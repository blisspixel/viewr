//! Bounded animated-image decoding and deterministic playback timing.
//!
//! Frames stay in memory only for the current image. Decoding runs through the
//! background-priority decode gate and never creates a disk cache.

use std::io::{BufReader, Read, Seek};
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use image::{AnimationDecoder, ImageDecoder};

use crate::decode::{ColorNormalizer, DecodedImage, SourceImage};
use crate::error::Error;

const MAX_ANIMATION_BYTES: usize = 256 * 1024 * 1024;
const MAX_ANIMATION_FRAMES: usize = 1_000;
const MIN_FRAME_DELAY: Duration = Duration::from_millis(10);
const MAX_FRAME_DELAY: Duration = Duration::from_hours(1);

/// One fully composited animation frame.
pub(crate) struct AnimationFrame {
    image: Arc<DecodedImage>,
    delay: Duration,
}

/// Loop behavior carried by the image container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AnimationRepeat {
    Infinite,
    Finite(NonZeroU32),
}

/// A bounded, fully decoded animation ready for UI-thread playback.
pub(crate) struct DecodedAnimation {
    frames: Vec<AnimationFrame>,
    repeat: AnimationRepeat,
}

impl DecodedAnimation {
    /// Decode animation frames for GIF, animated WebP, or APNG. A still image
    /// or a supported container with only one frame returns `Ok(None)`.
    #[cfg(test)]
    pub(crate) fn load_background_if_current(
        path: &Path,
        source: &crate::fs::ImageSource,
        current_generation: &AtomicU64,
        generation: u64,
    ) -> Result<Option<Self>, Error> {
        Self::load_background_if_current_with_hook(
            path,
            source,
            current_generation,
            generation,
            || {},
        )
    }

    /// Decode animation frames inside an outer full-content witness bracket.
    ///
    /// Callers must run a leading and trailing `source.version_is_current_while`
    /// check around the complete batch before publishing any returned frames.
    pub(crate) fn load_background_within_witness_bracket(
        path: &Path,
        source: &crate::fs::ImageSource,
        current_generation: &AtomicU64,
        generation: u64,
    ) -> Result<Option<Self>, Error> {
        let is_current = || current_generation.load(Ordering::Acquire) == generation;
        if !source.native_version_and_path_current_while(is_current) {
            return Ok(None);
        }
        let file = source
            .clone_for_decode()
            .map_err(|error| Error::Decode(error.to_string()))?;
        let animation = crate::decode::with_background_decode_permit(|| {
            Self::load_file_with_cancellation(path, file, &is_current)
        })?;
        if !source.native_version_and_path_current_while(is_current) {
            return Ok(None);
        }
        Ok(animation)
    }

    #[cfg(test)]
    fn load_background_if_current_with_hook(
        path: &Path,
        source: &crate::fs::ImageSource,
        current_generation: &AtomicU64,
        generation: u64,
        before_final_version_check: impl FnOnce(),
    ) -> Result<Option<Self>, Error> {
        let is_current = || current_generation.load(Ordering::Acquire) == generation;
        if !source.version_is_current_while(is_current) {
            return Ok(None);
        }
        let file = source
            .clone_for_decode()
            .map_err(|error| Error::Decode(error.to_string()))?;
        let animation = crate::decode::with_background_decode_permit(|| {
            Self::load_file_with_cancellation(path, file, &is_current)
        })?;
        before_final_version_check();
        if !source.version_is_current_while(is_current) {
            return Ok(None);
        }
        Ok(animation)
    }

    #[cfg(test)]
    fn load_with_cancellation(
        path: &Path,
        is_current: &impl Fn() -> bool,
    ) -> Result<Option<Self>, Error> {
        let source =
            crate::fs::ImageSource::open(path).map_err(|error| Error::Decode(error.to_string()))?;
        let file = source
            .clone_for_decode()
            .map_err(|error| Error::Decode(error.to_string()))?;
        Self::load_file_with_cancellation(path, file, is_current)
    }

    fn load_file_with_cancellation<R>(
        _path: &Path,
        mut file: R,
        is_current: &impl Fn() -> bool,
    ) -> Result<Option<Self>, Error>
    where
        R: Read + Seek,
    {
        if !is_current() {
            return Ok(None);
        }
        let format = image::ImageReader::new(BufReader::new(&mut file))
            .with_guessed_format()
            .map_err(|error| Error::Decode(format!("animation format detection failed: {error}")))?
            .format();
        file.rewind()
            .map_err(|error| Error::Decode(error.to_string()))?;
        if !is_current() {
            return Ok(None);
        }
        match format {
            Some(image::ImageFormat::Gif) => Self::decode_gif(file, is_current),
            Some(image::ImageFormat::WebP) => Self::decode_webp(file, is_current),
            Some(image::ImageFormat::Png) => Self::decode_apng(file, is_current),
            _ => Ok(None),
        }
    }

    pub(crate) fn decode_from_memory(bytes: &[u8]) -> Result<Option<Self>, Error> {
        let format = image::guess_format(bytes).ok();
        let is_current = || true;
        match format {
            Some(image::ImageFormat::Gif) => {
                Self::decode_gif(std::io::Cursor::new(bytes), &is_current)
            }
            Some(image::ImageFormat::WebP) => {
                Self::decode_webp(std::io::Cursor::new(bytes), &is_current)
            }
            Some(image::ImageFormat::Png) => {
                Self::decode_apng(std::io::Cursor::new(bytes), &is_current)
            }
            _ => Ok(None),
        }
    }

    fn decode_gif(
        file: impl Read + Seek,
        is_current: &impl Fn() -> bool,
    ) -> Result<Option<Self>, Error> {
        let reader = BufReader::new(file);
        let mut decoder = image::codecs::gif::GifDecoder::new(reader)
            .map_err(|error| animation_decode_error(&error))?;
        decoder
            .set_limits(animation_limits())
            .map_err(|error| animation_decode_error(&error))?;
        validate_animation_canvas(decoder.dimensions())?;
        let color_normalizer = ColorNormalizer::from_decoder(&mut decoder);
        let orientation = decoder
            .orientation()
            .map_err(|error| animation_decode_error(&error))?;
        collect_frames(decoder, orientation, &color_normalizer, is_current)
    }

    fn decode_webp(
        file: impl Read + Seek,
        is_current: &impl Fn() -> bool,
    ) -> Result<Option<Self>, Error> {
        let mut reader = BufReader::new(file);
        crate::decode::enforce_embedded_metadata_limits(&mut reader)?;
        reader
            .rewind()
            .map_err(|error| Error::Decode(error.to_string()))?;
        let mut decoder = image::codecs::webp::WebPDecoder::new(reader)
            .map_err(|error| animation_decode_error(&error))?;
        decoder
            .set_limits(animation_limits())
            .map_err(|error| animation_decode_error(&error))?;
        if !decoder.has_animation() {
            return Ok(None);
        }
        validate_animated_canvas(decoder.dimensions())?;
        let color_normalizer = ColorNormalizer::from_decoder(&mut decoder);
        let orientation = decoder
            .orientation()
            .map_err(|error| animation_decode_error(&error))?;
        collect_frames(decoder, orientation, &color_normalizer, is_current)
    }

    fn decode_apng(
        file: impl Read + Seek,
        is_current: &impl Fn() -> bool,
    ) -> Result<Option<Self>, Error> {
        let mut reader = BufReader::new(file);
        crate::decode::enforce_embedded_metadata_limits(&mut reader)?;
        reader
            .rewind()
            .map_err(|error| Error::Decode(error.to_string()))?;
        let mut decoder = image::codecs::png::PngDecoder::with_limits(reader, animation_limits())
            .map_err(|error| animation_decode_error(&error))?;
        if !decoder
            .is_apng()
            .map_err(|error| animation_decode_error(&error))?
        {
            return Ok(None);
        }
        validate_animated_canvas(decoder.dimensions())?;
        let color_normalizer = ColorNormalizer::from_decoder(&mut decoder);
        let orientation = decoder
            .orientation()
            .map_err(|error| animation_decode_error(&error))?;
        let decoder = decoder
            .apng()
            .map_err(|error| animation_decode_error(&error))?;
        collect_frames(decoder, orientation, &color_normalizer, is_current)
    }
}

fn animation_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(viewr_protocol::MAX_DECODE_DIMENSION);
    limits.max_image_height = Some(viewr_protocol::MAX_DECODE_DIMENSION);
    limits.max_alloc = Some(u64::try_from(MAX_ANIMATION_BYTES).unwrap_or(u64::MAX));
    limits
}

fn validate_animation_canvas((width, height): (u32, u32)) -> Result<(), Error> {
    let bytes = viewr_protocol::checked_rgba_len(width, height)
        .map_err(|error| Error::Decode(error.to_string()))?;
    if bytes > MAX_ANIMATION_BYTES {
        return Err(Error::Decode(format!(
            "animation canvas exceeds the {} MiB playback limit",
            MAX_ANIMATION_BYTES / (1024 * 1024)
        )));
    }
    Ok(())
}

fn validate_animated_canvas((width, height): (u32, u32)) -> Result<(), Error> {
    let bytes = viewr_protocol::checked_rgba_len(width, height)
        .map_err(|error| Error::Decode(error.to_string()))?;
    // Called only once a stream is known to be animated (at least two frames),
    // rejecting canvases whose two-frame footprint already exceeds the limit.
    if bytes
        .checked_mul(2)
        .is_none_or(|two| two > MAX_ANIMATION_BYTES)
    {
        return Err(Error::Decode(format!(
            "animation canvas exceeds the {} MiB playback limit",
            MAX_ANIMATION_BYTES / (1024 * 1024)
        )));
    }
    Ok(())
}

fn animation_decode_error(error: &image::ImageError) -> Error {
    Error::Decode(format!("animation decode failed: {error}"))
}

fn collect_frames<'a>(
    decoder: impl AnimationDecoder<'a>,
    orientation: image::metadata::Orientation,
    color_normalizer: &ColorNormalizer,
    is_current: &impl Fn() -> bool,
) -> Result<Option<DecodedAnimation>, Error> {
    collect_frames_with_limit(
        decoder,
        orientation,
        color_normalizer,
        MAX_ANIMATION_BYTES,
        is_current,
    )
}

fn collect_frames_with_limit<'a>(
    decoder: impl AnimationDecoder<'a>,
    orientation: image::metadata::Orientation,
    color_normalizer: &ColorNormalizer,
    max_bytes: usize,
    is_current: &impl Fn() -> bool,
) -> Result<Option<DecodedAnimation>, Error> {
    let repeat = match decoder.loop_count() {
        image::metadata::LoopCount::Infinite => AnimationRepeat::Infinite,
        image::metadata::LoopCount::Finite(count) => AnimationRepeat::Finite(count),
    };
    let mut frames = Vec::new();
    let mut decoded_bytes = 0usize;
    let mut expected_dimensions = None;

    let mut decoded_frames = decoder.into_frames();
    loop {
        if !is_current() {
            return Ok(None);
        }
        let Some(frame_result) = decoded_frames.next() else {
            break;
        };
        if frames.len() == MAX_ANIMATION_FRAMES {
            return Err(Error::Decode(format!(
                "animation exceeds the {MAX_ANIMATION_FRAMES}-frame safety limit"
            )));
        }
        let frame = frame_result.map_err(|error| animation_decode_error(&error))?;
        let delay = normalized_frame_delay(frame.delay());
        // Check byte budget using raw frame dimensions (invariant under 90-degree
        // orientation transforms) before applying orientation or color conversion.
        let (raw_width, raw_height) = frame.buffer().dimensions();
        let raw_bytes = viewr_protocol::checked_rgba_len(raw_width, raw_height)
            .map_err(|error| Error::Decode(error.to_string()))?;
        let next_bytes = decoded_bytes
            .checked_add(raw_bytes)
            .ok_or_else(|| Error::Decode("animation byte count overflowed".into()))?;
        if next_bytes > max_bytes {
            return Err(Error::Decode(format!(
                "animation exceeds the {} MiB playback limit",
                max_bytes / (1024 * 1024)
            )));
        }
        let mut image = image::DynamicImage::ImageRgba8(frame.into_buffer());
        image.apply_orientation(orientation);
        let buffer = image.into_rgba8();
        let (width, height) = buffer.dimensions();
        let expected_bytes = viewr_protocol::checked_rgba_len(width, height)
            .map_err(|error| Error::Decode(error.to_string()))?;
        if expected_dimensions.is_some_and(|dimensions| dimensions != (width, height)) {
            return Err(Error::Decode(
                "animation frames returned inconsistent dimensions".into(),
            ));
        }
        expected_dimensions = Some((width, height));
        decoded_bytes = decoded_bytes
            .checked_add(expected_bytes)
            .ok_or_else(|| Error::Decode("animation byte count overflowed".into()))?;
        if decoded_bytes > max_bytes {
            return Err(Error::Decode(format!(
                "animation exceeds the {} MiB playback limit",
                max_bytes / (1024 * 1024)
            )));
        }
        let rgba = buffer.into_raw();
        if rgba.len() != expected_bytes {
            return Err(Error::Decode(
                "animation frame returned an invalid RGBA buffer".into(),
            ));
        }
        let Some(image) = color_normalizer
            .normalize_while_current(SourceImage::new(rgba, width, height)?, is_current)?
        else {
            return Ok(None);
        };
        frames.push(AnimationFrame {
            image: Arc::new(image),
            delay,
        });
    }

    if frames.len() <= 1 {
        Ok(None)
    } else {
        Ok(Some(DecodedAnimation { frames, repeat }))
    }
}

fn stepped_index(index: usize, delta: isize, count: usize) -> Option<usize> {
    let next = index.checked_add_signed(delta)?;
    if next == index || next >= count {
        None
    } else {
        Some(next)
    }
}

fn normalized_frame_delay(delay: image::Delay) -> Duration {
    let (numerator, denominator) = delay.numer_denom_ms();
    let denominator = u128::from(denominator.max(1));
    let nanos = u128::from(numerator)
        .saturating_mul(1_000_000)
        .checked_div(denominator)
        .unwrap_or(0);
    let nanos = u64::try_from(nanos).unwrap_or(u64::MAX);
    Duration::from_nanos(nanos).clamp(MIN_FRAME_DELAY, MAX_FRAME_DELAY)
}

/// Mutable playback cursor with an explicit wake deadline.
pub(crate) struct AnimationPlayback {
    animation: DecodedAnimation,
    frame_index: usize,
    completed_cycles: u32,
    playing: bool,
    next_frame_at: Option<Instant>,
}

impl AnimationPlayback {
    pub(crate) fn new(animation: DecodedAnimation, now: Instant) -> Self {
        debug_assert!(animation.frames.len() > 1);
        let next_frame_at = now.checked_add(animation.frames[0].delay);
        Self {
            animation,
            frame_index: 0,
            completed_cycles: 0,
            playing: true,
            next_frame_at,
        }
    }

    pub(crate) fn current_image(&self) -> Arc<DecodedImage> {
        Arc::clone(&self.animation.frames[self.frame_index].image)
    }

    pub(crate) const fn frame_index(&self) -> usize {
        self.frame_index
    }

    pub(crate) fn frame_count(&self) -> usize {
        self.animation.frames.len()
    }

    #[must_use]
    pub(crate) fn all_frames_fit(&self, fits: impl Fn(&DecodedImage) -> bool) -> bool {
        self.animation.frames.iter().all(|frame| fits(&frame.image))
    }

    pub(crate) const fn is_playing(&self) -> bool {
        self.playing
    }

    pub(crate) const fn next_deadline(&self) -> Option<Instant> {
        self.next_frame_at
    }

    pub(crate) fn toggle(&mut self, now: Instant) {
        if self.playing {
            self.playing = false;
            self.next_frame_at = None;
            return;
        }
        if self.finished() {
            self.frame_index = 0;
            self.completed_cycles = 0;
        }
        self.playing = true;
        self.next_frame_at = now.checked_add(self.current_delay());
    }

    pub(crate) fn pause(&mut self) {
        self.playing = false;
        self.next_frame_at = None;
    }

    /// Pause timed playback and move by `delta` frames without wrapping.
    pub(crate) fn step(&mut self, delta: isize) -> bool {
        self.pause();
        let Some(next) = stepped_index(self.frame_index, delta, self.animation.frames.len()) else {
            return false;
        };
        if self.finished() && next + 1 < self.animation.frames.len() {
            self.completed_cycles = self.completed_cycles.saturating_sub(1);
        }
        self.frame_index = next;
        true
    }

    #[must_use]
    pub(crate) fn can_step(&self, delta: isize) -> bool {
        stepped_index(self.frame_index, delta, self.animation.frames.len()).is_some()
    }

    /// Advance every due frame, returning whether the displayed frame changed.
    pub(crate) fn advance(&mut self, now: Instant) -> bool {
        if !self.playing {
            return false;
        }
        let mut changed = false;
        let max_steps = self.animation.frames.len().saturating_mul(2).max(1);
        for _ in 0..max_steps {
            let Some(deadline) = self.next_frame_at else {
                break;
            };
            if deadline > now {
                break;
            }
            changed |= self.advance_one();
            if self.playing {
                self.next_frame_at = deadline.checked_add(self.current_delay());
            } else {
                self.next_frame_at = None;
                break;
            }
        }
        if self.next_frame_at.is_some_and(|deadline| deadline <= now) {
            self.next_frame_at = now.checked_add(self.current_delay());
        }
        changed
    }

    fn advance_one(&mut self) -> bool {
        if self.frame_index + 1 < self.animation.frames.len() {
            self.frame_index += 1;
            return true;
        }
        self.completed_cycles = self.completed_cycles.saturating_add(1);
        if self.finished() {
            self.playing = false;
            return false;
        }
        self.frame_index = 0;
        true
    }

    fn current_delay(&self) -> Duration {
        self.animation.frames[self.frame_index].delay
    }

    fn finished(&self) -> bool {
        match self.animation.repeat {
            AnimationRepeat::Infinite => false,
            AnimationRepeat::Finite(total) => self.completed_cycles >= total.get(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::ColorProfileStatus;
    use crate::ephemeral::TempWorkspace;
    use std::fs::File;
    use std::io::Write;

    fn write_apng(path: &Path) {
        let file = File::create(path).unwrap();
        let mut encoder = png::Encoder::new(file, 2, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_animated(2, 0).unwrap();
        encoder.set_frame_delay(1, 50).unwrap();
        encoder.validate_sequence(true);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[255, 0, 0, 255, 255, 0, 0, 255])
            .unwrap();
        writer
            .write_image_data(&[0, 0, 255, 255, 0, 0, 255, 255])
            .unwrap();
        writer.finish().unwrap();
    }

    fn push_u24(bytes: &mut Vec<u8>, value: u32) {
        assert!(value <= 0x00ff_ffff);
        bytes.extend_from_slice(&value.to_le_bytes()[..3]);
    }

    fn push_webp_chunk(bytes: &mut Vec<u8>, kind: [u8; 4], payload: &[u8]) {
        bytes.extend_from_slice(&kind);
        bytes.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_le_bytes());
        bytes.extend_from_slice(payload);
        if !payload.len().is_multiple_of(2) {
            bytes.push(0);
        }
    }

    fn lossless_webp_chunk(image: &image::RgbaImage) -> Vec<u8> {
        let mut still = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut still)
            .encode(
                image.as_raw(),
                image.width(),
                image.height(),
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        assert_eq!(&still[..4], b"RIFF");
        assert_eq!(&still[8..12], b"WEBP");
        assert_eq!(&still[12..16], b"VP8L");
        let payload_len =
            usize::try_from(u32::from_le_bytes(still[16..20].try_into().unwrap())).unwrap();
        let end = 20 + payload_len + (payload_len % 2);
        assert_eq!(end, still.len());
        still[12..end].to_vec()
    }

    fn write_animated_webp(path: &Path) {
        let mut chunks = Vec::new();
        let mut extended = vec![0x02, 0, 0, 0];
        push_u24(&mut extended, 1);
        push_u24(&mut extended, 0);
        push_webp_chunk(&mut chunks, *b"VP8X", &extended);

        let mut animation = Vec::new();
        animation.extend_from_slice(&0_u32.to_le_bytes());
        animation.extend_from_slice(&0_u16.to_le_bytes());
        push_webp_chunk(&mut chunks, *b"ANIM", &animation);

        for color in [[255, 0, 0, 255], [0, 0, 255, 255]] {
            let image = image::RgbaImage::from_pixel(2, 1, image::Rgba(color));
            let mut payload = Vec::new();
            push_u24(&mut payload, 0);
            push_u24(&mut payload, 0);
            push_u24(&mut payload, 1);
            push_u24(&mut payload, 0);
            push_u24(&mut payload, 25);
            payload.push(0);
            payload.extend_from_slice(&lossless_webp_chunk(&image));
            push_webp_chunk(&mut chunks, *b"ANMF", &payload);
        }

        let riff_size = u32::try_from(4 + chunks.len()).unwrap();
        let mut file = File::create(path).unwrap();
        file.write_all(b"RIFF").unwrap();
        file.write_all(&riff_size.to_le_bytes()).unwrap();
        file.write_all(b"WEBP").unwrap();
        file.write_all(&chunks).unwrap();
    }

    fn assert_two_frame_colors(animation: &DecodedAnimation) {
        assert_eq!(animation.frames.len(), 2);
        let first = &animation.frames[0].image.rgba[..4];
        let second = &animation.frames[1].image.rgba[..4];
        assert!(first[0] >= 254);
        assert_eq!(&first[1..], &[0, 0, 255]);
        assert!(second[2] >= 254);
        assert_eq!(second[0], 0);
        assert_eq!(second[1], 0);
        assert_eq!(second[3], 255);
        assert_eq!(animation.repeat, AnimationRepeat::Infinite);
    }

    fn frame(id: u8, delay_ms: u64) -> AnimationFrame {
        AnimationFrame {
            image: Arc::new(DecodedImage {
                rgba: vec![id, 0, 0, 255],
                width: 1,
                height: 1,
                color_profile: ColorProfileStatus::AssumedSrgb,
                working_color: crate::color::WorkingColorEncoding::SRGB_RGBA8,
                decode_proof: None,
            }),
            delay: Duration::from_millis(delay_ms),
        }
    }

    fn playback(repeat: AnimationRepeat, now: Instant) -> AnimationPlayback {
        AnimationPlayback::new(
            DecodedAnimation {
                frames: vec![frame(1, 20), frame(2, 30)],
                repeat,
            },
            now,
        )
    }

    #[test]
    fn gif_loader_decodes_timing_and_composited_frames() {
        let workspace = TempWorkspace::new("animated_gif").unwrap();
        let path = workspace.path().join("two-frames.gif");
        let file = File::create(&path).unwrap();
        let mut encoder = image::codecs::gif::GifEncoder::new(file);
        encoder
            .set_repeat(image::codecs::gif::Repeat::Infinite)
            .unwrap();
        let frames = [
            image::Frame::from_parts(
                image::RgbaImage::from_pixel(2, 1, image::Rgba([255, 0, 0, 255])),
                0,
                0,
                image::Delay::from_numer_denom_ms(20, 1),
            ),
            image::Frame::from_parts(
                image::RgbaImage::from_pixel(2, 1, image::Rgba([0, 0, 255, 255])),
                0,
                0,
                image::Delay::from_numer_denom_ms(30, 1),
            ),
        ];
        encoder.encode_frames(frames).unwrap();
        drop(encoder);

        let animation = DecodedAnimation::load_with_cancellation(&path, &|| true)
            .unwrap()
            .unwrap();
        assert_eq!(animation.frames.len(), 2);
        assert_eq!(animation.frames[0].delay, Duration::from_millis(20));
        assert_eq!(animation.frames[1].delay, Duration::from_millis(30));
        assert_eq!(animation.frames[0].image.rgba[0], 255);
        assert_eq!(animation.frames[1].image.rgba[2], 255);
        assert_eq!(animation.repeat, AnimationRepeat::Infinite);
    }

    #[test]
    fn apng_loader_decodes_frames_timing_and_looping() {
        let workspace = TempWorkspace::new("animated_apng").unwrap();
        let path = workspace.path().join("two-frames.png");
        write_apng(&path);

        let animation = DecodedAnimation::load_with_cancellation(&path, &|| true)
            .unwrap()
            .unwrap();

        assert_two_frame_colors(&animation);
        assert_eq!(animation.frames[0].delay, Duration::from_millis(20));
        assert_eq!(animation.frames[1].delay, Duration::from_millis(20));
    }

    #[test]
    fn animated_webp_loader_decodes_frames_timing_and_looping() {
        let workspace = TempWorkspace::new("animated_webp").unwrap();
        let path = workspace.path().join("two-frames.webp");
        write_animated_webp(&path);

        let animation = DecodedAnimation::load_with_cancellation(&path, &|| true)
            .unwrap()
            .unwrap();

        assert_two_frame_colors(&animation);
        assert_eq!(animation.frames[0].delay, Duration::from_millis(25));
        assert_eq!(animation.frames[1].delay, Duration::from_millis(25));
    }

    #[test]
    fn animation_rejects_an_accepted_source_changed_by_path_replacement() {
        let workspace = TempWorkspace::new("animated_source_identity").unwrap();
        let path = workspace.path().join("animated.gif");
        let retained = workspace.path().join("retained.gif");
        let encode = |path: &Path, color: image::Rgba<u8>| {
            let file = File::create(path).unwrap();
            let mut encoder = image::codecs::gif::GifEncoder::new(file);
            encoder
                .encode_frames([
                    image::Frame::new(image::RgbaImage::from_pixel(1, 1, color)),
                    image::Frame::new(image::RgbaImage::from_pixel(1, 1, color)),
                ])
                .unwrap();
        };
        encode(&path, image::Rgba([255, 0, 0, 255]));
        let source = crate::fs::ImageSource::open(&path).unwrap();
        std::fs::rename(&path, &retained).unwrap();
        encode(&path, image::Rgba([0, 255, 0, 255]));
        let generation = AtomicU64::new(1);

        let animation =
            DecodedAnimation::load_background_if_current(&path, &source, &generation, 1).unwrap();
        assert!(animation.is_none());
        assert!(!source.version_is_current());
        assert_eq!(
            source.matches_path(&path),
            crate::fs::ImageSourceMatch::Changed
        );
    }

    #[test]
    fn animation_is_rejected_if_the_accepted_object_changes_during_decode() {
        let workspace = TempWorkspace::new("animated_source_version").unwrap();
        let path = workspace.path().join("animated.gif");
        let replacement = workspace.path().join("replacement.gif");
        let encode = |path: &Path, color: image::Rgba<u8>| {
            let file = File::create(path).unwrap();
            let mut encoder = image::codecs::gif::GifEncoder::new(file);
            encoder
                .encode_frames([
                    image::Frame::new(image::RgbaImage::from_pixel(1, 1, color)),
                    image::Frame::new(image::RgbaImage::from_pixel(1, 1, color)),
                ])
                .unwrap();
        };
        encode(&path, image::Rgba([255, 0, 0, 255]));
        encode(&replacement, image::Rgba([0, 255, 0, 255]));
        let source = crate::fs::ImageSource::open(&path).unwrap();
        let generation = AtomicU64::new(1);

        let animation = DecodedAnimation::load_background_if_current_with_hook(
            &path,
            &source,
            &generation,
            1,
            || std::fs::write(&path, std::fs::read(&replacement).unwrap()).unwrap(),
        )
        .unwrap();

        assert!(animation.is_none());
        assert!(!source.version_is_current());
    }

    #[test]
    fn still_png_is_not_reported_as_animation() {
        let workspace = TempWorkspace::new("animated_still").unwrap();
        let path = workspace.path().join("still.png");
        image::RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 255]))
            .save(&path)
            .unwrap();
        assert!(
            DecodedAnimation::load_with_cancellation(&path, &|| true)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn animation_is_detected_by_content_after_a_misleading_rename() {
        let workspace = TempWorkspace::new("animated_content_detection").unwrap();
        let gif_path = workspace.path().join("two-frames.gif");
        let renamed_path = workspace.path().join("two-frames.png");
        let file = File::create(&gif_path).unwrap();
        let mut encoder = image::codecs::gif::GifEncoder::new(file);
        encoder
            .encode_frames([
                image::Frame::new(image::RgbaImage::from_pixel(
                    1,
                    1,
                    image::Rgba([1, 2, 3, 255]),
                )),
                image::Frame::new(image::RgbaImage::from_pixel(
                    1,
                    1,
                    image::Rgba([4, 5, 6, 255]),
                )),
            ])
            .unwrap();
        drop(encoder);
        std::fs::rename(gif_path, &renamed_path).unwrap();

        let animation = DecodedAnimation::load_with_cancellation(&renamed_path, &|| true)
            .unwrap()
            .unwrap();
        assert_eq!(animation.frames.len(), 2);
    }

    #[test]
    fn superseded_animation_stops_between_frames() {
        let workspace = TempWorkspace::new("animated_frame_cancellation").unwrap();
        let path = workspace.path().join("three-frames.gif");
        let file = File::create(&path).unwrap();
        let mut encoder = image::codecs::gif::GifEncoder::new(file);
        encoder
            .encode_frames((0..3).map(|value| {
                image::Frame::new(image::RgbaImage::from_pixel(
                    2,
                    2,
                    image::Rgba([value, 0, 0, 255]),
                ))
            }))
            .unwrap();
        drop(encoder);

        let checks = std::cell::Cell::new(0_u8);
        let animation = DecodedAnimation::load_with_cancellation(&path, &|| {
            let next = checks.get() + 1;
            checks.set(next);
            next < 4
        })
        .unwrap();
        assert!(animation.is_none());
        assert_eq!(checks.get(), 4);
    }

    #[test]
    fn frame_delay_is_safe_and_fractional() {
        assert_eq!(
            normalized_frame_delay(image::Delay::from_numer_denom_ms(0, 1)),
            MIN_FRAME_DELAY
        );
        assert_eq!(
            normalized_frame_delay(image::Delay::from_numer_denom_ms(25, 2)),
            Duration::from_micros(12_500)
        );
        assert_eq!(
            normalized_frame_delay(image::Delay::from_numer_denom_ms(u32::MAX, 1)),
            MAX_FRAME_DELAY
        );
    }

    #[test]
    fn animation_canvas_is_bounded_before_frame_allocation() {
        // Single-frame GIFs cannot be distinguished pre-decode, so the GIF canvas
        // check allows up to one full 256 MiB frame.
        assert!(validate_animation_canvas((8_192, 8_192)).is_ok());
        let error = validate_animation_canvas((9_000, 8_000)).unwrap_err();
        assert!(error.to_string().contains("playback limit"));

        // Confirmed animations enforce a two-frame floor before allocating.
        assert!(validate_animated_canvas((4_096, 4_096)).is_ok());
        let error = validate_animated_canvas((8_192, 8_192)).unwrap_err();
        assert!(error.to_string().contains("playback limit"));
    }

    #[test]
    fn playback_advances_pauses_and_restarts() {
        let now = Instant::now();
        let mut playback = playback(AnimationRepeat::Finite(NonZeroU32::new(1).unwrap()), now);
        assert_eq!(playback.current_image().rgba[0], 1);
        assert!(!playback.advance(now + Duration::from_millis(19)));
        assert!(playback.advance(now + Duration::from_millis(20)));
        assert_eq!(playback.frame_index(), 1);
        assert!(!playback.advance(now + Duration::from_millis(50)));
        assert!(!playback.is_playing());
        playback.toggle(now + Duration::from_millis(60));
        assert!(playback.is_playing());
        assert_eq!(playback.frame_index(), 0);
        playback.toggle(now + Duration::from_millis(61));
        assert!(!playback.is_playing());
        assert_eq!(playback.next_deadline(), None);
    }

    #[test]
    fn paused_step_does_not_wrap_or_resume() {
        let now = Instant::now();
        let mut playback = playback(AnimationRepeat::Infinite, now);
        assert!(playback.step(1));
        assert_eq!(playback.frame_index(), 1);
        assert!(!playback.is_playing());
        assert!(!playback.step(1));
        assert!(playback.can_step(-1));
        assert!(playback.step(-1));
        assert_eq!(playback.frame_index(), 0);
        assert!(!playback.can_step(-1));
    }

    #[test]
    fn infinite_playback_resynchronizes_after_a_long_stall() {
        let now = Instant::now();
        let mut playback = playback(AnimationRepeat::Infinite, now);
        assert!(playback.advance(now + Duration::from_secs(10)));
        assert!(playback.is_playing());
        assert!(
            playback
                .next_deadline()
                .is_some_and(|deadline| deadline > now)
        );
    }

    #[test]
    fn stepping_back_from_finished_finite_loop_resumes_from_stepped_frame() {
        let now = Instant::now();
        let mut playback = playback(AnimationRepeat::Finite(NonZeroU32::new(1).unwrap()), now);
        assert!(playback.advance(now + Duration::from_millis(20)));
        assert_eq!(playback.frame_index(), 1);
        assert!(!playback.advance(now + Duration::from_millis(50)));
        assert!(!playback.is_playing());
        assert!(playback.finished());

        assert!(playback.step(-1));
        assert_eq!(playback.frame_index(), 0);
        assert!(!playback.finished());

        playback.toggle(now + Duration::from_millis(60));
        assert!(playback.is_playing());
        assert_eq!(playback.frame_index(), 0);
        assert!(playback.advance(now + Duration::from_millis(80)));
        assert_eq!(playback.frame_index(), 1);
        assert!(!playback.advance(now + Duration::from_millis(120)));
        assert!(!playback.is_playing());
        assert!(playback.finished());
    }

    #[test]
    fn all_frames_fit_reports_false_when_any_frame_fails_predicate() {
        let now = Instant::now();
        let playback = playback(AnimationRepeat::Infinite, now);
        assert!(playback.all_frames_fit(|frame| frame.width <= 16 && frame.height <= 16));
        assert!(!playback.all_frames_fit(|frame| frame.width == 0));
    }

    #[test]
    fn collect_frames_accepts_exact_budget_and_canvas_enforces_two_frame_floor() {
        struct FixedDecoder {
            total: usize,
        }

        impl<'a> image::AnimationDecoder<'a> for FixedDecoder {
            fn into_frames(self) -> image::Frames<'a> {
                let mut produced = 0;
                let total = self.total;
                image::Frames::new(Box::new(std::iter::from_fn(move || {
                    if produced == total {
                        return None;
                    }
                    produced += 1;
                    Some(Ok(image::Frame::new(image::RgbaImage::new(2, 2))))
                })))
            }

            fn loop_count(&self) -> image::metadata::LoopCount {
                image::metadata::LoopCount::Infinite
            }
        }

        // Exact budget (2 frames * 16 bytes = 32 bytes) must succeed cleanly.
        let exact = super::collect_frames_with_limit(
            FixedDecoder { total: 2 },
            image::metadata::Orientation::NoTransforms,
            &ColorNormalizer::assumed_srgb(),
            32,
            &|| true,
        )
        .unwrap_or_else(|err| panic!("exact budget must succeed: {err}"))
        .expect("two frames form an animation");
        assert_eq!(exact.frames.len(), 2);

        // One extra frame exceeds the 32-byte limit and fails closed.
        let Err(err) = super::collect_frames_with_limit(
            FixedDecoder { total: 3 },
            image::metadata::Orientation::NoTransforms,
            &ColorNormalizer::assumed_srgb(),
            32,
            &|| true,
        ) else {
            panic!("third frame must exceed budget");
        };
        assert!(err.to_string().contains("playback limit"), "{err}");

        // 4096x4096 -> 64 MiB/frame (128 MiB for two frames) fits within 256 MiB.
        assert!(super::validate_animated_canvas((4096, 4096)).is_ok());
        // 6000x6000 -> 144 MiB/frame (288 MiB for two frames) exceeds 256 MiB.
        assert!(super::validate_animated_canvas((6000, 6000)).is_err());
    }
}
