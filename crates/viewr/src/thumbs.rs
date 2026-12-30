//! Bounded background thumbnail ownership for the filmstrip.
//!
//! The event loop owns every active job and is the sole authority for source
//! paths, playlist generations, and texture publication. Workers return only a
//! validated pixel payload or a path-free failure category.

use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::job::{JobPoll, OneShotJob, try_schedule_one_shot};

/// Target edge length for filmstrip thumbnails (pixels).
pub const THUMB_EDGE: u32 = 72;

/// The filmstrip exposes at most nine cells around the current image.
pub(crate) const MAX_ACTIVE_THUMBNAILS: usize = 9;

/// A stable, path-free reason why a thumbnail could not be prepared.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ThumbnailFailure {
    Decode,
    UnsupportedWorkingEncoding,
    EmptyImage,
    InvalidRgbaBuffer,
    InvalidOutput,
    WorkerPanicked,
    WorkerDisconnected,
}

impl ThumbnailFailure {
    /// Stable diagnostic text that cannot disclose a source path.
    pub(crate) const fn diagnostic_name(self) -> &'static str {
        match self {
            Self::Decode => "decode failed",
            Self::UnsupportedWorkingEncoding => "unsupported working encoding",
            Self::EmptyImage => "empty image",
            Self::InvalidRgbaBuffer => "invalid decoded RGBA buffer",
            Self::InvalidOutput => "invalid thumbnail output",
            Self::WorkerPanicked => "worker panicked",
            Self::WorkerDisconnected => "worker disconnected",
        }
    }
}

/// Validated RGBA8 thumbnail ready for egui upload.
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct ThumbRgba {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl ThumbRgba {
    fn new(
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        working_color: crate::color::WorkingColorEncoding,
    ) -> Result<Self, ThumbnailFailure> {
        let expected_len = usize::try_from(width)
            .ok()
            .and_then(|width| {
                usize::try_from(height)
                    .ok()
                    .and_then(|height| width.checked_mul(height))
            })
            .and_then(|pixels| pixels.checked_mul(4));
        if width == 0
            || height == 0
            || width > THUMB_EDGE
            || height > THUMB_EDGE
            || working_color != crate::color::WorkingColorEncoding::SRGB_RGBA8
            || expected_len != Some(rgba.len())
        {
            return Err(ThumbnailFailure::InvalidOutput);
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    /// Pixel dimensions in the shape expected by egui.
    pub(crate) fn dimensions(&self) -> [usize; 2] {
        [self.width as usize, self.height as usize]
    }

    /// Borrow the tightly packed, unmultiplied RGBA8 rows.
    pub(crate) fn rgba(&self) -> &[u8] {
        &self.rgba
    }
}

#[derive(Debug)]
struct ThumbnailJobContext {
    path: PathBuf,
    generation: u64,
    cancellation: Arc<AtomicU64>,
}

type ThumbnailResult = Result<ThumbRgba, ThumbnailFailure>;
type ThumbnailWorkerResult = Result<Option<ThumbRgba>, ThumbnailFailure>;

/// A current completion whose path came from event-loop-owned job context.
#[derive(Debug)]
pub(crate) enum ThumbnailCompletion {
    Ready { path: PathBuf, thumbnail: ThumbRgba },
    Failed { failure: ThumbnailFailure },
}

/// Results of one non-blocking pass over the active thumbnail jobs.
pub(crate) struct ThumbnailPoll {
    /// Current, visible completions that may affect presentation state.
    pub(crate) completions: Vec<ThumbnailCompletion>,
    /// Whether any active owner reached a terminal state, including stale work.
    pub(crate) made_progress: bool,
}

type BackgroundDecodeHook = Arc<dyn Fn() + Send + Sync>;

/// Event-loop-owned thumbnail generation, active jobs, and terminal failures.
#[derive(Default)]
pub(crate) struct ThumbnailSchedule {
    generation: u64,
    active: HashMap<PathBuf, OneShotJob<ThumbnailJobContext, ThumbnailWorkerResult>>,
    terminal_failures: HashSet<PathBuf>,
    on_background_decode_start: Option<BackgroundDecodeHook>,
}

impl ThumbnailSchedule {
    /// Attach an explicit qualification/test hook invoked after a thumbnail
    /// worker acquires its background decode permit.
    pub(crate) fn set_background_decode_hook(&mut self, hook: Option<BackgroundDecodeHook>) {
        self.on_background_decode_start = hook;
    }

    /// Invalidate results from the current playlist or disk snapshot and signal
    /// cooperative cancellation to every queued or in-flight thumbnail worker.
    ///
    /// Existing owners remain until workers finish so their terminal transition
    /// can wake the event loop and free shared decode capacity deterministically.
    pub(crate) fn reset(&mut self) {
        for job in self.active.values() {
            job.context().cancellation.store(1, Ordering::Release);
        }
        self.generation = self.generation.wrapping_add(1);
        self.terminal_failures.clear();
    }

    /// Forget failure suppression after a path leaves the visible window.
    pub(crate) fn retain_visible_failures(&mut self, visible: &HashSet<PathBuf>) {
        self.terminal_failures.retain(|path| visible.contains(path));
    }

    /// Cooperatively cancel queued or in-flight thumbnails that have scrolled
    /// outside the currently visible filmstrip window.
    pub(crate) fn cancel_off_window(&mut self, visible: &HashSet<PathBuf>) {
        for (path, job) in &self.active {
            if job.context().generation == self.generation && !visible.contains(path) {
                job.context().cancellation.store(1, Ordering::Release);
            }
        }
    }

    /// Schedule one eligible path through a caller-supplied bounded executor.
    ///
    /// Saturation is non-terminal: the path remains eligible after another
    /// worker completion wakes the event loop. The worker always emits a wake,
    /// even when its owner has become stale, because queue capacity changed.
    pub(crate) fn request<N, S>(&mut self, path: PathBuf, notify: N, schedule: S) -> bool
    where
        N: FnOnce() + Send + 'static,
        S: FnOnce(Box<dyn FnOnce() + Send>) -> bool,
    {
        let hook = self.on_background_decode_start.clone();
        self.request_cancellable_with(path, notify, schedule, move |path, cancellation| {
            generate_thumb_with_hook(path, cancellation, hook.as_deref())
        })
    }

    /// Schedule a thumbnail bound to the regular object observed by folder scanning.
    pub(crate) fn request_scanned<N, S>(
        &mut self,
        path: PathBuf,
        provenance: crate::fs::ScanProvenance,
        notify: N,
        schedule: S,
    ) -> bool
    where
        N: FnOnce() + Send + 'static,
        S: FnOnce(Box<dyn FnOnce() + Send>) -> bool,
    {
        let hook = self.on_background_decode_start.clone();
        self.request_cancellable_with(path, notify, schedule, move |path, cancellation| {
            generate_scanned_thumb_with_hook(path, provenance, cancellation, hook.as_deref())
        })
    }

    #[cfg(test)]
    fn request_with<N, S, W>(&mut self, path: PathBuf, notify: N, schedule: S, worker: W) -> bool
    where
        N: FnOnce() + Send + 'static,
        S: FnOnce(Box<dyn FnOnce() + Send>) -> bool,
        W: FnOnce(&Path) -> ThumbnailResult + Send + 'static,
    {
        self.request_cancellable_with(path, notify, schedule, move |path, _| {
            worker(path).map(Some)
        })
    }

    fn request_cancellable_with<N, S, W>(
        &mut self,
        path: PathBuf,
        notify: N,
        schedule: S,
        worker: W,
    ) -> bool
    where
        N: FnOnce() + Send + 'static,
        S: FnOnce(Box<dyn FnOnce() + Send>) -> bool,
        W: FnOnce(&Path, &AtomicU64) -> ThumbnailWorkerResult + Send + 'static,
    {
        if self.active.len() >= MAX_ACTIVE_THUMBNAILS
            || self.active.contains_key(&path)
            || self.terminal_failures.contains(&path)
        {
            return false;
        }

        let cancellation = Arc::new(AtomicU64::new(0));
        let context = ThumbnailJobContext {
            path: path.clone(),
            generation: self.generation,
            cancellation: Arc::clone(&cancellation),
        };
        let worker_path = path.clone();
        let owner_path = path;
        try_schedule_one_shot(
            context,
            notify,
            schedule,
            move || {
                catch_unwind(AssertUnwindSafe(|| worker(&worker_path, &cancellation)))
                    .unwrap_or(Err(ThumbnailFailure::WorkerPanicked))
            },
            |owner| {
                let replaced = self.active.insert(owner_path, owner);
                debug_assert!(replaced.is_none(), "eligible thumbnail path must be unique");
            },
        )
    }

    /// Poll every active owner once and return only current visible results.
    pub(crate) fn poll(&mut self, visible: &HashSet<PathBuf>) -> ThumbnailPoll {
        let mut terminal = Vec::new();
        for (path, job) in &self.active {
            match job.poll() {
                JobPoll::Pending => {}
                JobPoll::Ready(result) => terminal.push((path.clone(), Some(result))),
                JobPoll::Disconnected => terminal.push((path.clone(), None)),
            }
        }

        let made_progress = !terminal.is_empty();
        let mut completions = Vec::with_capacity(terminal.len());
        for (key, result) in terminal {
            let owner = self
                .active
                .remove(&key)
                .expect("polled thumbnail owner remains active until collection");
            let context = owner.into_context();
            if context.generation != self.generation || !visible.contains(&context.path) {
                continue;
            }
            match result {
                Some(Ok(Some(thumbnail))) => completions.push(ThumbnailCompletion::Ready {
                    path: context.path,
                    thumbnail,
                }),
                Some(Ok(None)) => {}
                Some(Err(failure)) => {
                    self.terminal_failures.insert(context.path.clone());
                    completions.push(ThumbnailCompletion::Failed { failure });
                }
                None => {
                    self.terminal_failures.insert(context.path.clone());
                    completions.push(ThumbnailCompletion::Failed {
                        failure: ThumbnailFailure::WorkerDisconnected,
                    });
                }
            }
        }
        ThumbnailPoll {
            completions,
            made_progress,
        }
    }

    /// Number of event-loop-owned jobs, including stale jobs awaiting cleanup.
    pub(crate) fn in_flight_len(&self) -> usize {
        self.active.len()
    }

    /// Whether every scheduled owner has reached a terminal state.
    pub(crate) fn is_idle(&self) -> bool {
        self.active.is_empty()
    }

    /// Whether the visible path has a stable placeholder for this generation.
    pub(crate) fn has_terminal_failure(&self, path: &Path) -> bool {
        self.terminal_failures.contains(path)
    }
}

/// Decode `path` and downscale to fit inside a [`THUMB_EDGE`] box.
#[cfg(test)]
pub(crate) fn generate_thumb(path: &Path) -> ThumbnailResult {
    let never = AtomicU64::new(0);
    generate_thumb_with_hook(path, &never, None)?.ok_or(ThumbnailFailure::Decode)
}

/// Full decode control for the filmstrip benchmark. Keep the worker's
/// cancellation and final resize identical to the hinted path.
#[cfg(test)]
pub(crate) fn full_decode_thumb(path: &Path) -> ThumbnailResult {
    let never = AtomicU64::new(0);
    let loaded = crate::decode::DecodedImage::load_background_if_current(path, &never, 0)
        .map_err(|_| ThumbnailFailure::Decode)?;
    finish_decoded_thumb(loaded, &never)?.ok_or(ThumbnailFailure::Decode)
}

fn generate_thumb_with_hook(
    path: &Path,
    cancellation: &AtomicU64,
    on_permit_acquired: Option<&(dyn Fn() + Send + Sync)>,
) -> ThumbnailWorkerResult {
    // Keep at least a 2x downscale margin for the 72 px filmstrip box.
    let scale_hint = crate::decode::JpegScaleHint::for_min_long_edge(THUMB_EDGE * 2);
    let hook = on_permit_acquired.unwrap_or(&|| {});
    let loaded = crate::decode::DecodedImage::load_background_scaled_if_current_with_hook(
        path,
        scale_hint,
        cancellation,
        0,
        hook,
    )
    .map_err(|_| ThumbnailFailure::Decode)?;
    finish_decoded_thumb(loaded, cancellation)
}

fn generate_scanned_thumb_with_hook(
    path: &Path,
    provenance: crate::fs::ScanProvenance,
    cancellation: &AtomicU64,
    on_permit_acquired: Option<&(dyn Fn() + Send + Sync)>,
) -> ThumbnailWorkerResult {
    // Keep at least a 2x downscale margin for the 72 px filmstrip box.
    let scale_hint = crate::decode::JpegScaleHint::for_min_long_edge(THUMB_EDGE * 2);
    let hook = on_permit_acquired.unwrap_or(&|| {});
    let loaded = crate::decode::DecodedImage::load_scanned_background_scaled_if_current_with_hook(
        path,
        provenance,
        scale_hint,
        cancellation,
        0,
        hook,
    )
    .map_err(|_| ThumbnailFailure::Decode)?;
    finish_decoded_thumb(loaded, cancellation)
}

fn finish_decoded_thumb(
    loaded: Option<crate::decode::LoadedImage>,
    cancellation: &AtomicU64,
) -> ThumbnailWorkerResult {
    let Some(loaded) = loaded else {
        return Ok(None);
    };
    if cancellation.load(Ordering::Acquire) != 0 {
        return Ok(None);
    }
    let decoded = Arc::try_unwrap(loaded.image).map_err(|_| ThumbnailFailure::InvalidRgbaBuffer)?;
    resize_decoded(decoded).map(Some)
}

fn resize_decoded(decoded: crate::decode::DecodedImage) -> ThumbnailResult {
    if decoded.working_color != crate::color::WorkingColorEncoding::SRGB_RGBA8 {
        return Err(ThumbnailFailure::UnsupportedWorkingEncoding);
    }
    if decoded.width == 0 || decoded.height == 0 {
        return Err(ThumbnailFailure::EmptyImage);
    }
    let expected = u64::from(decoded.width) * u64::from(decoded.height) * 4;
    if u64::try_from(decoded.rgba.len()).ok() != Some(expected) {
        return Err(ThumbnailFailure::InvalidRgbaBuffer);
    }
    let (width, height) = fit_size(decoded.width, decoded.height, THUMB_EDGE);
    let factor = box_reduction_factor(decoded.width, decoded.height, width, height);
    let (reduced_width, reduced_height, reduced) =
        box_reduce(decoded.rgba, decoded.width, decoded.height, factor);
    let rgba = if reduced_width == width && reduced_height == height {
        reduced
    } else if crate::image_info::rgba_has_transparency(&reduced) {
        resize_premultiplied_straight(reduced, reduced_width, reduced_height, width, height)?
    } else {
        let img = image::RgbaImage::from_raw(reduced_width, reduced_height, reduced)
            .ok_or(ThumbnailFailure::InvalidRgbaBuffer)?;
        image::imageops::resize(&img, width, height, image::imageops::FilterType::Triangle)
            .into_raw()
    };
    ThumbRgba::new(width, height, rgba, decoded.working_color)
}

/// Triangle-resize straight RGBA by filtering premultiplied encoded bytes.
///
/// `image::imageops::resize` averages channels independently and assumes alpha
/// is already premultiplied. Opaque bytes are an identity under this round
/// trip, so callers skip it when every alpha is 255 and keep those thumbnails
/// identical to a direct resize. The returned buffer is straight again.
fn resize_premultiplied_straight(
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    target_width: u32,
    target_height: u32,
) -> Result<Vec<u8>, ThumbnailFailure> {
    let premul = premultiply_encoded_rgba(rgba);
    let img = image::RgbaImage::from_raw(width, height, premul)
        .ok_or(ThumbnailFailure::InvalidRgbaBuffer)?;
    let resized = image::imageops::resize(
        &img,
        target_width,
        target_height,
        image::imageops::FilterType::Triangle,
    );
    Ok(unpremultiply_encoded_rgba(resized.into_raw()))
}

fn premultiply_encoded_rgba(mut rgba: Vec<u8>) -> Vec<u8> {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel[..3] {
            let value = (u32::from(*channel) * alpha + 127) / 255;
            *channel = u8::try_from(value).unwrap_or(u8::MAX);
        }
    }
    rgba
}

fn unpremultiply_encoded_rgba(mut rgba: Vec<u8>) -> Vec<u8> {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha == 0 {
            pixel[0] = 0;
            pixel[1] = 0;
            pixel[2] = 0;
            continue;
        }
        for channel in &mut pixel[..3] {
            let value = (u32::from(*channel) * 255 + alpha / 2) / alpha;
            *channel = u8::try_from(value).unwrap_or(u8::MAX);
        }
    }
    rgba
}

/// Integer block size for the cheap first reduction of a thumbnail source.
///
/// Filtering a full photo straight to a preview costs a third of the preview's
/// work. Averaging whole blocks first leaves at least twice the target size in
/// each direction, so the final filter still has real detail to resample.
#[must_use]
fn box_reduction_factor(width: u32, height: u32, target_width: u32, target_height: u32) -> u32 {
    let horizontal = width / target_width.max(1).saturating_mul(2);
    let vertical = height / target_height.max(1).saturating_mul(2);
    horizontal.min(vertical).max(1)
}

/// Average `factor` by `factor` blocks into straight RGBA. RGB is weighted by
/// alpha, so a fully transparent color does not tint the block. Rows and
/// columns past the last whole block are dropped, at most `factor - 1` source
/// pixels. A factor of one returns the pixels unchanged.
fn box_reduce(rgba: Vec<u8>, width: u32, height: u32, factor: u32) -> (u32, u32, Vec<u8>) {
    if factor <= 1 {
        return (width, height, rgba);
    }
    let Some(area) = u64::from(factor).checked_mul(u64::from(factor)) else {
        return (width, height, rgba);
    };
    // Each pixel contributes at most 255 * 255 to a weighted channel sum.
    if area > u64::MAX / (255 * 255) {
        return (width, height, rgba);
    }
    let out_width = width / factor;
    let out_height = height / factor;
    let stride = width as usize * 4;
    let block = factor as usize;
    let columns = out_width as usize;
    let mut weighted = vec![0_u64; columns * 3];
    let mut alpha_sums = vec![0_u64; columns];
    let mut out = Vec::with_capacity(columns * out_height as usize * 4);
    for out_row in 0..out_height as usize {
        weighted.fill(0);
        alpha_sums.fill(0);
        for row in rgba.chunks_exact(stride).skip(out_row * block).take(block) {
            for ((rgb, alpha_sum), run) in weighted
                .as_chunks_mut::<3>()
                .0
                .iter_mut()
                .zip(alpha_sums.iter_mut())
                .zip(row.chunks_exact(block * 4))
            {
                for pixel in run.as_chunks::<4>().0 {
                    let alpha = u64::from(pixel[3]);
                    rgb[0] += u64::from(pixel[0]) * alpha;
                    rgb[1] += u64::from(pixel[1]) * alpha;
                    rgb[2] += u64::from(pixel[2]) * alpha;
                    *alpha_sum += alpha;
                }
            }
        }
        for (rgb, alpha_sum) in weighted
            .as_chunks::<3>()
            .0
            .iter()
            .zip(alpha_sums.iter().copied())
        {
            let alpha_byte = u8::try_from((alpha_sum + area / 2) / area).unwrap_or(u8::MAX);
            if alpha_sum == 0 || alpha_byte == 0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let half = alpha_sum / 2;
            out.push(u8::try_from((rgb[0] + half) / alpha_sum).unwrap_or(u8::MAX));
            out.push(u8::try_from((rgb[1] + half) / alpha_sum).unwrap_or(u8::MAX));
            out.push(u8::try_from((rgb[2] + half) / alpha_sum).unwrap_or(u8::MAX));
            out.push(alpha_byte);
        }
    }
    (out_width, out_height, out)
}

/// Scale `(w, h)` to fit inside a square of `edge` while preserving aspect ratio.
#[must_use]
pub fn fit_size(w: u32, h: u32, edge: u32) -> (u32, u32) {
    if w == 0 || h == 0 || edge == 0 {
        return (1, 1);
    }
    let wf = f64::from(w);
    let hf = f64::from(h);
    let e = f64::from(edge);
    let scale = (e / wf).min(e / hf).min(1.0);
    let tw = f64_to_px((wf * scale).round().max(1.0));
    let th = f64_to_px((hf * scale).round().max(1.0));
    (tw, th)
}

fn f64_to_px(v: f64) -> u32 {
    let v = v.clamp(1.0, f64::from(u32::MAX));
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        v as u32
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use super::{
        MAX_ACTIVE_THUMBNAILS, THUMB_EDGE, ThumbRgba, ThumbnailCompletion, ThumbnailFailure,
        ThumbnailSchedule, box_reduce, box_reduction_factor, fit_size, generate_thumb,
        resize_decoded,
    };

    fn valid_thumbnail() -> ThumbRgba {
        ThumbRgba::new(
            2,
            2,
            vec![0; 16],
            crate::color::WorkingColorEncoding::SRGB_RGBA8,
        )
        .unwrap()
    }

    fn visible(paths: &[&str]) -> HashSet<PathBuf> {
        paths.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn fit_size_preserves_aspect_and_caps_edge() {
        assert_eq!(fit_size(200, 100, 50), (50, 25));
        assert_eq!(fit_size(100, 200, 50), (25, 50));
        assert_eq!(fit_size(20, 10, 50), (20, 10));
        assert_eq!(fit_size(0, 50, THUMB_EDGE), (1, 1));
    }

    #[test]
    fn generate_thumb_from_png() {
        let ws = crate::ephemeral::TempWorkspace::new("thumb").unwrap();
        let path = ws.path().join("big.png");
        image::RgbImage::from_fn(120, 80, |x, y| {
            image::Rgb([(x % 255) as u8, (y % 255) as u8, 40])
        })
        .save(&path)
        .unwrap();

        let thumb = generate_thumb(&path).expect("thumb");

        assert!(thumb.dimensions()[0] <= THUMB_EDGE as usize);
        assert!(thumb.dimensions()[1] <= THUMB_EDGE as usize);
        assert_eq!(
            thumb.rgba().len(),
            thumb.dimensions()[0] * thumb.dimensions()[1] * 4
        );
    }

    #[test]
    fn thumbnail_rejects_an_unsupported_working_encoding() {
        let decoded = crate::decode::DecodedImage {
            rgba: vec![0; 16],
            width: 2,
            height: 2,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: crate::color::WorkingColorEncoding::DISPLAY_P3_RGBA8,
            decode_proof: None,
        };

        assert_eq!(
            resize_decoded(decoded),
            Err(ThumbnailFailure::UnsupportedWorkingEncoding)
        );
    }

    #[test]
    fn thumbnail_rejects_empty_dimensions_before_resizing() {
        let decoded = crate::decode::DecodedImage {
            rgba: Vec::new(),
            width: 0,
            height: 1,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: crate::color::WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };

        assert_eq!(resize_decoded(decoded), Err(ThumbnailFailure::EmptyImage));
    }

    #[test]
    fn thumbnail_payload_rejects_invalid_shape_bytes_and_encoding() {
        let srgb = crate::color::WorkingColorEncoding::SRGB_RGBA8;
        assert_eq!(
            ThumbRgba::new(0, 1, Vec::new(), srgb),
            Err(ThumbnailFailure::InvalidOutput)
        );
        assert_eq!(
            ThumbRgba::new(
                THUMB_EDGE + 1,
                1,
                vec![0; (THUMB_EDGE as usize + 1) * 4],
                srgb
            ),
            Err(ThumbnailFailure::InvalidOutput)
        );
        assert_eq!(
            ThumbRgba::new(2, 2, vec![0; 15], srgb),
            Err(ThumbnailFailure::InvalidOutput)
        );
        assert_eq!(
            ThumbRgba::new(
                2,
                2,
                vec![0; 16],
                crate::color::WorkingColorEncoding::DISPLAY_P3_RGBA8,
            ),
            Err(ThumbnailFailure::InvalidOutput)
        );
    }

    #[test]
    fn schedule_caps_owners_and_does_not_own_rejected_work() {
        let mut schedule = ThumbnailSchedule::default();
        let queued = Arc::new(Mutex::new(Vec::new()));
        for index in 0..MAX_ACTIVE_THUMBNAILS {
            let queued = Arc::clone(&queued);
            assert!(schedule.request_with(
                PathBuf::from(format!("{index}.png")),
                || {},
                move |task| {
                    queued.lock().unwrap().push(task);
                    true
                },
                |_| Ok(valid_thumbnail()),
            ));
        }
        assert_eq!(schedule.in_flight_len(), MAX_ACTIVE_THUMBNAILS);
        assert!(!schedule.request_with(
            PathBuf::from("overflow.png"),
            || {},
            |_| true,
            |_| Ok(valid_thumbnail()),
        ));

        let rejected_notifications = Arc::new(AtomicUsize::new(0));
        let rejected_notified = Arc::clone(&rejected_notifications);
        let mut rejected = ThumbnailSchedule::default();
        assert!(!rejected.request_with(
            PathBuf::from("retry.png"),
            move || {
                rejected_notified.fetch_add(1, Ordering::AcqRel);
            },
            |task| {
                drop(task);
                false
            },
            |_| Ok(valid_thumbnail()),
        ));
        assert!(rejected.is_idle());
        assert_eq!(rejected_notifications.load(Ordering::Acquire), 0);
    }

    #[test]
    fn old_generation_completion_cannot_publish_for_same_visible_path() {
        let mut schedule = ThumbnailSchedule::default();
        let queued = Arc::new(Mutex::new(Vec::new()));
        let queued_worker = Arc::clone(&queued);
        assert!(schedule.request_with(
            PathBuf::from("same.png"),
            || {},
            move |task| {
                queued_worker.lock().unwrap().push(task);
                true
            },
            |_| Ok(valid_thumbnail()),
        ));
        schedule.reset();
        let task = queued.lock().unwrap().pop().unwrap();
        task();

        let poll = schedule.poll(&visible(&["same.png"]));

        assert!(poll.made_progress);
        assert!(poll.completions.is_empty());
        assert!(schedule.is_idle());
    }

    #[test]
    fn off_window_completion_is_rejected_but_still_reports_progress() {
        let mut schedule = ThumbnailSchedule::default();
        assert!(schedule.request_with(
            PathBuf::from("old.png"),
            || {},
            |task| {
                task();
                true
            },
            |_| Ok(valid_thumbnail()),
        ));

        let poll = schedule.poll(&visible(&["new.png"]));

        assert!(poll.made_progress);
        assert!(poll.completions.is_empty());
    }

    #[test]
    fn failure_is_terminal_only_while_path_remains_visible() {
        let mut schedule = ThumbnailSchedule::default();
        let path = PathBuf::from("broken.png");
        assert!(schedule.request_with(
            path.clone(),
            || {},
            |task| {
                task();
                true
            },
            |_| Err(ThumbnailFailure::Decode),
        ));

        let poll = schedule.poll(&visible(&["broken.png"]));

        assert!(matches!(
            poll.completions.as_slice(),
            [ThumbnailCompletion::Failed {
                failure: ThumbnailFailure::Decode,
            }]
        ));
        assert!(schedule.has_terminal_failure(&path));
        assert!(!schedule.request_with(path.clone(), || {}, |_| true, |_| Ok(valid_thumbnail()),));

        schedule.retain_visible_failures(&HashSet::new());
        assert!(!schedule.has_terminal_failure(&path));
        assert!(schedule.request_with(
            path,
            || {},
            |task| {
                task();
                true
            },
            |_| Ok(valid_thumbnail()),
        ));
    }

    #[test]
    fn generation_reset_clears_terminal_failure_suppression() {
        let mut schedule = ThumbnailSchedule::default();
        let path = PathBuf::from("retry-after-reset.png");
        assert!(schedule.request_with(
            path.clone(),
            || {},
            |task| {
                task();
                true
            },
            |_| Err(ThumbnailFailure::Decode),
        ));
        let failure = schedule.poll(&visible(&["retry-after-reset.png"]));
        assert!(matches!(
            failure.completions.as_slice(),
            [ThumbnailCompletion::Failed {
                failure: ThumbnailFailure::Decode,
            }]
        ));

        schedule.reset();

        assert!(!schedule.has_terminal_failure(&path));
        assert!(schedule.request_with(
            path,
            || {},
            |task| {
                task();
                true
            },
            |_| Ok(valid_thumbnail()),
        ));
    }

    #[test]
    fn dropped_worker_and_panicking_worker_are_observable_terminal_failures() {
        let notifications = Arc::new(AtomicUsize::new(0));
        let notified = Arc::clone(&notifications);
        let mut schedule = ThumbnailSchedule::default();
        assert!(schedule.request_with(
            PathBuf::from("panic.png"),
            move || {
                notified.fetch_add(1, Ordering::AcqRel);
            },
            |task| {
                task();
                true
            },
            |_| panic!("thumbnail test panic"),
        ));
        let panic_poll = schedule.poll(&visible(&["panic.png"]));
        assert!(matches!(
            panic_poll.completions.as_slice(),
            [ThumbnailCompletion::Failed {
                failure: ThumbnailFailure::WorkerPanicked,
            }]
        ));
        assert_eq!(notifications.load(Ordering::Acquire), 1);

        let disconnected_notifications = Arc::new(AtomicUsize::new(0));
        let disconnected_notified = Arc::clone(&disconnected_notifications);
        assert!(schedule.request_with(
            PathBuf::from("dropped.png"),
            move || {
                disconnected_notified.fetch_add(1, Ordering::AcqRel);
            },
            |task| {
                drop(task);
                true
            },
            |_| Ok(valid_thumbnail()),
        ));
        let disconnected = schedule.poll(&visible(&["dropped.png"]));
        assert!(matches!(
            disconnected.completions.as_slice(),
            [ThumbnailCompletion::Failed {
                failure: ThumbnailFailure::WorkerDisconnected,
            }]
        ));
        assert_eq!(disconnected_notifications.load(Ordering::Acquire), 1);
    }

    #[test]
    fn completion_path_comes_from_owner_context() {
        let mut schedule = ThumbnailSchedule::default();
        let path = PathBuf::from("authoritative.png");
        assert!(schedule.request_with(
            path.clone(),
            || {},
            |task| {
                task();
                true
            },
            |_| Ok(valid_thumbnail()),
        ));

        let poll = schedule.poll(&visible(&["authoritative.png"]));

        assert!(matches!(
            poll.completions.as_slice(),
            [ThumbnailCompletion::Ready {
                path: completed_path,
                ..
            }] if completed_path == &path
        ));
    }

    #[test]
    fn block_reduction_averages_whole_blocks_and_drops_only_the_remainder() {
        // 5 x 3 source, factor 2: two output columns, one output row. The fifth
        // column and third row are the dropped remainder.
        let mut rgba = Vec::new();
        for row in 0..3_u8 {
            for column in 0..5_u8 {
                rgba.extend([column * 10, row * 20, 255, 128 + column]);
            }
        }
        let (width, height, out) = box_reduce(rgba.clone(), 5, 3, 2);
        assert_eq!((width, height), (2, 1));
        // Block one averages columns 0 and 1 of rows 0 and 1.
        assert_eq!(&out[..4], &[5, 10, 255, 129]);
        // Block two averages columns 2 and 3; alpha 130.5 rounds up to 131.
        assert_eq!(&out[4..], &[25, 10, 255, 131]);

        let (width, height, same) = box_reduce(rgba.clone(), 5, 3, 1);
        assert_eq!((width, height, same), (5, 3, rgba));

        let uniform = [7_u8, 70, 170, 200].repeat(12 * 9);
        let (_, _, reduced) = box_reduce(uniform, 12, 9, 3);
        assert!(
            reduced
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [7, 70, 170, 200])
        );
    }

    #[test]
    fn block_reduction_keeps_at_least_twice_the_preview_size() {
        let (target_width, target_height) = fit_size(4000, 3000, THUMB_EDGE);
        let factor = box_reduction_factor(4000, 3000, target_width, target_height);
        assert!(factor > 1, "a camera photo is reduced before filtering");
        assert!(4000 / factor >= target_width * 2);
        assert!(3000 / factor >= target_height * 2);
        assert_eq!(
            box_reduction_factor(100, 80, 72, 58),
            1,
            "small sources are filtered directly"
        );
        assert_eq!(
            box_reduction_factor(10_000, 10, 72, 1),
            5,
            "the narrow side bounds the factor"
        );
    }

    #[test]
    fn a_reduced_preview_matches_a_direct_resample() {
        let (width, height) = (1600_u32, 1200_u32);
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            for x in 0..width {
                rgba.extend([
                    u8::try_from(x * 255 / width).unwrap(),
                    u8::try_from(y * 255 / height).unwrap(),
                    u8::try_from((x + y) % 256).unwrap_or(0),
                    255,
                ]);
            }
        }
        let source = image::RgbaImage::from_raw(width, height, rgba.clone()).unwrap();
        let (target_width, target_height) = fit_size(width, height, THUMB_EDGE);
        let direct = image::imageops::resize(
            &source,
            target_width,
            target_height,
            image::imageops::FilterType::Triangle,
        );
        let reduced = resize_decoded(crate::decode::DecodedImage {
            rgba,
            width,
            height,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: crate::color::WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        })
        .unwrap();
        assert_eq!(
            (reduced.width, reduced.height),
            (target_width, target_height)
        );
        // Smooth gradients: the two paths agree closely on red and green.
        let worst = reduced
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(direct.as_raw().as_chunks::<4>().0)
            .flat_map(|(a, b)| (0..2).map(move |channel| a[channel].abs_diff(b[channel])))
            .max()
            .unwrap();
        assert!(worst <= 3, "reduced preview drifted by {worst}");
    }

    #[test]
    fn transparent_color_does_not_tint_a_reduced_thumbnail() {
        let fringe = vec![255, 0, 0, 0, 0, 0, 255, 255, 255, 0, 0, 0, 0, 0, 255, 255];
        let (width, height, out) = box_reduce(fringe, 2, 2, 2);
        assert_eq!((width, height), (1, 1));
        assert_eq!(out, vec![0, 0, 255, 128]);

        let kept = vec![255, 0, 0, 0];
        let unchanged = resize_decoded(crate::decode::DecodedImage {
            rgba: kept.clone(),
            width: 1,
            height: 1,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: crate::color::WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        })
        .unwrap();
        assert_eq!(
            unchanged.rgba, kept,
            "a same-size thumb keeps straight bytes"
        );

        let mut wide = Vec::new();
        for _row in 0..2 {
            for column in 0..144_u32 {
                if column < 72 {
                    wide.extend([255, 0, 0, 0]);
                } else {
                    wide.extend([0, 0, 255, 255]);
                }
            }
        }
        let (target_width, target_height) = fit_size(144, 2, THUMB_EDGE);
        let straight_image = image::RgbaImage::from_raw(144, 2, wide.clone()).unwrap();
        let straight = image::imageops::resize(
            &straight_image,
            target_width,
            target_height,
            image::imageops::FilterType::Triangle,
        );
        let filtered = resize_decoded(crate::decode::DecodedImage {
            rgba: wide,
            width: 144,
            height: 2,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: crate::color::WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        })
        .unwrap();
        assert_eq!(
            (filtered.width, filtered.height),
            (target_width, target_height)
        );
        assert!(
            filtered
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[0] == 0),
            "transparent red tinted the thumbnail: {:?}",
            filtered.rgba
        );
        let right = usize::try_from(target_width / 2).unwrap();
        let straight_right_red = straight.as_raw()[right * 4..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[0])
            .max()
            .unwrap_or(0);
        assert!(
            straight_right_red > 0,
            "straight resize did not place red on the opaque side"
        );
    }

    #[test]
    fn reset_and_off_window_cancel_active_thumbnails_without_recording_failures() {
        let mut schedule = ThumbnailSchedule::default();
        let queued = Arc::new(Mutex::new(Vec::new()));
        let seen_cancelled = Arc::new(Mutex::new(Vec::new()));

        for name in ["keep.png", "leave.png"] {
            let queued_worker = Arc::clone(&queued);
            let seen_worker = Arc::clone(&seen_cancelled);
            assert!(schedule.request_cancellable_with(
                PathBuf::from(name),
                || {},
                move |task| {
                    queued_worker.lock().unwrap().push(task);
                    true
                },
                move |path, cancellation| {
                    let cancelled = cancellation.load(std::sync::atomic::Ordering::Acquire) != 0;
                    seen_worker
                        .lock()
                        .unwrap()
                        .push((path.to_path_buf(), cancelled));
                    if cancelled {
                        Ok(None)
                    } else {
                        Ok(Some(valid_thumbnail()))
                    }
                },
            ));
        }

        schedule.cancel_off_window(&visible(&["keep.png"]));
        let tasks: Vec<_> = queued.lock().unwrap().drain(..).collect();
        for task in tasks {
            task();
        }
        let poll = schedule.poll(&visible(&["keep.png"]));
        assert!(poll.made_progress);
        assert_eq!(poll.completions.len(), 1);
        assert!(matches!(
            &poll.completions[0],
            ThumbnailCompletion::Ready { path, .. } if path == std::path::Path::new("keep.png")
        ));
        assert!(!schedule.has_terminal_failure(std::path::Path::new("leave.png")));
        let recorded = seen_cancelled.lock().unwrap().clone();
        assert!(recorded.contains(&(PathBuf::from("keep.png"), false)));
        assert!(recorded.contains(&(PathBuf::from("leave.png"), true)));

        // Reset also signals cancellation to every active job.
        let queued_reset = Arc::clone(&queued);
        let reset_observed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reset_worker = Arc::clone(&reset_observed);
        assert!(schedule.request_cancellable_with(
            PathBuf::from("folder-a.png"),
            || {},
            move |task| {
                queued_reset.lock().unwrap().push(task);
                true
            },
            move |_, cancellation| {
                reset_worker.store(
                    cancellation.load(std::sync::atomic::Ordering::Acquire) != 0,
                    Ordering::Release,
                );
                Ok(None)
            },
        ));
        schedule.reset();
        let task = queued.lock().unwrap().pop().unwrap();
        task();
        assert!(reset_observed.load(Ordering::Acquire));
        let reset_poll = schedule.poll(&visible(&["folder-a.png"]));
        assert!(reset_poll.made_progress);
        assert!(reset_poll.completions.is_empty());
        assert!(!schedule.has_terminal_failure(std::path::Path::new("folder-a.png")));
    }

    #[test]
    fn scanned_thumb_and_post_decode_cancellation_paths_behave_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scanned.png");
        image::RgbImage::from_fn(40, 30, |_, _| image::Rgb([30, 120, 210]))
            .save(&path)
            .unwrap();
        let scanned = crate::fs::scan_image_entries_while(dir.path(), || true).unwrap();
        let provenance = scanned
            .into_iter()
            .find(|entry| entry.path().file_name() == path.file_name())
            .map(|entry| entry.provenance())
            .expect("scanned provenance");

        let never = std::sync::atomic::AtomicU64::new(0);
        let hook_called = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = Arc::clone(&hook_called);
        let hook = move || flag.store(true, Ordering::Release);
        let thumb = super::generate_scanned_thumb_with_hook(&path, provenance, &never, Some(&hook))
            .unwrap()
            .expect("scanned thumbnail");
        assert!(hook_called.load(Ordering::Acquire));
        assert_eq!(thumb.dimensions(), [40, 30]);

        // Cancelling inside the permit hook stops before resizing or returning pixels.
        let cancel = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let cancel_in_hook = Arc::clone(&cancel);
        let cancel_hook = move || cancel_in_hook.store(1, Ordering::Release);
        let cancelled =
            super::generate_scanned_thumb_with_hook(&path, provenance, &cancel, Some(&cancel_hook))
                .unwrap();
        assert!(cancelled.is_none());

        // Post-decode cancellation in finish_decoded_thumb also yields Ok(None).
        let loaded = crate::decode::DecodedImage::load_if_current(&path, &never, 0)
            .unwrap()
            .expect("loaded image");
        let already_cancelled = std::sync::atomic::AtomicU64::new(1);
        assert!(
            super::finish_decoded_thumb(Some(loaded), &already_cancelled)
                .unwrap()
                .is_none()
        );
    }
}
