//! Non-destructive edits and export: cropping and saving to another format.
//!
//! Export re-encodes from raw pixels. By default any metadata in the source
//! file (EXIF, GPS, camera serials) is **dropped** as a deliberate privacy
//! property. Users can opt in to retain EXIF for a session via
//! [`SaveOptions::retain_exif`]. See `docs/PRIVACY.md`.

use std::io::{BufWriter, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use image::{ColorType, ExtendedColorType, ImageEncoder as _, ImageFormat};
use little_exif::exif_tag::ExifTag;
use little_exif::filetype::FileExtension;
use little_exif::ifd::ExifTagGroup;
use little_exif::metadata::Metadata;

use crate::color::WorkingColorEncoding;
use crate::decode::DecodedImage;
use crate::error::Error;

/// A pixel rectangle, used to describe a crop region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    /// Left edge, in pixels from the image's left.
    pub x: u32,
    /// Top edge, in pixels from the image's top.
    pub y: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

/// Lossless quarter-turn and axis-flip operations applied by the viewer.
///
/// Flips use source-image axes and are followed by the clockwise rotation. This
/// is the same sampling order as the GPU preview, so exported pixels match the
/// visible image exactly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PixelTransform {
    quarter_turns: i32,
    flip_horizontal: bool,
    flip_vertical: bool,
}

impl PixelTransform {
    /// Construct a transform from the viewer's current rotation and flip state.
    #[must_use]
    pub const fn new(quarter_turns: i32, flip_horizontal: bool, flip_vertical: bool) -> Self {
        Self {
            quarter_turns,
            flip_horizontal,
            flip_vertical,
        }
    }

    /// Return whether applying this transform would leave every pixel unchanged.
    #[must_use]
    pub fn is_identity(self) -> bool {
        self.quarter_turns.rem_euclid(4) == 0 && !self.flip_horizontal && !self.flip_vertical
    }

    /// Return the output dimensions after the quarter-turn rotation.
    #[must_use]
    pub fn output_size(self, source: (u32, u32)) -> (u32, u32) {
        if self.quarter_turns.rem_euclid(2) == 0 {
            source
        } else {
            (source.1, source.0)
        }
    }

    /// Materialize the transform into a tightly packed RGBA8 image.
    ///
    /// # Errors
    /// Returns [`Error::Encode`] when the source buffer does not match its
    /// dimensions or the output allocation cannot be reserved.
    pub fn apply(self, source: &DecodedImage) -> Result<DecodedImage, Error> {
        let source_len = rgba_len(source.width, source.height)?;
        if source.rgba.len() != source_len {
            return Err(Error::Encode(
                "pixel buffer does not match dimensions".to_owned(),
            ));
        }

        let output_size = self.output_size((source.width, source.height));
        let output_len = rgba_len(output_size.0, output_size.1)?;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(output_len).map_err(|error| {
            Error::Encode(format!("could not allocate transformed image: {error}"))
        })?;
        rgba.resize(output_len, 0);

        let rotation = self.quarter_turns.rem_euclid(4);
        for output_y in 0..output_size.1 {
            for output_x in 0..output_size.0 {
                let (mut source_x, mut source_y) = match rotation {
                    1 => (output_y, source.height - 1 - output_x),
                    2 => (source.width - 1 - output_x, source.height - 1 - output_y),
                    3 => (source.width - 1 - output_y, output_x),
                    _ => (output_x, output_y),
                };
                if self.flip_horizontal {
                    source_x = source.width - 1 - source_x;
                }
                if self.flip_vertical {
                    source_y = source.height - 1 - source_y;
                }

                let source_offset = pixel_offset(source_x, source_y, source.width)?;
                let output_offset = pixel_offset(output_x, output_y, output_size.0)?;
                rgba[output_offset..output_offset + 4]
                    .copy_from_slice(&source.rgba[source_offset..source_offset + 4]);
            }
        }

        Ok(DecodedImage {
            rgba,
            width: output_size.0,
            height: output_size.1,
            color_profile: source.color_profile,
            working_color: source.working_color,
            decode_proof: source.decode_proof,
        })
    }
}

fn rgba_len(width: u32, height: u32) -> Result<usize, Error> {
    let bytes = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| Error::Encode("image dimensions overflow the pixel buffer".to_owned()))?;
    usize::try_from(bytes)
        .map_err(|_| Error::Encode("image dimensions exceed this platform's limits".to_owned()))
}

fn pixel_offset(x: u32, y: u32, width: u32) -> Result<usize, Error> {
    let offset = (u64::from(y) * u64::from(width) + u64::from(x)) * 4;
    usize::try_from(offset)
        .map_err(|_| Error::Encode("pixel offset exceeds this platform's limits".to_owned()))
}

/// Largest image, in pixels, accepted for one clipboard copy.
///
/// The check uses dimensions before the buffer is read, so an oversized image
/// is refused without allocating a transformed copy.
pub(crate) const MAX_CLIPBOARD_PIXELS: u64 = 32 * 1024 * 1024;

/// Tightly packed RGBA8 pixels ready for the system clipboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClipboardImage {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

/// Why a clipboard copy did not produce pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipboardCopyError {
    /// Width times height exceeds [`MAX_CLIPBOARD_PIXELS`].
    TooLarge,
    /// The buffer is empty, zero-sized, or does not match its dimensions.
    Pixels,
}

/// Why pasting an image from the OS clipboard failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipboardPasteError {
    /// Image has zero width or height.
    Empty,
    /// Image exceeds viewer decode dimensions or [`MAX_CLIPBOARD_PIXELS`].
    TooLarge,
    /// Pixel slice length does not match `width * height * 4`.
    InvalidPixels,
}

/// Validate OS clipboard RGBA8 bytes into a [`DecodedImage`] ready for viewing
/// and export, enforcing dimension and pixel-count caps before allocation.
pub(crate) fn decode_clipboard_rgba(
    width: usize,
    height: usize,
    bytes: Vec<u8>,
) -> Result<DecodedImage, ClipboardPasteError> {
    let Ok(w) = u32::try_from(width) else {
        return Err(ClipboardPasteError::TooLarge);
    };
    let Ok(h) = u32::try_from(height) else {
        return Err(ClipboardPasteError::TooLarge);
    };
    if w == 0 || h == 0 {
        return Err(ClipboardPasteError::Empty);
    }
    if w > crate::decode::MAX_DECODE_DIMENSION
        || h > crate::decode::MAX_DECODE_DIMENSION
        || u64::from(w).saturating_mul(u64::from(h)) > MAX_CLIPBOARD_PIXELS
    {
        return Err(ClipboardPasteError::TooLarge);
    }
    let Ok(expected) = rgba_len(w, h) else {
        return Err(ClipboardPasteError::TooLarge);
    };
    if bytes.len() != expected {
        return Err(ClipboardPasteError::InvalidPixels);
    }
    Ok(DecodedImage {
        rgba: bytes,
        width: w,
        height: h,
        color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
        working_color: WorkingColorEncoding::SRGB_RGBA8,
        decode_proof: None,
    })
}

/// Prepare the on-screen image for the clipboard.
///
/// An identity transform clones the source bytes. Any other transform uses the
/// same pixel order as the GPU preview.
pub(crate) fn clipboard_image(
    source: &DecodedImage,
    transform: PixelTransform,
) -> Result<ClipboardImage, ClipboardCopyError> {
    if source.width == 0 || source.height == 0 {
        return Err(ClipboardCopyError::Pixels);
    }
    let pixels = u64::from(source.width).saturating_mul(u64::from(source.height));
    if pixels > MAX_CLIPBOARD_PIXELS {
        return Err(ClipboardCopyError::TooLarge);
    }
    if transform.is_identity() {
        let expected =
            rgba_len(source.width, source.height).map_err(|_| ClipboardCopyError::Pixels)?;
        if source.rgba.len() != expected {
            return Err(ClipboardCopyError::Pixels);
        }
        return Ok(ClipboardImage {
            width: source.width,
            height: source.height,
            rgba: source.rgba.clone(),
        });
    }
    let transformed = transform
        .apply(source)
        .map_err(|_| ClipboardCopyError::Pixels)?;
    Ok(ClipboardImage {
        width: transformed.width,
        height: transformed.height,
        rgba: transformed.rgba,
    })
}

/// Largest edge length accepted for an interactive in-memory Resize.
pub const MAX_RESIZE_EDGE: u32 = 16_384;

/// Largest pixel count accepted for an interactive in-memory Resize (64 megapixels).
pub const MAX_RESIZE_PIXELS: u64 = 64 * 1024 * 1024;

/// Resampling filter choices for in-memory image Resize.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResizeFilter {
    /// High-detail sharpness for downscaling and photographs.
    #[default]
    Lanczos3,
    /// Smooth cubic interpolation with balanced edge contrast.
    CatmullRom,
    /// Linear filtering with minimal ringing.
    Triangle,
    /// Nearest-neighbor pixel sampling for crisp pixel art.
    Nearest,
}

impl ResizeFilter {
    /// Every supported resampling filter in display order.
    pub const ALL: [Self; 4] = [
        Self::Lanczos3,
        Self::CatmullRom,
        Self::Triangle,
        Self::Nearest,
    ];

    /// Cataloged English label for controls.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Lanczos3 => "Lanczos3",
            Self::CatmullRom => "Catmull-Rom",
            Self::Triangle => "Triangle",
            Self::Nearest => "Nearest",
        }
    }

    const fn support(self) -> f32 {
        match self {
            Self::Lanczos3 => 3.0,
            Self::CatmullRom => 2.0,
            Self::Triangle => 1.0,
            Self::Nearest => 0.0,
        }
    }

    fn kernel(self, x: f32) -> f32 {
        match self {
            Self::Triangle => {
                let a = x.abs();
                if a < 1.0 { 1.0 - a } else { 0.0 }
            }
            Self::CatmullRom => {
                let a = x.abs();
                if a < 1.0 {
                    (1.5 * a * a * a) - (2.5 * a * a) + 1.0
                } else if a < 2.0 {
                    (-0.5 * a * a * a) + (2.5 * a * a) - (4.0 * a) + 2.0
                } else {
                    0.0
                }
            }
            Self::Lanczos3 => {
                let a = x.abs();
                if a >= 3.0 {
                    0.0
                } else if a < 1e-6 {
                    1.0
                } else {
                    let px = std::f32::consts::PI * x;
                    let px3 = px / 3.0;
                    (px.sin() / px) * (px3.sin() / px3)
                }
            }
            Self::Nearest => 0.0,
        }
    }
}

/// Validate target width and height before allocating a resized pixel buffer.
///
/// # Errors
/// Returns [`Error::Encode`] when either edge is zero or exceeds [`MAX_RESIZE_EDGE`],
/// or when total pixels exceed [`MAX_RESIZE_PIXELS`].
pub fn validate_resize_dimensions(width: u32, height: u32) -> Result<(), Error> {
    if width == 0 || height == 0 {
        return Err(Error::Encode(
            "resize width and height must be greater than zero".to_owned(),
        ));
    }
    if width > MAX_RESIZE_EDGE || height > MAX_RESIZE_EDGE {
        return Err(Error::Encode(format!(
            "resize dimensions exceed {MAX_RESIZE_EDGE} px limit"
        )));
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MAX_RESIZE_PIXELS {
        return Err(Error::Encode(
            "resize dimensions exceed 64 megapixel limit".to_owned(),
        ));
    }
    Ok(())
}

/// Compute aspect-locked target height for a desired `new_width`.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "clamped to 1..=MAX_RESIZE_EDGE before cast"
)]
pub fn linked_resize_height(src_width: u32, src_height: u32, new_width: u32) -> u32 {
    if src_width == 0 || src_height == 0 || new_width == 0 {
        return src_height.clamp(1, MAX_RESIZE_EDGE);
    }
    let num = u64::from(new_width) * u64::from(src_height) + u64::from(src_width) / 2;
    (num / u64::from(src_width)).clamp(1, u64::from(MAX_RESIZE_EDGE)) as u32
}

/// Compute aspect-locked target width for a desired `new_height`.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "clamped to 1..=MAX_RESIZE_EDGE before cast"
)]
pub fn linked_resize_width(src_width: u32, src_height: u32, new_height: u32) -> u32 {
    if src_width == 0 || src_height == 0 || new_height == 0 {
        return src_width.clamp(1, MAX_RESIZE_EDGE);
    }
    let num = u64::from(new_height) * u64::from(src_width) + u64::from(src_height) / 2;
    (num / u64::from(src_height)).clamp(1, u64::from(MAX_RESIZE_EDGE)) as u32
}

/// Compute rounded dimensions for an integer percentage scale factor.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "clamped to 1..=MAX_RESIZE_EDGE before cast"
)]
pub fn scaled_resize_dimensions(src_width: u32, src_height: u32, percent: u32) -> (u32, u32) {
    let pct = u64::from(percent.max(1));
    let width = ((u64::from(src_width) * pct + 50) / 100).clamp(1, u64::from(MAX_RESIZE_EDGE));
    let height = ((u64::from(src_height) * pct + 50) / 100).clamp(1, u64::from(MAX_RESIZE_EDGE));
    (width as u32, height as u32)
}

struct AxisTapRange {
    start: usize,
    end: usize,
    weights_offset: usize,
}

struct AxisTaps {
    ranges: Vec<AxisTapRange>,
    weights: Vec<f32>,
}

impl AxisTaps {
    fn build(src_len: u32, dst_len: u32, filter: ResizeFilter) -> Result<Self, Error> {
        let dst_usize = usize::try_from(dst_len)
            .map_err(|_| Error::Encode("resize axis exceeds address space".to_owned()))?;
        let src_i64 = i64::from(src_len);
        let ratio = (src_len as f32) / (dst_len as f32);
        let sratio = ratio.max(1.0);
        let filter_support = filter.support() * sratio;

        let mut ranges = Vec::new();
        ranges
            .try_reserve_exact(dst_usize)
            .map_err(|error| Error::Encode(format!("could not allocate resize taps: {error}")))?;
        #[allow(clippy::cast_sign_loss)]
        let est_span = ((2.0 * filter_support).ceil() as usize).saturating_add(2);
        let est_weights = dst_usize
            .checked_mul(est_span)
            .unwrap_or(dst_usize)
            .min(4 * 1024 * 1024);
        let mut weights = Vec::new();
        weights.try_reserve_exact(est_weights).map_err(|error| {
            Error::Encode(format!("could not allocate resize weights: {error}"))
        })?;

        for out_i in 0..dst_usize {
            let center = (out_i as f32 + 0.5) * ratio;
            let left_i64 = ((center - filter_support).floor() as i64).clamp(0, src_i64 - 1);
            let right_i64 = ((center + filter_support).ceil() as i64).clamp(left_i64 + 1, src_i64);
            #[allow(clippy::cast_sign_loss)]
            let left = left_i64 as usize;
            #[allow(clippy::cast_sign_loss)]
            let right = right_i64 as usize;
            let weights_offset = weights.len();
            let mut sum = 0.0_f32;
            for in_i in left..right {
                let weight = filter.kernel((in_i as f32 + 0.5 - center) / sratio);
                weights.push(weight);
                sum += weight;
            }
            if sum.abs() > 1e-12 {
                let inv = 1.0 / sum;
                for weight in &mut weights[weights_offset..] {
                    *weight *= inv;
                }
            } else if let Some(first) = weights.get_mut(weights_offset) {
                *first = 1.0;
                for weight in &mut weights[weights_offset + 1..] {
                    *weight = 0.0;
                }
            }
            ranges.push(AxisTapRange {
                start: left,
                end: right,
                weights_offset,
            });
        }
        Ok(Self { ranges, weights })
    }

    fn max_active_ranges(&self) -> usize {
        // Ranges advance monotonically in `start` and `end`, so a two-pointer scan
        // finds the peak simultaneous output rows touching any single input row.
        let mut active_start = 0_usize;
        let mut max_overlap = 1_usize;
        for (idx, range) in self.ranges.iter().enumerate() {
            while active_start < idx && self.ranges[active_start].end <= range.start {
                active_start += 1;
            }
            max_overlap = max_overlap.max(idx - active_start + 1);
        }
        max_overlap
    }

    fn row_weights(&self, row: usize) -> &[f32] {
        let range = &self.ranges[row];
        let count = range.end - range.start;
        &self.weights[range.weights_offset..range.weights_offset + count]
    }
}

fn try_alloc_f32_rows(count: usize) -> Result<Vec<[f32; 4]>, Error> {
    let mut vec = Vec::new();
    vec.try_reserve_exact(count)
        .map_err(|error| Error::Encode(format!("could not allocate resize workspace: {error}")))?;
    vec.resize(count, [0.0; 4]);
    Ok(vec)
}

fn resample_horizontal_row(
    src_row: &[u8],
    premul: bool,
    h_taps: &AxisTaps,
    src_scratch: &mut [[f32; 4]],
    dst_row: &mut [[f32; 4]],
) {
    let linear = crate::color::srgb_decode_table();
    for (dst, px) in src_scratch.iter_mut().zip(src_row.as_chunks::<4>().0) {
        let r = linear[usize::from(px[0])];
        let g = linear[usize::from(px[1])];
        let b = linear[usize::from(px[2])];
        if premul {
            let a = f32::from(px[3]) / 255.0;
            *dst = [r * a, g * a, b * a, a];
        } else {
            *dst = [r, g, b, 1.0];
        }
    }
    for (ox, range) in h_taps.ranges.iter().enumerate() {
        let weights = h_taps.row_weights(ox);
        let mut acc = [0.0_f32; 4];
        for (px, &w) in src_scratch[range.start..range.end]
            .iter()
            .zip(weights.iter())
        {
            acc[0] += px[0] * w;
            acc[1] += px[1] * w;
            acc[2] += px[2] * w;
            acc[3] += px[3] * w;
        }
        dst_row[ox] = acc;
    }
}

#[allow(clippy::cast_sign_loss)]
fn write_rgba_row_from_f32(src_row: &[[f32; 4]], dst_row: &mut [u8], premul: bool) {
    for (px, dst) in src_row.iter().zip(dst_row.as_chunks_mut::<4>().0) {
        if premul {
            let a = px[3].clamp(0.0, 1.0);
            let a_u8 = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            if a_u8 == 0 {
                dst.copy_from_slice(&[0, 0, 0, 0]);
            } else {
                let inv_a = 1.0 / a;
                dst[0] = crate::color::linear_to_srgb_byte(px[0] * inv_a);
                dst[1] = crate::color::linear_to_srgb_byte(px[1] * inv_a);
                dst[2] = crate::color::linear_to_srgb_byte(px[2] * inv_a);
                dst[3] = a_u8;
            }
        } else {
            dst[0] = crate::color::linear_to_srgb_byte(px[0]);
            dst[1] = crate::color::linear_to_srgb_byte(px[1]);
            dst[2] = crate::color::linear_to_srgb_byte(px[2]);
            dst[3] = 255;
        }
    }
}

fn resize_nearest_into(
    src: &DecodedImage,
    target_width: u32,
    target_height: u32,
    dst: &mut [u8],
    is_cancelled: &mut impl FnMut() -> bool,
) -> Result<bool, Error> {
    let dst_w = target_width as usize;
    let src_row_bytes = rgba_len(src.width, 1)?;
    let dst_row_bytes = rgba_len(target_width, 1)?;
    let mut x_map = Vec::new();
    x_map
        .try_reserve_exact(dst_w)
        .map_err(|error| Error::Encode(format!("could not allocate resize map: {error}")))?;
    for ox in 0..dst_w {
        let sx = ((ox as u64 * 2 + 1) * u64::from(src.width) / (u64::from(target_width) * 2))
            .min(u64::from(src.width - 1)) as usize;
        x_map.push(sx * 4);
    }
    for oy in 0..target_height as usize {
        if is_cancelled() {
            return Ok(false);
        }
        let sy = ((oy as u64 * 2 + 1) * u64::from(src.height) / (u64::from(target_height) * 2))
            .min(u64::from(src.height - 1)) as usize;
        let src_start = sy * src_row_bytes;
        let src_row = &src.rgba[src_start..src_start + src_row_bytes];
        let dst_start = oy * dst_row_bytes;
        let dst_row = &mut dst[dst_start..dst_start + dst_row_bytes];
        for (&sx_off, dst_px) in x_map.iter().zip(dst_row.as_chunks_mut::<4>().0) {
            dst_px.copy_from_slice(&src_row[sx_off..sx_off + 4]);
        }
    }
    Ok(true)
}

fn resize_vertical_upscale(
    src: &DecodedImage,
    dst: &mut [u8],
    h_taps: &AxisTaps,
    v_taps: &AxisTaps,
    premul: bool,
    is_cancelled: &mut impl FnMut() -> bool,
) -> Result<bool, Error> {
    let src_w = src.width as usize;
    let dst_w = h_taps.ranges.len();
    let src_row_bytes = rgba_len(src.width, 1)?;
    let dst_row_bytes = dst_w * 4;
    let ring_rows = v_taps
        .ranges
        .iter()
        .map(|r| r.end - r.start)
        .max()
        .unwrap_or(1);
    let mut ring = try_alloc_f32_rows(ring_rows.saturating_mul(dst_w))?;
    let mut ring_indices = vec![usize::MAX; ring_rows];
    let mut src_scratch = try_alloc_f32_rows(src_w)?;
    let mut out_row = try_alloc_f32_rows(dst_w)?;

    for (oy, v_range) in v_taps.ranges.iter().enumerate() {
        if is_cancelled() {
            return Ok(false);
        }
        out_row.fill([0.0; 4]);
        let weights = v_taps.row_weights(oy);
        for (iy, &w) in (v_range.start..v_range.end).zip(weights.iter()) {
            let slot = iy % ring_rows;
            let row_slice = &mut ring[slot * dst_w..(slot + 1) * dst_w];
            if ring_indices[slot] != iy {
                let src_start = iy * src_row_bytes;
                resample_horizontal_row(
                    &src.rgba[src_start..src_start + src_row_bytes],
                    premul,
                    h_taps,
                    &mut src_scratch,
                    row_slice,
                );
                ring_indices[slot] = iy;
            }
            for (acc, px) in out_row.iter_mut().zip(row_slice.iter()) {
                acc[0] += px[0] * w;
                acc[1] += px[1] * w;
                acc[2] += px[2] * w;
                acc[3] += px[3] * w;
            }
        }
        let dst_start = oy * dst_row_bytes;
        write_rgba_row_from_f32(
            &out_row,
            &mut dst[dst_start..dst_start + dst_row_bytes],
            premul,
        );
    }
    Ok(true)
}

fn resize_vertical_downscale(
    src: &DecodedImage,
    dst: &mut [u8],
    h_taps: &AxisTaps,
    v_taps: &AxisTaps,
    premul: bool,
    is_cancelled: &mut impl FnMut() -> bool,
) -> Result<bool, Error> {
    let src_w = src.width as usize;
    let dst_w = h_taps.ranges.len();
    let dst_h = v_taps.ranges.len();
    let src_row_bytes = rgba_len(src.width, 1)?;
    let dst_row_bytes = dst_w * 4;
    let ring_rows = v_taps.max_active_ranges();
    let mut ring = try_alloc_f32_rows(ring_rows.saturating_mul(dst_w))?;
    let mut src_scratch = try_alloc_f32_rows(src_w)?;
    let mut horiz_row = try_alloc_f32_rows(dst_w)?;
    let mut next_to_finalize = 0_usize;
    let mut next_to_activate = 0_usize;

    for iy in 0..src.height as usize {
        if is_cancelled() {
            return Ok(false);
        }
        while next_to_finalize < dst_h && v_taps.ranges[next_to_finalize].end <= iy {
            let slot = next_to_finalize % ring_rows;
            let acc_slice = &mut ring[slot * dst_w..(slot + 1) * dst_w];
            let dst_start = next_to_finalize * dst_row_bytes;
            write_rgba_row_from_f32(
                acc_slice,
                &mut dst[dst_start..dst_start + dst_row_bytes],
                premul,
            );
            acc_slice.fill([0.0; 4]);
            next_to_finalize += 1;
        }
        while next_to_activate < dst_h && v_taps.ranges[next_to_activate].start <= iy {
            next_to_activate += 1;
        }
        let src_start = iy * src_row_bytes;
        resample_horizontal_row(
            &src.rgba[src_start..src_start + src_row_bytes],
            premul,
            h_taps,
            &mut src_scratch,
            &mut horiz_row,
        );
        for oy in next_to_finalize..next_to_activate {
            let range = &v_taps.ranges[oy];
            let w = v_taps.row_weights(oy)[iy - range.start];
            let slot = oy % ring_rows;
            let acc_slice = &mut ring[slot * dst_w..(slot + 1) * dst_w];
            for (acc, px) in acc_slice.iter_mut().zip(horiz_row.iter()) {
                acc[0] += px[0] * w;
                acc[1] += px[1] * w;
                acc[2] += px[2] * w;
                acc[3] += px[3] * w;
            }
        }
    }

    while next_to_finalize < dst_h {
        let slot = next_to_finalize % ring_rows;
        let acc_slice = &ring[slot * dst_w..(slot + 1) * dst_w];
        let dst_start = next_to_finalize * dst_row_bytes;
        write_rgba_row_from_f32(
            acc_slice,
            &mut dst[dst_start..dst_start + dst_row_bytes],
            premul,
        );
        next_to_finalize += 1;
    }
    Ok(true)
}

/// Resize `src` in memory to `target_width x target_height` using `filter`.
///
/// Semitransparent images are premultiplied around filtering (except Nearest)
/// so transparent edges do not bleed black halos into neighboring colors.
///
/// # Errors
/// Returns [`Error::Encode`] when `src` is not sRGB RGBA8, its byte length does
/// not match its dimensions, or target dimensions fail [`validate_resize_dimensions`].
pub fn resize_image(
    src: &DecodedImage,
    target_width: u32,
    target_height: u32,
    filter: ResizeFilter,
) -> Result<DecodedImage, Error> {
    resize_image_while(src, target_width, target_height, filter, || false)?
        .ok_or_else(|| Error::Encode("image resize was cancelled unexpectedly".to_owned()))
}

pub(crate) fn resize_image_while(
    src: &DecodedImage,
    target_width: u32,
    target_height: u32,
    filter: ResizeFilter,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Option<DecodedImage>, Error> {
    if src.working_color != WorkingColorEncoding::SRGB_RGBA8 {
        return Err(Error::Encode(
            "resize does not support this working color encoding".into(),
        ));
    }
    if src.width == 0 || src.height == 0 {
        return Err(Error::Encode(
            "source image dimensions must be positive".to_owned(),
        ));
    }
    let source_len = rgba_len(src.width, src.height)?;
    if src.rgba.len() != source_len {
        return Err(Error::Encode(
            "pixel buffer does not match dimensions".to_owned(),
        ));
    }
    validate_resize_dimensions(target_width, target_height)?;
    if is_cancelled() {
        return Ok(None);
    }
    let output_len = rgba_len(target_width, target_height)?;
    let mut dst = Vec::new();
    dst.try_reserve_exact(output_len)
        .map_err(|error| Error::Encode(format!("could not allocate resized image: {error}")))?;
    dst.resize(output_len, 0);

    let same_size = src.width == target_width && src.height == target_height;
    if same_size {
        let row_bytes = rgba_len(src.width, 1)?;
        for (src_row, dst_row) in src
            .rgba
            .chunks_exact(row_bytes)
            .zip(dst.chunks_exact_mut(row_bytes))
        {
            if is_cancelled() {
                return Ok(None);
            }
            dst_row.copy_from_slice(src_row);
        }
    } else if filter == ResizeFilter::Nearest {
        if !resize_nearest_into(
            src,
            target_width,
            target_height,
            &mut dst,
            &mut is_cancelled,
        )? {
            return Ok(None);
        }
    } else {
        let premul = crate::image_info::rgba_has_transparency(&src.rgba);
        let h_taps = AxisTaps::build(src.width, target_width, filter)?;
        let v_taps = AxisTaps::build(src.height, target_height, filter)?;
        let completed = if target_height >= src.height {
            resize_vertical_upscale(src, &mut dst, &h_taps, &v_taps, premul, &mut is_cancelled)?
        } else {
            resize_vertical_downscale(src, &mut dst, &h_taps, &v_taps, premul, &mut is_cancelled)?
        };
        if !completed {
            return Ok(None);
        }
    }

    Ok(Some(DecodedImage {
        rgba: dst,
        width: target_width,
        height: target_height,
        color_profile: src.color_profile,
        working_color: src.working_color,
        decode_proof: if same_size { src.decode_proof } else { None },
    }))
}

impl Rect {
    /// Return this rectangle clipped so it lies entirely within a `bounds`
    /// (width, height) image. The origin is clamped first, then the extent, so
    /// the result never reads outside the image. A rectangle that starts past
    /// the image edge collapses to zero area.
    #[must_use]
    pub fn clamped_to(self, bounds: (u32, u32)) -> Rect {
        let x = self.x.min(bounds.0);
        let y = self.y.min(bounds.1);
        Rect {
            x,
            y,
            width: self.width.min(bounds.0 - x),
            height: self.height.min(bounds.1 - y),
        }
    }
}

/// Options for [`save_with_options`].
///
/// Defaults strip all metadata (privacy-first): `retain_exif` is `false`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SaveOptions {
    /// When `true`, copy EXIF tags from the source file into the output after
    /// encoding pixels. **Default is `false`**, so metadata is removed.
    pub retain_exif: bool,
    /// When `true` alongside `!retain_exif` on an unedited sRGB JPEG source,
    /// strip metadata segments losslessly without recompressing image blocks.
    pub allow_lossless_jpeg_strip: bool,
}

/// What happened to source EXIF during a completed export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetadataDisposition {
    /// Retention was disabled, so the output intentionally contains only pixels.
    Stripped,
    /// Metadata segments were removed cleanly without recompressing JPEG entropy.
    LosslessStripped,
    /// Supported source EXIF was found and written to the output.
    Retained,
    /// Retention was requested, but the source had no supported EXIF payload.
    NotPresent,
}

enum DestinationState {
    Absent,
    Present(crate::fs::PathIdentitySource),
}

/// Destination identity captured immediately after the native overwrite
/// decision and rechecked immediately before commit.
pub(crate) struct SaveDestination {
    path: PathBuf,
    parent_path: PathBuf,
    parent: crate::fs::DirectorySource,
    state: DestinationState,
}

impl SaveDestination {
    fn capture(path: &Path) -> Result<Self, Error> {
        let file_name = path
            .file_name()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| Error::Encode("Save As destination requires a filename".into()))?;
        #[cfg(target_os = "windows")]
        if crate::fs::is_windows_reserved_filename(file_name) {
            return Err(Error::Encode(
                "Save As destination cannot use a reserved Windows filename".into(),
            ));
        }
        let requested_parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let parent_path = requested_parent
            .canonicalize()
            .map_err(|_| Error::Encode("could not verify the Save As destination parent".into()))?;
        let parent = crate::fs::DirectorySource::open(&parent_path)
            .map_err(|_| Error::Encode("could not verify the Save As destination parent".into()))?;
        let path = parent_path.join(file_name);
        let state = match parent.open_image_identity(file_name) {
            Ok(source) if source.matches_path(&path) == crate::fs::ImageSourceMatch::Same => {
                DestinationState::Present(source)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => DestinationState::Absent,
            Err(error) if error.kind() == std::io::ErrorKind::InvalidInput => {
                return Err(Error::Encode(
                    "Save As destination must be an ordinary file path".into(),
                ));
            }
            Ok(_) | Err(_) => {
                if std::fs::symlink_metadata(&path).is_ok_and(|metadata| !metadata.is_file()) {
                    return Err(Error::Encode(
                        "Save As destination must be an ordinary file path".into(),
                    ));
                }
                return Err(Error::Encode(
                    "could not verify the Save As destination".into(),
                ));
            }
        };
        if !parent.matches_path(&parent_path) {
            return Err(Error::Encode(
                "Save As destination parent changed during confirmation".into(),
            ));
        }
        Ok(Self {
            path,
            parent_path,
            parent,
            state,
        })
    }

    /// Return whether the captured destination names an existing file and
    /// therefore requires an app-owned overwrite confirmation.
    #[must_use]
    pub(crate) const fn requires_overwrite_confirmation(&self) -> bool {
        matches!(&self.state, DestinationState::Present(_))
    }

    /// Revalidate the exact existing file after the user confirms overwrite.
    ///
    /// The save transaction performs the same check again before commit. This
    /// earlier check binds consent to the object captured after the native file
    /// dialog instead of trusting what happened to occupy that path later.
    pub(crate) fn confirm_overwrite(&self) -> Result<(), Error> {
        if !self.requires_overwrite_confirmation() {
            return Err(Error::Encode(
                "Save As overwrite confirmation did not name an existing file".into(),
            ));
        }
        self.verify_unchanged().map_err(|_| {
            Error::Encode(
                "Save As destination changed before overwrite confirmation; nothing was replaced"
                    .into(),
            )
        })
    }

    fn verify_parent_unchanged(&self) -> Result<(), Error> {
        if self.parent.matches_path(&self.parent_path) {
            Ok(())
        } else {
            Err(Error::Encode(
                "Save As destination parent changed after confirmation; nothing was replaced"
                    .into(),
            ))
        }
    }

    fn verify_unchanged(&self) -> Result<(), Error> {
        self.verify_parent_unchanged()?;
        let unchanged = match &self.state {
            DestinationState::Absent => std::fs::symlink_metadata(&self.path)
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound),
            DestinationState::Present(source) => {
                source.matches_path(&self.path) == crate::fs::ImageSourceMatch::Same
            }
        };
        if unchanged {
            Ok(())
        } else {
            Err(Error::Encode(
                "Save As destination changed after confirmation; nothing was replaced".into(),
            ))
        }
    }

    fn aliases(&self, source: &crate::fs::ImageSource) -> bool {
        match &self.state {
            DestinationState::Absent => false,
            DestinationState::Present(destination) => destination.same_object(source),
        }
    }
}

enum ExportMetadataSource<'a> {
    Path(&'a Path),
    Accepted(&'a crate::fs::ImageSource),
}

impl ExportMetadataSource<'_> {
    fn load_bounded(&self) -> Option<Metadata> {
        match self {
            Self::Path(path) => crate::image_info::load_bounded_metadata(path),
            Self::Accepted(source) => crate::image_info::load_bounded_metadata_from_source(source),
        }
    }

    fn version_is_current(&self) -> bool {
        match self {
            Self::Path(_) => true,
            Self::Accepted(source) => source.version_is_current(),
        }
    }

    fn read_bounded_jpeg_bytes(&self) -> Option<Vec<u8>> {
        let max_bytes = crate::jpeg_strip::MAX_LOSSLESS_JPEG_BYTES;
        let owned;
        let source = match self {
            Self::Accepted(source) => *source,
            Self::Path(path) => {
                owned = crate::fs::ImageSource::open_regular(path).ok()?;
                &owned
            }
        };
        if !source.version_is_current() {
            return None;
        }
        let reader = source.clone_for_decode().ok()?;
        let mut raw = Vec::new();
        reader
            .take((max_bytes as u64).saturating_add(1))
            .read_to_end(&mut raw)
            .ok()?;
        if raw.len() > max_bytes || !source.version_is_current() {
            return None;
        }
        Some(raw)
    }
}

pub(crate) fn prepare_save_destination(path: &Path) -> Result<SaveDestination, Error> {
    SaveDestination::capture(path)
}

impl SaveOptions {
    /// Privacy default: re-encode pixels only, drop all metadata.
    #[must_use]
    pub const fn strip() -> Self {
        Self {
            retain_exif: false,
            allow_lossless_jpeg_strip: false,
        }
    }

    /// Strip metadata without recompressing JPEG entropy when source and
    /// destination qualify (identity orientation, sRGB, unedited pixels).
    #[must_use]
    pub const fn strip_lossless() -> Self {
        Self {
            retain_exif: false,
            allow_lossless_jpeg_strip: true,
        }
    }

    /// Copy EXIF from the source path into the destination when possible.
    #[must_use]
    pub const fn retain_exif() -> Self {
        Self {
            retain_exif: true,
            allow_lossless_jpeg_strip: false,
        }
    }
}

/// Crop `src` to `rect`, returning a new image. The rectangle is clamped to the
/// source bounds first, so out-of-range rectangles are safe and never panic.
///
/// # Errors
/// Returns [`Error::Encode`] when the source buffer does not match its declared
/// dimensions or the cropped buffer cannot be allocated.
pub fn crop(src: &DecodedImage, rect: Rect) -> Result<DecodedImage, Error> {
    match crop_while(src, rect, || false)? {
        Some(image) => Ok(image),
        None => unreachable!("a crop without a cancellation source cannot be cancelled"),
    }
}

/// Crop while observing a cooperative cancellation flag before allocation and
/// between copied rows. A cancelled crop returns no partial image.
pub(crate) fn crop_cancellable(
    src: &DecodedImage,
    rect: Rect,
    cancel: &AtomicBool,
) -> Result<Option<DecodedImage>, Error> {
    crop_while(src, rect, || cancel.load(Ordering::Acquire))
}

fn cubic_axis_taps(center: f64, max_idx: i64) -> ([usize; 4], [f32; 4]) {
    let base = center.floor() as i64;
    let clamped = |offset: i64| -> usize {
        let clamped = (base + offset).clamp(0, max_idx);
        usize::try_from(clamped).unwrap_or(0)
    };
    let idx = [clamped(-1), clamped(0), clamped(1), clamped(2)];
    let mut weights = [0.0_f32; 4];
    let mut sum = 0.0_f32;
    for (slot, offset) in [-1_i64, 0, 1, 2].into_iter().enumerate() {
        let d = (base + offset) as f64 - center;
        let w = ResizeFilter::CatmullRom.kernel(d as f32);
        weights[slot] = w;
        sum += w;
    }
    if sum.abs() > 1e-12 {
        let inv = 1.0 / sum;
        for w in &mut weights {
            *w *= inv;
        }
    }
    (idx, weights)
}

#[allow(clippy::too_many_arguments)]
fn sample_straightened_pixel(
    src: &DecodedImage,
    horiz_src: f64,
    vert_src: f64,
    max_col: i64,
    max_row: i64,
    has_alpha: bool,
    linear_table: &[f32; 256],
) -> [u8; 4] {
    let src_w = f64::from(src.width);
    let src_h = f64::from(src.height);
    if horiz_src < -0.5 || horiz_src > src_w - 0.5 || vert_src < -0.5 || vert_src > src_h - 0.5 {
        return [0, 0, 0, if has_alpha { 0 } else { 255 }];
    }
    let (col_indices, col_weights) = cubic_axis_taps(horiz_src, max_col);
    let (row_indices, row_weights) = cubic_axis_taps(vert_src, max_row);
    let src_stride = src.width as usize;
    let mut acc = [0.0_f32; 4];
    for (row_idx, &row_w) in row_indices.into_iter().zip(&row_weights) {
        let row_offset = row_idx * src_stride;
        for (col_idx, &col_w) in col_indices.into_iter().zip(&col_weights) {
            let w = col_w * row_w;
            let base = (row_offset + col_idx) * 4;
            let pr = linear_table[usize::from(src.rgba[base])];
            let pg = linear_table[usize::from(src.rgba[base + 1])];
            let pb = linear_table[usize::from(src.rgba[base + 2])];
            if has_alpha {
                let pa = f32::from(src.rgba[base + 3]) / 255.0;
                acc[0] += pr * pa * w;
                acc[1] += pg * pa * w;
                acc[2] += pb * pa * w;
                acc[3] += pa * w;
            } else {
                acc[0] += pr * w;
                acc[1] += pg * w;
                acc[2] += pb * w;
            }
        }
    }
    if has_alpha {
        let a = acc[3].clamp(0.0, 1.0);
        #[allow(clippy::cast_sign_loss)]
        let a_u8 = (a * 255.0).round().clamp(0.0, 255.0) as u8;
        if a_u8 == 0 {
            [0, 0, 0, 0]
        } else {
            let inv_a = 1.0 / a;
            [
                crate::color::linear_to_srgb_byte(acc[0] * inv_a),
                crate::color::linear_to_srgb_byte(acc[1] * inv_a),
                crate::color::linear_to_srgb_byte(acc[2] * inv_a),
                a_u8,
            ]
        }
    } else {
        [
            crate::color::linear_to_srgb_byte(acc[0]),
            crate::color::linear_to_srgb_byte(acc[1]),
            crate::color::linear_to_srgb_byte(acc[2]),
            255,
        ]
    }
}

/// Rotate around source center by `angle_degrees` using IEC 61966-2-1 linear
/// light Catmull-Rom 4x4 resampling and extract `rect`, honoring cancellation.
pub(crate) fn straighten_and_crop_cancellable(
    src: &DecodedImage,
    rect: Rect,
    angle_degrees: f32,
    cancel: &AtomicBool,
) -> Result<Option<DecodedImage>, Error> {
    if !angle_degrees.is_finite() || angle_degrees.abs() < 0.05 {
        return crop_cancellable(src, rect, cancel);
    }
    if cancel.load(Ordering::Acquire) {
        return Ok(None);
    }
    let source_len = rgba_len(src.width, src.height)?;
    if src.rgba.len() != source_len {
        return Err(Error::Encode(
            "pixel buffer does not match dimensions".to_owned(),
        ));
    }

    let r = rect.clamped_to((src.width, src.height));
    let output_len = rgba_len(r.width, r.height)?;
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(output_len).map_err(|error| {
        Error::Encode(format!(
            "could not allocate straightened crop image: {error}"
        ))
    })?;
    rgba.resize(output_len, 0);

    let theta = crate::crop::clamp_straighten_degrees(angle_degrees).to_radians();
    let cos_t = f64::from(theta.cos());
    let sin_t = f64::from(theta.sin());
    let center_x = f64::from(src.width) * 0.5;
    let center_y = f64::from(src.height) * 0.5;
    let has_alpha = src.rgba.as_chunks::<4>().0.iter().any(|px| px[3] < 255);
    let max_col = i64::from(src.width.saturating_sub(1));
    let max_row = i64::from(src.height.saturating_sub(1));
    let linear_table = crate::color::srgb_decode_table();

    let dst_w = r.width as usize;
    for oy in 0..r.height {
        if cancel.load(Ordering::Acquire) {
            return Ok(None);
        }
        let dy = (f64::from(r.y + oy) + 0.5) - center_y;
        let row_dst = &mut rgba[(oy as usize * dst_w * 4)..((oy as usize + 1) * dst_w * 4)];
        for (ox, out_px) in row_dst.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let dx = (f64::from(r.x) + ox as f64 + 0.5) - center_x;
            let horiz_src = dx * cos_t + dy * sin_t + center_x - 0.5;
            let vert_src = -dx * sin_t + dy * cos_t + center_y - 0.5;
            *out_px = sample_straightened_pixel(
                src,
                horiz_src,
                vert_src,
                max_col,
                max_row,
                has_alpha,
                linear_table,
            );
        }
    }

    Ok(Some(DecodedImage {
        rgba,
        width: r.width,
        height: r.height,
        color_profile: src.color_profile,
        working_color: src.working_color,
        decode_proof: None,
    }))
}

fn crop_while(
    src: &DecodedImage,
    rect: Rect,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Option<DecodedImage>, Error> {
    if is_cancelled() {
        return Ok(None);
    }
    let source_len = rgba_len(src.width, src.height)?;
    if src.rgba.len() != source_len {
        return Err(Error::Encode(
            "pixel buffer does not match dimensions".to_owned(),
        ));
    }

    let r = rect.clamped_to((src.width, src.height));
    let output_len = rgba_len(r.width, r.height)?;
    let row_bytes = rgba_len(r.width, 1)?;
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(output_len)
        .map_err(|error| Error::Encode(format!("could not allocate cropped image: {error}")))?;
    if is_cancelled() {
        return Ok(None);
    }
    let bottom =
        r.y.checked_add(r.height)
            .ok_or_else(|| Error::Encode("crop rectangle exceeds image dimensions".to_owned()))?;
    for row in r.y..bottom {
        if is_cancelled() {
            return Ok(None);
        }
        let start = pixel_offset(r.x, row, src.width)?;
        let end = start
            .checked_add(row_bytes)
            .ok_or_else(|| Error::Encode("crop row exceeds the pixel buffer".to_owned()))?;
        let source_row = src
            .rgba
            .get(start..end)
            .ok_or_else(|| Error::Encode("crop row exceeds the pixel buffer".to_owned()))?;
        rgba.extend_from_slice(source_row);
    }
    if is_cancelled() {
        return Ok(None);
    }
    Ok(Some(DecodedImage {
        rgba,
        width: r.width,
        height: r.height,
        color_profile: src.color_profile,
        working_color: src.working_color,
        decode_proof: src.decode_proof,
    }))
}

/// Save `image` to `path`, stripping all metadata (EXIF, GPS, …).
///
/// Equivalent to [`save_with_options`] with [`SaveOptions::strip`] and no source.
///
/// # Errors
/// Returns [`Error::Encode`] if the pixel buffer is malformed, the extension is
/// not a recognized format, or the file cannot be encoded or written.
pub fn save(image: &DecodedImage, path: &Path) -> Result<(), Error> {
    save_with_options(image, path, None, SaveOptions::strip()).map(|_| ())
}

/// Save `image` to `dest`, optionally copying EXIF from `source`.
///
/// When `opts.retain_exif` is `false` (the default), the file contains **only
/// pixels**: no EXIF, GPS, or other sidecar metadata. When `true` and
/// `source` is provided, EXIF tags are best-effort copied from the source into
/// the freshly encoded destination (supported containers: JPEG, PNG, and WebP).
/// The return value distinguishes intentional stripping, successful retention,
/// and a source with no supported EXIF payload.
///
/// # Errors
/// Returns [`Error::Encode`] on encode failure or if EXIF copy was requested
/// and could not be applied.
pub fn save_with_options(
    image: &DecodedImage,
    dest: &Path,
    source: Option<&Path>,
    opts: SaveOptions,
) -> Result<MetadataDisposition, Error> {
    let destination = prepare_save_destination(dest)?;
    save_to_destination(
        image,
        &destination,
        source,
        None,
        source.map(ExportMetadataSource::Path),
        opts,
    )
}

pub(crate) fn save_with_accepted_source(
    image: &DecodedImage,
    destination: &SaveDestination,
    source_path: Option<&Path>,
    source: Option<&crate::fs::ImageSource>,
    opts: SaveOptions,
) -> Result<MetadataDisposition, Error> {
    save_to_destination(
        image,
        destination,
        source_path,
        source,
        source.map(ExportMetadataSource::Accepted),
        opts,
    )
}

fn save_to_destination(
    image: &DecodedImage,
    destination: &SaveDestination,
    source_path: Option<&Path>,
    accepted_source: Option<&crate::fs::ImageSource>,
    metadata_source: Option<ExportMetadataSource<'_>>,
    opts: SaveOptions,
) -> Result<MetadataDisposition, Error> {
    let dest = &destination.path;
    if accepted_source.is_some_and(|source| destination.aliases(source))
        || source_path.is_some_and(|source| paths_refer_to_same_file(source, dest))
    {
        return Err(Error::Encode(
            "Save As destination must differ from the open source file".into(),
        ));
    }
    let (format, expected_len) = validate_export(image, dest)?;
    let mut retained_metadata = if opts.retain_exif {
        let Some(ref source) = metadata_source else {
            return Err(Error::Encode(
                "retain EXIF requested but no accepted source was available".into(),
            ));
        };
        if !path_supports_exif(dest) {
            return Err(Error::Encode(
                "destination format cannot carry EXIF (use JPEG, PNG, or WebP, or turn retain off)"
                    .into(),
            ));
        }
        if !source.version_is_current() {
            return Err(Error::Encode(
                "open source changed before metadata could be retained; nothing was saved".into(),
            ));
        }
        let metadata = source.load_bounded();
        if !source.version_is_current() {
            return Err(Error::Encode(
                "open source changed while metadata was read; nothing was saved".into(),
            ));
        }
        metadata.map(|mut metadata| {
            normalize_export_metadata(&mut metadata, image.width, image.height);
            metadata
        })
    } else {
        None
    };

    destination.verify_parent_unchanged()?;
    let suffix = dest
        .extension()
        .and_then(|extension| extension.to_str())
        .ok_or_else(|| Error::Encode("output filename requires a supported extension".into()))?;
    let mut temporary = tempfile::Builder::new()
        .prefix(".viewr-save-")
        .suffix(&format!(".{suffix}"))
        .tempfile_in(&destination.parent_path)
        .map_err(|_| {
            Error::Encode("could not create a temporary output beside the destination".into())
        })?;
    destination.verify_parent_unchanged()?;

    let metadata_disposition = if retained_metadata.is_some() {
        MetadataDisposition::Retained
    } else if opts.retain_exif {
        MetadataDisposition::NotPresent
    } else {
        MetadataDisposition::Stripped
    };
    if opts.allow_lossless_jpeg_strip
        && !opts.retain_exif
        && format == ImageFormat::Jpeg
        && matches!(
            image.color_profile,
            crate::decode::ColorProfileStatus::AssumedSrgb
                | crate::decode::ColorProfileStatus::TaggedSrgb
        )
        && let Some(source) = metadata_source
        && let Some(raw_bytes) = source.read_bounded_jpeg_bytes()
        && let crate::jpeg_strip::LosslessStripOutcome::Stripped { bytes, .. } =
            crate::jpeg_strip::try_strip_jpeg_metadata(&raw_bytes)
    {
        temporary
            .as_file_mut()
            .write_all(&bytes)
            .and_then(|()| temporary.as_file_mut().flush())
            .map_err(|error| {
                Error::Encode(format!(
                    "could not write lossless stripped JPEG copy: {error}"
                ))
            })?;
        commit_temporary(destination, temporary)?;
        return Ok(MetadataDisposition::LosslessStripped);
    }
    if format == ImageFormat::WebP {
        encode_webp_with_optional_exif(
            image,
            temporary.as_file_mut(),
            dest,
            retained_metadata.as_ref(),
        )?;
    } else {
        encode_pixels_only(image, temporary.as_file_mut(), dest, format, expected_len)?;
        if let Some(metadata) = retained_metadata.as_mut() {
            write_metadata_to_open_file(metadata, temporary.as_file_mut(), format)?;
        }
    }
    commit_temporary(destination, temporary)?;
    Ok(metadata_disposition)
}

fn commit_temporary(
    destination: &SaveDestination,
    temporary: tempfile::NamedTempFile,
) -> Result<(), Error> {
    commit_temporary_with_hook(destination, temporary, || {})
}

fn commit_temporary_with_hook(
    destination: &SaveDestination,
    temporary: tempfile::NamedTempFile,
    before_install: impl FnOnce(),
) -> Result<(), Error> {
    destination.verify_unchanged()?;
    if !crate::fs::regular_path_matches_file(temporary.path(), temporary.as_file()) {
        return Err(Error::Encode(
            "temporary output changed before commit; nothing was replaced".into(),
        ));
    }
    before_install();
    match &destination.state {
        DestinationState::Absent => {
            #[cfg(unix)]
            {
                let temp_path = temporary.into_temp_path();
                let Ok(kept) = temp_path.keep() else {
                    return Err(Error::Encode("temporary output missing filename".into()));
                };
                let Some(temp_name) = kept.file_name() else {
                    return Err(Error::Encode("temporary output missing filename".into()));
                };
                let Some(dest_name) = destination.path.file_name() else {
                    let _ = destination.parent.unlink_regular_entry(temp_name);
                    return Err(Error::Encode("destination missing filename".into()));
                };
                if destination
                    .parent
                    .install_noclobber_at(temp_name, dest_name)
                    .is_err()
                {
                    let _ = destination.parent.unlink_regular_entry(temp_name);
                    return Err(Error::Encode(
                        "could not install the completed output without overwriting a new file"
                            .into(),
                    ));
                }
                Ok(())
            }
            #[cfg(not(unix))]
            {
                temporary
                    .persist_noclobber(&destination.path)
                    .map_err(|_| {
                        Error::Encode(
                            "could not install the completed output without overwriting a new file"
                                .into(),
                        )
                    })
                    .map(|_| ())
            }
        }
        DestinationState::Present(_) => {
            #[cfg(target_os = "windows")]
            {
                let temporary = temporary.into_temp_path();
                crate::fs::replace_file_no_follow(&destination.path, &temporary).map_err(|_| {
                    Error::Encode(
                        "could not replace the destination with the completed output".into(),
                    )
                })?;
                Ok(())
            }
            #[cfg(unix)]
            {
                let temp_path = temporary.into_temp_path();
                let Ok(kept) = temp_path.keep() else {
                    return Err(Error::Encode("temporary output missing filename".into()));
                };
                let Some(temp_name) = kept.file_name() else {
                    return Err(Error::Encode("temporary output missing filename".into()));
                };
                let Some(dest_name) = destination.path.file_name() else {
                    let _ = destination.parent.unlink_regular_entry(temp_name);
                    return Err(Error::Encode("destination missing filename".into()));
                };
                if destination
                    .parent
                    .rename_entry_at(temp_name, dest_name)
                    .is_err()
                {
                    let _ = destination.parent.unlink_regular_entry(temp_name);
                    return Err(Error::Encode(
                        "could not replace the destination with the completed output".into(),
                    ));
                }
                Ok(())
            }
            #[cfg(all(not(target_os = "windows"), not(unix)))]
            {
                temporary.persist(&destination.path).map_err(|_| {
                    Error::Encode(
                        "could not replace the destination with the completed output".into(),
                    )
                })?;
                Ok(())
            }
        }
    }
}

fn paths_refer_to_same_file(left: &Path, right: &Path) -> bool {
    same_file::is_same_file(left, right).unwrap_or(left == right)
}

fn validate_export(image: &DecodedImage, path: &Path) -> Result<(ImageFormat, usize), Error> {
    if image.working_color != WorkingColorEncoding::SRGB_RGBA8 {
        return Err(Error::Encode(
            "export does not support this working color encoding".into(),
        ));
    }
    let expected_len = rgba_len(image.width, image.height)?;
    if image.rgba.len() != expected_len {
        return Err(Error::Encode(
            "pixel buffer does not match dimensions".to_owned(),
        ));
    }
    // Filename only, never the full path, so encode errors are safe in logs/toasts.
    let name = path
        .file_name()
        .map_or_else(|| "output".into(), |s| s.to_string_lossy().into_owned());
    let encode = |e: image::ImageError| Error::Encode(format!("{name}: {e}"));
    let format = ImageFormat::from_path(path).map_err(encode)?;
    Ok((format, expected_len))
}

/// Encode RGBA pixels to an already-open staging file with no metadata written.
fn encode_pixels_only(
    image: &DecodedImage,
    writer: &mut (impl Write + Seek),
    output_path: &Path,
    format: ImageFormat,
    expected_len: usize,
) -> Result<(), Error> {
    let name = output_path
        .file_name()
        .map_or_else(|| "output".into(), |s| s.to_string_lossy().into_owned());
    let encode = |e: image::ImageError| Error::Encode(format!("{name}: {e}"));
    let mut writer = BufWriter::new(writer);
    let encoded = if supports_alpha(format) {
        image::write_buffer_with_format(
            &mut writer,
            &image.rgba,
            image.width,
            image.height,
            ColorType::Rgba8,
            format,
        )
        .map_err(encode)
    } else {
        let pixels = expected_len / 4;
        let rgb_len = pixels
            .checked_mul(3)
            .ok_or_else(|| Error::Encode("RGB export dimensions overflow".to_owned()))?;
        let mut rgb = Vec::new();
        rgb.try_reserve_exact(rgb_len)
            .map_err(|error| Error::Encode(format!("could not allocate RGB export: {error}")))?;
        let decode = srgb_to_linear_table();
        for pixel in image.rgba.as_chunks::<4>().0 {
            let [r, g, b, a] = *pixel;
            if a == 255 {
                rgb.extend_from_slice(&[r, g, b]);
            } else if a == 0 {
                // Composite fully transparent pixels over opaque white so masked-out
                // hidden RGB values are never leaked into non-alpha exports.
                rgb.extend_from_slice(&[255, 255, 255]);
            } else {
                let alpha = f32::from(a) / 255.0;
                let bg = 1.0 - alpha;
                rgb.push(linear_to_srgb_u8(decode[usize::from(r)] * alpha + bg));
                rgb.push(linear_to_srgb_u8(decode[usize::from(g)] * alpha + bg));
                rgb.push(linear_to_srgb_u8(decode[usize::from(b)] * alpha + bg));
            }
        }
        image::write_buffer_with_format(
            &mut writer,
            &rgb,
            image.width,
            image.height,
            ColorType::Rgb8,
            format,
        )
        .map_err(encode)
    };
    encoded?;
    writer
        .flush()
        .map_err(|_| Error::Encode("could not flush the temporary output".into()))
}

fn srgb_to_linear_table() -> &'static [f32; 256] {
    static TABLE: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|index| {
            let encoded = index as f32 / 255.0;
            if encoded <= 0.040_45 {
                encoded / 12.92
            } else {
                ((encoded + 0.055) / 1.055).powf(2.4)
            }
        })
    })
}

fn linear_to_srgb_u8(linear: f32) -> u8 {
    let clamped = linear.clamp(0.0, 1.0);
    let encoded = if clamped <= 0.003_130_8 {
        clamped * 12.92
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        (encoded.clamp(0.0, 1.0) * 255.0).round() as u8
    }
}

/// Encode RGBA pixels directly to WebP using `image-webp`'s native VP8X/EXIF
/// container writer so non-square dimensions and alpha flags stay valid.
fn encode_webp_with_optional_exif(
    image: &DecodedImage,
    writer: &mut (impl Write + Seek),
    output_path: &Path,
    metadata: Option<&Metadata>,
) -> Result<(), Error> {
    let name = output_path
        .file_name()
        .map_or_else(|| "output".into(), |s| s.to_string_lossy().into_owned());
    let encode = |e: image::ImageError| Error::Encode(format!("{name}: {e}"));
    let mut writer = BufWriter::new(writer);
    let mut encoder = image::codecs::webp::WebPEncoder::new_lossless(&mut writer);
    if let Some(metadata) = metadata {
        let exif = webp_exif_chunk_payload(metadata)?;
        encoder
            .set_exif_metadata(exif)
            .map_err(|_| Error::Encode("could not attach EXIF metadata to WebP output".into()))?;
    }
    encoder
        .write_image(
            &image.rgba,
            image.width,
            image.height,
            ExtendedColorType::Rgba8,
        )
        .map_err(encode)?;
    writer
        .flush()
        .map_err(|_| Error::Encode("could not flush the temporary output".into()))
}

fn webp_exif_chunk_payload(metadata: &Metadata) -> Result<Vec<u8>, Error> {
    let chunk = metadata
        .as_u8_vec(FileExtension::WEBP)
        .map_err(|_| Error::Encode("could not encode EXIF metadata for WebP".into()))?;
    let header = chunk
        .get(..8)
        .ok_or_else(|| Error::Encode("encoded WebP EXIF chunk is truncated".into()))?;
    if &header[..4] != b"EXIF" {
        return Err(Error::Encode(
            "encoded WebP EXIF chunk has an unexpected header".into(),
        ));
    }
    let payload_len = usize::try_from(u32::from_le_bytes([
        header[4], header[5], header[6], header[7],
    ]))
    .map_err(|_| Error::Encode("encoded WebP EXIF chunk length overflowed".into()))?;
    let end = 8_usize
        .checked_add(payload_len)
        .ok_or_else(|| Error::Encode("encoded WebP EXIF chunk length overflowed".into()))?;
    let payload = chunk
        .get(8..end)
        .ok_or_else(|| Error::Encode("encoded WebP EXIF chunk payload is truncated".into()))?;
    if payload.is_empty() {
        return Err(Error::Encode(
            "encoded WebP EXIF chunk payload is empty".into(),
        ));
    }
    Ok(payload.to_vec())
}

// JPEG APP1 length is u16 (max 65,535) minus 2 length bytes and 6-byte "Exif\0\0".
const MAX_JPEG_APP1_EXIF_BYTES: usize = 65_527;

fn write_metadata_to_open_file(
    metadata: &Metadata,
    file: &mut std::fs::File,
    format: ImageFormat,
) -> Result<(), Error> {
    let file_type = match format {
        ImageFormat::Jpeg => {
            let encoded_exif = metadata
                .encode()
                .map_err(|_| Error::Encode("could not encode EXIF metadata for JPEG".into()))?;
            if encoded_exif.len() > MAX_JPEG_APP1_EXIF_BYTES {
                return Err(Error::Encode(
                    "EXIF metadata exceeds the JPEG 64 KiB APP1 limit; save as PNG/WebP or turn retain EXIF off"
                        .into(),
                ));
            }
            FileExtension::JPEG
        }
        ImageFormat::Png => FileExtension::PNG {
            as_zTXt_chunk: true,
        },
        _ => {
            return Err(Error::Encode("destination format cannot carry EXIF".into()));
        }
    };
    file.rewind()
        .map_err(|_| Error::Encode("could not read the temporary output for EXIF".into()))?;
    let encoded_len = usize::try_from(
        file.metadata()
            .map_err(|_| Error::Encode("could not inspect the temporary output".into()))?
            .len(),
    )
    .map_err(|_| Error::Encode("temporary output is too large to retain EXIF".into()))?;
    let mut encoded = Vec::new();
    encoded
        .try_reserve_exact(encoded_len)
        .map_err(|error| Error::Encode(format!("could not allocate EXIF output: {error}")))?;
    file.read_to_end(&mut encoded)
        .map_err(|_| Error::Encode("could not read the temporary output for EXIF".into()))?;
    metadata
        .write_to_vec(&mut encoded, file_type)
        .map_err(|_| Error::Encode("could not write EXIF to the temporary output".into()))?;
    file.set_len(0)
        .map_err(|_| Error::Encode("could not rewrite the temporary EXIF output".into()))?;
    file.rewind()
        .map_err(|_| Error::Encode("could not rewrite the temporary EXIF output".into()))?;
    file.write_all(&encoded)
        .and_then(|()| file.flush())
        .map_err(|_| Error::Encode("could not rewrite the temporary EXIF output".into()))
}

/// Whether `path`'s extension is a container that can carry EXIF via `little_exif`.
#[must_use]
pub fn path_supports_exif(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp")
}

/// Normalize tags whose meaning changes after Viewr has decoded, oriented, or
/// cropped the pixels. Descriptive, camera, and GPS metadata remains intact.
///
/// Strips orientation, dimension, thumbnail, and strip tags across every EXIF
/// IFD group so pre-crop thumbnails or misgrouped dimensions cannot survive
/// export inside sub-IFDs.
fn normalize_export_metadata(metadata: &mut Metadata, width: u32, height: u32) {
    const STRIPPED_HEX_TAGS: [u16; 10] = [
        0x0112, // Orientation
        0x0100, // ImageWidth
        0x0101, // ImageHeight
        0xa001, // ColorSpace
        0xa002, // ExifImageWidth
        0xa003, // ExifImageHeight
        0x0201, // ThumbnailOffset
        0x0202, // ThumbnailLength
        0x0111, // StripOffsets
        0x0117, // StripByteCounts
    ];
    for group in [
        ExifTagGroup::GENERIC,
        ExifTagGroup::EXIF,
        ExifTagGroup::GPS,
        ExifTagGroup::INTEROP,
    ] {
        for hex in STRIPPED_HEX_TAGS {
            metadata.remove_tag_by_hex_group(hex, group);
        }
    }
    // Strip DCF 2.0 InteropIndex (R03 = Adobe RGB) without touching GPS 0x0001 (GPSLatitudeRef).
    metadata.remove_tag_by_hex_group(0x0001, ExifTagGroup::INTEROP);

    metadata.set_tag(ExifTag::Orientation(vec![1]));
    metadata.set_tag(ExifTag::ColorSpace(vec![1]));
    metadata.set_tag(ExifTag::ImageWidth(vec![width]));
    metadata.set_tag(ExifTag::ImageHeight(vec![height]));
    metadata.set_tag(ExifTag::ExifImageWidth(vec![width]));
    metadata.set_tag(ExifTag::ExifImageHeight(vec![height]));
}

/// Whether `format`'s encoder accepts an alpha channel. The few that do not get
/// an RGB conversion before saving.
fn supports_alpha(format: ImageFormat) -> bool {
    !matches!(
        format,
        ImageFormat::Jpeg | ImageFormat::Pnm | ImageFormat::Hdr
    )
}

#[cfg(test)]
mod tests {
    use super::{
        ClipboardCopyError, ClipboardImage, MAX_CLIPBOARD_PIXELS, MetadataDisposition,
        PixelTransform, Rect, SaveOptions, clipboard_image, commit_temporary_with_hook, crop,
        crop_cancellable, crop_while, encode_pixels_only, path_supports_exif,
        prepare_save_destination, save, save_with_accepted_source, save_with_options,
    };
    #[cfg(unix)]
    use super::{commit_temporary, write_metadata_to_open_file};
    use crate::color::WorkingColorEncoding;
    use crate::decode::DecodedImage;
    use crate::ephemeral::TempWorkspace;
    use image::ImageFormat;
    use little_exif::exif_tag::ExifTag;
    #[cfg(unix)]
    use little_exif::filetype::FileExtension;
    use little_exif::metadata::Metadata;
    use std::path::Path;
    use std::sync::atomic::AtomicBool;

    /// A 4x4 image where each pixel's red channel encodes its (x + y*4) index,
    /// so crops can be checked precisely.
    fn indexed_4x4() -> DecodedImage {
        let mut rgba = Vec::new();
        for i in 0..16u8 {
            rgba.extend_from_slice(&[i, 0, 0, 255]);
        }
        DecodedImage {
            rgba,
            width: 4,
            height: 4,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        }
    }

    fn indexed_3x2() -> DecodedImage {
        let mut rgba = Vec::new();
        for index in 1..=6u8 {
            rgba.extend_from_slice(&[index, 0, 0, 255]);
        }
        DecodedImage {
            rgba,
            width: 3,
            height: 2,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        }
    }

    fn red_channels(image: &DecodedImage) -> Vec<u8> {
        image
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[0])
            .collect()
    }

    fn solid_rgba(w: u32, h: u32) -> DecodedImage {
        DecodedImage {
            rgba: vec![10, 20, 30, 255]
                .into_iter()
                .cycle()
                .take((w * h * 4) as usize)
                .collect(),
            width: w,
            height: h,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        }
    }

    #[test]
    fn clamp_keeps_rect_inside_bounds() {
        let r = Rect {
            x: 3,
            y: 3,
            width: 10,
            height: 10,
        }
        .clamped_to((4, 4));
        assert_eq!(
            r,
            Rect {
                x: 3,
                y: 3,
                width: 1,
                height: 1
            }
        );
    }

    #[test]
    fn clamp_origin_past_edge_collapses_to_zero() {
        let r = Rect {
            x: 9,
            y: 9,
            width: 5,
            height: 5,
        }
        .clamped_to((4, 4));
        assert_eq!(r.width, 0);
        assert_eq!(r.height, 0);
    }

    #[test]
    fn crop_extracts_the_right_pixels() {
        // Take the 2x2 block at (1,1): indices 5,6 / 9,10.
        let out = crop(
            &indexed_4x4(),
            Rect {
                x: 1,
                y: 1,
                width: 2,
                height: 2,
            },
        )
        .unwrap();
        assert_eq!(out.width, 2);
        assert_eq!(out.height, 2);
        assert_eq!(out.working_color, WorkingColorEncoding::SRGB_RGBA8);
        let reds: Vec<u8> = out.rgba.as_chunks::<4>().0.iter().map(|p| p[0]).collect();
        assert_eq!(reds, vec![5, 6, 9, 10]);
    }

    #[test]
    fn cancellable_crop_stops_before_allocation_and_between_rows() {
        let image = solid_rgba(16, 16);
        let rect = Rect {
            x: 0,
            y: 0,
            width: 16,
            height: 16,
        };
        let cancel = AtomicBool::new(true);
        assert!(crop_cancellable(&image, rect, &cancel).unwrap().is_none());

        let checks = std::cell::Cell::new(0usize);
        let cancelled = crop_while(&image, rect, || {
            let next = checks.get() + 1;
            checks.set(next);
            next >= 5
        })
        .unwrap();
        assert!(cancelled.is_none());
        assert_eq!(checks.get(), 5);
    }

    #[test]
    fn crop_out_of_range_is_clamped_not_panicking() {
        let out = crop(
            &indexed_4x4(),
            Rect {
                x: 2,
                y: 2,
                width: 100,
                height: 100,
            },
        )
        .unwrap();
        assert_eq!(out.width, 2);
        assert_eq!(out.height, 2);
    }

    #[test]
    fn crop_rejects_a_malformed_source_without_indexing_it() {
        let malformed = DecodedImage {
            rgba: vec![0; 15],
            width: 2,
            height: 2,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        assert!(
            crop(
                &malformed,
                Rect {
                    x: 0,
                    y: 0,
                    width: 2,
                    height: 2,
                },
            )
            .is_err()
        );
    }

    #[test]
    fn pixel_transform_matches_clockwise_gpu_preview() {
        let source = indexed_3x2();
        let clockwise = PixelTransform::new(1, false, false).apply(&source).unwrap();
        assert_eq!((clockwise.width, clockwise.height), (2, 3));
        assert_eq!(clockwise.working_color, source.working_color);
        assert_eq!(red_channels(&clockwise), vec![4, 1, 5, 2, 6, 3]);

        let counterclockwise = PixelTransform::new(-1, false, false)
            .apply(&source)
            .unwrap();
        assert_eq!(red_channels(&counterclockwise), vec![3, 6, 2, 5, 1, 4]);
    }

    #[test]
    fn clipboard_image_clones_identity_and_matches_a_clockwise_preview() {
        let source = indexed_3x2();
        let copied = clipboard_image(&source, PixelTransform::default()).unwrap();
        assert_eq!(
            copied,
            ClipboardImage {
                width: source.width,
                height: source.height,
                rgba: source.rgba.clone(),
            }
        );

        let rotated = clipboard_image(&source, PixelTransform::new(1, false, false)).unwrap();
        assert_eq!((rotated.width, rotated.height), (2, 3));
        assert_eq!(
            red_channels(&DecodedImage {
                rgba: rotated.rgba,
                width: rotated.width,
                height: rotated.height,
                color_profile: source.color_profile,
                working_color: source.working_color,
                decode_proof: None,
            }),
            vec![4, 1, 5, 2, 6, 3]
        );
    }

    #[test]
    fn clipboard_image_rejects_oversized_and_malformed_buffers_before_use() {
        let oversized = DecodedImage {
            width: u32::try_from(MAX_CLIPBOARD_PIXELS).unwrap() + 1,
            height: 1,
            rgba: Vec::new(),
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        assert_eq!(
            clipboard_image(&oversized, PixelTransform::default()),
            Err(ClipboardCopyError::TooLarge)
        );

        let malformed = DecodedImage {
            width: 2,
            height: 2,
            rgba: vec![1, 2, 3],
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        assert_eq!(
            clipboard_image(&malformed, PixelTransform::default()),
            Err(ClipboardCopyError::Pixels)
        );

        let empty = DecodedImage {
            width: 0,
            height: 1,
            rgba: Vec::new(),
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        assert_eq!(
            clipboard_image(&empty, PixelTransform::default()),
            Err(ClipboardCopyError::Pixels)
        );
    }

    #[test]
    fn pixel_transform_applies_source_axis_flips_before_rotation() {
        let source = indexed_3x2();
        let horizontal = PixelTransform::new(0, true, false).apply(&source).unwrap();
        assert_eq!(red_channels(&horizontal), vec![3, 2, 1, 6, 5, 4]);

        let horizontal_then_clockwise = PixelTransform::new(1, true, false).apply(&source).unwrap();
        assert_eq!(
            red_channels(&horizontal_then_clockwise),
            vec![6, 3, 5, 2, 4, 1]
        );

        let vertical = PixelTransform::new(0, false, true).apply(&source).unwrap();
        assert_eq!(red_channels(&vertical), vec![4, 5, 6, 1, 2, 3]);
    }

    #[test]
    fn pixel_transform_normalizes_turns_and_rejects_malformed_input() {
        let source = indexed_3x2();
        assert!(PixelTransform::new(4, false, false).is_identity());
        assert_eq!(
            PixelTransform::new(5, false, false).output_size((3, 2)),
            (2, 3)
        );
        assert_eq!(
            red_channels(&PixelTransform::new(2, false, false).apply(&source).unwrap()),
            vec![6, 5, 4, 3, 2, 1]
        );

        let malformed = DecodedImage {
            rgba: vec![0; 3],
            width: 2,
            height: 2,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        assert!(PixelTransform::default().apply(&malformed).is_err());
    }

    #[test]
    fn save_rejects_malformed_buffer() {
        let bad = DecodedImage {
            rgba: vec![0, 0, 0],
            width: 4,
            height: 4,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        let ws = TempWorkspace::new("edit_bad").unwrap();
        let path = ws.path().join("viewr_bad.png");
        assert!(save(&bad, &path).is_err());
    }

    #[test]
    fn save_rejects_an_unsupported_working_encoding_before_touching_destination() {
        let mut image = solid_rgba(1, 1);
        image.working_color = WorkingColorEncoding::DISPLAY_P3_RGBA8;
        let workspace = TempWorkspace::new("edit_working_color").unwrap();
        let destination = workspace.path().join("unsupported.png");

        let error = save(&image, &destination).unwrap_err();

        assert!(error.to_string().contains("working color"));
        assert!(!destination.exists());
    }

    #[test]
    fn saves_to_alpha_less_format_by_dropping_alpha() {
        let img = DecodedImage {
            rgba: vec![10, 20, 30, 255, 40, 50, 60, 255],
            width: 2,
            height: 1,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        let ws = TempWorkspace::new("edit_jpeg").unwrap();
        let path = ws.path().join("viewr_jpeg.jpg");
        assert!(save(&img, &path).is_ok());
    }

    #[test]
    fn save_options_default_strips_metadata() {
        assert!(!SaveOptions::default().retain_exif);
        assert!(!SaveOptions::strip().retain_exif);
        assert!(SaveOptions::retain_exif().retain_exif);
    }

    #[test]
    fn path_supports_exif_for_common_containers() {
        assert!(path_supports_exif(Path::new("a.jpg")));
        assert!(path_supports_exif(Path::new("a.PNG")));
        assert!(path_supports_exif(Path::new("a.webp")));
        assert!(!path_supports_exif(Path::new("a.tiff")));
        assert!(!path_supports_exif(Path::new("a.bmp")));
        assert!(!path_supports_exif(Path::new("a.gif")));
    }

    /// Build a JPEG with a known `ImageDescription`, then export with strip vs retain.
    #[test]
    fn default_save_strips_exif_retain_keeps_description() {
        let ws = TempWorkspace::new("edit_exif").unwrap();
        let source = ws.path().join("with_exif.jpg");
        let stripped = ws.path().join("stripped.jpg");
        let retained = ws.path().join("retained.jpg");

        let img = solid_rgba(8, 8);
        encode_and_stamp_description(&img, &source, "viewr-test-gps-should-not-leak");

        // Default / strip path: no retain, description must not appear.
        assert_eq!(
            save_with_options(&img, &stripped, Some(&source), SaveOptions::strip()).unwrap(),
            MetadataDisposition::Stripped
        );
        assert!(
            !file_has_description(&stripped, "viewr-test-gps-should-not-leak"),
            "default Save As must strip EXIF description"
        );

        // Opt-in retain: description must survive.
        assert_eq!(
            save_with_options(&img, &retained, Some(&source), SaveOptions::retain_exif()).unwrap(),
            MetadataDisposition::Retained
        );
        assert!(
            file_has_description(&retained, "viewr-test-gps-should-not-leak"),
            "retain_exif must copy ImageDescription from source"
        );
    }

    #[test]
    fn retention_reports_when_the_source_contains_no_supported_exif() {
        let ws = TempWorkspace::new("edit_no_exif").unwrap();
        let source = ws.path().join("source.png");
        let destination = ws.path().join("copy.png");
        let image = solid_rgba(3, 2);
        save(&image, &source).unwrap();

        let disposition = save_with_options(
            &image,
            &destination,
            Some(&source),
            SaveOptions::retain_exif(),
        )
        .unwrap();

        assert_eq!(disposition, MetadataDisposition::NotPresent);
        assert!(destination.is_file());
    }

    #[test]
    fn retained_exif_is_normalized_to_exported_pixels() {
        let ws = TempWorkspace::new("edit_exif_dimensions").unwrap();
        let source = ws.path().join("source.jpg");
        let retained = ws.path().join("retained.jpg");
        let source_image = solid_rgba(8, 6);
        save(&source_image, &source).unwrap();

        let mut source_metadata = Metadata::new();
        source_metadata.set_tag(ExifTag::ImageDescription("kept-description".into()));
        source_metadata.set_tag(ExifTag::Orientation(vec![6]));
        source_metadata.set_tag(ExifTag::ImageWidth(vec![8]));
        source_metadata.set_tag(ExifTag::ImageHeight(vec![6]));
        source_metadata.set_tag(ExifTag::ExifImageWidth(vec![8]));
        source_metadata.set_tag(ExifTag::ExifImageHeight(vec![6]));
        source_metadata.write_to_file(&source).unwrap();

        let exported = solid_rgba(3, 2);
        save_with_options(
            &exported,
            &retained,
            Some(&source),
            SaveOptions::retain_exif(),
        )
        .unwrap();

        let retained_metadata = Metadata::new_from_path(&retained).unwrap();
        assert_eq!(tag_u16(&retained_metadata, 0x0112), vec![1]);
        assert_eq!(tag_u32(&retained_metadata, 0x0100), vec![3]);
        assert_eq!(tag_u32(&retained_metadata, 0x0101), vec![2]);
        assert_eq!(tag_u32(&retained_metadata, 0xa002), vec![3]);
        assert_eq!(tag_u32(&retained_metadata, 0xa003), vec![2]);
        assert!(file_has_description(&retained, "kept-description"));
    }

    #[test]
    fn save_as_rejects_the_open_source_before_changing_it() {
        let ws = TempWorkspace::new("edit_same_path").unwrap();
        let source = ws.path().join("source.jpg");
        let image = solid_rgba(8, 6);
        encode_and_stamp_description(&image, &source, "source-must-survive");
        let before = std::fs::read(&source).unwrap();

        let result = save_with_options(
            &solid_rgba(3, 2),
            &source,
            Some(&source),
            SaveOptions::retain_exif(),
        );

        assert!(result.is_err());
        assert_eq!(std::fs::read(&source).unwrap(), before);
        assert!(file_has_description(&source, "source-must-survive"));
    }

    #[test]
    fn strip_lossless_preserves_jpeg_entropy_and_falls_back_when_rotated() {
        let ws = TempWorkspace::new("edit_lossless_strip").unwrap();
        let source = ws.path().join("source.jpg");
        let dest = ws.path().join("stripped.jpg");
        let rotated_source = ws.path().join("rotated.jpg");
        let rotated_dest = ws.path().join("rotated_stripped.jpg");
        let png_dest = ws.path().join("stripped.png");

        let image = solid_rgba(8, 6);
        encode_and_stamp_description(&image, &source, "strip-this-exif");
        let disposition =
            save_with_options(&image, &dest, Some(&source), SaveOptions::strip_lossless()).unwrap();
        assert_eq!(disposition, MetadataDisposition::LosslessStripped);
        assert!(!file_has_description(&dest, "strip-this-exif"));
        let decoded = DecodedImage::load(&dest).expect("stripped JPEG decodes");
        assert_eq!((decoded.width, decoded.height), (8, 6));

        // Orientation != 1 falls back cleanly to pixel re-encode.
        save(&image, &rotated_source).unwrap();
        let mut rotated_meta = Metadata::new();
        rotated_meta.set_tag(ExifTag::Orientation(vec![6]));
        rotated_meta.set_tag(ExifTag::ImageDescription("sideways-secret".into()));
        rotated_meta.write_to_file(&rotated_source).unwrap();
        let fallback_disp = save_with_options(
            &image,
            &rotated_dest,
            Some(&rotated_source),
            SaveOptions::strip_lossless(),
        )
        .unwrap();
        assert_eq!(fallback_disp, MetadataDisposition::Stripped);
        assert!(!file_has_description(&rotated_dest, "sideways-secret"));

        // Non-JPEG target ignores lossless JPEG strip cleanly.
        let png_disp = save_with_options(
            &image,
            &png_dest,
            Some(&source),
            SaveOptions::strip_lossless(),
        )
        .unwrap();
        assert_eq!(png_disp, MetadataDisposition::Stripped);

        // Tagged sRGB without embedded ICC still strips losslessly.
        let tagged_dest = ws.path().join("tagged_stripped.jpg");
        let mut tagged_image = solid_rgba(8, 6);
        tagged_image.color_profile = crate::decode::ColorProfileStatus::TaggedSrgb;
        let tagged_disp = save_with_options(
            &tagged_image,
            &tagged_dest,
            Some(&source),
            SaveOptions::strip_lossless(),
        )
        .unwrap();
        assert_eq!(tagged_disp, MetadataDisposition::LosslessStripped);
        assert!(!file_has_description(&tagged_dest, "strip-this-exif"));

        // Source carrying ICC_PROFILE\0 falls back to pixel re-encode cleanly.
        let icc_source = ws.path().join("with_icc.jpg");
        let icc_dest = ws.path().join("with_icc_stripped.jpg");
        let raw_src = std::fs::read(&source).unwrap();
        let mut with_icc = Vec::new();
        with_icc.extend_from_slice(&raw_src[..2]);
        let icc_payload = b"ICC_PROFILE\0\x01\x01DUMMYICC";
        let seg_len = u16::try_from(icc_payload.len() + 2).unwrap();
        with_icc.extend_from_slice(&[0xFF, 0xE2]);
        with_icc.extend_from_slice(&seg_len.to_be_bytes());
        with_icc.extend_from_slice(icc_payload);
        with_icc.extend_from_slice(&raw_src[2..]);
        std::fs::write(&icc_source, &with_icc).unwrap();
        let icc_disp = save_with_options(
            &tagged_image,
            &icc_dest,
            Some(&icc_source),
            SaveOptions::strip_lossless(),
        )
        .unwrap();
        assert_eq!(icc_disp, MetadataDisposition::Stripped);
        assert!(
            !std::fs::read(&icc_dest)
                .unwrap()
                .windows(11)
                .any(|w| w == b"ICC_PROFILE")
        );
    }

    #[test]
    fn retain_preconditions_fail_before_touching_the_destination() {
        let ws = TempWorkspace::new("edit_retain_preconditions").unwrap();
        let source = ws.path().join("source.jpg");
        let unsupported = ws.path().join("existing.bmp");
        let missing_source = ws.path().join("existing.png");
        let image = solid_rgba(3, 2);
        encode_and_stamp_description(&image, &source, "keep-me");
        std::fs::write(&unsupported, b"existing bmp bytes").unwrap();
        std::fs::write(&missing_source, b"existing png bytes").unwrap();

        assert!(
            save_with_options(
                &image,
                &unsupported,
                Some(&source),
                SaveOptions::retain_exif(),
            )
            .is_err()
        );
        assert_eq!(std::fs::read(&unsupported).unwrap(), b"existing bmp bytes");
        assert!(
            save_with_options(&image, &missing_source, None, SaveOptions::retain_exif(),).is_err()
        );
        assert_eq!(
            std::fs::read(&missing_source).unwrap(),
            b"existing png bytes"
        );
        assert!(std::fs::read_dir(ws.path()).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".viewr-save-")
        }));
    }

    #[test]
    fn retained_exif_is_detected_by_content_after_source_rename() {
        let ws = TempWorkspace::new("edit_content_exif").unwrap();
        let original = ws.path().join("source.jpg");
        let renamed = ws.path().join("source.bmp");
        let retained = ws.path().join("retained.jpg");
        let image = solid_rgba(3, 2);
        encode_and_stamp_description(&image, &original, "content-detected");
        std::fs::rename(&original, &renamed).unwrap();

        save_with_options(
            &image,
            &retained,
            Some(&renamed),
            SaveOptions::retain_exif(),
        )
        .unwrap();

        assert!(file_has_description(&retained, "content-detected"));
    }

    #[test]
    fn retained_exif_ignores_an_oversized_source_payload_safely() {
        let ws = TempWorkspace::new("edit_bounded_exif").unwrap();
        let source = ws.path().join("hostile.png");
        let destination = ws.path().join("safe.png");
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend_from_slice(&(3_u32 * 1024 * 1024).to_be_bytes());
        bytes.extend_from_slice(b"eXIf");
        std::fs::write(&source, bytes).unwrap();

        let image = solid_rgba(3, 2);
        save_with_options(
            &image,
            &destination,
            Some(&source),
            SaveOptions::retain_exif(),
        )
        .unwrap();
        assert_eq!(
            image::open(destination).unwrap().to_rgba8().dimensions(),
            (3, 2)
        );
    }

    #[test]
    fn save_rejects_a_destination_created_after_confirmation() {
        let ws = TempWorkspace::new("edit_destination_created").unwrap();
        let destination_path = ws.path().join("copy.png");
        let destination = prepare_save_destination(&destination_path).unwrap();
        std::fs::write(&destination_path, b"valuable replacement").unwrap();

        let result = save_with_accepted_source(
            &solid_rgba(3, 2),
            &destination,
            Some(Path::new("source.png")),
            None,
            SaveOptions::strip(),
        );

        assert!(result.is_err());
        assert_eq!(
            std::fs::read(&destination_path).unwrap(),
            b"valuable replacement"
        );
    }

    #[test]
    fn absent_destination_never_clobbers_a_file_created_after_final_verification() {
        let ws = TempWorkspace::new("edit_destination_noclobber").unwrap();
        let destination_path = ws.path().join("copy.png");
        let destination = prepare_save_destination(&destination_path).unwrap();
        let mut temporary = tempfile::Builder::new()
            .prefix(".viewr-save-")
            .suffix(".png")
            .tempfile_in(ws.path())
            .unwrap();
        let image = solid_rgba(3, 2);
        encode_pixels_only(
            &image,
            temporary.as_file_mut(),
            &destination_path,
            ImageFormat::Png,
            image.rgba.len(),
        )
        .unwrap();

        let result = commit_temporary_with_hook(&destination, temporary, || {
            std::fs::write(&destination_path, b"concurrent valuable file").unwrap();
        });

        assert!(result.is_err());
        assert_eq!(
            std::fs::read(&destination_path).unwrap(),
            b"concurrent valuable file"
        );
    }

    #[cfg(unix)]
    #[test]
    fn staging_path_substitution_cannot_redirect_pixels_or_exif() {
        use std::io::{Read, Seek};
        use std::os::unix::fs::symlink;

        let ws = TempWorkspace::new("edit_staging_identity").unwrap();
        let destination_path = ws.path().join("copy.jpg");
        let victim = ws.path().join("victim.txt");
        std::fs::write(&victim, b"valuable victim").unwrap();
        let destination = prepare_save_destination(&destination_path).unwrap();
        let mut temporary = tempfile::Builder::new()
            .prefix(".viewr-save-")
            .suffix(".jpg")
            .tempfile_in(ws.path())
            .unwrap();
        let image = solid_rgba(3, 2);
        encode_pixels_only(
            &image,
            temporary.as_file_mut(),
            &destination_path,
            ImageFormat::Jpeg,
            image.rgba.len(),
        )
        .unwrap();
        let mut metadata = Metadata::new();
        metadata.set_tag(ExifTag::ImageDescription("retained-handle".into()));
        write_metadata_to_open_file(&metadata, temporary.as_file_mut(), ImageFormat::Jpeg).unwrap();
        let mut retained = temporary.as_file().try_clone().unwrap();
        let temporary_path = temporary.path().to_owned();
        std::fs::remove_file(&temporary_path).unwrap();
        symlink(&victim, &temporary_path).unwrap();

        let error = commit_temporary(&destination, temporary).unwrap_err();

        assert_eq!(std::fs::read(&victim).unwrap(), b"valuable victim");
        assert!(error.to_string().contains("temporary output changed"));
        retained.rewind().unwrap();
        let mut encoded = Vec::new();
        retained.read_to_end(&mut encoded).unwrap();
        assert_eq!(
            image::load_from_memory_with_format(&encoded, ImageFormat::Jpeg)
                .unwrap()
                .to_rgba8()
                .dimensions(),
            (3, 2)
        );
        let metadata = Metadata::new_from_vec(&encoded, FileExtension::JPEG).unwrap();
        assert!(metadata.into_iter().any(|tag| {
            matches!(tag, ExifTag::ImageDescription(value) if value.contains("retained-handle"))
        }));
    }

    #[test]
    fn save_destination_rejects_a_non_file_entry() {
        let ws = TempWorkspace::new("edit_destination_directory").unwrap();
        let destination = ws.path().join("folder.png");
        std::fs::create_dir(&destination).unwrap();

        let error = prepare_save_destination(&destination)
            .err()
            .expect("a directory cannot be a Save As destination");

        assert_eq!(
            error.to_string(),
            "could not save image: Save As destination must be an ordinary file path"
        );
    }

    #[test]
    fn overwrite_confirmation_is_bound_to_the_captured_existing_file() {
        let ws = TempWorkspace::new("edit_overwrite_confirmation").unwrap();
        let destination_path = ws.path().join("copy.png");
        let displaced = ws.path().join("displaced.png");

        let absent = prepare_save_destination(&destination_path).unwrap();
        assert!(!absent.requires_overwrite_confirmation());

        save(&solid_rgba(1, 1), &destination_path).unwrap();
        let present = prepare_save_destination(&destination_path).unwrap();
        assert!(present.requires_overwrite_confirmation());
        present.confirm_overwrite().unwrap();

        std::fs::rename(&destination_path, &displaced).unwrap();
        std::fs::write(&destination_path, b"unconfirmed replacement").unwrap();
        let error = present.confirm_overwrite().unwrap_err();

        assert_eq!(
            error.to_string(),
            "could not save image: Save As destination changed before overwrite confirmation; nothing was replaced"
        );
        assert_eq!(
            std::fs::read(&destination_path).unwrap(),
            b"unconfirmed replacement"
        );
    }

    #[test]
    fn save_rejects_a_destination_replaced_after_confirmation() {
        let ws = TempWorkspace::new("edit_destination_replaced").unwrap();
        let destination_path = ws.path().join("copy.png");
        let displaced = ws.path().join("displaced.png");
        save(&solid_rgba(1, 1), &destination_path).unwrap();
        let destination = prepare_save_destination(&destination_path).unwrap();
        std::fs::rename(&destination_path, &displaced).unwrap();
        std::fs::write(&destination_path, b"valuable replacement").unwrap();

        let result = save_with_accepted_source(
            &solid_rgba(3, 2),
            &destination,
            Some(Path::new("source.png")),
            None,
            SaveOptions::strip(),
        );

        assert!(result.is_err());
        assert_eq!(
            std::fs::read(&destination_path).unwrap(),
            b"valuable replacement"
        );
    }

    #[test]
    fn save_replaces_the_exact_confirmed_destination() {
        let ws = TempWorkspace::new("edit_destination_confirmed").unwrap();
        let destination_path = ws.path().join("copy.png");
        save(&solid_rgba(1, 1), &destination_path).unwrap();
        let destination = prepare_save_destination(&destination_path).unwrap();

        save_with_accepted_source(
            &solid_rgba(3, 2),
            &destination,
            Some(Path::new("source.png")),
            None,
            SaveOptions::strip(),
        )
        .unwrap();

        assert_eq!(
            image::open(destination_path)
                .unwrap()
                .to_rgba8()
                .dimensions(),
            (3, 2)
        );
    }

    #[test]
    fn save_rejects_a_replaced_destination_parent() {
        let ws = TempWorkspace::new("edit_destination_parent").unwrap();
        let parent = ws.path().join("selected");
        let displaced_parent = ws.path().join("displaced");
        std::fs::create_dir(&parent).unwrap();
        let destination_path = parent.join("copy.png");
        let destination = prepare_save_destination(&destination_path).unwrap();
        std::fs::rename(&parent, &displaced_parent).unwrap();
        std::fs::create_dir(&parent).unwrap();

        let error = save_with_accepted_source(
            &solid_rgba(3, 2),
            &destination,
            Some(Path::new("source.png")),
            None,
            SaveOptions::strip(),
        )
        .unwrap_err();

        assert_eq!(
            error.to_string(),
            "could not save image: Save As destination parent changed after confirmation; nothing was replaced"
        );
        assert!(!parent.join("copy.png").exists());
        assert!(!displaced_parent.join("copy.png").exists());
    }

    #[test]
    fn save_rejects_an_alias_of_the_accepted_source_after_rename() {
        let ws = TempWorkspace::new("edit_accepted_source_alias").unwrap();
        let source_path = ws.path().join("source.png");
        let accepted_alias = ws.path().join("accepted.png");
        let image = solid_rgba(3, 2);
        save(&image, &source_path).unwrap();
        let source = crate::fs::ImageSource::open(&source_path).unwrap();
        std::fs::rename(&source_path, &accepted_alias).unwrap();
        save(&solid_rgba(1, 1), &source_path).unwrap();
        let accepted_bytes = std::fs::read(&accepted_alias).unwrap();
        let destination = prepare_save_destination(&accepted_alias).unwrap();

        let error = save_with_accepted_source(
            &image,
            &destination,
            Some(&source_path),
            Some(&source),
            SaveOptions::strip(),
        )
        .unwrap_err();

        assert_eq!(
            error.to_string(),
            "could not save image: Save As destination must differ from the open source file"
        );
        assert_eq!(std::fs::read(&accepted_alias).unwrap(), accepted_bytes);
    }

    #[cfg(unix)]
    #[test]
    fn save_rejects_a_retargeted_symlink_sources_accepted_object() {
        use std::os::unix::fs::symlink;

        let ws = TempWorkspace::new("edit_symlink_source_alias").unwrap();
        let accepted_path = ws.path().join("accepted.png");
        let source_path = ws.path().join("source.png");
        let image = solid_rgba(3, 2);
        save(&image, &accepted_path).unwrap();
        symlink(&accepted_path, &source_path).unwrap();
        let source = crate::fs::ImageSource::open(&source_path).unwrap();
        let accepted_bytes = std::fs::read(&accepted_path).unwrap();
        std::fs::remove_file(&source_path).unwrap();
        save(&solid_rgba(1, 1), &source_path).unwrap();
        let destination = prepare_save_destination(&accepted_path).unwrap();

        let error = save_with_accepted_source(
            &image,
            &destination,
            Some(&source_path),
            Some(&source),
            SaveOptions::strip(),
        )
        .unwrap_err();

        assert_eq!(
            error.to_string(),
            "could not save image: Save As destination must differ from the open source file"
        );
        assert_eq!(std::fs::read(&accepted_path).unwrap(), accepted_bytes);
    }

    #[test]
    fn retained_exif_fails_closed_after_the_accepted_source_is_renamed() {
        let ws = TempWorkspace::new("edit_accepted_metadata_source").unwrap();
        let source_path = ws.path().join("source.jpg");
        let original_path = ws.path().join("original.jpg");
        let destination_path = ws.path().join("copy.jpg");
        let image = solid_rgba(3, 2);
        encode_and_stamp_description(&image, &source_path, "accepted-original");
        let source = crate::fs::ImageSource::open(&source_path).unwrap();
        std::fs::rename(&source_path, &original_path).unwrap();
        encode_and_stamp_description(&image, &source_path, "replacement-metadata");
        let destination = prepare_save_destination(&destination_path).unwrap();

        let error = save_with_accepted_source(
            &image,
            &destination,
            Some(&source_path),
            Some(&source),
            SaveOptions::retain_exif(),
        )
        .unwrap_err();

        assert_eq!(
            error.to_string(),
            "could not save image: open source changed before metadata could be retained; nothing was saved"
        );
        assert!(!destination_path.exists());
    }

    #[test]
    fn retained_exif_rejects_an_in_place_source_rewrite() {
        let ws = TempWorkspace::new("edit_accepted_source_version").unwrap();
        let source_path = ws.path().join("source.jpg");
        let replacement_path = ws.path().join("replacement.jpg");
        let destination_path = ws.path().join("copy.jpg");
        let image = solid_rgba(3, 2);
        encode_and_stamp_description(&image, &source_path, "accepted-original");
        let source = crate::fs::ImageSource::open(&source_path).unwrap();
        encode_and_stamp_description(&image, &replacement_path, "replacement-metadata");
        std::fs::write(&source_path, std::fs::read(&replacement_path).unwrap()).unwrap();
        let destination = prepare_save_destination(&destination_path).unwrap();

        let error = save_with_accepted_source(
            &image,
            &destination,
            Some(&source_path),
            Some(&source),
            SaveOptions::retain_exif(),
        )
        .unwrap_err();

        assert_eq!(
            error.to_string(),
            "could not save image: open source changed before metadata could be retained; nothing was saved"
        );
        assert!(!destination_path.exists());
    }

    #[test]
    fn non_alpha_export_composites_transparency_over_white_without_leaking_hidden_rgb() {
        let ws = TempWorkspace::new("edit_alpha_flatten").unwrap();
        let ppm_output = ws.path().join("flattened.ppm");
        // Pixel 0: fully transparent red (hidden RGB must not leak, becomes white).
        // Pixel 1: fully opaque black (stays black).
        // Pixel 2: 50% black over white (linear-light mid-gray ~188 sRGB).
        let image = DecodedImage {
            width: 3,
            height: 1,
            rgba: vec![
                255, 0, 0, 0, // transparent secret red
                0, 0, 0, 255, // opaque black
                0, 0, 0, 128, // semi-transparent black
            ],
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        save(&image, &ppm_output).unwrap();
        let decoded = image::open(&ppm_output).unwrap().to_rgb8();
        assert_eq!(decoded.get_pixel(0, 0).0, [255, 255, 255]);
        assert_eq!(decoded.get_pixel(1, 0).0, [0, 0, 0]);
        let mid = decoded.get_pixel(2, 0).0;
        assert_eq!(mid[0], mid[1]);
        assert_eq!(mid[1], mid[2]);
        assert!(
            (180..=195).contains(&mid[0]),
            "expected linear-composited mid-gray around 188, got {}",
            mid[0]
        );

        let jpg_output = ws.path().join("flattened.jpg");
        let solid_hidden = DecodedImage {
            width: 8,
            height: 8,
            rgba: [255, 0, 0, 0].repeat(64),
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        save(&solid_hidden, &jpg_output).unwrap();
        let decoded_jpg = image::open(&jpg_output).unwrap().to_rgb8();
        for pixel in decoded_jpg.pixels() {
            assert!(
                pixel.0.iter().all(|&c| c >= 250),
                "transparent hidden red leaked into JPEG export: {:?}",
                pixel.0
            );
        }
    }

    #[test]
    fn retain_exif_webp_export_preserves_non_square_dimensions_alpha_and_exif() {
        let dir = tempfile::tempdir().unwrap();
        let src_jpg = dir.path().join("source.jpg");
        let dst_webp = dir.path().join("export.webp");
        let (width, height) = (24_u32, 11_u32);
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let alpha = if x < 12 { 128 } else { 255 };
                rgba.extend_from_slice(&[(x * 9) as u8, (y * 20) as u8, 200, alpha]);
            }
        }
        let image = DecodedImage {
            rgba: rgba.clone(),
            width,
            height,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        encode_and_stamp_description(&image, &src_jpg, "webp-retain-exif-check");

        let disposition = save_with_options(
            &image,
            &dst_webp,
            Some(&src_jpg),
            SaveOptions::retain_exif(),
        )
        .unwrap();
        assert_eq!(disposition, MetadataDisposition::Retained);

        let round_tripped = DecodedImage::load(&dst_webp).unwrap();
        assert_eq!((round_tripped.width, round_tripped.height), (width, height));
        assert_eq!(round_tripped.rgba, rgba);
        assert!(file_has_description(&dst_webp, "webp-retain-exif-check"));
    }

    #[test]
    fn normalize_export_metadata_strips_ifd1_strip_thumbnail_tags_and_jpeg_rejects_oversized_exif()
    {
        let mut meta = Metadata::new();
        meta.set_tag(ExifTag::StripOffsets(vec![128], vec![vec![0xaa; 16]]));
        meta.set_tag(ExifTag::StripByteCounts(vec![16]));
        super::normalize_export_metadata(&mut meta, 16, 16);
        assert!(!meta.into_iter().any(|tag| matches!(
            tag,
            ExifTag::StripOffsets(..) | ExifTag::StripByteCounts(..)
        )));

        let mut huge_meta = Metadata::new();
        huge_meta.set_tag(ExifTag::ImageDescription("X".repeat(70_000)));
        let mut temp = tempfile::NamedTempFile::new().unwrap();
        let img = DecodedImage {
            rgba: vec![128; 4 * 4 * 4],
            width: 4,
            height: 4,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        super::encode_pixels_only(
            &img,
            temp.as_file_mut(),
            Path::new("out.jpg"),
            image::ImageFormat::Jpeg,
            img.rgba.len(),
        )
        .unwrap();
        let err = super::write_metadata_to_open_file(
            &huge_meta,
            temp.as_file_mut(),
            image::ImageFormat::Jpeg,
        )
        .unwrap_err();
        assert!(err.to_string().contains("64 KiB APP1"), "{err}");
    }

    fn encode_and_stamp_description(img: &DecodedImage, path: &Path, text: &str) {
        save(img, path).unwrap();
        let mut meta = Metadata::new();
        meta.set_tag(ExifTag::ImageDescription(text.to_string()));
        meta.write_to_file(path).unwrap();
    }

    fn file_has_description(path: &Path, expected: &str) -> bool {
        let Ok(meta) = Metadata::new_from_path(path) else {
            return false;
        };
        for tag in &meta {
            if let ExifTag::ImageDescription(s) = tag
                && s.contains(expected)
            {
                return true;
            }
        }
        false
    }

    fn tag_u16(metadata: &Metadata, hex: u16) -> Vec<u16> {
        metadata
            .into_iter()
            .find_map(|tag| match tag {
                ExifTag::Orientation(values) if tag.as_u16() == hex => Some(values.clone()),
                _ => None,
            })
            .unwrap_or_default()
    }

    fn tag_u32(metadata: &Metadata, hex: u16) -> Vec<u32> {
        metadata
            .into_iter()
            .find_map(|tag| match tag {
                ExifTag::ImageWidth(values)
                | ExifTag::ImageHeight(values)
                | ExifTag::ExifImageWidth(values)
                | ExifTag::ExifImageHeight(values)
                    if tag.as_u16() == hex =>
                {
                    Some(values.clone())
                }
                _ => None,
            })
            .unwrap_or_default()
    }

    #[test]
    fn normalize_export_metadata_strips_sub_ifd_thumbnails_and_strips() {
        let mut metadata = Metadata::new();
        metadata.set_tag(ExifTag::UnknownINT32U(
            vec![128],
            0x0201,
            little_exif::ifd::ExifTagGroup::EXIF,
        ));
        metadata.set_tag(ExifTag::UnknownINT32U(
            vec![64],
            0x0202,
            little_exif::ifd::ExifTagGroup::EXIF,
        ));
        metadata.set_tag(ExifTag::UnknownINT32U(
            vec![256],
            0x0111,
            little_exif::ifd::ExifTagGroup::INTEROP,
        ));
        metadata.set_tag(ExifTag::UnknownINT32U(
            vec![32],
            0x0117,
            little_exif::ifd::ExifTagGroup::INTEROP,
        ));
        metadata.set_tag(ExifTag::ImageDescription("keep me".to_string()));

        super::normalize_export_metadata(&mut metadata, 320, 240);

        let remaining_hexes: Vec<u16> = metadata.into_iter().map(ExifTag::as_u16).collect();
        assert!(!remaining_hexes.contains(&0x0201));
        assert!(!remaining_hexes.contains(&0x0202));
        assert!(!remaining_hexes.contains(&0x0111));
        assert!(!remaining_hexes.contains(&0x0117));
        assert_eq!(tag_u16(&metadata, 0x0112), vec![1]);
        assert_eq!(tag_u32(&metadata, 0x0100), vec![320]);
        assert_eq!(tag_u32(&metadata, 0x0101), vec![240]);
    }

    #[test]
    fn resize_image_validates_bounds_and_preserves_transparent_edges() {
        let mut rgba = Vec::with_capacity(4 * 4 * 4);
        for y in 0..4 {
            for x in 0..4 {
                if x < 2 {
                    rgba.extend_from_slice(&[220, 40, 20, 255]);
                } else {
                    rgba.extend_from_slice(&[0, 0, 0, 0]);
                }
                let _ = y;
            }
        }
        let img = DecodedImage {
            rgba,
            width: 4,
            height: 4,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        let unchanged = super::resize_image(&img, 4, 4, super::ResizeFilter::Lanczos3).unwrap();
        assert_eq!((unchanged.width, unchanged.height), (4, 4));
        assert_eq!(unchanged.rgba, img.rgba);
        assert!(super::resize_image(&img, 0, 4, super::ResizeFilter::Triangle).is_err());
        assert!(super::resize_image(&img, 16_385, 4, super::ResizeFilter::Triangle).is_err());
        assert!(super::resize_image(&img, 16_384, 16_384, super::ResizeFilter::Triangle).is_err());

        let scaled = super::resize_image(&img, 2, 2, super::ResizeFilter::Triangle).unwrap();
        assert_eq!((scaled.width, scaled.height), (2, 2));
        // Straight color at the transparent boundary must stay un-darkened red,
        // without black halos from transparent `[0, 0, 0, 0]` neighbors.
        assert!(scaled.rgba[0] >= 215, "red={}", scaled.rgba[0]);
        assert!(scaled.rgba[3] > 200, "alpha={}", scaled.rgba[3]);
        // Transparent-side boundary pixel with non-zero alpha also retains pure red hue.
        if scaled.rgba[7] > 0 {
            assert!(scaled.rgba[4] >= 210, "edge red={}", scaled.rgba[4]);
        }
    }

    #[test]
    fn linked_and_scaled_resize_dimensions_respect_aspect_and_limits() {
        assert_eq!(super::linked_resize_height(1920, 1080, 960), 540);
        assert_eq!(super::linked_resize_width(1920, 1080, 540), 960);
        assert_eq!(super::scaled_resize_dimensions(1920, 1080, 50), (960, 540));
        assert_eq!(
            super::scaled_resize_dimensions(1920, 1080, 200),
            (3840, 2160)
        );
        assert_eq!(
            super::scaled_resize_dimensions(10_000, 10_000, 200),
            (16_384, 16_384)
        );
    }

    #[test]
    fn save_with_options_exports_all_supported_common_formats() {
        use image::GenericImageView as _;
        let workspace = TempWorkspace::new("edit-export").unwrap();
        let source = workspace.path().join("source.png");
        let img = DecodedImage {
            rgba: vec![
                200, 100, 50, 255, 20, 180, 90, 255, 50, 90, 210, 255, 255, 255, 0, 255,
            ],
            width: 2,
            height: 2,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        save(&img, &source).unwrap();

        for ext in ["jpg", "png", "webp", "bmp", "tif", "qoi"] {
            let dest = workspace.path().join(format!("export.{ext}"));
            let disposition =
                save_with_options(&img, &dest, Some(&source), SaveOptions::strip()).unwrap();
            assert_eq!(disposition, MetadataDisposition::Stripped);
            let decoded = image::open(&dest).expect("exported image should decode");
            assert_eq!(decoded.dimensions(), (2, 2));
        }
    }

    #[test]
    fn resize_image_handles_asymmetric_panoramas_with_bounded_memory_and_cancels() {
        // An intermediate full Rgba32FImage for 65_535 -> 16_384 would try to allocate
        // ~4 GiB infallibly in image::imageops::resize; the streaming resampler keeps
        // intermediate storage bounded to a handful of rows.
        let width = 65_535;
        let mut rgba = Vec::with_capacity(width as usize * 4);
        for x in 0..width {
            let v = (x % 251) as u8;
            rgba.extend_from_slice(&[v, 180, 90, 255]);
        }
        let wide = DecodedImage {
            rgba,
            width,
            height: 1,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        let tall = super::resize_image(&wide, 1, 16_384, super::ResizeFilter::Lanczos3)
            .expect("asymmetric panorama resize must succeed without OOM");
        assert_eq!((tall.width, tall.height), (1, 16_384));
        assert_eq!(tall.rgba.len(), 16_384 * 4);
        assert_eq!(tall.rgba[3], 255);

        let mut polls = 0_u32;
        let cancelled =
            super::resize_image_while(&wide, 32, 32, super::ResizeFilter::CatmullRom, || {
                polls += 1;
                polls >= 2
            })
            .expect("cancel result");
        assert!(cancelled.is_none());
    }

    #[test]
    fn resize_image_conserves_physical_luminance_on_checkerboard() {
        // 2x2 black/white checkerboard downsampled to 1x1 averages 0.5 linear light (~188 sRGB),
        // preventing the gamma darkening error (~128) of naive gamma-space averaging.
        let bw = DecodedImage {
            rgba: vec![
                0, 0, 0, 255, 255, 255, 255, 255, //
                255, 255, 255, 255, 0, 0, 0, 255,
            ],
            width: 2,
            height: 2,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        let out_bw = super::resize_image(&bw, 1, 1, super::ResizeFilter::Triangle).unwrap();
        assert!(
            (187..=189).contains(&out_bw.rgba[0]),
            "got {:?}",
            out_bw.rgba
        );

        // Red + Green 50/50 mix yields bright yellow [~188, ~188, 0], not muddy olive [128, 128, 0].
        let rg = DecodedImage {
            rgba: vec![
                255, 0, 0, 255, 0, 255, 0, 255, //
                0, 255, 0, 255, 255, 0, 0, 255,
            ],
            width: 2,
            height: 2,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        let out_rg = super::resize_image(&rg, 1, 1, super::ResizeFilter::Triangle).unwrap();
        assert!((187..=189).contains(&out_rg.rgba[0]));
        assert!((187..=189).contains(&out_rg.rgba[1]));
        assert_eq!(out_rg.rgba[2], 0);
    }

    #[test]
    fn resize_image_preserves_constant_srgb_colors_across_filters() {
        for pixel in [[1_u8, 2, 3, 255], [42, 137, 211, 255], [188, 188, 188, 255]] {
            let mut rgba = Vec::with_capacity(8 * 8 * 4);
            for _ in 0..(8 * 8) {
                rgba.extend_from_slice(&pixel);
            }
            let src = DecodedImage {
                rgba,
                width: 8,
                height: 8,
                color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
                working_color: WorkingColorEncoding::SRGB_RGBA8,
                decode_proof: None,
            };
            for filter in super::ResizeFilter::ALL {
                let out = super::resize_image(&src, 5, 5, filter).unwrap();
                for actual in out.rgba.as_chunks::<4>().0 {
                    assert_eq!(*actual, pixel, "filter {filter:?} drifted constant pixel");
                }
            }
        }
    }

    #[test]
    fn straighten_and_crop_preserves_solid_color_and_cancels_cleanly() {
        let pixel = [64_u8, 137, 211, 255];
        let src = DecodedImage {
            rgba: pixel.repeat(32 * 24),
            width: 32,
            height: 24,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        let rect = super::Rect {
            x: 6,
            y: 4,
            width: 20,
            height: 16,
        };
        let cancel = AtomicBool::new(false);
        // Zero angle matches plain crop exactly.
        let flat = super::straighten_and_crop_cancellable(&src, rect, 0.02, &cancel)
            .unwrap()
            .unwrap();
        assert_eq!((flat.width, flat.height), (20, 16));
        assert!(flat.rgba.as_chunks::<4>().0.iter().all(|px| *px == pixel));

        // 12.5 deg rotation preserves exact linear-light solid color inside inscribed box.
        let tilted = super::straighten_and_crop_cancellable(&src, rect, 12.5, &cancel)
            .unwrap()
            .unwrap();
        assert_eq!((tilted.width, tilted.height), (20, 16));
        assert!(tilted.rgba.as_chunks::<4>().0.iter().all(|px| *px == pixel));

        cancel.store(true, std::sync::atomic::Ordering::Release);
        assert!(
            super::straighten_and_crop_cancellable(&src, rect, 12.5, &cancel)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn decode_clipboard_rgba_validates_bounds_and_preserves_pixels() {
        assert_eq!(
            super::decode_clipboard_rgba(0, 4, vec![]).err(),
            Some(super::ClipboardPasteError::Empty)
        );
        assert_eq!(
            super::decode_clipboard_rgba(4, 0, vec![]).err(),
            Some(super::ClipboardPasteError::Empty)
        );
        assert_eq!(
            super::decode_clipboard_rgba(20_000, 2_000, vec![]).err(),
            Some(super::ClipboardPasteError::TooLarge)
        );
        assert_eq!(
            super::decode_clipboard_rgba(70_000, 1, vec![]).err(),
            Some(super::ClipboardPasteError::TooLarge)
        );
        assert_eq!(
            super::decode_clipboard_rgba(2, 2, vec![1, 2, 3]).err(),
            Some(super::ClipboardPasteError::InvalidPixels)
        );
        let decoded =
            super::decode_clipboard_rgba(2, 1, vec![10, 20, 30, 255, 40, 50, 60, 255]).unwrap();
        assert_eq!((decoded.width, decoded.height), (2, 1));
        assert_eq!(decoded.rgba, vec![10, 20, 30, 255, 40, 50, 60, 255]);
    }

    #[test]
    fn resize_image_rejects_zero_dimension_sources_without_panicking() {
        for (width, height) in [(0, 10), (10, 0)] {
            let src = DecodedImage {
                rgba: Vec::new(),
                width,
                height,
                color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
                working_color: WorkingColorEncoding::SRGB_RGBA8,
                decode_proof: None,
            };
            for filter in [super::ResizeFilter::Lanczos3, super::ResizeFilter::Nearest] {
                let Err(err) = super::resize_image(&src, 4, 4, filter) else {
                    panic!("zero-dimension source must fail");
                };
                assert!(matches!(err, super::Error::Encode(_)));
            }
        }
    }

    #[test]
    fn normalize_export_metadata_replaces_dcf_adobe_rgb_and_keeps_gps_ref() {
        let mut metadata = Metadata::new();
        metadata.set_tag(ExifTag::ColorSpace(vec![0xFFFF]));
        metadata.set_tag(ExifTag::UnknownSTRING(
            "R03".to_owned(),
            0x0001,
            super::ExifTagGroup::INTEROP,
        ));
        metadata.set_tag(ExifTag::GPSLatitudeRef("N".to_owned()));

        super::normalize_export_metadata(&mut metadata, 16, 12);

        let endian = metadata.get_endian();
        assert_eq!(
            metadata
                .get_tag_by_hex(0xA001, Some(super::ExifTagGroup::EXIF))
                .next()
                .map(|tag| tag.value_as_u8_vec(&endian)),
            Some(ExifTag::ColorSpace(vec![1]).value_as_u8_vec(&endian))
        );
        assert!(
            metadata
                .get_tag_by_hex(0x0001, Some(super::ExifTagGroup::INTEROP))
                .next()
                .is_none()
        );
        assert!(
            metadata
                .get_tag_by_hex(0x0001, Some(super::ExifTagGroup::GPS))
                .next()
                .is_some()
        );
    }

    #[test]
    fn save_with_no_source_path_allows_clipboard_filename_destination() {
        let ws = TempWorkspace::new("edit_clipboard_name").unwrap();
        let destination_path = ws.path().join("clipboard.png");
        let destination = prepare_save_destination(&destination_path).unwrap();

        let disposition = save_with_accepted_source(
            &solid_rgba(4, 3),
            &destination,
            None,
            None,
            SaveOptions::strip(),
        )
        .unwrap();

        assert_eq!(disposition, MetadataDisposition::Stripped);
        assert!(destination_path.exists());
    }
}
