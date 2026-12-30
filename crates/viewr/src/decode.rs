//! Turning an image file on disk into pixels the GPU can upload.
//!
//! Pure-Rust formats decode in-process (`image`, `jxl-oxide`, `resvg`). Formats
//! that need C-backed decoders (AVIF, HEIC, RAW) are delegated to
//! [`crate::sandbox`]. Decoder-owned source pixels cross one explicit color
//! normalization boundary before becoming a [`DecodedImage`] in the renderer's
//! typed working encoding.

use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::color::WorkingColorEncoding;
use crate::error::Error;

pub(crate) use viewr_protocol::MAX_DECODE_DIMENSION;
const MAX_SVG_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SVG_ELEMENTS: usize = 100_000;
const MAX_SVG_ELEMENT_DEPTH: usize = 128;
const MAX_SVG_ATTRIBUTES: usize = 100_000;
const MAX_SVG_ATTRIBUTE_BYTES: usize = 4 * 1024 * 1024;
const MAX_SVG_GEOMETRY_BYTES: usize = 512 * 1024;
const MAX_SVG_GEOMETRY_TOKENS: usize = 100_000;
const MAX_SVG_RENDER_NODES: usize = 100_000;
const MAX_SVG_PATH_SEGMENTS: usize = 100_000;
const MAX_SVG_SEGMENTS_PER_PATH: usize = 8_192;
const MAX_SVG_SCANLINE_EDGE_WORK: u64 = 4_000_000;
const MAX_SVG_SEGMENT_TILE_WORK: u64 = 400_000;
const MAX_SVG_INTERMEDIATE_BYTES: u64 = 256 * 1024 * 1024;
const SVG_RENDER_WORK_FLOOR_PIXELS: u64 = 16 * 1024 * 1024;
const SVG_RENDER_WORK_MULTIPLIER: u64 = 8;
const MAX_SVG_RENDER_WORK_PIXELS: u64 = 512 * 1024 * 1024;
const SVG_IMAGE_RESOURCE_ERROR: &str =
    "SVG embedded and external image resources are not supported";
const SVG_DOCUMENT_TYPE_ERROR: &str = "SVG document type declarations are not supported";
const SVG_COMPLEX_FEATURE_ERROR: &str = "SVG feature exceeds the supported safety profile";
const SVG_MARKUP_COMPLEXITY_ERROR: &str = "SVG markup exceeds the supported complexity limit";
const SVG_RENDER_BUDGET_ERROR: &str = "SVG render layers exceed the memory safety limit";
const SVG_RENDER_WORK_ERROR: &str = "SVG render work exceeds the supported safety limit";
const MAX_ICC_PROFILE_BYTES: usize = jxl_color::icc::MAX_EMBEDDED_ICC_BYTES as usize;
const MAX_PNG_ICC_CHUNK_BYTES: usize = MAX_ICC_PROFILE_BYTES + 64 * 1024;
// PNG EXIF written as an ImageMagick-compatible raw profile is hex encoded,
// making a bounded 2 MiB TIFF payload slightly larger than 4 MiB. Keep room
// for that interoperable representation while bounding all retained text.
const MAX_PNG_TEXT_BYTES: u64 = 8 * 1024 * 1024;
const MAX_CONTAINER_CHUNKS: usize = 4096;
const MAX_PNG_DATA_CHUNKS: usize = 65_536;
const MAX_JPEG_COMMENT_BYTES: u64 = 2 * 1024 * 1024;
const MAX_JPEG_METADATA_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TEXT_HEADER_BYTES: usize = 64 * 1024;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const JXL_CODESTREAM_SIGNATURE: &[u8] = b"\xff\x0a";
const JXL_CONTAINER_SIGNATURE: &[u8] = b"\0\0\0\x0cJXL \r\n\x87\n";
const MIN_CONCURRENT_FILE_DECODES: usize = 2;
const MAX_CONCURRENT_FILE_DECODES: usize = 6;
const BACKGROUND_DECODE_QUEUE_CAPACITY: usize = 8;
// Larger stream read buffer reduces BufReader syscall churn when reading
// multi-megapixel JPEG, TIFF, PNG, and JXL files sequentially.
const DECODE_READ_BUFFER_BYTES: usize = 64 * 1024;

/// How many files may decode at once on a machine with `logical_cpus` processors.
///
/// The UI and GPU keep one core. The floor is the historical dual-decoder gate.
/// The ceiling bounds peak working RAM: one file may allocate a 64 Mi pixel
/// RGBA image before the neighbor cache evicts it.
#[must_use]
pub(crate) fn max_concurrent_file_decodes_for(logical_cpus: usize) -> usize {
    logical_cpus
        .saturating_sub(1)
        .clamp(MIN_CONCURRENT_FILE_DECODES, MAX_CONCURRENT_FILE_DECODES)
}

#[must_use]
pub(crate) fn max_concurrent_file_decodes() -> usize {
    max_concurrent_file_decodes_for(
        std::thread::available_parallelism()
            .map_or(MIN_CONCURRENT_FILE_DECODES, std::num::NonZeroUsize::get),
    )
}

#[derive(Clone, Copy)]
pub(crate) struct DecodeGeneration<'a> {
    current: Option<&'a AtomicU64>,
    expected: u64,
}

impl DecodeGeneration<'_> {
    pub(crate) const fn unconditional() -> Self {
        Self {
            current: None,
            expected: 0,
        }
    }

    pub(crate) const fn tracked(current: &AtomicU64, expected: u64) -> DecodeGeneration<'_> {
        DecodeGeneration {
            current: Some(current),
            expected,
        }
    }

    pub(crate) fn is_current(self) -> bool {
        self.current
            .is_none_or(|current| current.load(Ordering::Acquire) == self.expected)
    }

    // read_exact and read_to_end retry Interrupted. A stale generation can
    // never become current again, so a decoder must not retry that error.
    // Preserve genuine Interrupted errors from the underlying reader.
    fn ensure_io_current(self) -> io::Result<()> {
        self.ensure_current().map_err(io::Error::other)
    }

    pub(crate) fn ensure_current(self) -> io::Result<()> {
        if self.is_current() {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "image decode request was superseded",
            ))
        }
    }
}

#[derive(Clone, Copy)]
enum SourceOpen {
    Direct,
    Scanned(crate::fs::ScanProvenance),
    RefreshedRegular,
}

/// Reader boundary that turns generation changes into cooperative decoder
/// cancellation. Decoders observe the interruption at their next read or seek;
/// the outer request then discards that expected error instead of surfacing it.
struct GenerationReader<'a, R> {
    inner: R,
    generation: DecodeGeneration<'a>,
}

impl<'a, R> GenerationReader<'a, R> {
    const fn new(inner: R, generation: DecodeGeneration<'a>) -> Self {
        Self { inner, generation }
    }
}

impl<R: Read> Read for GenerationReader<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.generation.ensure_io_current()?;
        let read = self.inner.read(buffer)?;
        self.generation.ensure_io_current()?;
        Ok(read)
    }
}

impl<R: BufRead> BufRead for GenerationReader<'_, R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.generation.ensure_io_current()?;
        let bytes = self.inner.fill_buf()?;
        self.generation.ensure_io_current()?;
        Ok(bytes)
    }

    fn consume(&mut self, amount: usize) {
        self.inner.consume(amount);
    }
}

impl<R: Seek> Seek for GenerationReader<'_, R> {
    fn seek(&mut self, position: io::SeekFrom) -> io::Result<u64> {
        self.generation.ensure_io_current()?;
        let position = self.inner.seek(position)?;
        self.generation.ensure_io_current()?;
        Ok(position)
    }

    // Forward relative skips so a buffered reader can retain its contents
    // while walking JPEG markers. The default seek discards the read-ahead.
    fn seek_relative(&mut self, offset: i64) -> io::Result<()> {
        self.generation.ensure_io_current()?;
        self.inner.seek_relative(offset)?;
        self.generation.ensure_io_current()
    }
}

type DecodeJob = Box<dyn FnOnce() + Send + 'static>;

#[derive(Default)]
struct LatestJobQueue {
    state: std::sync::Mutex<LatestJobQueueState>,
    ready: std::sync::Condvar,
}

#[derive(Default)]
struct LatestJobQueueState {
    job: Option<DecodeJob>,
    closed: bool,
}

impl LatestJobQueue {
    fn replace(&self, job: DecodeJob) -> Result<(), DecodeJob> {
        let replaced = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.closed {
                return Err(job);
            }
            state.job.replace(job)
        };
        drop(replaced);
        self.ready.notify_one();
        Ok(())
    }

    fn take(&self) -> Option<DecodeJob> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            if let Some(job) = state.job.take() {
                return Some(job);
            }
            if state.closed {
                return None;
            }
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    fn close(&self) {
        let pending = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.closed = true;
            state.job.take()
        };
        drop(pending);
        self.ready.notify_all();
    }
}

/// Closes a replace-latest queue once its last worker stops.
///
/// A worker that unwinds must not leave its queue accepting work: the queue
/// would keep taking jobs no thread will ever run, the completion the event
/// loop waits on would never be dropped, and the operation would stay busy
/// forever with nothing to report. Closing makes the next submission fail with
/// a named error instead. The count means a queue served by several workers
/// survives losing one of them, and closes only when the last one is gone.
struct CloseLatestJobQueueOnLastExit {
    queue: std::sync::Arc<LatestJobQueue>,
    live_workers: std::sync::Arc<AtomicUsize>,
}

impl Drop for CloseLatestJobQueueOnLastExit {
    fn drop(&mut self) {
        if self.live_workers.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.queue.close();
        }
    }
}

fn run_guarded_latest_queue(
    queue: std::sync::Arc<LatestJobQueue>,
    live_workers: std::sync::Arc<AtomicUsize>,
) {
    let close_on_exit = CloseLatestJobQueueOnLastExit {
        queue,
        live_workers,
    };
    while let Some(job) = close_on_exit.queue.take() {
        job();
    }
}

struct DecodeExecutor {
    foreground: std::sync::Arc<LatestJobQueue>,
    auxiliary: std::sync::Arc<LatestJobQueue>,
    presentation: std::sync::Arc<LatestJobQueue>,
    background: std::sync::mpsc::SyncSender<DecodeJob>,
    _threads: Vec<std::thread::JoinHandle<()>>,
}

impl DecodeExecutor {
    fn new() -> Result<Self, String> {
        let concurrent = max_concurrent_file_decodes();
        let (background, background_rx) =
            std::sync::mpsc::sync_channel::<DecodeJob>(BACKGROUND_DECODE_QUEUE_CAPACITY);
        let background_rx = std::sync::Arc::new(std::sync::Mutex::new(background_rx));
        let mut threads = Vec::with_capacity(concurrent * 2);
        for index in 0..concurrent {
            let receiver = std::sync::Arc::clone(&background_rx);
            let thread = std::thread::Builder::new()
                .name(format!("viewr-decode-background-{index}"))
                .spawn(move || {
                    loop {
                        let job = receiver
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .recv();
                        let Ok(job) = job else {
                            break;
                        };
                        job();
                    }
                })
                .map_err(|error| format!("failed to start background decoder: {error}"))?;
            threads.push(thread);
        }

        let foreground = std::sync::Arc::new(LatestJobQueue::default());
        let foreground_workers = std::sync::Arc::new(AtomicUsize::new(concurrent));
        for index in 0..concurrent {
            let foreground_rx = std::sync::Arc::clone(&foreground);
            let live_workers = std::sync::Arc::clone(&foreground_workers);
            let thread = std::thread::Builder::new()
                .name(format!("viewr-decode-foreground-{index}"))
                .spawn(move || run_guarded_latest_queue(foreground_rx, live_workers))
                .map_err(|error| format!("failed to start foreground decoder: {error}"))?;
            threads.push(thread);
        }

        let auxiliary = std::sync::Arc::new(LatestJobQueue::default());
        let auxiliary_rx = std::sync::Arc::clone(&auxiliary);
        let auxiliary_workers = std::sync::Arc::new(AtomicUsize::new(1));
        threads.push(
            std::thread::Builder::new()
                .name("viewr-decode-current-details".into())
                .spawn(move || run_guarded_latest_queue(auxiliary_rx, auxiliary_workers))
                .map_err(|error| format!("failed to start current-image decoder: {error}"))?,
        );

        let presentation = std::sync::Arc::new(LatestJobQueue::default());
        let presentation_rx = std::sync::Arc::clone(&presentation);
        let presentation_workers = std::sync::Arc::new(AtomicUsize::new(1));
        threads.push(
            std::thread::Builder::new()
                .name("viewr-image-preview".into())
                .spawn(move || run_guarded_latest_queue(presentation_rx, presentation_workers))
                .map_err(|error| format!("failed to start image preview worker: {error}"))?,
        );

        Ok(Self {
            foreground,
            auxiliary,
            presentation,
            background,
            _threads: threads,
        })
    }
}

fn decode_executor() -> Result<&'static DecodeExecutor, Error> {
    static EXECUTOR: std::sync::OnceLock<Result<DecodeExecutor, String>> =
        std::sync::OnceLock::new();
    EXECUTOR
        .get_or_init(DecodeExecutor::new)
        .as_ref()
        .map_err(|message| Error::Decode(message.clone()))
}

/// Queue a replace-latest foreground decode without creating per-open threads.
pub(crate) fn schedule_foreground_decode(job: impl FnOnce() + Send + 'static) -> Result<(), Error> {
    decode_executor()?
        .foreground
        .replace(Box::new(job))
        .map_err(|_| Error::Decode("foreground image executor stopped unexpectedly".into()))
}

/// Queue replace-latest animation and metadata work for the current image.
/// This queue cannot reject the final selection when speculative work is full.
pub(crate) fn schedule_current_image_details(
    job: impl FnOnce() + Send + 'static,
) -> Result<(), Error> {
    decode_executor()?
        .auxiliary
        .replace(Box::new(job))
        .map_err(|_| Error::Decode("current-image executor stopped unexpectedly".into()))
}

/// Queue replace-latest preview preparation without blocking decode or UI work.
pub(crate) fn schedule_image_preview(job: impl FnOnce() + Send + 'static) -> Result<(), Error> {
    decode_executor()?
        .presentation
        .replace(Box::new(job))
        .map_err(|_| Error::Decode("image preview executor stopped unexpectedly".into()))
}

/// Queue bounded speculative work, returning false when the queue is saturated.
pub(crate) fn schedule_background_decode(job: impl FnOnce() + Send + 'static) -> bool {
    decode_executor()
        .is_ok_and(|executor| try_schedule_background(&executor.background, Box::new(job)))
}

/// Run decode work under the shared background-priority concurrency gate.
pub(crate) fn with_background_decode_permit<T>(work: impl FnOnce() -> T) -> T {
    let _permit = acquire_decode_permit(DecodePriority::Background);
    work()
}

fn try_schedule_background(
    sender: &std::sync::mpsc::SyncSender<DecodeJob>,
    job: DecodeJob,
) -> bool {
    sender.try_send(job).is_ok()
}

#[derive(Default)]
struct DecodeGateState {
    active: usize,
    active_background: usize,
    waiting_foreground: usize,
}

/// Background decode concurrency cap under a shared `limit`, reserving one slot
/// for foreground opens whenever `limit > 1` so selected photos do not queue
/// behind in-flight thumbnails or neighbor prefetches.
#[must_use]
pub(crate) const fn background_decode_limit_for(limit: usize) -> usize {
    if limit > 1 { limit - 1 } else { 1 }
}

struct DecodeGate {
    limit: usize,
    background_limit: usize,
    state: std::sync::Mutex<DecodeGateState>,
    available: std::sync::Condvar,
    peak_active: AtomicUsize,
}

impl DecodeGate {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            background_limit: background_decode_limit_for(limit),
            state: std::sync::Mutex::new(DecodeGateState::default()),
            available: std::sync::Condvar::new(),
            peak_active: AtomicUsize::new(0),
        }
    }
}

struct DecodePermit {
    gate: std::sync::Arc<DecodeGate>,
    priority: DecodePriority,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum DecodePriority {
    Foreground,
    Background,
}

impl Drop for DecodePermit {
    fn drop(&mut self) {
        let mut state = self
            .gate
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.active = state.active.saturating_sub(1);
        if self.priority == DecodePriority::Background {
            state.active_background = state.active_background.saturating_sub(1);
        }
        self.gate.available.notify_all();
    }
}

fn decode_gate() -> &'static std::sync::Arc<DecodeGate> {
    static GATE: std::sync::OnceLock<std::sync::Arc<DecodeGate>> = std::sync::OnceLock::new();
    GATE.get_or_init(|| std::sync::Arc::new(DecodeGate::new(max_concurrent_file_decodes())))
}

/// High-water mark of simultaneously active file decodes since the last reset.
#[must_use]
pub(crate) fn peak_active_file_decodes() -> usize {
    decode_gate().peak_active.load(Ordering::Acquire)
}

/// Reset the active-decode high-water mark to the currently held permit count.
pub(crate) fn reset_peak_active_file_decodes() {
    let gate = decode_gate();
    let active = gate
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .active;
    gate.peak_active.store(active, Ordering::Release);
}

/// Maximum concurrent background file decodes allowed by the current gate.
#[must_use]
pub(crate) fn max_background_file_decodes() -> usize {
    background_decode_limit_for(max_concurrent_file_decodes())
}

fn acquire_decode_permit(priority: DecodePriority) -> DecodePermit {
    acquire_decode_permit_from(std::sync::Arc::clone(decode_gate()), priority)
}

fn acquire_decode_permit_from(
    gate: std::sync::Arc<DecodeGate>,
    priority: DecodePriority,
) -> DecodePermit {
    let mut state = gate
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if priority == DecodePriority::Foreground {
        state.waiting_foreground += 1;
        while state.active >= gate.limit {
            state = gate
                .available
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        state.waiting_foreground = state.waiting_foreground.saturating_sub(1);
    } else {
        while state.active >= gate.limit
            || state.active_background >= gate.background_limit
            || state.waiting_foreground > 0
        {
            state = gate
                .available
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        state.active_background += 1;
    }
    state.active += 1;
    gate.peak_active.fetch_max(state.active, Ordering::AcqRel);
    // When the last waiting foreground decode acquires a permit while spare
    // background capacity still exists, wake parked background waiters that
    // yielded solely for `waiting_foreground > 0`.
    if priority == DecodePriority::Foreground
        && state.waiting_foreground == 0
        && state.active < gate.limit
        && state.active_background < gate.background_limit
    {
        gate.available.notify_all();
    }
    drop(state);
    DecodePermit { gate, priority }
}

/// Decoder-owned RGBA8 pixels that have not entered the working color space.
pub(crate) struct SourceImage {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
}

impl SourceImage {
    pub(crate) fn new(rgba: Vec<u8>, width: u32, height: u32) -> Result<Self, Error> {
        let expected_size = validate_dimensions(width, height)?;
        if rgba.len() != expected_size {
            return Err(Error::Decode(
                "decoder returned an invalid RGBA buffer".into(),
            ));
        }
        Ok(Self {
            rgba,
            width,
            height,
        })
    }

    fn from_dynamic_image(decoded: image::DynamicImage) -> Result<Self, Error> {
        match decoded {
            image::DynamicImage::ImageRgba8(rgba) => {
                let (width, height) = rgba.dimensions();
                Self::new(rgba.into_raw(), width, height)
            }
            image::DynamicImage::ImageRgb8(rgb) => {
                let (width, height) = rgb.dimensions();
                let expected_size = validate_dimensions(width, height)?;
                let raw = rgb.into_raw();
                let (chunks, remainder) = raw.as_chunks::<3>();
                if !remainder.is_empty() || chunks.len().saturating_mul(4) != expected_size {
                    return Err(Error::Decode(
                        "decoder returned an invalid RGB buffer".into(),
                    ));
                }
                let mut out = Vec::new();
                out.try_reserve_exact(expected_size)
                    .map_err(|_| Error::Decode("not enough memory for RGBA conversion".into()))?;
                // Expand in a small scratch block so the inner loop can
                // vectorize without a Vec capacity check on every pixel.
                let mut rgba = [[0u8; 4]; 1024];
                for block in chunks.chunks(rgba.len()) {
                    for (&[r, g, b], pixel) in block.iter().zip(&mut rgba) {
                        *pixel = [r, g, b, 255];
                    }
                    out.extend_from_slice(rgba[..block.len()].as_flattened());
                }
                Self::new(out, width, height)
            }
            image::DynamicImage::ImageLuma8(luma) => {
                let (width, height) = luma.dimensions();
                let expected_size = validate_dimensions(width, height)?;
                let raw = luma.into_raw();
                if raw.len().saturating_mul(4) != expected_size {
                    return Err(Error::Decode(
                        "decoder returned an invalid Luma buffer".into(),
                    ));
                }
                let mut out = Vec::new();
                out.try_reserve_exact(expected_size)
                    .map_err(|_| Error::Decode("not enough memory for RGBA conversion".into()))?;
                for &y in &raw {
                    out.extend_from_slice(&[y, y, y, 255]);
                }
                Self::new(out, width, height)
            }
            other => {
                let width = other.width();
                let height = other.height();
                Self::new(other.into_rgba8().into_raw(), width, height)
            }
        }
    }

    fn into_working(self, color_profile: ColorProfileStatus) -> DecodedImage {
        DecodedImage {
            rgba: self.rgba,
            width: self.width,
            height: self.height,
            color_profile,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        }
    }
}

/// A decoded image in the form the renderer uploads: tightly packed RGBA8 sRGB,
/// eight bits per channel, `width * height * 4` bytes, top row first.
pub struct DecodedImage {
    /// Row-major RGBA8 pixels, no padding.
    pub rgba: Vec<u8>,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// How embedded color metadata was handled before the pixels reached the GPU.
    pub color_profile: ColorProfileStatus,
    /// Complete color-space and storage interpretation for `rgba`.
    pub working_color: WorkingColorEncoding,
    /// Local file-decode measurement. Absent for derived pixels and in-memory
    /// diagnostics. Not persisted and not logged.
    pub decode_proof: Option<DecodeProof>,
}

/// Where one file decode ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeRoute {
    /// Pure-Rust decoder in this process.
    InProcess,
    /// Isolated `viewr-decode` worker.
    SandboxedWorker,
}

/// Measured local file decode for one opened image.
///
/// The clock covers the decoder call after the source handle is open. It does
/// not include a queue wait, and it is not stored as a preference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeProof {
    /// Time spent in the chosen decoder.
    pub duration: Duration,
    /// Whether the sandboxed worker or the in-process decoder produced the pixels.
    pub route: DecodeRoute,
}

/// The same worker-or-process choice `load` uses for a path.
#[must_use]
pub(crate) fn decode_route(path: &Path) -> DecodeRoute {
    if crate::fs::is_worker_format(path) {
        DecodeRoute::SandboxedWorker
    } else {
        DecodeRoute::InProcess
    }
}

/// Round a decode duration to 0.1 ms, half up.
#[must_use]
pub(crate) fn format_decode_milliseconds(duration: Duration) -> String {
    const NANOS_PER_TENTH_MS: u128 = 100_000;
    let tenths = duration.as_nanos().saturating_add(NANOS_PER_TENTH_MS / 2) / NANOS_PER_TENTH_MS;
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// Pixels plus live ownership of the exact source object used to decode them.
pub(crate) struct LoadedImage {
    pub(crate) image: Arc<DecodedImage>,
    pub(crate) source: Arc<crate::fs::ImageSource>,
    /// Whether any pixel in `image` has alpha < 255 (computed off the UI thread).
    pub(crate) has_transparency: bool,
    /// Original full pixel dimensions when decoded at reduced JPEG IDCT scale.
    pub(crate) reduced_from: Option<(u32, u32)>,
}

/// Color-management result attached to decoded pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorProfileStatus {
    /// No usable embedded color profile was present, so standard sRGB is assumed.
    #[default]
    AssumedSrgb,
    /// Embedded metadata explicitly identifies standard sRGB component values.
    TaggedSrgb,
    /// An embedded RGB ICC profile was converted into sRGB.
    ConvertedToSrgb,
    /// Embedded color metadata was present but could not be converted safely.
    EmbeddedProfileFallback,
    /// An isolated decoder could not establish the pixel stream's color space.
    UnknownWorkerProfileFallback,
}

impl ColorProfileStatus {
    /// Short, user-facing description for Image Information.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::AssumedSrgb => "sRGB",
            Self::TaggedSrgb => "Embedded color metadata: sRGB",
            Self::ConvertedToSrgb => "Embedded ICC converted to sRGB",
            Self::EmbeddedProfileFallback => "Embedded color metadata unavailable; sRGB fallback",
            Self::UnknownWorkerProfileFallback => "Worker color space unknown; sRGB fallback",
        }
    }
}

pub(crate) struct ColorNormalizer {
    transform: Option<std::sync::Arc<moxcms::Transform8BitExecutor>>,
    status: ColorProfileStatus,
}

impl ColorNormalizer {
    pub(crate) fn assumed_srgb() -> Self {
        Self::without_transform(ColorProfileStatus::AssumedSrgb)
    }

    pub(crate) fn tagged_srgb() -> Self {
        Self::without_transform(ColorProfileStatus::TaggedSrgb)
    }

    pub(crate) fn unsupported_profile() -> Self {
        Self::without_transform(ColorProfileStatus::EmbeddedProfileFallback)
    }

    pub(crate) fn unknown_worker_profile() -> Self {
        Self::without_transform(ColorProfileStatus::UnknownWorkerProfileFallback)
    }

    fn without_transform(status: ColorProfileStatus) -> Self {
        Self {
            transform: None,
            status,
        }
    }

    pub(crate) fn from_decoder(decoder: &mut impl image::ImageDecoder) -> Self {
        Self::from_decoder_for_format(decoder, false)
    }

    pub(crate) fn from_decoder_for_format(
        decoder: &mut impl image::ImageDecoder,
        is_jpeg: bool,
    ) -> Self {
        match decoder.icc_profile() {
            Ok(Some(profile)) => Self::from_icc_profile(&profile),
            Ok(None) => {
                if is_jpeg
                    && decoder
                        .exif_metadata()
                        .ok()
                        .flatten()
                        .as_deref()
                        .is_some_and(crate::jpeg_strip::exif_is_dcf_adobe_rgb)
                {
                    Self::from_color_profile(&moxcms::ColorProfile::new_adobe_rgb())
                } else {
                    Self::assumed_srgb()
                }
            }
            Err(_) => Self::unsupported_profile(),
        }
    }

    pub(crate) fn from_icc_profile(profile: &[u8]) -> Self {
        if profile.len() > MAX_ICC_PROFILE_BYTES {
            return Self::fallback();
        }
        let Some(source) = crate::color::parse_bounded_icc_profile(profile) else {
            return Self::fallback();
        };
        Self::from_color_profile(&source)
    }

    pub(crate) fn from_color_profile(source: &moxcms::ColorProfile) -> Self {
        if source.color_space != moxcms::DataColorSpace::Rgb {
            return Self::fallback();
        }
        let destination = moxcms::ColorProfile::new_srgb();
        let Ok(transform) = source.create_transform_8bit(
            moxcms::Layout::Rgba,
            &destination,
            moxcms::Layout::Rgba,
            moxcms::TransformOptions::default(),
        ) else {
            return Self::fallback();
        };
        Self {
            transform: Some(transform),
            status: ColorProfileStatus::ConvertedToSrgb,
        }
    }

    fn fallback() -> Self {
        Self::unsupported_profile()
    }

    pub(crate) fn normalize(&self, source: SourceImage) -> Result<DecodedImage, Error> {
        self.normalize_if_current(source, DecodeGeneration::unconditional())
            .map_err(|error| Error::Decode(error.to_string()))
    }

    pub(crate) fn normalize_if_current(
        &self,
        source: SourceImage,
        generation: DecodeGeneration<'_>,
    ) -> io::Result<DecodedImage> {
        self.normalize_with_check(source, || generation.ensure_current())
    }

    pub(crate) fn normalize_while_current(
        &self,
        source: SourceImage,
        is_current: &impl Fn() -> bool,
    ) -> Result<Option<DecodedImage>, Error> {
        match self.normalize_with_check(source, || {
            if is_current() {
                Ok(())
            } else {
                Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "image decode request was superseded",
                ))
            }
        }) {
            Ok(image) => Ok(Some(image)),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(None),
            Err(error) => Err(Error::Decode(error.to_string())),
        }
    }

    fn normalize_with_check(
        &self,
        mut source: SourceImage,
        ensure_current: impl Fn() -> io::Result<()>,
    ) -> io::Result<DecodedImage> {
        ensure_current()?;
        let Some(transform) = self.transform.as_ref() else {
            return Ok(source.into_working(self.status));
        };
        let Some(row_bytes) = usize::try_from(source.width)
            .ok()
            .and_then(|width| width.checked_mul(4))
        else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "source row size exceeds this platform",
            ));
        };
        if row_bytes == 0 || !source.rgba.len().is_multiple_of(row_bytes) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "source pixels do not match their dimensions",
            ));
        }
        let mut converted = Vec::new();
        converted
            .try_reserve_exact(row_bytes)
            .map_err(|_| io::Error::other("not enough memory for one converted image row"))?;
        converted.resize(row_bytes, 0);
        for row in source.rgba.chunks_exact_mut(row_bytes) {
            ensure_current()?;
            transform.transform(row, &mut converted).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "embedded ICC transform failed")
            })?;
            row.copy_from_slice(&converted);
        }
        ensure_current()?;
        Ok(source.into_working(self.status))
    }
}

fn take_decoded_image(loaded: LoadedImage) -> Result<DecodedImage, Error> {
    Arc::try_unwrap(loaded.image)
        .map_err(|_| Error::Decode("decoded image ownership was unexpectedly shared".into()))
}

/// Minimum full-resolution RGBA byte size (32 MiB, ~8.4 MP) before single-photo
/// neighbor prefetch opts into reduced-IDCT display-size JPEG decoding.
pub(crate) const NEIGHBOR_SCALED_MIN_FULL_RGBA_BYTES: u64 = 32 * 1024 * 1024;

/// Desired minimum pixel coverage for reduced-IDCT JPEG decoding.
///
/// Used by thumbnail, collage, and large-sensor neighbor prefetch decodes.
/// Primary startup opens, zoom, the `Z` loupe, Crop, Spot Heal, Resize, Save As,
/// Copy, Print, and Compare always require full resolution.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct JpegScaleHint {
    min_long_edge: u32,
    max_pixels: u64,
    min_source_rgba_bytes: u64,
}

impl JpegScaleHint {
    /// Require at least `min_long_edge` pixels along the scaled long edge.
    #[must_use]
    pub(crate) const fn for_min_long_edge(min_long_edge: u32) -> Self {
        Self {
            min_long_edge,
            max_pixels: u64::MAX,
            min_source_rgba_bytes: 0,
        }
    }

    /// Cover the dimensions retained by `prepare_display_image_for_limits`.
    #[must_use]
    pub(crate) const fn for_display_limits(max_edge: u32, max_pixels: u64) -> Self {
        Self {
            min_long_edge: max_edge,
            max_pixels,
            min_source_rgba_bytes: 0,
        }
    }

    /// Cover the window's physical viewport long edge for large-sensor JPEG
    /// neighbor prefetch so all burst neighbors fit inside the 256 MiB cache.
    #[must_use]
    pub(crate) const fn for_neighbor_viewport(viewport_long_edge: u32) -> Self {
        Self {
            min_long_edge: viewport_long_edge,
            max_pixels: u64::MAX,
            min_source_rgba_bytes: NEIGHBOR_SCALED_MIN_FULL_RGBA_BYTES,
        }
    }
}

/// Select the smallest whole-MCU-safe `n/8` DCT scale covering `hint`.
///
/// Returns `None` when dimensions are not multiples of 16 (avoiding partial-MCU
/// edge artifacts across 4:4:4, 4:2:2, 4:4:0, and 4:2:0 subsampling), when the
/// source already fits inside `hint`, when below `min_source_rgba_bytes`, or
/// when no reduced scale covers `hint`.
#[must_use]
pub(crate) fn choose_jpeg_dct_scale(
    width: u32,
    height: u32,
    hint: JpegScaleHint,
) -> Option<zune_core::options::JpegScale> {
    use zune_core::options::JpegScale;

    if width == 0 || height == 0 || !width.is_multiple_of(16) || !height.is_multiple_of(16) {
        return None;
    }
    let total_pixels = u64::from(width) * u64::from(height);
    if hint.max_pixels == 0 || total_pixels.saturating_mul(4) < hint.min_source_rgba_bytes {
        return None;
    }
    // Match the whole pixels retained by the display path. Rounding a
    // continuous scale up can demand an extra row and force a full decode.
    let (target_w, target_h) = crate::gpu_image::texture_dimensions(
        (width, height),
        hint.min_long_edge.max(1),
        hint.max_pixels,
    );
    if (target_w, target_h) == (width, height) {
        return None;
    }

    for scale in [
        JpegScale::Eighth,
        JpegScale::Quarter,
        JpegScale::ThreeEighths,
        JpegScale::Half,
    ] {
        let num = scale.numerator();
        let den = scale.denominator();
        let sw = (width as usize).saturating_mul(num).div_ceil(den);
        let sh = (height as usize).saturating_mul(num).div_ceil(den);
        if sw >= target_w as usize && sh >= target_h as usize {
            return Some(scale);
        }
    }
    None
}

fn scaled_jpeg_sample_ratio_supported(ratio: zune_jpeg::SampleRatios) -> bool {
    matches!(
        ratio,
        zune_jpeg::SampleRatios::None
            | zune_jpeg::SampleRatios::H
            | zune_jpeg::SampleRatios::V
            | zune_jpeg::SampleRatios::HV
    )
}

fn scaled_jpeg_budget_ok(scaled_width: u32, scaled_height: u32) -> bool {
    // zune-jpeg allocates 6 bytes/pixel for its internal scaled scratch buffer
    // in addition to our 3 bytes/pixel RGB output buffer.
    u64::from(scaled_width)
        .checked_mul(u64::from(scaled_height))
        .and_then(|pixels| pixels.checked_mul(9))
        .is_some_and(|bytes| bytes <= viewr_protocol::MAX_RGBA_BYTES)
}

/// Returns true only for single-scan baseline/extended-sequential JPEGs (SOF0/SOF1
/// with every frame component in the first SOS scan), because zune-jpeg buffers
/// full-resolution `i16` coefficients for progressive and multi-scan frames even
/// on the reduced-IDCT path.
fn jpeg_is_single_scan_baseline(encoded: &[u8]) -> bool {
    if !encoded.starts_with(&[0xFF, 0xD8]) {
        return false;
    }
    let mut pos = 2usize;
    let mut sof_components: Option<u8> = None;
    while pos < encoded.len() {
        if encoded[pos] != 0xFF {
            return false;
        }
        while pos < encoded.len() && encoded[pos] == 0xFF {
            pos += 1;
        }
        let Some(&marker) = encoded.get(pos) else {
            return false;
        };
        pos += 1;
        if marker == 0x00 || marker == 0xD9 {
            return false;
        }
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        let Some(len_bytes) = encoded.get(pos..pos + 2) else {
            return false;
        };
        let seg_len = usize::from(u16::from_be_bytes([len_bytes[0], len_bytes[1]]));
        if seg_len < 2 {
            return false;
        }
        let Some(payload) = encoded.get(pos + 2..pos + seg_len) else {
            return false;
        };
        match marker {
            0xC0 | 0xC1 => {
                if sof_components.is_some() || payload.len() < 6 {
                    return false;
                }
                sof_components = Some(payload[5]);
            }
            0xC2 | 0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return false,
            0xDA => {
                return matches!(
                    (sof_components, payload.first().copied()),
                    (Some(expected), Some(ns)) if expected > 0 && ns == expected
                );
            }
            _ => {}
        }
        pos += seg_len;
    }
    false
}

struct RawScaledJpeg {
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    full_dims: (u32, u32),
    out_cs: zune_core::colorspace::ColorSpace,
    icc: Option<Vec<u8>>,
    dcf_adobe_rgb: bool,
    orientation: image::metadata::Orientation,
}

struct DecodedWithMeta {
    image: DecodedImage,
    reduced_from: Option<(u32, u32)>,
    has_transparency: bool,
}

impl DecodedImage {
    /// Decode the image at `path`, choosing the format by content then extension.
    ///
    /// # Errors
    /// Returns [`Error::Decode`] if the file cannot be read or is not a supported,
    /// well-formed image.
    pub fn load(path: &Path) -> Result<Self, Error> {
        let _permit = acquire_decode_permit(DecodePriority::Foreground);
        Self::load_file(path)
    }

    /// Speculatively decode only while its per-job cancellation generation is current.
    pub(crate) fn load_background_if_current(
        path: &Path,
        current_generation: &AtomicU64,
        generation: u64,
    ) -> Result<Option<LoadedImage>, Error> {
        Self::load_background_if_current_with_hook(path, current_generation, generation, || {})
    }

    /// Speculatively decode only while its per-job cancellation generation is
    /// current, invoking `on_permit_acquired` once the background permit is held.
    pub(crate) fn load_background_if_current_with_hook(
        path: &Path,
        current_generation: &AtomicU64,
        generation: u64,
        on_permit_acquired: impl FnOnce(),
    ) -> Result<Option<LoadedImage>, Error> {
        let tracked = DecodeGeneration::tracked(current_generation, generation);
        if !tracked.is_current() {
            return Ok(None);
        }
        let _permit = acquire_decode_permit(DecodePriority::Background);
        if !tracked.is_current() {
            return Ok(None);
        }
        on_permit_acquired();
        Self::load_file_if_current(path, tracked, SourceOpen::Direct)
    }

    /// Speculatively decode a scan-bound neighbor without following a replaced entry.
    pub(crate) fn load_scanned_background_if_current(
        path: &Path,
        provenance: crate::fs::ScanProvenance,
        current_generation: &AtomicU64,
        generation: u64,
    ) -> Result<Option<LoadedImage>, Error> {
        Self::load_scanned_background_if_current_with_hook(
            path,
            provenance,
            current_generation,
            generation,
            || {},
        )
    }

    /// Speculatively decode a scan-bound neighbor or thumbnail while current,
    /// invoking `on_permit_acquired` once the background permit is held.
    pub(crate) fn load_scanned_background_if_current_with_hook(
        path: &Path,
        provenance: crate::fs::ScanProvenance,
        current_generation: &AtomicU64,
        generation: u64,
        on_permit_acquired: impl FnOnce(),
    ) -> Result<Option<LoadedImage>, Error> {
        let tracked = DecodeGeneration::tracked(current_generation, generation);
        if !tracked.is_current() {
            return Ok(None);
        }
        let _permit = acquire_decode_permit(DecodePriority::Background);
        if !tracked.is_current() {
            return Ok(None);
        }
        on_permit_acquired();
        Self::load_file_if_current(path, tracked, SourceOpen::Scanned(provenance))
    }

    /// Speculatively decode a thumbnail or collage image using reduced-IDCT
    /// JPEG scaling when eligible, falling back seamlessly to full decode.
    pub(crate) fn load_background_scaled_if_current_with_hook(
        path: &Path,
        scale_hint: JpegScaleHint,
        current_generation: &AtomicU64,
        generation: u64,
        on_permit_acquired: impl FnOnce(),
    ) -> Result<Option<LoadedImage>, Error> {
        let tracked = DecodeGeneration::tracked(current_generation, generation);
        if !tracked.is_current() {
            return Ok(None);
        }
        let _permit = acquire_decode_permit(DecodePriority::Background);
        if !tracked.is_current() {
            return Ok(None);
        }
        on_permit_acquired();
        Self::load_file_if_current_scaled(
            path,
            tracked,
            SourceOpen::Direct,
            Some(scale_hint),
            || {},
        )
    }

    /// Speculatively decode a scan-bound thumbnail or collage image using
    /// reduced-IDCT JPEG scaling when eligible.
    pub(crate) fn load_scanned_background_scaled_if_current_with_hook(
        path: &Path,
        provenance: crate::fs::ScanProvenance,
        scale_hint: JpegScaleHint,
        current_generation: &AtomicU64,
        generation: u64,
        on_permit_acquired: impl FnOnce(),
    ) -> Result<Option<LoadedImage>, Error> {
        let tracked = DecodeGeneration::tracked(current_generation, generation);
        if !tracked.is_current() {
            return Ok(None);
        }
        let _permit = acquire_decode_permit(DecodePriority::Background);
        if !tracked.is_current() {
            return Ok(None);
        }
        on_permit_acquired();
        Self::load_file_if_current_scaled(
            path,
            tracked,
            SourceOpen::Scanned(provenance),
            Some(scale_hint),
            || {},
        )
    }

    /// Decode only if `generation` still identifies the latest foreground request.
    pub(crate) fn load_if_current(
        path: &Path,
        current_generation: &AtomicU64,
        generation: u64,
    ) -> Result<Option<LoadedImage>, Error> {
        let tracked = DecodeGeneration::tracked(current_generation, generation);
        if !tracked.is_current() {
            return Ok(None);
        }
        let _permit = acquire_decode_permit(DecodePriority::Foreground);
        Self::load_file_if_current(path, tracked, SourceOpen::Direct)
    }

    /// Decode a scan-bound selection only if its original regular object remains.
    pub(crate) fn load_scanned_if_current(
        path: &Path,
        provenance: crate::fs::ScanProvenance,
        current_generation: &AtomicU64,
        generation: u64,
    ) -> Result<Option<LoadedImage>, Error> {
        let tracked = DecodeGeneration::tracked(current_generation, generation);
        if !tracked.is_current() {
            return Ok(None);
        }
        let _permit = acquire_decode_permit(DecodePriority::Foreground);
        Self::load_file_if_current(path, tracked, SourceOpen::Scanned(provenance))
    }

    /// Explicitly refresh a scan-bound selection from the current regular
    /// pathname object without following a substituted final link.
    pub(crate) fn load_refreshed_regular_if_current(
        path: &Path,
        current_generation: &AtomicU64,
        generation: u64,
    ) -> Result<Option<LoadedImage>, Error> {
        let tracked = DecodeGeneration::tracked(current_generation, generation);
        if !tracked.is_current() {
            return Ok(None);
        }
        let _permit = acquire_decode_permit(DecodePriority::Foreground);
        Self::load_file_if_current(path, tracked, SourceOpen::RefreshedRegular)
    }

    /// Decode only if `generation` still identifies the latest foreground request,
    /// invoking `before_publish` after decoding and before final currency verification.
    #[cfg(test)]
    pub(crate) fn load_if_current_with_before_publish(
        path: &Path,
        current_generation: &AtomicU64,
        generation: u64,
        before_publish: impl FnOnce(),
    ) -> Result<Option<LoadedImage>, Error> {
        let tracked = DecodeGeneration::tracked(current_generation, generation);
        if !tracked.is_current() {
            return Ok(None);
        }
        let _permit = acquire_decode_permit(DecodePriority::Foreground);
        Self::load_file_if_current_with_hook(path, tracked, SourceOpen::Direct, before_publish)
    }

    fn load_file(path: &Path) -> Result<Self, Error> {
        let loaded = Self::load_file_if_current(
            path,
            DecodeGeneration::unconditional(),
            SourceOpen::Direct,
        )?
        .ok_or_else(|| {
            Error::Decode("unconditional image decode stopped before completion".into())
        })?;
        take_decoded_image(loaded)
    }

    fn load_file_if_current(
        path: &Path,
        generation: DecodeGeneration<'_>,
        source_open: SourceOpen,
    ) -> Result<Option<LoadedImage>, Error> {
        Self::load_file_if_current_with_hook(path, generation, source_open, || {})
    }

    fn load_file_if_current_with_hook(
        path: &Path,
        generation: DecodeGeneration<'_>,
        source_open: SourceOpen,
        before_publish: impl FnOnce(),
    ) -> Result<Option<LoadedImage>, Error> {
        Self::load_file_if_current_scaled(path, generation, source_open, None, before_publish)
    }

    fn load_file_if_current_scaled(
        path: &Path,
        generation: DecodeGeneration<'_>,
        source_open: SourceOpen,
        scale_hint: Option<JpegScaleHint>,
        before_publish: impl FnOnce(),
    ) -> Result<Option<LoadedImage>, Error> {
        if !generation.is_current() {
            return Ok(None);
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        let route = decode_route(path);
        let use_ranged_raw = matches!(route, DecodeRoute::SandboxedWorker)
            && crate::fs::is_embedded_preview_candidate(path);

        let opened = if use_ranged_raw {
            match source_open {
                SourceOpen::Direct => {
                    crate::fs::ImageSource::open_preview_while(path, || generation.is_current())
                }
                SourceOpen::Scanned(provenance) => {
                    crate::fs::ImageSource::open_scanned_preview_while(path, provenance, || {
                        generation.is_current()
                    })
                }
                SourceOpen::RefreshedRegular => {
                    crate::fs::ImageSource::open_regular_preview_while(path, || {
                        generation.is_current()
                    })
                }
            }
        } else {
            match source_open {
                SourceOpen::Direct => {
                    crate::fs::ImageSource::open_while(path, || generation.is_current())
                }
                SourceOpen::Scanned(provenance) => {
                    crate::fs::ImageSource::open_scanned_while(path, provenance, || {
                        generation.is_current()
                    })
                }
                SourceOpen::RefreshedRegular => {
                    crate::fs::ImageSource::open_regular_while(path, || generation.is_current())
                }
            }
        };
        if !generation.is_current() {
            return Ok(None);
        }
        let mut source_owned =
            opened.map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;

        let started = Instant::now();
        let result = Self::decode_route_with_meta(
            path,
            &ext,
            route,
            use_ranged_raw,
            &mut source_owned,
            scale_hint,
            generation,
        );
        let duration = started.elapsed();
        let source = Arc::new(source_owned);

        before_publish();
        let DecodedWithMeta {
            mut image,
            reduced_from,
            has_transparency,
        } = match result {
            Ok(decoded) => {
                if !source.version_is_current_while(|| generation.is_current()) {
                    return Ok(None);
                }
                decoded
            }
            Err(error) => {
                if !source.error_source_is_current_while(|| generation.is_current()) {
                    return Ok(None);
                }
                return Err(error);
            }
        };
        image.decode_proof = Some(DecodeProof { duration, route });
        Ok(Some(LoadedImage {
            image: Arc::new(image),
            source,
            has_transparency,
            reduced_from,
        }))
    }

    fn decode_route_with_meta(
        path: &Path,
        ext: &str,
        route: DecodeRoute,
        use_ranged_raw: bool,
        source_owned: &mut crate::fs::ImageSource,
        scale_hint: Option<JpegScaleHint>,
        generation: DecodeGeneration<'_>,
    ) -> Result<DecodedWithMeta, Error> {
        if use_ranged_raw {
            let image =
                crate::sandbox::load_via_worker_ranged_preview(path, source_owned, generation)?;
            return Ok(DecodedWithMeta {
                image,
                reduced_from: None,
                has_transparency: false,
            });
        }
        let file = source_owned
            .clone_for_decode()
            .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
        if matches!(route, DecodeRoute::SandboxedWorker) {
            let image = crate::sandbox::load_via_worker(path, file, generation)?;
            let has_transparency = crate::image_info::rgba_has_transparency(&image.rgba);
            return Ok(DecodedWithMeta {
                image,
                reduced_from: None,
                has_transparency,
            });
        }
        if ext == "jxl" {
            let image = Self::load_jxl(file, generation)?;
            let has_transparency = crate::image_info::rgba_has_transparency(&image.rgba);
            return Ok(DecodedWithMeta {
                image,
                reduced_from: None,
                has_transparency,
            });
        }
        if ext == "svg" {
            let image = Self::load_svg(file, generation)?;
            let has_transparency = crate::image_info::rgba_has_transparency(&image.rgba);
            return Ok(DecodedWithMeta {
                image,
                reduced_from: None,
                has_transparency,
            });
        }
        if ext == "ico" {
            let image = Self::load_ico(file, generation)?;
            let has_transparency = crate::image_info::rgba_has_transparency(&image.rgba);
            return Ok(DecodedWithMeta {
                image,
                reduced_from: None,
                has_transparency,
            });
        }
        if let Some(hint) = scale_hint
            && matches!(ext, "jpg" | "jpeg")
        {
            return Self::load_scaled_jpeg_or_full(path, file, hint, generation);
        }
        let (image, has_transparency) = Self::load_core_image_with_opacity(path, file, generation)?;
        Ok(DecodedWithMeta {
            image,
            reduced_from: None,
            has_transparency,
        })
    }

    fn load_scaled_jpeg_or_full(
        path: &Path,
        file: impl Read + Seek,
        hint: JpegScaleHint,
        generation: DecodeGeneration<'_>,
    ) -> Result<DecodedWithMeta, Error> {
        let mut reader = GenerationReader::new(
            BufReader::with_capacity(DECODE_READ_BUFFER_BYTES, file),
            generation,
        );
        let prefix = reader
            .fill_buf()
            .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
        if !prefix.starts_with(&[0xFF, 0xD8]) {
            // The fallback takes the underlying file, bypassing the buffer.
            reader
                .rewind()
                .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
            let (image, has_transparency) =
                Self::load_core_image_with_opacity(path, reader.inner.into_inner(), generation)?;
            return Ok(DecodedWithMeta {
                image,
                reduced_from: None,
                has_transparency,
            });
        }
        let candidate = enforce_jpeg_metadata_limit(&mut reader)?;
        if !jpeg_stream_has_eoi(&mut reader)? {
            return Err(Error::Decode("the file is damaged or incomplete".into()));
        }
        let stream_len = reader
            .seek(SeekFrom::End(0))
            .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
        let limit = viewr_protocol::MAX_ENCODED_INPUT_BYTES;
        if stream_len > limit {
            return Err(Error::Decode("JPEG input exceeds safety limit".into()));
        }
        // A full decode buffers the JPEG itself. Avoid an extra payload read
        // and allocation when the preflight already rules out scaling.
        if candidate.is_some_and(|(w, h)| choose_jpeg_dct_scale(w, h, hint).is_some()) {
            reader
                .rewind()
                .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
            let mut encoded = Vec::new();
            let expected_len = usize::try_from(stream_len)
                .map_err(|_| Error::Decode("JPEG input exceeds safety limit".into()))?;
            encoded
                .try_reserve_exact(expected_len)
                .map_err(|_| Error::Decode("JPEG input exceeds available memory".into()))?;
            reader
                .by_ref()
                .take(limit.saturating_add(1))
                .read_to_end(&mut encoded)
                .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
            if encoded.len() as u64 > limit {
                return Err(Error::Decode("JPEG input exceeds safety limit".into()));
            }
            generation
                .ensure_current()
                .map_err(|error| Error::Decode(error.to_string()))?;
            if let Some(raw) = Self::try_decode_jpeg_scaled_raw(&encoded, hint, generation)? {
                // Release both the encoded JPEG payload and zune-jpeg's internal
                // scratch buffer before orienting and converting to RGBA8.
                drop(encoded);
                let full_dims = raw.full_dims;
                let image = Self::finish_scaled_jpeg(raw, generation)?;
                return Ok(DecodedWithMeta {
                    image,
                    reduced_from: Some(full_dims),
                    has_transparency: false,
                });
            }
            // Release the speculative buffer before the fallback decoder runs.
        }
        reader
            .rewind()
            .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
        // Bound image-rs's read_to_end even if another process appends bytes.
        // The source witness still rejects changed files before publication.
        let reader =
            image::ImageReader::with_format(reader.take(stream_len), image::ImageFormat::Jpeg);
        let (image, has_transparency) =
            Self::decode_image_reader_with_eoi_checked(reader, generation, true)?;
        Ok(DecodedWithMeta {
            image,
            reduced_from: None,
            has_transparency,
        })
    }

    #[cfg(test)]
    #[allow(
        clippy::type_complexity,
        reason = "internal helper returns decoded image paired with oriented full-resolution dimensions"
    )]
    fn try_decode_jpeg_scaled(
        encoded: &[u8],
        hint: JpegScaleHint,
        generation: DecodeGeneration<'_>,
    ) -> Result<Option<(Self, (u32, u32))>, Error> {
        let Some(raw) = Self::try_decode_jpeg_scaled_raw(encoded, hint, generation)? else {
            return Ok(None);
        };
        let full_dims = raw.full_dims;
        Self::finish_scaled_jpeg(raw, generation).map(|image| Some((image, full_dims)))
    }

    fn try_decode_jpeg_scaled_raw(
        encoded: &[u8],
        hint: JpegScaleHint,
        generation: DecodeGeneration<'_>,
    ) -> Result<Option<RawScaledJpeg>, Error> {
        use zune_core::bytestream::ZCursor;
        use zune_core::colorspace::ColorSpace;

        if !jpeg_is_single_scan_baseline(encoded) {
            return Ok(None);
        }
        let options = zune_core::options::DecoderOptions::default()
            .set_strict_mode(false)
            .set_max_width(MAX_DECODE_DIMENSION as usize)
            .set_max_height(MAX_DECODE_DIMENSION as usize);
        let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(encoded), options);
        decoder
            .decode_headers()
            .map_err(|error| Error::Decode(format!("decode failed: {error}")))?;
        let Some(info) = decoder.info() else {
            return Ok(None);
        };
        if !scaled_jpeg_sample_ratio_supported(info.sample_ratio) {
            return Ok(None);
        }
        let Some((w, h)) = decoder.dimensions() else {
            return Ok(None);
        };
        let (Ok(width), Ok(height)) = (u32::try_from(w), u32::try_from(h)) else {
            return Ok(None);
        };
        validate_dimensions(width, height)?;
        let Some(input_cs) = decoder.input_colorspace() else {
            return Ok(None);
        };
        let out_cs = match input_cs {
            ColorSpace::RGB | ColorSpace::YCbCr => ColorSpace::RGB,
            ColorSpace::Luma => ColorSpace::Luma,
            _ => return Ok(None),
        };
        let Some(scale) = choose_jpeg_dct_scale(width, height, hint) else {
            return Ok(None);
        };
        let icc = decoder.icc_profile();
        let exif_chunk = decoder.exif().cloned();
        let dcf_adobe_rgb = exif_chunk
            .as_deref()
            .is_some_and(crate::jpeg_strip::exif_is_dcf_adobe_rgb);
        let orientation = exif_chunk
            .as_deref()
            .and_then(image::metadata::Orientation::from_exif_chunk)
            .unwrap_or(image::metadata::Orientation::NoTransforms);
        let full_dims = match orientation {
            image::metadata::Orientation::Rotate90
            | image::metadata::Orientation::Rotate270
            | image::metadata::Orientation::Rotate90FlipH
            | image::metadata::Orientation::Rotate270FlipH => (height, width),
            _ => (width, height),
        };
        let updated = decoder.options().jpeg_set_out_colorspace(out_cs);
        decoder.set_options(updated);
        let Some((sw, sh)) = decoder.scaled_dimensions(scale) else {
            return Ok(None);
        };
        let (Ok(scaled_width), Ok(scaled_height)) = (u32::try_from(sw), u32::try_from(sh)) else {
            return Ok(None);
        };
        validate_dimensions(scaled_width, scaled_height)?;
        if !scaled_jpeg_budget_ok(scaled_width, scaled_height) {
            return Ok(None);
        }
        let Some(buffer_len) = decoder.scaled_output_buffer_size(scale) else {
            return Ok(None);
        };
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(buffer_len)
            .map_err(|_| Error::Decode("decoded image exceeds available memory".into()))?;
        pixels.resize(buffer_len, 0);
        decoder
            .decode_scaled_into(scale, &mut pixels)
            .map_err(|error| Error::Decode(format!("decode failed: {error}")))?;
        drop(decoder);
        generation
            .ensure_current()
            .map_err(|error| Error::Decode(error.to_string()))?;
        Ok(Some(RawScaledJpeg {
            pixels,
            width: scaled_width,
            height: scaled_height,
            full_dims,
            out_cs,
            icc,
            dcf_adobe_rgb,
            orientation,
        }))
    }

    fn finish_scaled_jpeg(
        raw: RawScaledJpeg,
        generation: DecodeGeneration<'_>,
    ) -> Result<Self, Error> {
        use zune_core::colorspace::ColorSpace;

        let mut dynamic_image = match raw.out_cs {
            ColorSpace::RGB => image::RgbImage::from_raw(raw.width, raw.height, raw.pixels)
                .map(image::DynamicImage::ImageRgb8),
            ColorSpace::Luma => image::GrayImage::from_raw(raw.width, raw.height, raw.pixels)
                .map(image::DynamicImage::ImageLuma8),
            _ => unreachable!("filtered to supported colorspaces above"),
        }
        .ok_or_else(|| Error::Decode("decoded scaled JPEG buffer size mismatch".into()))?;
        dynamic_image.apply_orientation(raw.orientation);
        let color_normalizer = if let Some(profile) = raw.icc.as_deref() {
            ColorNormalizer::from_icc_profile(profile)
        } else if raw.dcf_adobe_rgb {
            ColorNormalizer::from_color_profile(&moxcms::ColorProfile::new_adobe_rgb())
        } else {
            ColorNormalizer::assumed_srgb()
        };
        color_normalizer
            .normalize_if_current(SourceImage::from_dynamic_image(dynamic_image)?, generation)
            .map_err(|error| Error::Decode(error.to_string()))
    }

    fn load_core_image_with_opacity(
        path: &Path,
        file: impl Read + Seek,
        generation: DecodeGeneration<'_>,
    ) -> Result<(Self, bool), Error> {
        let mut reader = GenerationReader::new(
            BufReader::with_capacity(DECODE_READ_BUFFER_BYTES, file),
            generation,
        );
        enforce_embedded_metadata_limits(&mut reader)?;
        reader
            .rewind()
            .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
        // Never embed full filesystem paths in error strings (privacy / logs).
        let mut reader = image::ImageReader::new(reader);
        if let Ok(format) = image::ImageFormat::from_path(path) {
            reader.set_format(format);
        }
        let reader = reader
            .with_guessed_format()
            .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
        if reader.format() == Some(image::ImageFormat::Ico) {
            return Self::decode_ico(reader.into_inner(), generation).map(|img| {
                let has_alpha = crate::image_info::rgba_has_transparency(&img.rgba);
                (img, has_alpha)
            });
        }
        Self::decode_image_reader_with_eoi_checked(reader, generation, false)
    }

    /// Decode image bytes already in memory (no temp file, no path on disk).
    ///
    /// Used by doctor / default benchmark so product diagnostics leave **zero**
    /// debris under the system temp directory.
    ///
    /// # Errors
    /// Returns [`Error::Decode`] if the bytes are not a supported, well-formed image.
    pub fn load_from_memory(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.starts_with(JXL_CODESTREAM_SIGNATURE) || bytes.starts_with(JXL_CONTAINER_SIGNATURE)
        {
            return Self::decode_jxl(
                std::io::Cursor::new(bytes),
                DecodeGeneration::unconditional(),
            );
        }

        // SVG is not handled by `image::load_from_memory`; sniff the payload.
        let trimmed = bytes
            .iter()
            .position(|&b| !b.is_ascii_whitespace())
            .map_or(bytes, |i| &bytes[i..]);
        if trimmed.starts_with(b"<svg")
            || trimmed.starts_with(b"<?xml")
            || trimmed.starts_with(b"<SVG")
        {
            return Self::load_svg_bytes(trimmed);
        }

        enforce_embedded_metadata_limits(std::io::Cursor::new(bytes))?;

        let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| Error::Decode(format!("decode failed: {e}")))?;
        if reader.format() == Some(image::ImageFormat::Ico) {
            return Self::decode_ico(reader.into_inner(), DecodeGeneration::unconditional());
        }
        Self::decode_image_reader(reader, DecodeGeneration::unconditional())
    }

    /// Decode bytes using the decoder associated with a core file extension.
    ///
    /// Unlike [`Self::load_from_memory`], this does not depend on a recognizable
    /// file signature. It is useful for non-seekable callers that receive the
    /// original filename separately and for exercising every decoder with
    /// malformed fuzz input.
    ///
    /// # Errors
    /// Returns [`Error::Decode`] when `extension` is not an enabled core format,
    /// or when the bytes are not a well-formed image of that format.
    pub fn load_from_memory_with_extension(bytes: &[u8], extension: &str) -> Result<Self, Error> {
        let extension = extension
            .strip_prefix('.')
            .unwrap_or(extension)
            .to_ascii_lowercase();
        if !crate::fs::CORE_EXTENSIONS.contains(&extension.as_str()) {
            return Err(Error::Decode("unsupported core image format".into()));
        }
        match extension.as_str() {
            "jxl" => Self::decode_jxl(
                std::io::Cursor::new(bytes),
                DecodeGeneration::unconditional(),
            ),
            "svg" => Self::load_svg_bytes(bytes),
            "ico" => Self::decode_ico(
                std::io::Cursor::new(bytes),
                DecodeGeneration::unconditional(),
            ),
            _ => {
                enforce_embedded_metadata_limits(std::io::Cursor::new(bytes))?;
                let format = image::ImageFormat::from_extension(&extension)
                    .ok_or_else(|| Error::Decode("unsupported core image format".into()))?;
                let reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
                Self::decode_image_reader(reader, DecodeGeneration::unconditional())
            }
        }
    }

    fn decode_image_reader<R>(
        reader: image::ImageReader<R>,
        generation: DecodeGeneration<'_>,
    ) -> Result<Self, Error>
    where
        R: BufRead + Seek,
    {
        Self::decode_image_reader_with_eoi_checked(reader, generation, false).map(|(img, _)| img)
    }

    fn decode_image_reader_with_eoi_checked<R>(
        mut reader: image::ImageReader<R>,
        generation: DecodeGeneration<'_>,
        jpeg_eoi_verified: bool,
    ) -> Result<(Self, bool), Error>
    where
        R: BufRead + Seek,
    {
        if reader.format() == Some(image::ImageFormat::Jpeg) && !jpeg_eoi_verified {
            let mut inner = reader.into_inner();
            // A missing end marker is rejected before decode. The decoder can
            // finish a cut-off scan as a full image, and that image does not
            // always end in the grey fill used for unwritten pixels.
            if !jpeg_stream_has_eoi(&mut inner)? {
                return Err(Error::Decode("the file is damaged or incomplete".into()));
            }
            inner
                .rewind()
                .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
            reader = image::ImageReader::with_format(inner, image::ImageFormat::Jpeg);
        } else if reader.format() == Some(image::ImageFormat::OpenExr) {
            let mut inner = reader.into_inner();
            validate_openexr_header(&mut inner)?;
            inner
                .rewind()
                .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
            reader = image::ImageReader::with_format(inner, image::ImageFormat::OpenExr);
        } else if reader.format() == Some(image::ImageFormat::Hdr) {
            let mut inner = reader.into_inner();
            validate_hdr_header(&mut inner)?;
            inner
                .rewind()
                .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
            reader = image::ImageReader::with_format(inner, image::ImageFormat::Hdr);
        } else if reader.format() == Some(image::ImageFormat::Pnm) {
            let mut inner = reader.into_inner();
            validate_pnm_header(&mut inner)?;
            inner
                .rewind()
                .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
            reader = image::ImageReader::with_format(inner, image::ImageFormat::Pnm);
        }

        reader.limits(decode_limits());

        let is_jpeg = reader.format() == Some(image::ImageFormat::Jpeg);
        let mut decoder = reader
            .into_decoder()
            .map_err(|e| Error::Decode(format!("decode failed: {e}")))?;
        validate_decoder_allocation(&decoder)?;
        let color_normalizer = ColorNormalizer::from_decoder_for_format(&mut decoder, is_jpeg);
        let orientation = image::ImageDecoder::orientation(&mut decoder)
            .map_err(|e| Error::Decode(format!("could not read image orientation: {e}")))?;
        let mut dynamic_image = image::DynamicImage::from_decoder(decoder)
            .map_err(|e| Error::Decode(format!("decode failed: {e}")))?;
        let source_has_alpha = dynamic_image.color().has_alpha();
        dynamic_image.apply_orientation(orientation);
        let normalized = color_normalizer
            .normalize_if_current(SourceImage::from_dynamic_image(dynamic_image)?, generation)
            .map_err(|error| Error::Decode(error.to_string()))?;
        let has_transparency =
            source_has_alpha && crate::image_info::rgba_has_transparency(&normalized.rgba);
        Ok((normalized, has_transparency))
    }

    fn load_jxl(file: impl Read, generation: DecodeGeneration<'_>) -> Result<Self, Error> {
        Self::decode_jxl(
            GenerationReader::new(
                BufReader::with_capacity(DECODE_READ_BUFFER_BYTES, file),
                generation,
            ),
            generation,
        )
    }

    fn decode_jxl(reader: impl Read, generation: DecodeGeneration<'_>) -> Result<Self, Error> {
        let encoded = read_bounded_jxl_bytes(reader)?;
        generation
            .ensure_current()
            .map_err(|error| Error::Decode(error.to_string()))?;
        let codestream_owned;
        let codestream: &[u8] = if encoded.starts_with(JXL_CONTAINER_SIGNATURE) {
            codestream_owned = extract_jxl_codestream_from_container(&encoded)?;
            &codestream_owned
        } else {
            &encoded
        };
        let memory_limit = usize::try_from(viewr_protocol::MAX_RGBA_BYTES).unwrap_or(usize::MAX);
        let mut image = jxl_oxide::JxlImage::builder()
            .alloc_tracker(jxl_oxide::AllocTracker::with_limit(memory_limit))
            .read(std::io::Cursor::new(codestream))
            .map_err(|e| Error::Decode(format!("failed to init JXL decoder: {e}")))?;
        validate_dimensions(image.width(), image.height())?;
        validate_jxl_loaded_frames(&image)?;
        if image.pixel_format().has_black()
            || (image.pixel_format().is_grayscale()
                && (image.image_header().metadata.xyb_encoded
                    || matches!(
                        image.image_header().metadata.colour_encoding,
                        jxl_color::ColourEncoding::Enum(_)
                    )))
        {
            image.request_color_encoding(jxl_oxide::EnumColourEncoding::srgb(
                jxl_oxide::RenderingIntent::Relative,
            ));
        }
        let color_normalizer = ColorNormalizer::from_icc_profile(&image.rendered_icc());
        if image.num_loaded_keyframes() == 0 {
            return Err(Error::Decode(
                "failed to decode JXL: stream ended before first frame".into(),
            ));
        }
        let frame = image
            .render_frame(0)
            .map_err(|e| Error::Decode(format!("failed to decode JXL: {e}")))?;
        let decoded = jxl_render_to_dynamic(&image, &frame)?;
        color_normalizer
            .normalize_if_current(SourceImage::from_dynamic_image(decoded)?, generation)
            .map_err(|error| Error::Decode(error.to_string()))
    }

    /// Render an SVG to RGBA8 with pure-Rust `resvg` / `usvg`.
    fn load_svg(file: impl Read, generation: DecodeGeneration<'_>) -> Result<Self, Error> {
        let reader = GenerationReader::new(
            BufReader::with_capacity(DECODE_READ_BUFFER_BYTES, file),
            generation,
        );
        let mut data = Vec::new();
        reader
            .take(MAX_SVG_BYTES + 1)
            .read_to_end(&mut data)
            .map_err(|e| Error::Decode(e.to_string()))?;
        generation
            .ensure_current()
            .map_err(|error| Error::Decode(error.to_string()))?;
        if data.len() as u64 > MAX_SVG_BYTES {
            return Err(Error::Decode("SVG input exceeds safety limit".into()));
        }
        Self::load_svg_bytes(&data)
    }

    /// Render SVG markup already held in memory (no temp file).
    fn load_svg_bytes(data: &[u8]) -> Result<Self, Error> {
        if data.len() as u64 > MAX_SVG_BYTES {
            return Err(Error::Decode("SVG input exceeds safety limit".into()));
        }
        if data.starts_with(&[0x1f, 0x8b]) {
            return Err(Error::Decode(
                "compressed SVG input is not supported".into(),
            ));
        }
        validate_svg_markup(data)?;
        let rejected_resource = Arc::new(AtomicBool::new(false));
        let rejected_data = Arc::clone(&rejected_resource);
        let rejected_string = Arc::clone(&rejected_resource);
        let options = resvg::usvg::Options::default();
        let resolvers = resvg::usvg::Resolvers {
            image_href: resvg::usvg::ImageHrefResolver {
                resolve_data: Box::new(move |_, _, _, _| {
                    rejected_data.store(true, Ordering::Release);
                    None
                }),
                resolve_string: Box::new(move |_, _, _| {
                    rejected_string.store(true, Ordering::Release);
                    None
                }),
            },
        };
        let tree = resvg::usvg::Tree::from_data(data, &options, &resolvers)
            .map_err(|e| Error::Decode(format!("failed to parse SVG: {e}")))?;
        if rejected_resource.load(Ordering::Acquire) {
            return Err(Error::Decode(SVG_IMAGE_RESOURCE_ERROR.into()));
        }

        let size = tree.size();
        let width = positive_f32_to_px(size.width());
        let height = positive_f32_to_px(size.height());
        let expected_size = validate_dimensions(width, height)?;
        validate_svg_render_budget(&tree, width, height)?;

        let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
            .ok_or_else(|| Error::Decode("SVG produced invalid pixel dimensions".into()))?;
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::default(),
            &mut pixmap.as_mut(),
        );

        // tiny-skia renders premultiplied RGBA8, while viewr's color, GPU,
        // and Save As pipelines expect straight RGBA8.
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(expected_size)
            .map_err(|_| Error::Decode("not enough memory for SVG pixel buffer".into()))?;
        for pixel in pixmap.pixels() {
            let straight = pixel.demultiply();
            rgba.extend_from_slice(&[
                straight.red(),
                straight.green(),
                straight.blue(),
                straight.alpha(),
            ]);
        }
        if rgba.len() != expected_size {
            return Err(Error::Decode(
                "SVG renderer returned an invalid RGBA buffer".into(),
            ));
        }
        ColorNormalizer::assumed_srgb().normalize(SourceImage::new(rgba, width, height)?)
    }

    fn load_ico(file: impl Read + Seek, generation: DecodeGeneration<'_>) -> Result<Self, Error> {
        Self::decode_ico(
            GenerationReader::new(
                BufReader::with_capacity(DECODE_READ_BUFFER_BYTES, file),
                generation,
            ),
            generation,
        )
    }

    fn decode_ico(
        reader: impl Read + Seek,
        generation: DecodeGeneration<'_>,
    ) -> Result<Self, Error> {
        let mut frames = crate::pages::decode_ico_frames(reader, &|| generation.is_current())?
            .ok_or_else(|| Error::Decode("ICO decode was cancelled".into()))?;
        if frames.is_empty() {
            return Err(Error::Decode("ICO file contains no frames".into()));
        }
        let largest_index = frames
            .iter()
            .enumerate()
            .max_by_key(|(_, frame)| u64::from(frame.image.width) * u64::from(frame.image.height))
            .map_or(0, |(index, _)| index);
        let frame = frames.swap_remove(largest_index);
        Ok(Arc::into_inner(frame.image).expect("frame arc is uniquely owned"))
    }
}

fn validate_svg_markup(data: &[u8]) -> Result<(), Error> {
    use quick_xml::events::Event;
    use quick_xml::reader::Reader;

    let mut reader = Reader::from_reader(data);
    let mut element_count = 0_usize;
    let mut depth = 0_usize;
    let mut attribute_count = 0_usize;
    let mut attribute_bytes = 0_usize;
    let mut geometry_bytes = 0_usize;
    let mut geometry_tokens = 0_usize;
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                element_count = element_count.saturating_add(1);
                depth = depth.saturating_add(1);
                if element_count > MAX_SVG_ELEMENTS || depth > MAX_SVG_ELEMENT_DEPTH {
                    return Err(Error::Decode(SVG_MARKUP_COMPLEXITY_ERROR.into()));
                }
                validate_svg_element(
                    &element,
                    &mut attribute_count,
                    &mut attribute_bytes,
                    &mut geometry_bytes,
                    &mut geometry_tokens,
                )?;
            }
            Ok(Event::Empty(element)) => {
                element_count = element_count.saturating_add(1);
                if element_count > MAX_SVG_ELEMENTS {
                    return Err(Error::Decode(SVG_MARKUP_COMPLEXITY_ERROR.into()));
                }
                validate_svg_element(
                    &element,
                    &mut attribute_count,
                    &mut attribute_bytes,
                    &mut geometry_bytes,
                    &mut geometry_tokens,
                )?;
            }
            Ok(Event::End(_)) => {
                depth = depth.saturating_sub(1);
            }
            Ok(Event::DocType(_)) => {
                return Err(Error::Decode(SVG_DOCUMENT_TYPE_ERROR.into()));
            }
            Ok(Event::Eof) => return Ok(()),
            Ok(_) => {}
            Err(error) => {
                return Err(Error::Decode(format!("failed to parse SVG: {error}")));
            }
        }
    }
}

fn validate_svg_element(
    element: &quick_xml::events::BytesStart<'_>,
    attribute_count: &mut usize,
    attribute_bytes: &mut usize,
    geometry_bytes: &mut usize,
    geometry_tokens: &mut usize,
) -> Result<(), Error> {
    let local_name = quick_xml::name::LocalName::from(element.name()).into_inner();
    match local_name {
        "image" => return Err(Error::Decode(SVG_IMAGE_RESOURCE_ERROR.into())),
        "use" | "marker" | "filter" | "mask" | "clipPath" | "pattern" | "text" | "tspan"
        | "textPath" | "tref" | "style" | "linearGradient" | "radialGradient" | "stop" => {
            return Err(Error::Decode(SVG_COMPLEX_FEATURE_ERROR.into()));
        }
        _ => {}
    }

    for attribute in element.attributes().with_checks(true) {
        let attribute =
            attribute.map_err(|error| Error::Decode(format!("failed to parse SVG: {error}")))?;
        *attribute_count = attribute_count.saturating_add(1);
        *attribute_bytes = attribute_bytes
            .saturating_add(attribute.key.as_ref().len())
            .saturating_add(attribute.value.len());
        if *attribute_count > MAX_SVG_ATTRIBUTES || *attribute_bytes > MAX_SVG_ATTRIBUTE_BYTES {
            return Err(Error::Decode(SVG_MARKUP_COMPLEXITY_ERROR.into()));
        }
        let local_name = attribute.key.local_name();
        if matches!(local_name.as_ref(), "style" | "stroke-dasharray") {
            return Err(Error::Decode(SVG_COMPLEX_FEATURE_ERROR.into()));
        }
        if local_name.as_ref() == "stroke" && !attribute.value.trim().eq_ignore_ascii_case("none") {
            return Err(Error::Decode(SVG_COMPLEX_FEATURE_ERROR.into()));
        }
        if matches!(local_name.as_ref(), "d" | "points") {
            let value = attribute.value.as_bytes();
            *geometry_bytes = geometry_bytes.saturating_add(value.len());
            *geometry_tokens = geometry_tokens.saturating_add(svg_geometry_tokens(value));
            if *geometry_bytes > MAX_SVG_GEOMETRY_BYTES
                || *geometry_tokens > MAX_SVG_GEOMETRY_TOKENS
            {
                return Err(Error::Decode(SVG_MARKUP_COMPLEXITY_ERROR.into()));
            }
        }
    }
    Ok(())
}

fn svg_geometry_tokens(value: &[u8]) -> usize {
    let mut tokens = 0_usize;
    let mut in_number = false;
    let mut has_decimal = false;
    let mut in_exponent = false;
    let mut previous = None;
    for &byte in value {
        if byte.is_ascii_alphabetic() {
            if matches!(byte, b'e' | b'E') && in_number {
                in_exponent = true;
            } else {
                tokens = tokens.saturating_add(1);
                in_number = false;
                has_decimal = false;
                in_exponent = false;
            }
        } else if byte.is_ascii_digit() {
            if !in_number {
                tokens = tokens.saturating_add(1);
                in_number = true;
            }
        } else if byte == b'.' {
            if !in_number || has_decimal || in_exponent {
                tokens = tokens.saturating_add(1);
                in_number = true;
                in_exponent = false;
            }
            has_decimal = true;
        } else if matches!(byte, b'+' | b'-') {
            if !matches!(previous, Some(b'e' | b'E')) {
                tokens = tokens.saturating_add(1);
                has_decimal = false;
                in_exponent = false;
            }
            in_number = true;
        } else {
            in_number = false;
            has_decimal = false;
            in_exponent = false;
        }
        previous = Some(byte);
    }
    tokens
}

fn validate_svg_render_budget(
    tree: &resvg::usvg::Tree,
    canvas_width: u32,
    canvas_height: u32,
) -> Result<(), Error> {
    let mut precheck_nodes = 0_usize;
    validate_svg_tree_nodes(tree.root(), &mut precheck_nodes)?;
    let mut budget = SvgRenderBudget::new(canvas_width, canvas_height)?;
    validate_svg_group_budget(tree.root(), 0, &mut budget)
}

/// Reject strokes, filters, masks, clips, images, and text before any group
/// bounding-box query (`abs_layer_bounding_box`), which otherwise tessellates
/// stroked paths with unbounded `stroke-width`.
fn validate_svg_tree_nodes(group: &resvg::usvg::Group, nodes: &mut usize) -> Result<(), Error> {
    *nodes = nodes.saturating_add(1);
    if *nodes > MAX_SVG_RENDER_NODES {
        return Err(Error::Decode(SVG_RENDER_WORK_ERROR.into()));
    }
    if !group.filters().is_empty() || group.clip_path().is_some() || group.mask().is_some() {
        return Err(Error::Decode(SVG_COMPLEX_FEATURE_ERROR.into()));
    }
    for node in group.children() {
        match node {
            resvg::usvg::Node::Group(child) => validate_svg_tree_nodes(child, nodes)?,
            resvg::usvg::Node::Path(path) => {
                *nodes = nodes.saturating_add(1);
                if *nodes > MAX_SVG_RENDER_NODES {
                    return Err(Error::Decode(SVG_RENDER_WORK_ERROR.into()));
                }
                if path.stroke().is_some() {
                    return Err(Error::Decode(SVG_COMPLEX_FEATURE_ERROR.into()));
                }
                if let Some(fill) = path.fill() {
                    validate_svg_paint(fill.paint())?;
                }
            }
            resvg::usvg::Node::Image(_) => {
                return Err(Error::Decode(SVG_IMAGE_RESOURCE_ERROR.into()));
            }
            resvg::usvg::Node::Text(_) => {
                return Err(Error::Decode(SVG_COMPLEX_FEATURE_ERROR.into()));
            }
        }
    }
    Ok(())
}

fn validate_svg_group_budget(
    group: &resvg::usvg::Group,
    parent_live_bytes: u64,
    budget: &mut SvgRenderBudget,
) -> Result<(), Error> {
    budget.record_node()?;
    if !group.filters().is_empty() || group.clip_path().is_some() || group.mask().is_some() {
        return Err(Error::Decode(SVG_COMPLEX_FEATURE_ERROR.into()));
    }

    let live_bytes = if group.should_isolate() {
        let layer_pixels =
            svg_group_layer_pixels(group, budget.canvas_width, budget.canvas_height)?;
        budget.charge_work(layer_pixels)?;
        parent_live_bytes
            .checked_add(
                layer_pixels
                    .checked_mul(4)
                    .ok_or_else(|| Error::Decode(SVG_RENDER_BUDGET_ERROR.into()))?,
            )
            .ok_or_else(|| Error::Decode(SVG_RENDER_BUDGET_ERROR.into()))?
    } else {
        parent_live_bytes
    };
    if live_bytes > MAX_SVG_INTERMEDIATE_BYTES {
        return Err(Error::Decode(SVG_RENDER_BUDGET_ERROR.into()));
    }

    for node in group.children() {
        match node {
            resvg::usvg::Node::Group(child) => {
                validate_svg_group_budget(child, live_bytes, budget)?;
            }
            resvg::usvg::Node::Path(path) => {
                budget.record_node()?;
                let segments = path.data().segments().count();
                budget.record_path_segments(segments)?;
                if let Some(fill) = path.fill() {
                    validate_svg_paint(fill.paint())?;
                    if path.is_visible()
                        && let Some(bounds) = path.abs_bounding_box()
                    {
                        budget.charge_paint_bounds(bounds.width(), bounds.height())?;
                        budget.charge_scanline_edge_work(segments, bounds.height())?;
                    }
                }
                if path.stroke().is_some() {
                    return Err(Error::Decode(SVG_COMPLEX_FEATURE_ERROR.into()));
                }
            }
            resvg::usvg::Node::Image(_) => {
                return Err(Error::Decode(SVG_IMAGE_RESOURCE_ERROR.into()));
            }
            resvg::usvg::Node::Text(_) => {
                return Err(Error::Decode(SVG_COMPLEX_FEATURE_ERROR.into()));
            }
        }
    }
    Ok(())
}

fn validate_svg_paint(paint: &resvg::usvg::Paint) -> Result<(), Error> {
    if matches!(paint, resvg::usvg::Paint::Color(_)) {
        Ok(())
    } else {
        Err(Error::Decode(SVG_COMPLEX_FEATURE_ERROR.into()))
    }
}

fn svg_group_layer_pixels(
    group: &resvg::usvg::Group,
    canvas_width: u32,
    canvas_height: u32,
) -> Result<u64, Error> {
    let Some(bounding_box) = group.abs_layer_bounding_box() else {
        return Ok(0);
    };
    let max_width = u64::from(canvas_width).saturating_mul(5);
    let max_height = u64::from(canvas_height).saturating_mul(5);
    let width = u64::from(positive_f32_to_px(bounding_box.width()))
        .saturating_add(4)
        .min(max_width);
    let height = u64::from(positive_f32_to_px(bounding_box.height()))
        .saturating_add(4)
        .min(max_height);
    width
        .checked_mul(height)
        .ok_or_else(|| Error::Decode(SVG_RENDER_BUDGET_ERROR.into()))
}

struct SvgRenderBudget {
    canvas_width: u32,
    canvas_height: u32,
    work_limit: u64,
    work: u64,
    nodes: usize,
    path_segments: usize,
    segment_tile_work: u64,
    scanline_edge_work: u64,
}

impl SvgRenderBudget {
    fn new(canvas_width: u32, canvas_height: u32) -> Result<Self, Error> {
        let canvas_pixels = u64::from(canvas_width)
            .checked_mul(u64::from(canvas_height))
            .ok_or_else(|| Error::Decode(SVG_RENDER_WORK_ERROR.into()))?;
        let work_limit = canvas_pixels
            .saturating_mul(SVG_RENDER_WORK_MULTIPLIER)
            .clamp(SVG_RENDER_WORK_FLOOR_PIXELS, MAX_SVG_RENDER_WORK_PIXELS);
        Ok(Self {
            canvas_width,
            canvas_height,
            work_limit,
            work: 0,
            nodes: 0,
            path_segments: 0,
            segment_tile_work: 0,
            scanline_edge_work: 0,
        })
    }

    fn record_node(&mut self) -> Result<(), Error> {
        self.nodes = self.nodes.saturating_add(1);
        if self.nodes > MAX_SVG_RENDER_NODES {
            return Err(Error::Decode(SVG_RENDER_WORK_ERROR.into()));
        }
        Ok(())
    }

    fn record_path_segments(&mut self, segments: usize) -> Result<(), Error> {
        if segments > MAX_SVG_SEGMENTS_PER_PATH {
            return Err(Error::Decode(SVG_RENDER_WORK_ERROR.into()));
        }
        self.path_segments = self.path_segments.saturating_add(segments);
        let horizontal_tiles = u64::from(self.canvas_width).div_ceil(8191);
        let vertical_tiles = u64::from(self.canvas_height).div_ceil(8191);
        let tile_work = u64::try_from(segments)
            .ok()
            .and_then(|count| count.checked_mul(horizontal_tiles))
            .and_then(|count| count.checked_mul(vertical_tiles))
            .ok_or_else(|| Error::Decode(SVG_RENDER_WORK_ERROR.into()))?;
        self.segment_tile_work = self
            .segment_tile_work
            .checked_add(tile_work)
            .ok_or_else(|| Error::Decode(SVG_RENDER_WORK_ERROR.into()))?;
        if self.path_segments > MAX_SVG_PATH_SEGMENTS
            || self.segment_tile_work > MAX_SVG_SEGMENT_TILE_WORK
        {
            return Err(Error::Decode(SVG_RENDER_WORK_ERROR.into()));
        }
        Ok(())
    }

    fn charge_scanline_edge_work(&mut self, segments: usize, height: f32) -> Result<(), Error> {
        let clipped_height =
            u64::from(positive_f32_to_px(height)).min(u64::from(self.canvas_height));
        let edge_work = u64::try_from(segments)
            .ok()
            .and_then(|count| count.checked_mul(clipped_height))
            .ok_or_else(|| Error::Decode(SVG_RENDER_WORK_ERROR.into()))?;
        self.scanline_edge_work = self
            .scanline_edge_work
            .checked_add(edge_work)
            .ok_or_else(|| Error::Decode(SVG_RENDER_WORK_ERROR.into()))?;
        if self.scanline_edge_work > MAX_SVG_SCANLINE_EDGE_WORK {
            return Err(Error::Decode(SVG_RENDER_WORK_ERROR.into()));
        }
        Ok(())
    }

    fn charge_paint_bounds(&mut self, width: f32, height: f32) -> Result<(), Error> {
        let width = u64::from(positive_f32_to_px(width)).min(u64::from(self.canvas_width));
        let height = u64::from(positive_f32_to_px(height)).min(u64::from(self.canvas_height));
        let pixels = width
            .checked_mul(height)
            .ok_or_else(|| Error::Decode(SVG_RENDER_WORK_ERROR.into()))?;
        self.charge_work(pixels)
    }

    fn charge_work(&mut self, pixels: u64) -> Result<(), Error> {
        self.work = self
            .work
            .checked_add(pixels)
            .ok_or_else(|| Error::Decode(SVG_RENDER_WORK_ERROR.into()))?;
        if self.work > self.work_limit {
            return Err(Error::Decode(SVG_RENDER_WORK_ERROR.into()));
        }
        Ok(())
    }
}

pub(crate) fn enforce_embedded_metadata_limits(mut reader: impl Read + Seek) -> Result<(), Error> {
    let mut signature = [0_u8; 12];
    let signature_len = reader.read(&mut signature).unwrap_or(0);
    reader
        .rewind()
        .map_err(|error| Error::Decode(format!("could not inspect color metadata: {error}")))?;
    if signature_len >= PNG_SIGNATURE.len() && &signature[..PNG_SIGNATURE.len()] == PNG_SIGNATURE {
        return enforce_png_icc_limit(&mut reader);
    }
    if signature_len >= 12 && &signature[..4] == b"RIFF" && &signature[8..12] == b"WEBP" {
        return enforce_webp_icc_limit(&mut reader);
    }
    if signature_len >= 2 && signature[..2] == [0xff, 0xd8] {
        return enforce_jpeg_metadata_limit(&mut reader).map(|_| ());
    }
    if signature_len >= 4
        && matches!(
            &signature[..4],
            b"II\x2a\x00" | b"MM\x00\x2a" | b"II\x2b\x00" | b"MM\x00\x2b"
        )
    {
        return enforce_tiff_metadata_limits(&mut reader);
    }
    Ok(())
}

const MAX_TIFF_IFDS: usize = 1_024;
const MAX_TIFF_ENTRIES_PER_IFD: usize = 1_024;
const MAX_TIFF_ENTRIES_TOTAL: usize = 8_192;
const MAX_TIFF_SCALAR_TAG_BYTES: u64 = 64;
const MAX_TIFF_TAG_BYTES: u64 = 16 * 1024 * 1024;

fn tiff_type_byte_size(field_type: u16) -> Option<u64> {
    match field_type {
        1 | 2 | 6 | 7 => Some(1),
        3 | 8 => Some(2),
        4 | 9 | 11 | 13 => Some(4),
        5 | 10 | 12 | 16..=18 => Some(8),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct TiffHeaderInfo {
    little_endian: bool,
    is_bigtiff: bool,
    first_ifd_offset: u64,
}

impl TiffHeaderInfo {
    fn read_u16(self, buf: [u8; 2]) -> u16 {
        if self.little_endian {
            u16::from_le_bytes(buf)
        } else {
            u16::from_be_bytes(buf)
        }
    }

    fn read_u32(self, buf: [u8; 4]) -> u32 {
        if self.little_endian {
            u32::from_le_bytes(buf)
        } else {
            u32::from_be_bytes(buf)
        }
    }

    fn read_u64(self, buf: [u8; 8]) -> u64 {
        if self.little_endian {
            u64::from_le_bytes(buf)
        } else {
            u64::from_be_bytes(buf)
        }
    }
}

fn read_tiff_header_info(
    reader: &mut (impl Read + Seek),
    file_len: u64,
) -> Result<Option<TiffHeaderInfo>, Error> {
    if file_len < 8 {
        return Ok(None);
    }
    let mut magic = [0_u8; 4];
    if reader.read_exact(&mut magic).is_err() {
        let _ = reader.rewind();
        return Ok(None);
    }
    let (little_endian, is_bigtiff) = match &magic {
        b"II\x2a\x00" => (true, false),
        b"MM\x00\x2a" => (false, false),
        b"II\x2b\x00" => (true, true),
        b"MM\x00\x2b" => (false, true),
        _ => {
            let _ = reader.rewind();
            return Ok(None);
        }
    };
    let mut info = TiffHeaderInfo {
        little_endian,
        is_bigtiff,
        first_ifd_offset: 0,
    };
    info.first_ifd_offset = if is_bigtiff {
        if file_len < 16 {
            return Err(Error::Decode("BigTIFF header is truncated".into()));
        }
        let mut big_hdr = [0_u8; 12];
        reader
            .read_exact(&mut big_hdr)
            .map_err(|_| Error::Decode("BigTIFF header is truncated".into()))?;
        let offset_size = info.read_u16([big_hdr[0], big_hdr[1]]);
        let reserved = info.read_u16([big_hdr[2], big_hdr[3]]);
        if offset_size != 8 || reserved != 0 {
            return Err(Error::Decode(
                "BigTIFF header parameters are invalid".into(),
            ));
        }
        info.read_u64([
            big_hdr[4],
            big_hdr[5],
            big_hdr[6],
            big_hdr[7],
            big_hdr[8],
            big_hdr[9],
            big_hdr[10],
            big_hdr[11],
        ])
    } else {
        let mut offset_bytes = [0_u8; 4];
        reader
            .read_exact(&mut offset_bytes)
            .map_err(|_| Error::Decode("TIFF header is truncated".into()))?;
        u64::from(info.read_u32(offset_bytes))
    };
    Ok(Some(info))
}

fn validate_tiff_ifd_entry(
    reader: &mut impl Read,
    info: TiffHeaderInfo,
    file_len: u64,
    max_icc: u64,
) -> Result<(), Error> {
    let inline_limit = if info.is_bigtiff { 8_u64 } else { 4_u64 };
    let (tag, field_type, count, value_or_offset, inline_bytes) = if info.is_bigtiff {
        let mut entry = [0_u8; 20];
        reader
            .read_exact(&mut entry)
            .map_err(|_| Error::Decode("BigTIFF IFD entry is truncated".into()))?;
        let raw_val = [
            entry[12], entry[13], entry[14], entry[15], entry[16], entry[17], entry[18], entry[19],
        ];
        (
            info.read_u16([entry[0], entry[1]]),
            info.read_u16([entry[2], entry[3]]),
            info.read_u64([
                entry[4], entry[5], entry[6], entry[7], entry[8], entry[9], entry[10], entry[11],
            ]),
            info.read_u64(raw_val),
            raw_val,
        )
    } else {
        let mut entry = [0_u8; 12];
        reader
            .read_exact(&mut entry)
            .map_err(|_| Error::Decode("TIFF IFD entry is truncated".into()))?;
        let raw_val = [entry[8], entry[9], entry[10], entry[11], 0, 0, 0, 0];
        (
            info.read_u16([entry[0], entry[1]]),
            info.read_u16([entry[2], entry[3]]),
            u64::from(info.read_u32([entry[4], entry[5], entry[6], entry[7]])),
            u64::from(info.read_u32([entry[8], entry[9], entry[10], entry[11]])),
            raw_val,
        )
    };

    let Some(elem_size) = tiff_type_byte_size(field_type) else {
        if info.is_bigtiff {
            // `tiff` 0.11 skips only 8 bytes on unknown types even in BigTIFF,
            // desynchronizing the 20-byte IFD stream if allowed through.
            return Err(Error::Decode(
                "BigTIFF IFD entry has an unknown type".into(),
            ));
        }
        return Ok(());
    };
    let byte_len = count
        .checked_mul(elem_size)
        .ok_or_else(|| Error::Decode("TIFF tag byte length overflowed".into()))?;
    // Tag 259 (`Compression`): `tiff` 0.11 decodes ModernJPEG (7) by reading
    // full strips into an unbounded Vec and invoking `zune-jpeg` with default
    // limits, bypassing `tiff::Limits`, `image::Limits`, and JPEG metadata
    // preflight. Reject OldJPEG (6) and ModernJPEG (7) before decoding.
    if tag == 259 {
        if count != 1 || byte_len > inline_limit {
            return Err(Error::Decode(
                "TIFF compression tag must be a single scalar value".into(),
            ));
        }
        let compression = match field_type {
            1 => u64::from(inline_bytes[0]),
            3 => u64::from(info.read_u16([inline_bytes[0], inline_bytes[1]])),
            4 => u64::from(info.read_u32([
                inline_bytes[0],
                inline_bytes[1],
                inline_bytes[2],
                inline_bytes[3],
            ])),
            16 => info.read_u64(inline_bytes),
            _ => {
                return Err(Error::Decode(
                    "TIFF compression tag has invalid type".into(),
                ));
            }
        };
        if matches!(compression, 6 | 7) {
            return Err(Error::Decode(
                "JPEG-compressed TIFF images are not supported for safety".into(),
            ));
        }
    }
    if matches!(tag, 258 | 274 | 277 | 338 | 339) && byte_len > MAX_TIFF_SCALAR_TAG_BYTES {
        return Err(Error::Decode(
            "TIFF channel or orientation tag exceeds safety limit".into(),
        ));
    }
    if tag == 34_675 && byte_len > max_icc {
        return Err(Error::Decode(
            "TIFF ICC profile exceeds safety limit".into(),
        ));
    }
    // Tag 37724 (`ImageSourceData`) stores Photoshop layer data that neither
    // `tiff` nor viewr materializes; still check its file bounds below so
    // tiny crafted files cannot declare fabricated payloads.
    if tag != 37_724 && byte_len > MAX_TIFF_TAG_BYTES {
        return Err(Error::Decode(
            "TIFF tag payload exceeds safety limit".into(),
        ));
    }
    if byte_len > inline_limit
        && value_or_offset
            .checked_add(byte_len)
            .is_none_or(|end| end > file_len)
    {
        return Err(Error::Decode(
            "TIFF tag payload is truncated (exceeds file bounds)".into(),
        ));
    }
    Ok(())
}

/// Bound Classic TIFF and `BigTIFF` IFD chains and external tag value sizes before
/// handing untrusted bytes to `tiff::decoder::Decoder`.
///
/// The upstream `tiff` decoder reads tag arrays like `SampleFormat` and
/// `IccProfile` into heap allocations sized from header counts without always
/// checking against file length first; a 200-byte crafted TIFF can claim a
/// multi-hundred-megabyte tag payload.
pub(crate) fn enforce_tiff_metadata_limits(reader: &mut (impl Read + Seek)) -> Result<(), Error> {
    let file_len = reader
        .seek(SeekFrom::End(0))
        .map_err(|error| Error::Decode(format!("could not inspect TIFF metadata: {error}")))?;
    reader
        .seek(SeekFrom::Start(0))
        .map_err(|error| Error::Decode(format!("could not inspect TIFF metadata: {error}")))?;
    let Some(info) = read_tiff_header_info(reader, file_len)? else {
        return Ok(());
    };

    let mut ifd_offset = info.first_ifd_offset;
    let mut visited = std::collections::BTreeSet::new();
    let mut ifd_count = 0_usize;
    let mut total_entries = 0_usize;
    let entry_size = if info.is_bigtiff { 20_u64 } else { 12_u64 };
    let count_size = if info.is_bigtiff { 8_u64 } else { 2_u64 };
    let next_ptr_size = if info.is_bigtiff { 8_u64 } else { 4_u64 };
    let max_icc = u64::try_from(MAX_ICC_PROFILE_BYTES).unwrap_or(u64::MAX);

    while ifd_offset != 0 {
        if ifd_count >= MAX_TIFF_IFDS {
            return Err(Error::Decode("TIFF IFD count exceeds safety limit".into()));
        }
        if !visited.insert(ifd_offset) {
            return Err(Error::Decode("TIFF IFD chain contains a cycle".into()));
        }
        if ifd_offset
            .checked_add(count_size)
            .is_none_or(|end| end > file_len)
        {
            return Err(Error::Decode(
                "TIFF IFD is truncated (offset exceeds file bounds)".into(),
            ));
        }
        reader
            .seek(SeekFrom::Start(ifd_offset))
            .map_err(|error| Error::Decode(format!("could not seek TIFF IFD: {error}")))?;

        let entry_count = if info.is_bigtiff {
            let mut raw = [0_u8; 8];
            reader
                .read_exact(&mut raw)
                .map_err(|_| Error::Decode("BigTIFF IFD entry count is truncated".into()))?;
            usize::try_from(info.read_u64(raw))
                .map_err(|_| Error::Decode("BigTIFF IFD entry count exceeds safety limit".into()))?
        } else {
            let mut raw = [0_u8; 2];
            reader
                .read_exact(&mut raw)
                .map_err(|_| Error::Decode("TIFF IFD entry count is truncated".into()))?;
            usize::from(info.read_u16(raw))
        };
        if entry_count > MAX_TIFF_ENTRIES_PER_IFD {
            return Err(Error::Decode(
                "TIFF IFD entry count exceeds safety limit".into(),
            ));
        }
        total_entries = total_entries
            .checked_add(entry_count)
            .ok_or_else(|| Error::Decode("TIFF total IFD entry count overflowed".into()))?;
        if total_entries > MAX_TIFF_ENTRIES_TOTAL {
            return Err(Error::Decode(
                "TIFF total IFD entry count exceeds safety limit".into(),
            ));
        }
        let table_bytes = u64::try_from(entry_count)
            .ok()
            .and_then(|count| count.checked_mul(entry_size))
            .and_then(|bytes| bytes.checked_add(count_size))
            .and_then(|bytes| bytes.checked_add(next_ptr_size))
            .and_then(|bytes| ifd_offset.checked_add(bytes));
        if table_bytes.is_none_or(|end| end > file_len) {
            return Err(Error::Decode("TIFF IFD table is truncated".into()));
        }

        for _ in 0..entry_count {
            validate_tiff_ifd_entry(reader, info, file_len, max_icc)?;
        }

        ifd_offset = if info.is_bigtiff {
            let mut raw = [0_u8; 8];
            reader
                .read_exact(&mut raw)
                .map_err(|_| Error::Decode("BigTIFF next IFD offset is truncated".into()))?;
            info.read_u64(raw)
        } else {
            let mut raw = [0_u8; 4];
            reader
                .read_exact(&mut raw)
                .map_err(|_| Error::Decode("TIFF next IFD offset is truncated".into()))?;
            u64::from(info.read_u32(raw))
        };
        ifd_count += 1;
    }

    reader
        .rewind()
        .map_err(|error| Error::Decode(format!("could not rewind TIFF stream: {error}")))?;
    Ok(())
}

fn enforce_png_icc_limit(reader: &mut (impl Read + Seek)) -> Result<(), Error> {
    let mut signature = [0_u8; 8];
    if reader.read_exact(&mut signature).is_err() || signature != *PNG_SIGNATURE {
        return Ok(());
    }

    let mut saw_icc = false;
    let mut saw_exif = false;
    let mut text_bytes = 0_u64;
    let mut metadata_chunks = 0_usize;
    let mut data_chunks = 0_usize;
    loop {
        let mut header = [0_u8; 8];
        if reader.read_exact(&mut header).is_err() {
            return Ok(());
        }
        let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
        let kind = [header[4], header[5], header[6], header[7]];
        if matches!(&kind, b"IDAT" | b"fdAT") {
            data_chunks = data_chunks.saturating_add(1);
            if data_chunks > MAX_PNG_DATA_CHUNKS {
                return Err(Error::Decode(
                    "PNG contains too many image data chunks".into(),
                ));
            }
        } else {
            metadata_chunks = metadata_chunks.saturating_add(1);
            if metadata_chunks > MAX_CONTAINER_CHUNKS {
                return Err(Error::Decode(
                    "PNG contains too many chunks before image data".into(),
                ));
            }
        }
        if matches!(&kind, b"tEXt" | b"zTXt" | b"iTXt") {
            text_bytes = text_bytes
                .checked_add(u64::from(length))
                .ok_or_else(|| Error::Decode("PNG text metadata length overflowed".into()))?;
            if u64::from(length) > MAX_PNG_TEXT_BYTES || text_bytes > MAX_PNG_TEXT_BYTES {
                return Err(Error::Decode(
                    "PNG text metadata exceeds safety limit".into(),
                ));
            }
        }
        if &kind == b"eXIf" {
            if saw_exif {
                return Err(Error::Decode(
                    "PNG contains multiple embedded EXIF payloads".into(),
                ));
            }
            saw_exif = true;
            if u64::from(length) > crate::image_info::MAX_EXIF_BYTES {
                return Err(Error::Decode(
                    "PNG EXIF payload exceeds safety limit".into(),
                ));
            }
        }
        if &kind == b"iCCP" {
            if saw_icc {
                return Err(Error::Decode(
                    "PNG contains multiple embedded ICC profiles".into(),
                ));
            }
            saw_icc = true;
            let length = usize::try_from(length)
                .map_err(|_| Error::Decode("PNG ICC chunk exceeds safety limit".into()))?;
            if length > MAX_PNG_ICC_CHUNK_BYTES {
                return Err(Error::Decode("PNG ICC chunk exceeds safety limit".into()));
            }
            let mut payload = Vec::new();
            payload
                .try_reserve_exact(length)
                .map_err(|_| Error::Decode("not enough memory for bounded PNG ICC data".into()))?;
            payload.resize(length, 0);
            if reader.read_exact(&mut payload).is_err() {
                return Ok(());
            }
            validate_compressed_png_icc(&payload)?;
        } else if reader
            .seek(std::io::SeekFrom::Current(i64::from(length)))
            .is_err()
        {
            return Ok(());
        }

        if reader.seek(std::io::SeekFrom::Current(4)).is_err() {
            return Ok(());
        }
        if &kind == b"IEND" {
            return Ok(());
        }
    }
}

fn read_next_jpeg_marker(
    reader: &mut (impl Read + Seek),
    pending_marker: &mut Option<u8>,
    scanned_bytes: &mut u64,
) -> Result<Option<u8>, Error> {
    if let Some(marker) = pending_marker.take() {
        return Ok(Some(marker));
    }
    let mut byte = [0_u8; 1];
    loop {
        if reader.read_exact(&mut byte).is_err() {
            return Ok(None);
        }
        *scanned_bytes = scanned_bytes.saturating_add(1);
        if *scanned_bytes > JPEG_EOI_MAX_STREAM {
            return Err(Error::Decode("JPEG stream exceeds safety limit".into()));
        }
        if byte[0] == 0xff {
            break;
        }
    }
    loop {
        if reader.read_exact(&mut byte).is_err() {
            return Ok(None);
        }
        *scanned_bytes = scanned_bytes.saturating_add(1);
        if *scanned_bytes > JPEG_EOI_MAX_STREAM {
            return Err(Error::Decode("JPEG stream exceeds safety limit".into()));
        }
        if byte[0] != 0xff {
            return Ok(Some(byte[0]));
        }
    }
}

fn read_sos_components_and_skip_header(reader: &mut (impl Read + Seek)) -> Option<u8> {
    let mut len_buf = [0_u8; 2];
    reader.read_exact(&mut len_buf).ok()?;
    let length = u16::from_be_bytes(len_buf);
    if length < 3 {
        return None;
    }
    let mut ns = [0_u8; 1];
    reader.read_exact(&mut ns).ok()?;
    reader.seek_relative(i64::from(length - 3)).ok()?;
    Some(ns[0])
}

#[derive(Default)]
struct JpegMetadataTotals {
    icc: u64,
    exif: u64,
    comment: u64,
    total: u64,
}

fn account_jpeg_metadata_segment(
    reader: &mut (impl Read + Seek),
    marker: u8,
    payload_len: u64,
    max_icc: u64,
    totals: &mut JpegMetadataTotals,
) -> Result<Option<u64>, Error> {
    totals.total = totals.total.saturating_add(payload_len);
    if totals.total > MAX_JPEG_METADATA_BYTES {
        return Err(Error::Decode(
            "JPEG embedded metadata exceeds safety limit".into(),
        ));
    }
    if marker == 0xfe {
        totals.comment = totals.comment.saturating_add(payload_len);
        if totals.comment > MAX_JPEG_COMMENT_BYTES {
            return Err(Error::Decode(
                "JPEG comment metadata exceeds safety limit".into(),
            ));
        }
        return Ok(Some(0));
    }
    if marker == 0xe1 && payload_len >= 6 {
        let mut prefix = [0_u8; 6];
        if reader.read_exact(&mut prefix).is_err() {
            return Ok(None);
        }
        if &prefix == b"Exif\0\0" {
            totals.exif = totals.exif.saturating_add(payload_len - 6);
            if totals.exif > crate::image_info::MAX_EXIF_BYTES {
                return Err(Error::Decode(
                    "JPEG EXIF payload exceeds safety limit".into(),
                ));
            }
        }
        return Ok(Some(6));
    }
    if marker == 0xe2 && payload_len >= 14 {
        let mut prefix = [0_u8; 12];
        if reader.read_exact(&mut prefix).is_err() {
            return Ok(None);
        }
        if &prefix == b"ICC_PROFILE\0" {
            totals.icc = totals.icc.saturating_add(payload_len - 14);
            if totals.icc > max_icc {
                return Err(Error::Decode(
                    "JPEG ICC profile exceeds safety limit".into(),
                ));
            }
        }
        return Ok(Some(12));
    }
    Ok(Some(0))
}

/// Return candidate single-scan dimensions for an early scaling decision.
/// The decoder still checks the encoded frame and all limits independently.
fn enforce_jpeg_metadata_limit(
    reader: &mut (impl Read + Seek),
) -> Result<Option<(u32, u32)>, Error> {
    let mut soi = [0_u8; 2];
    if reader.read_exact(&mut soi).is_err() || soi != [0xff, 0xd8] {
        return Ok(None);
    }

    let mut totals = JpegMetadataTotals::default();
    let mut is_progressive = false;
    let mut candidate = None;
    let mut frame_components: Option<u8> = None;
    let mut pending_marker: Option<u8> = None;
    let mut entropy_scanned_bytes = 2_u64;
    let max_icc = u64::try_from(MAX_ICC_PROFILE_BYTES).unwrap_or(u64::MAX);

    for _ in 0..MAX_CONTAINER_CHUNKS {
        let Some(marker) =
            read_next_jpeg_marker(reader, &mut pending_marker, &mut entropy_scanned_bytes)?
        else {
            return Ok(None);
        };
        if marker == 0xd9 {
            return Ok(None);
        }
        is_progressive |= matches!(marker, 0xc2 | 0xc6 | 0xca | 0xce);
        if marker == 0xda {
            let Some(scan_components) = read_sos_components_and_skip_header(reader) else {
                return Ok(None);
            };
            let multi_scan =
                is_progressive || frame_components.is_some_and(|total| scan_components < total);
            if !multi_scan {
                return Ok(candidate.filter(|_| frame_components == Some(scan_components)));
            }
            candidate = None;
            let Some(next) = scan_jpeg_entropy_to_next_marker(reader, &mut entropy_scanned_bytes)?
            else {
                return Ok(None);
            };
            pending_marker = Some(next);
            continue;
        }
        if matches!(marker, 0x00 | 0x01 | 0xd0..=0xd8) {
            continue;
        }
        let mut len_buf = [0_u8; 2];
        if reader.read_exact(&mut len_buf).is_err() {
            return Ok(None);
        }
        let length = u16::from_be_bytes(len_buf);
        if length < 2 {
            return Ok(None);
        }
        let payload_len = u64::from(length - 2);
        let consumed = if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf)
            && payload_len >= 6
        {
            let mut sof = [0_u8; 6];
            if reader.read_exact(&mut sof).is_err() {
                return Ok(None);
            }
            candidate = if frame_components.is_none() && matches!(marker, 0xc0 | 0xc1) {
                let height = u16::from_be_bytes([sof[1], sof[2]]);
                let width = u16::from_be_bytes([sof[3], sof[4]]);
                Some((u32::from(width), u32::from(height)))
            } else {
                None
            };
            frame_components = Some(sof[5]);
            6
        } else if matches!(marker, 0xe0..=0xef | 0xfe) {
            let Some(consumed) =
                account_jpeg_metadata_segment(reader, marker, payload_len, max_icc, &mut totals)?
            else {
                return Ok(None);
            };
            consumed
        } else {
            0
        };
        let Ok(offset) = i64::try_from(payload_len.saturating_sub(consumed)) else {
            return Ok(None);
        };
        if reader.seek_relative(offset).is_err() {
            return Ok(None);
        }
    }
    Err(Error::Decode(
        "JPEG contains too many header segments".into(),
    ))
}

fn scan_jpeg_entropy_to_next_marker(
    reader: &mut (impl Read + Seek),
    scanned_bytes: &mut u64,
) -> Result<Option<u8>, Error> {
    let mut buf = [0_u8; 16 * 1024];
    let mut saw_ff = false;
    loop {
        let Ok(read) = reader.read(&mut buf) else {
            return Ok(None);
        };
        if read == 0 {
            return Ok(None);
        }
        for (index, &byte) in buf[..read].iter().enumerate() {
            if saw_ff {
                if byte == 0xff {
                    continue;
                }
                saw_ff = false;
                if matches!(byte, 0x00 | 0x01 | 0xd0..=0xd8) {
                    continue;
                }
                let unread = read - index - 1;
                if unread > 0 {
                    let back = i64::try_from(unread).unwrap_or(0);
                    if reader.seek_relative(-back).is_err() {
                        return Ok(None);
                    }
                }
                *scanned_bytes = scanned_bytes.saturating_add((index + 1) as u64);
                if *scanned_bytes > JPEG_EOI_MAX_STREAM {
                    return Err(Error::Decode("JPEG stream exceeds safety limit".into()));
                }
                return Ok(Some(byte));
            }
            if byte == 0xff {
                saw_ff = true;
            }
        }
        *scanned_bytes = scanned_bytes.saturating_add(read as u64);
        if *scanned_bytes > JPEG_EOI_MAX_STREAM {
            return Err(Error::Decode("JPEG stream exceeds safety limit".into()));
        }
    }
}

fn enforce_webp_icc_limit(reader: &mut (impl Read + Seek)) -> Result<(), Error> {
    let file_len = reader
        .seek(std::io::SeekFrom::End(0))
        .map_err(|error| Error::Decode(format!("could not inspect WebP metadata: {error}")))?;
    if file_len < 12 {
        return Ok(());
    }
    reader
        .seek(std::io::SeekFrom::Start(12))
        .map_err(|error| Error::Decode(format!("could not inspect WebP metadata: {error}")))?;

    let mut saw_icc = false;
    let mut saw_exif = false;
    let mut vp8x_header: Option<WebpVp8xHeader> = None;
    for chunk_index in 0..MAX_CONTAINER_CHUNKS {
        let mut header = [0_u8; 8];
        if reader.read_exact(&mut header).is_err() {
            return Ok(());
        }
        let kind = &header[..4];
        let length = u64::from(u32::from_le_bytes([
            header[4], header[5], header[6], header[7],
        ]));
        validate_webp_metadata_chunk(kind, length, &mut saw_icc, &mut saw_exif)?;

        let padded = length
            .checked_add(length % 2)
            .ok_or_else(|| Error::Decode("WebP chunk length overflowed".into()))?;
        let position = reader
            .stream_position()
            .map_err(|error| Error::Decode(format!("could not inspect WebP metadata: {error}")))?;
        let Some(end) = position.checked_add(length) else {
            return Err(Error::Decode("WebP chunk length overflowed".into()));
        };
        let Some(next) = position.checked_add(padded) else {
            return Err(Error::Decode("WebP chunk length overflowed".into()));
        };
        let keep_going = validate_webp_payload_chunk(
            reader,
            kind,
            WebpChunkSpan {
                index: chunk_index,
                length,
                end,
                next,
                file_len,
            },
            &mut vp8x_header,
        )?;
        if !keep_going {
            return Ok(());
        }
        reader
            .seek(std::io::SeekFrom::Start(next))
            .map_err(|error| Error::Decode(format!("could not inspect WebP metadata: {error}")))?;
    }
    Err(Error::Decode("WebP contains too many chunks".into()))
}

#[derive(Clone, Copy)]
struct WebpVp8xHeader {
    canvas_width: u32,
    canvas_height: u32,
    has_animation: bool,
}

#[derive(Clone, Copy)]
struct WebpChunkSpan {
    index: usize,
    length: u64,
    end: u64,
    next: u64,
    file_len: u64,
}

fn validate_webp_payload_chunk(
    reader: &mut (impl Read + Seek),
    kind: &[u8],
    span: WebpChunkSpan,
    vp8x_header: &mut Option<WebpVp8xHeader>,
) -> Result<bool, Error> {
    if kind == b"VP8X" {
        if span.index != 0 || vp8x_header.is_some() {
            return Err(Error::Decode(
                "WebP VP8X header must appear once as the first chunk".into(),
            ));
        }
        *vp8x_header = Some(read_webp_vp8x_header(
            reader,
            span.length,
            span.end,
            span.file_len,
        )?);
        return Ok(span.next <= span.file_len);
    }
    if kind == b"ALPH" {
        if span.end > span.file_len {
            return Err(Error::Decode("WebP alpha chunk is truncated".into()));
        }
        let Some(vp8x) = *vp8x_header else {
            return Err(Error::Decode(
                "WebP alpha chunk requires a valid VP8X header".into(),
            ));
        };
        validate_webp_alph_chunk(reader, span.length, vp8x.canvas_width, vp8x.canvas_height)?;
        return Ok(span.next <= span.file_len);
    }
    if kind == b"VP8L" {
        if span.end > span.file_len {
            return Err(Error::Decode("WebP VP8L frame is truncated".into()));
        }
        validate_webp_vp8l_chunk(reader, span.length, None)?;
        return Ok(span.next <= span.file_len);
    }
    if kind == b"ANMF" {
        if span.end > span.file_len {
            return Err(Error::Decode("WebP animation frame is truncated".into()));
        }
        let Some(vp8x) = *vp8x_header else {
            return Err(Error::Decode(
                "WebP animation frame requires an animated VP8X header".into(),
            ));
        };
        if !vp8x.has_animation {
            return Err(Error::Decode(
                "WebP animation frame requires an animated VP8X header".into(),
            ));
        }
        validate_webp_anmf_chunk(reader, span.length, vp8x.canvas_width, vp8x.canvas_height)?;
        if span.next > span.file_len {
            return Ok(false);
        }
        // `image-webp` advances `next_frame_start` by `anmf_size + 8` without
        // rounding odd lengths to even, so an odd-length non-final ANMF chunk
        // would desynchronize later frames from this preflight.
        if !span.length.is_multiple_of(2) && span.next < span.file_len {
            return Err(Error::Decode(
                "WebP animation frame length must be even before following chunks".into(),
            ));
        }
        return Ok(true);
    }
    Ok(span.next <= span.file_len)
}

fn validate_webp_metadata_chunk(
    kind: &[u8],
    length: u64,
    saw_icc: &mut bool,
    saw_exif: &mut bool,
) -> Result<(), Error> {
    if kind == b"ICCP" {
        if *saw_icc {
            return Err(Error::Decode(
                "WebP contains multiple embedded ICC profiles".into(),
            ));
        }
        *saw_icc = true;
        if length > u64::try_from(MAX_ICC_PROFILE_BYTES).unwrap_or(u64::MAX) {
            return Err(Error::Decode(
                "WebP ICC profile exceeds safety limit".into(),
            ));
        }
    } else if kind == b"EXIF" {
        if *saw_exif {
            return Err(Error::Decode(
                "WebP contains multiple embedded EXIF payloads".into(),
            ));
        }
        *saw_exif = true;
        if length > crate::image_info::MAX_EXIF_BYTES {
            return Err(Error::Decode(
                "WebP EXIF payload exceeds safety limit".into(),
            ));
        }
    }
    Ok(())
}

fn read_webp_vp8x_header(
    reader: &mut impl Read,
    length: u64,
    end: u64,
    file_len: u64,
) -> Result<WebpVp8xHeader, Error> {
    if length < 10 || end > file_len {
        return Err(Error::Decode("WebP VP8X header is truncated".into()));
    }
    let mut vp8x = [0_u8; 10];
    reader
        .read_exact(&mut vp8x)
        .map_err(|_| Error::Decode("WebP VP8X header is truncated".into()))?;
    let canvas_width = u32::from_le_bytes([vp8x[4], vp8x[5], vp8x[6], 0]) + 1;
    let canvas_height = u32::from_le_bytes([vp8x[7], vp8x[8], vp8x[9], 0]) + 1;
    validate_dimensions(canvas_width, canvas_height)?;
    Ok(WebpVp8xHeader {
        canvas_width,
        canvas_height,
        has_animation: (vp8x[0] & 0x02) != 0,
    })
}

/// Validate animated WebP `ANMF` sub-chunks before handing them to `image-webp`.
///
/// In particular, `image-webp`'s `ALPH + VP8 ` path does not verify that the
/// sub-chunk following `ALPH` is `VP8 ` or that the decoded VP8 frame matches
/// the `ANMF` header dimensions, which can panic on out-of-bounds indexing.
fn validate_webp_anmf_chunk(
    reader: &mut (impl Read + Seek),
    anmf_len: u64,
    canvas_width: u32,
    canvas_height: u32,
) -> Result<(), Error> {
    if anmf_len < 24 {
        return Err(Error::Decode("WebP animation frame is truncated".into()));
    }
    let mut frame_header = [0_u8; 16];
    reader
        .read_exact(&mut frame_header)
        .map_err(|_| Error::Decode("WebP animation frame header is truncated".into()))?;
    let frame_x = u64::from(u32::from_le_bytes([
        frame_header[0],
        frame_header[1],
        frame_header[2],
        0,
    ]))
    .saturating_mul(2);
    let frame_y = u64::from(u32::from_le_bytes([
        frame_header[3],
        frame_header[4],
        frame_header[5],
        0,
    ]))
    .saturating_mul(2);
    let frame_width =
        u32::from_le_bytes([frame_header[6], frame_header[7], frame_header[8], 0]) + 1;
    let frame_height =
        u32::from_le_bytes([frame_header[9], frame_header[10], frame_header[11], 0]) + 1;
    validate_dimensions(frame_width, frame_height)?;
    if frame_x.saturating_add(u64::from(frame_width)) > u64::from(canvas_width)
        || frame_y.saturating_add(u64::from(frame_height)) > u64::from(canvas_height)
    {
        return Err(Error::Decode(
            "WebP animation frame exceeds VP8X canvas bounds".into(),
        ));
    }

    let remaining = anmf_len - 16;
    let mut sub_header = [0_u8; 8];
    reader
        .read_exact(&mut sub_header)
        .map_err(|_| Error::Decode("WebP animation frame sub-chunk header is truncated".into()))?;
    let sub_kind = [sub_header[0], sub_header[1], sub_header[2], sub_header[3]];
    let sub_len = u64::from(u32::from_le_bytes([
        sub_header[4],
        sub_header[5],
        sub_header[6],
        sub_header[7],
    ]));
    let Some(sub_padded) = sub_len.checked_add(sub_len % 2) else {
        return Err(Error::Decode(
            "WebP animation frame length overflowed".into(),
        ));
    };
    if sub_len.saturating_add(8) > remaining {
        return Err(Error::Decode(
            "WebP animation frame sub-chunk exceeds frame length".into(),
        ));
    }

    match &sub_kind {
        b"VP8 " => validate_webp_vp8_dimensions(reader, sub_len, frame_width, frame_height),
        b"VP8L" => validate_webp_vp8l_chunk(reader, sub_len, Some((frame_width, frame_height))),
        b"ALPH" => validate_webp_anmf_alph_then_vp8(
            reader,
            sub_len,
            sub_padded,
            remaining,
            frame_width,
            frame_height,
        ),
        _ => Err(Error::Decode(
            "WebP animation frame payload chunk is invalid".into(),
        )),
    }
}

fn validate_webp_anmf_alph_then_vp8(
    reader: &mut (impl Read + Seek),
    sub_len: u64,
    sub_padded: u64,
    remaining: u64,
    frame_width: u32,
    frame_height: u32,
) -> Result<(), Error> {
    if sub_padded.saturating_add(16) > remaining {
        return Err(Error::Decode(
            "WebP animation alpha chunk is missing its VP8 frame".into(),
        ));
    }
    let alph_start = reader
        .stream_position()
        .map_err(|_| Error::Decode("WebP animation alpha chunk is truncated".into()))?;
    validate_webp_alph_chunk(reader, sub_len, frame_width, frame_height)?;
    let Some(after_alph) = alph_start.checked_add(sub_padded) else {
        return Err(Error::Decode("WebP alpha chunk length overflowed".into()));
    };
    reader
        .seek(SeekFrom::Start(after_alph))
        .map_err(|_| Error::Decode("WebP animation alpha chunk is truncated".into()))?;
    let mut next_header = [0_u8; 8];
    reader
        .read_exact(&mut next_header)
        .map_err(|_| Error::Decode("WebP animation VP8 header is truncated".into()))?;
    let next_kind = [
        next_header[0],
        next_header[1],
        next_header[2],
        next_header[3],
    ];
    let next_len = u64::from(u32::from_le_bytes([
        next_header[4],
        next_header[5],
        next_header[6],
        next_header[7],
    ]));
    if &next_kind != b"VP8 " {
        return Err(Error::Decode(
            "WebP animation alpha chunk must be followed by a VP8 frame".into(),
        ));
    }
    if sub_padded.saturating_add(16).saturating_add(next_len) > remaining {
        return Err(Error::Decode(
            "WebP animation VP8 frame exceeds ANMF length".into(),
        ));
    }
    validate_webp_vp8_dimensions(reader, next_len, frame_width, frame_height)
}

fn validate_webp_vp8_dimensions(
    reader: &mut impl Read,
    chunk_len: u64,
    expected_width: u32,
    expected_height: u32,
) -> Result<(), Error> {
    if chunk_len < 10 {
        return Err(Error::Decode(
            "WebP animation VP8 frame is truncated".into(),
        ));
    }
    let mut hdr = [0_u8; 10];
    reader
        .read_exact(&mut hdr)
        .map_err(|_| Error::Decode("WebP animation VP8 frame is truncated".into()))?;
    if (hdr[0] & 1) != 0 || hdr[3..6] != [0x9d, 0x01, 0x2a] {
        return Err(Error::Decode(
            "WebP animation VP8 frame header is invalid".into(),
        ));
    }
    let width = u32::from(u16::from_le_bytes([hdr[6], hdr[7]]) & 0x3fff);
    let height = u32::from(u16::from_le_bytes([hdr[8], hdr[9]]) & 0x3fff);
    if width != expected_width || height != expected_height {
        return Err(Error::Decode(
            "WebP animation frame dimensions do not match VP8 bitstream".into(),
        ));
    }
    Ok(())
}

/// Bound a lossless WebP (`VP8L`) chunk before handing it to `image-webp`.
///
/// Validates the 5-byte VP8L header (signature, zero version bits, and safe
/// dimensions) and caps the bitstream byte length relative to the decoded pixel
/// count to stop tiny-frame Huffman / bitstream bombs. Large-dimension
/// `image-webp` meta-Huffman allocation tracking remains an upstream limit.
fn validate_webp_vp8l_chunk(
    reader: &mut impl Read,
    chunk_len: u64,
    expected_dimensions: Option<(u32, u32)>,
) -> Result<(), Error> {
    if chunk_len < 5 {
        return Err(Error::Decode("WebP VP8L frame is truncated".into()));
    }
    let mut hdr = [0_u8; 5];
    reader
        .read_exact(&mut hdr)
        .map_err(|_| Error::Decode("WebP VP8L frame is truncated".into()))?;
    if hdr[0] != 0x2f {
        return Err(Error::Decode("WebP VP8L frame header is invalid".into()));
    }
    let bits = u32::from_le_bytes([hdr[1], hdr[2], hdr[3], hdr[4]]);
    let version = (bits >> 29) & 0x7;
    if version != 0 {
        return Err(Error::Decode("WebP VP8L version is unsupported".into()));
    }
    let width = (bits & 0x3fff) + 1;
    let height = ((bits >> 14) & 0x3fff) + 1;
    validate_dimensions(width, height)?;
    if let Some((expected_width, expected_height)) = expected_dimensions
        && (width != expected_width || height != expected_height)
    {
        return Err(Error::Decode(
            "WebP animation frame dimensions do not match VP8L bitstream".into(),
        ));
    }
    let max_chunk_bytes = 8_192_u64.max(
        u64::from(width)
            .saturating_mul(u64::from(height))
            .saturating_mul(8),
    );
    if chunk_len > max_chunk_bytes {
        return Err(Error::Decode("WebP VP8L chunk exceeds safety limit".into()));
    }
    Ok(())
}

/// Bound a WebP `ALPH` chunk (top-level or inside `ANMF`) before handing it to
/// `image-webp`. Lossless alpha (`compression == 1`) runs the VP8L Huffman
/// decoder without consulting `memory_limit`, so small-frame lossless alpha
/// payloads must be area-bounded just like `VP8L`.
fn validate_webp_alph_chunk(
    reader: &mut impl Read,
    chunk_len: u64,
    expected_width: u32,
    expected_height: u32,
) -> Result<(), Error> {
    if chunk_len < 1 {
        return Err(Error::Decode("WebP alpha chunk is truncated".into()));
    }
    let mut flags = [0_u8; 1];
    reader
        .read_exact(&mut flags)
        .map_err(|_| Error::Decode("WebP alpha chunk is truncated".into()))?;
    // Per RFC 9649 section 3.3, readers ignore the two reserved MSBs and check
    // compression method in bits 0..2.
    let compression = flags[0] & 0x3;
    let pixels = u64::from(expected_width).saturating_mul(u64::from(expected_height));
    match compression {
        0 => {
            let expected_len = pixels
                .checked_add(1)
                .ok_or_else(|| Error::Decode("WebP alpha dimensions overflowed".into()))?;
            if chunk_len != expected_len {
                return Err(Error::Decode(
                    "WebP uncompressed alpha chunk length does not match frame size".into(),
                ));
            }
        }
        1 => {
            let max_chunk_bytes = 4_096_u64.max(pixels.saturating_mul(2));
            if chunk_len > max_chunk_bytes {
                return Err(Error::Decode(
                    "WebP lossless alpha chunk exceeds safety limit".into(),
                ));
            }
        }
        _ => {
            return Err(Error::Decode(
                "WebP alpha chunk compression method is unsupported".into(),
            ));
        }
    }
    Ok(())
}

fn validate_compressed_png_icc(payload: &[u8]) -> Result<(), Error> {
    let Some(name_end) = payload.iter().position(|byte| *byte == 0) else {
        return Ok(());
    };
    let Some((&compression_method, compressed)) = payload[name_end + 1..].split_first() else {
        return Ok(());
    };
    if compression_method != 0 {
        return Ok(());
    }

    let decoder = flate2::read::ZlibDecoder::new(compressed);
    let limit = u64::try_from(MAX_ICC_PROFILE_BYTES)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut bounded = decoder.take(limit);
    let mut profile = Vec::new();
    profile
        .try_reserve_exact(MAX_ICC_PROFILE_BYTES.min(64 * 1024))
        .map_err(|_| Error::Decode("not enough memory for bounded PNG ICC data".into()))?;
    if bounded.read_to_end(&mut profile).is_err() {
        return Ok(());
    }
    if profile.len() > MAX_ICC_PROFILE_BYTES {
        return Err(Error::Decode("PNG ICC profile exceeds safety limit".into()));
    }
    Ok(())
}

/// Exercise auxiliary in-memory parsers (animation, multi-page containers,
/// bounded EXIF, JPEG/XMP ratings, and ICC profile validation) from fuzz
/// targets and unit tests.
#[doc(hidden)]
pub fn fuzz_auxiliary_decoders(selector: u8, payload: &[u8]) {
    match selector % 5 {
        0 => {
            let _ = crate::animated::DecodedAnimation::decode_from_memory(payload);
        }
        1 => {
            let _ = crate::pages::DecodedPages::decode_from_memory(payload);
        }
        2 => {
            let _ =
                crate::image_info::load_bounded_metadata_from_file(std::io::Cursor::new(payload));
        }
        3 => {
            crate::ratings::inspect_rating_bytes(payload);
        }
        _ => {
            let _ = crate::color::validate_icc_profile_structure(payload);
            let _ = crate::color::parse_bounded_icc_profile(payload);
        }
    }
}

fn validate_dimensions(width: u32, height: u32) -> Result<usize, Error> {
    viewr_protocol::checked_rgba_len(width, height)
        .map_err(|error| Error::Decode(error.to_string()))
}

const MAX_JXL_CONTAINER_BOXES: usize = 1024;
const MAX_JXL_FRAMES: usize = 1024;
const OPENEXR_MAGIC: [u8; 4] = [0x76, 0x2f, 0x31, 0x01];
const MAX_EXR_HEADER_BYTES: usize = 4 * 1024 * 1024;
const MAX_EXR_PARTS: usize = 64;
const MAX_EXR_ATTRIBUTES_PER_PART: usize = 512;
const MAX_EXR_CHANNELS: usize = 64;
const MAX_EXR_CHUNKS: u64 = 262_144;
// Bound single compressed OpenEXR block/tile allocations (`exr` pre-allocates
// `Vec::with_capacity(data_size)` up to `Header::max_block_byte_size()`).
const MAX_EXR_BLOCK_BYTES: u64 = 32 * 1024 * 1024;
// `exr`'s `unpack_rle_tokens` uses `!= expected_byte_size`, allowing up to 64x
// memory amplification on overshoot. Cap RLE blocks to 1 MiB (<= 64 MiB worst
// case), which still permits full 65,535px RGBA f32 scanlines and 256x256 tiles.
const MAX_EXR_RLE_BLOCK_BYTES: u64 = 1024 * 1024;

fn validate_jxl_loaded_frames(image: &jxl_oxide::JxlImage) -> Result<(), Error> {
    let loaded_frames = image.num_loaded_frames();
    if loaded_frames > MAX_JXL_FRAMES {
        return Err(Error::Decode(
            "JXL frame count exceeds safety limits".into(),
        ));
    }
    for index in 0..loaded_frames {
        let Some(frame) = image.frame(index) else {
            continue;
        };
        let header = frame.header();
        validate_dimensions(header.width, header.height)?;
        // `jxl-frame` 0.13.3 `Patches::parse` has an untracked u32 wraparound
        // plus LZ77 multi-GiB heap allocation even on tiny (e.g. 8x4) frames,
        // and `Splines::estimate_area` overflows on `quant_adjust == i32::MIN`
        // regardless of frame size; block both unconditionally until upstream
        // fixes #371.
        if header.flags.patches() {
            return Err(Error::Decode(
                "JXL patches feature is disabled for safety".into(),
            ));
        }
        if header.flags.splines() {
            return Err(Error::Decode(
                "JXL splines feature is disabled for safety".into(),
            ));
        }
    }
    Ok(())
}

fn read_bounded_jxl_bytes(reader: impl Read) -> Result<Vec<u8>, Error> {
    let limit = viewr_protocol::MAX_ENCODED_INPUT_BYTES;
    let mut data = Vec::new();
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut data)
        .map_err(|e| Error::Decode(format!("failed to init JXL decoder: {e}")))?;
    if data.len() as u64 > limit {
        return Err(Error::Decode(
            "failed to init JXL decoder: JXL input exceeds safety limit".into(),
        ));
    }
    Ok(data)
}

fn parse_jxl_box_header(data: &[u8], offset: usize) -> Result<([u8; 4], usize, usize), Error> {
    let header = data.get(offset..offset + 8).ok_or_else(|| {
        Error::Decode("failed to init JXL decoder: truncated JXL box header".into())
    })?;
    let raw_size = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
    let box_type = [header[4], header[5], header[6], header[7]];
    let (payload_start, box_end) = match raw_size {
        0 => (offset + 8, data.len()),
        1 => {
            let ext = data.get(offset + 8..offset + 16).ok_or_else(|| {
                Error::Decode("failed to init JXL decoder: truncated JXL extended box size".into())
            })?;
            let large_size = usize::try_from(u64::from_be_bytes(
                ext.try_into().expect("8-byte extended box size"),
            ))
            .map_err(|_| {
                Error::Decode("failed to init JXL decoder: JXL box size overflow".into())
            })?;
            if large_size < 16 {
                return Err(Error::Decode(
                    "failed to init JXL decoder: invalid JXL extended box size".into(),
                ));
            }
            let end = offset.checked_add(large_size).ok_or_else(|| {
                Error::Decode("failed to init JXL decoder: JXL box end overflow".into())
            })?;
            (offset + 16, end)
        }
        size if size >= 8 => {
            let end = offset.checked_add(size as usize).ok_or_else(|| {
                Error::Decode("failed to init JXL decoder: JXL box end overflow".into())
            })?;
            (offset + 8, end)
        }
        _ => {
            return Err(Error::Decode(
                "failed to init JXL decoder: invalid JXL box size".into(),
            ));
        }
    };
    if box_end > data.len() || payload_start > box_end {
        return Err(Error::Decode(
            "failed to init JXL decoder: truncated JXL container box".into(),
        ));
    }
    Ok((box_type, payload_start, box_end))
}

/// Extract only raw `jxlc`/`jxlp` codestream payload bytes from an ISOBMFF JXL
/// container so auxiliary `brob` (Brotli-compressed metadata) boxes are never
/// decompressed into unbounded memory.
fn extract_jxl_codestream_from_container(data: &[u8]) -> Result<Vec<u8>, Error> {
    let mut offset = 0usize;
    let mut boxes = 0usize;
    let mut codestream = Vec::new();
    let mut saw_complete_box = false;
    let mut saw_partial_box = false;
    let mut next_partial_index = 0u32;
    let mut saw_last_partial = false;

    while offset < data.len() {
        boxes += 1;
        if boxes > MAX_JXL_CONTAINER_BOXES {
            return Err(Error::Decode(
                "failed to init JXL decoder: JXL container has too many boxes".into(),
            ));
        }
        let (box_type, payload_start, box_end) = parse_jxl_box_header(data, offset)?;
        let payload = &data[payload_start..box_end];
        match &box_type {
            b"jxlc" => {
                if saw_complete_box || saw_partial_box {
                    return Err(Error::Decode(
                        "failed to init JXL decoder: duplicate JXL codestream box".into(),
                    ));
                }
                saw_complete_box = true;
                codestream.try_reserve(payload.len()).map_err(|_| {
                    Error::Decode("failed to init JXL decoder: out of memory".into())
                })?;
                codestream.extend_from_slice(payload);
            }
            b"jxlp" => {
                if saw_complete_box || saw_last_partial {
                    return Err(Error::Decode(
                        "failed to init JXL decoder: unexpected partial JXL codestream box".into(),
                    ));
                }
                let idx_bytes: [u8; 4] = payload
                    .get(..4)
                    .ok_or_else(|| {
                        Error::Decode(
                            "failed to init JXL decoder: truncated jxlp index header".into(),
                        )
                    })?
                    .try_into()
                    .expect("4-byte jxlp index");
                let raw_index = u32::from_be_bytes(idx_bytes);
                let is_last = (raw_index & 0x8000_0000) != 0;
                let index = raw_index & 0x7fff_ffff;
                if index != next_partial_index {
                    return Err(Error::Decode(
                        "failed to init JXL decoder: out-of-order jxlp box".into(),
                    ));
                }
                next_partial_index = next_partial_index.saturating_add(1);
                saw_partial_box = true;
                saw_last_partial = is_last;
                let chunk = &payload[4..];
                codestream.try_reserve(chunk.len()).map_err(|_| {
                    Error::Decode("failed to init JXL decoder: out of memory".into())
                })?;
                codestream.extend_from_slice(chunk);
            }
            _ => {}
        }
        offset = box_end;
    }

    if codestream.is_empty() {
        return Err(Error::Decode(
            "failed to init JXL decoder: JXL container has no codestream".into(),
        ));
    }
    Ok(codestream)
}

fn validate_jxl_output_layout(
    is_grayscale: bool,
    use_float: bool,
    need_16bit: bool,
    channels: usize,
    sample_count: usize,
) -> Result<(), Error> {
    let supported = if use_float || !is_grayscale {
        matches!(channels, 3 | 4)
    } else {
        matches!(channels, 1 | 2)
    };
    if !supported {
        return Err(Error::Decode(
            "failed to decode JXL: unsupported rendered pixel format".into(),
        ));
    }
    let bytes_per_sample = if use_float {
        std::mem::size_of::<f32>()
    } else if need_16bit {
        std::mem::size_of::<u16>()
    } else {
        std::mem::size_of::<u8>()
    };
    let total_bytes = sample_count
        .checked_mul(bytes_per_sample)
        .and_then(|bytes| u64::try_from(bytes).ok())
        .ok_or_else(|| Error::Decode("failed to decode JXL: pixel buffer overflow".into()))?;
    if total_bytes > viewr_protocol::MAX_RGBA_BYTES {
        return Err(Error::Decode(
            "decoder output allocation exceeds safety limit".into(),
        ));
    }
    Ok(())
}

fn jxl_render_to_dynamic(
    image: &jxl_oxide::JxlImage,
    render: &jxl_oxide::Render,
) -> Result<image::DynamicImage, Error> {
    let mut stream = render.stream();
    let width = stream.width();
    let height = stream.height();
    let channels = usize::try_from(stream.channels())
        .map_err(|_| Error::Decode("failed to decode JXL: invalid channel count".into()))?;
    validate_dimensions(width, height)?;
    let sample_count = usize::try_from(width)
        .ok()
        .and_then(|w| usize::try_from(height).ok().and_then(|h| w.checked_mul(h)))
        .and_then(|px| px.checked_mul(channels))
        .ok_or_else(|| Error::Decode("failed to decode JXL: pixel buffer overflow".into()))?;
    let is_grayscale = image.pixel_format().is_grayscale();
    let bit_depth = &image.image_header().metadata.bit_depth;
    let is_float = matches!(
        bit_depth,
        jxl_oxide::image::BitDepth::FloatSample { .. }
            | jxl_oxide::image::BitDepth::IntegerSample {
                bits_per_sample: 17..,
            }
    );
    let use_float = is_float && !is_grayscale;
    let need_16bit = bit_depth.bits_per_sample() > 8;
    validate_jxl_output_layout(is_grayscale, use_float, need_16bit, channels, sample_count)?;

    let dynamic =
        if use_float {
            let mut buf = Vec::new();
            buf.try_reserve_exact(sample_count)
                .map_err(|_| Error::Decode("failed to decode JXL: out of memory".into()))?;
            buf.resize(sample_count, 0.0f32);
            stream.write_to_buffer(&mut buf);
            match channels {
                3 => image::Rgb32FImage::from_raw(width, height, buf)
                    .map(image::DynamicImage::ImageRgb32F),
                4 => image::Rgba32FImage::from_raw(width, height, buf)
                    .map(image::DynamicImage::ImageRgba32F),
                _ => None,
            }
        } else if need_16bit {
            let mut buf = Vec::new();
            buf.try_reserve_exact(sample_count)
                .map_err(|_| Error::Decode("failed to decode JXL: out of memory".into()))?;
            buf.resize(sample_count, 0u16);
            stream.write_to_buffer(&mut buf);
            match (is_grayscale, channels) {
                (true, 1) => {
                    image::ImageBuffer::<image::Luma<u16>, Vec<u16>>::from_raw(width, height, buf)
                        .map(image::DynamicImage::ImageLuma16)
                }
                (true, 2) => {
                    image::ImageBuffer::<image::LumaA<u16>, Vec<u16>>::from_raw(width, height, buf)
                        .map(image::DynamicImage::ImageLumaA16)
                }
                (false, 3) => {
                    image::ImageBuffer::<image::Rgb<u16>, Vec<u16>>::from_raw(width, height, buf)
                        .map(image::DynamicImage::ImageRgb16)
                }
                (false, 4) => {
                    image::ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_raw(width, height, buf)
                        .map(image::DynamicImage::ImageRgba16)
                }
                _ => None,
            }
        } else {
            let mut buf = Vec::new();
            buf.try_reserve_exact(sample_count)
                .map_err(|_| Error::Decode("failed to decode JXL: out of memory".into()))?;
            buf.resize(sample_count, 0u8);
            stream.write_to_buffer(&mut buf);
            match (is_grayscale, channels) {
                (true, 1) => image::GrayImage::from_raw(width, height, buf)
                    .map(image::DynamicImage::ImageLuma8),
                (true, 2) => image::GrayAlphaImage::from_raw(width, height, buf)
                    .map(image::DynamicImage::ImageLumaA8),
                (false, 3) => image::RgbImage::from_raw(width, height, buf)
                    .map(image::DynamicImage::ImageRgb8),
                (false, 4) => image::RgbaImage::from_raw(width, height, buf)
                    .map(image::DynamicImage::ImageRgba8),
                _ => None,
            }
        };
    dynamic.ok_or_else(|| {
        Error::Decode("failed to decode JXL: unsupported rendered pixel format".into())
    })
}

/// Validate `OpenEXR` `dataWindow`, `channels`, `compression`, and `tiles`
/// attributes before `image::codecs::openexr` parses or decompresses chunks.
/// `OpenExrDecoder` reports only `displayWindow` in `dimensions()`, so an
/// oversized `dataWindow`, deep data, DWA/DWAB compression, or `RipMap` /
/// multi-part chunk explosion would otherwise bypass `decode_limits()`.
fn validate_openexr_header(reader: &mut (impl Read + Seek)) -> Result<(), Error> {
    let mut header_bytes = Vec::new();
    reader
        .take(u64::try_from(MAX_EXR_HEADER_BYTES).unwrap_or(u64::MAX))
        .read_to_end(&mut header_bytes)
        .map_err(|error| Error::Decode(format!("could not inspect OpenEXR header: {error}")))?;
    if header_bytes.len() < 8 || header_bytes[..4] != OPENEXR_MAGIC {
        return Ok(());
    }
    let version_field = u32::from_le_bytes([
        header_bytes[4],
        header_bytes[5],
        header_bytes[6],
        header_bytes[7],
    ]);
    if (version_field & 0x0800) != 0 {
        return Err(Error::Decode(
            "OpenEXR deep data images are not supported".into(),
        ));
    }
    let is_multipart = (version_field & 0x1000) != 0;
    let is_single_layer_tiled = (version_field & 0x0200) != 0;
    let max_parts = if is_multipart { MAX_EXR_PARTS } else { 1 };
    let mut offset = 8usize;
    let mut total_chunks = 0_u64;
    let mut total_layer_bytes = 0_u64;

    for part in 0..max_parts {
        if is_multipart && header_bytes.get(offset) == Some(&0) {
            if part == 0 {
                return Err(Error::Decode("OpenEXR header contains no parts".into()));
            }
            return Ok(());
        }
        let (next_offset, part_chunks, part_layer_bytes) =
            validate_openexr_part_header(&header_bytes, offset, is_single_layer_tiled)?;
        total_chunks = total_chunks
            .checked_add(part_chunks)
            .ok_or_else(|| Error::Decode("OpenEXR chunk count overflowed".into()))?;
        if total_chunks > MAX_EXR_CHUNKS {
            return Err(Error::Decode(
                "OpenEXR total chunk count exceeds safety limits".into(),
            ));
        }
        total_layer_bytes = total_layer_bytes
            .checked_add(part_layer_bytes)
            .ok_or_else(|| Error::Decode("OpenEXR layer size overflowed".into()))?;
        if total_layer_bytes > viewr_protocol::MAX_RGBA_BYTES.saturating_mul(4) {
            return Err(Error::Decode(
                "OpenEXR total pixel allocation exceeds safety limits".into(),
            ));
        }
        offset = next_offset;
    }
    if is_multipart && header_bytes.get(offset) != Some(&0) {
        return Err(Error::Decode(
            "OpenEXR exceeds part count safety limit".into(),
        ));
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct ExrTileDesc {
    width: u64,
    height: u64,
    level_mode: u8,
    rounding_mode: u8,
}

fn exr_scanlines_per_block(compression: Option<u8>) -> Result<u64, Error> {
    match compression {
        Some(0..=2) => Ok(1),
        Some(3 | 5) => Ok(16),
        Some(4 | 6 | 7) | None => Ok(32),
        Some(8 | 9) => Err(Error::Decode(
            "OpenEXR DWA/DWAB compression is not supported".into(),
        )),
        Some(_) => Err(Error::Decode(
            "OpenEXR compression mode is not supported".into(),
        )),
    }
}

fn exr_next_level_dim(size: u64, rounding_mode: u8) -> u64 {
    if rounding_mode == 1 {
        size.div_ceil(2).max(1)
    } else {
        (size / 2).max(1)
    }
}

fn exr_axis_tile_sum(mut size: u64, tile: u64, rounding_mode: u8) -> Result<u64, Error> {
    let mut sum = 0_u64;
    for _ in 0..32 {
        sum = sum
            .checked_add(size.div_ceil(tile))
            .ok_or_else(|| Error::Decode("OpenEXR chunk count overflowed".into()))?;
        if size <= 1 {
            return Ok(sum);
        }
        size = exr_next_level_dim(size, rounding_mode);
    }
    Err(Error::Decode("OpenEXR level count overflowed".into()))
}

fn exr_tile_chunk_count(width: u64, height: u64, tiles: ExrTileDesc) -> Result<u64, Error> {
    if tiles.width == 0 || tiles.height == 0 {
        return Err(Error::Decode(
            "OpenEXR tile dimensions must be non-zero".into(),
        ));
    }
    if tiles.rounding_mode > 1 {
        return Err(Error::Decode(
            "OpenEXR tile rounding mode is invalid".into(),
        ));
    }
    match tiles.level_mode {
        0 => width
            .div_ceil(tiles.width)
            .checked_mul(height.div_ceil(tiles.height))
            .ok_or_else(|| Error::Decode("OpenEXR chunk count overflowed".into())),
        1 => {
            let mut lw = width;
            let mut lh = height;
            let mut chunks = 0_u64;
            for _ in 0..32 {
                let level_chunks = lw
                    .div_ceil(tiles.width)
                    .checked_mul(lh.div_ceil(tiles.height))
                    .ok_or_else(|| Error::Decode("OpenEXR chunk count overflowed".into()))?;
                chunks = chunks
                    .checked_add(level_chunks)
                    .ok_or_else(|| Error::Decode("OpenEXR chunk count overflowed".into()))?;
                if chunks > MAX_EXR_CHUNKS {
                    return Err(Error::Decode(
                        "OpenEXR tile chunk count exceeds safety limits".into(),
                    ));
                }
                if lw <= 1 && lh <= 1 {
                    return Ok(chunks);
                }
                lw = exr_next_level_dim(lw, tiles.rounding_mode);
                lh = exr_next_level_dim(lh, tiles.rounding_mode);
            }
            Err(Error::Decode(
                "OpenEXR mipmap level count overflowed".into(),
            ))
        }
        2 => {
            let x_sum = exr_axis_tile_sum(width, tiles.width, tiles.rounding_mode)?;
            let y_sum = exr_axis_tile_sum(height, tiles.height, tiles.rounding_mode)?;
            x_sum
                .checked_mul(y_sum)
                .ok_or_else(|| Error::Decode("OpenEXR chunk count overflowed".into()))
        }
        _ => Err(Error::Decode("OpenEXR tile level mode is invalid".into())),
    }
}

fn read_cstr_end(bytes: &[u8], start: usize, max_len: usize) -> Option<usize> {
    let limit = start.saturating_add(max_len).min(bytes.len());
    let rel = bytes.get(start..limit)?.iter().position(|&b| b == 0)?;
    Some(start + rel)
}

fn parse_openexr_box2i_size(value: &[u8]) -> Result<(u64, u64), Error> {
    let x_min = i64::from(i32::from_le_bytes([value[0], value[1], value[2], value[3]]));
    let y_min = i64::from(i32::from_le_bytes([value[4], value[5], value[6], value[7]]));
    let x_max = i64::from(i32::from_le_bytes([
        value[8], value[9], value[10], value[11],
    ]));
    let y_max = i64::from(i32::from_le_bytes([
        value[12], value[13], value[14], value[15],
    ]));
    let width = x_max
        .checked_sub(x_min)
        .and_then(|d| d.checked_add(1))
        .and_then(|d| u64::try_from(d).ok())
        .filter(|&w| w > 0)
        .ok_or_else(|| Error::Decode("OpenEXR dataWindow width is invalid".into()))?;
    let height = y_max
        .checked_sub(y_min)
        .and_then(|d| d.checked_add(1))
        .and_then(|d| u64::try_from(d).ok())
        .filter(|&h| h > 0)
        .ok_or_else(|| Error::Decode("OpenEXR dataWindow height is invalid".into()))?;
    Ok((width, height))
}

fn parse_openexr_channels_bpp(value: &[u8]) -> Result<u64, Error> {
    let mut ch_offset = 0usize;
    let mut channels = 0usize;
    let mut bpp = 0u64;
    while ch_offset < value.len() {
        if value[ch_offset] == 0 {
            break;
        }
        channels += 1;
        if channels > MAX_EXR_CHANNELS {
            return Err(Error::Decode(
                "OpenEXR channel count exceeds safety limit".into(),
            ));
        }
        let ch_name_end = read_cstr_end(value, ch_offset, 256)
            .ok_or_else(|| Error::Decode("OpenEXR channel name is invalid".into()))?;
        let meta_start = ch_name_end + 1;
        let meta = value
            .get(meta_start..meta_start + 16)
            .ok_or_else(|| Error::Decode("OpenEXR channel descriptor is truncated".into()))?;
        let pixel_type = i32::from_le_bytes([meta[0], meta[1], meta[2], meta[3]]);
        let sample_bytes = match pixel_type {
            1 => 2u64,
            0 | 2 => 4u64,
            _ => {
                return Err(Error::Decode(
                    "OpenEXR channel uses an unsupported pixel type".into(),
                ));
            }
        };
        bpp = bpp.saturating_add(sample_bytes);
        ch_offset = meta_start + 16;
    }
    if channels == 0 {
        return Err(Error::Decode("OpenEXR header contains no channels".into()));
    }
    Ok(bpp)
}

fn check_openexr_part_limits(
    data_window: Option<(u64, u64)>,
    display_window: Option<(u64, u64)>,
    tile_desc: Option<ExrTileDesc>,
    is_tiled: bool,
    channel_bytes_per_pixel: Option<u64>,
    compression: Option<u8>,
) -> Result<(u64, u64), Error> {
    let (width, height) =
        data_window.ok_or_else(|| Error::Decode("OpenEXR header is missing dataWindow".into()))?;
    if let Some((display_w, display_h)) = display_window {
        let display_pixels = display_w
            .checked_mul(display_h)
            .ok_or_else(|| Error::Decode("OpenEXR displayWindow overflowed".into()))?;
        if display_w > u64::from(MAX_DECODE_DIMENSION)
            || display_h > u64::from(MAX_DECODE_DIMENSION)
            || display_pixels > viewr_protocol::MAX_DECODE_PIXELS
        {
            return Err(Error::Decode(
                "OpenEXR displayWindow exceeds safety limits".into(),
            ));
        }
    }
    let scanlines_per_block = exr_scanlines_per_block(compression)?;
    let pixels = width
        .checked_mul(height)
        .ok_or_else(|| Error::Decode("OpenEXR dataWindow overflowed".into()))?;
    if width > u64::from(MAX_DECODE_DIMENSION)
        || height > u64::from(MAX_DECODE_DIMENSION)
        || pixels > viewr_protocol::MAX_DECODE_PIXELS
    {
        return Err(Error::Decode(
            "OpenEXR dataWindow exceeds safety limits".into(),
        ));
    }
    let bpp = channel_bytes_per_pixel.unwrap_or(16).max(4);
    let max_scanline_block = width
        .checked_mul(scanlines_per_block)
        .and_then(|px| px.checked_mul(bpp))
        .ok_or_else(|| Error::Decode("OpenEXR block size overflowed".into()))?;
    let max_layer_bytes = pixels
        .checked_mul(bpp)
        .ok_or_else(|| Error::Decode("OpenEXR layer size overflowed".into()))?;
    let (chunks, max_block_bytes) = if is_tiled {
        let tiles = tile_desc.ok_or_else(|| {
            Error::Decode("OpenEXR tiled header is missing tiles attribute".into())
        })?;
        if tiles.width == 0
            || tiles.height == 0
            || tiles.width > u64::from(MAX_DECODE_DIMENSION)
            || tiles.height > u64::from(MAX_DECODE_DIMENSION)
        {
            return Err(Error::Decode(
                "OpenEXR tile dimensions exceed safety limits".into(),
            ));
        }
        let max_tile_block = tiles
            .width
            .checked_mul(tiles.height)
            .and_then(|px| px.checked_mul(bpp))
            .ok_or_else(|| Error::Decode("OpenEXR tile block size overflowed".into()))?;
        (exr_tile_chunk_count(width, height, tiles)?, max_tile_block)
    } else {
        (height.div_ceil(scanlines_per_block), max_scanline_block)
    };
    let block_limit = if compression == Some(1) {
        MAX_EXR_RLE_BLOCK_BYTES
    } else {
        MAX_EXR_BLOCK_BYTES
    };
    if max_block_bytes > block_limit
        || max_scanline_block > viewr_protocol::MAX_RGBA_BYTES
        || max_layer_bytes > viewr_protocol::MAX_RGBA_BYTES.saturating_mul(4)
    {
        return Err(Error::Decode(
            "OpenEXR pixel allocation exceeds safety limits".into(),
        ));
    }
    if chunks > MAX_EXR_CHUNKS {
        return Err(Error::Decode(
            "OpenEXR tile chunk count exceeds safety limits".into(),
        ));
    }
    Ok((chunks, max_layer_bytes))
}

#[derive(Default)]
struct OpenExrPartHeader<'a> {
    data_window: Option<(u64, u64)>,
    display_window: Option<(u64, u64)>,
    tile_desc: Option<ExrTileDesc>,
    channel_bytes_per_pixel: Option<u64>,
    compression: Option<u8>,
    part_type: Option<&'a [u8]>,
}

impl<'a> OpenExrPartHeader<'a> {
    fn record_attribute(
        &mut self,
        name: &[u8],
        attr_type: &[u8],
        value: &'a [u8],
    ) -> Result<(), Error> {
        match name {
            b"dataWindow" => {
                if self.data_window.is_some() {
                    return Err(Error::Decode(
                        "OpenEXR header contains duplicate dataWindow attribute".into(),
                    ));
                }
                if attr_type != b"box2i" || value.len() != 16 {
                    return Err(Error::Decode(
                        "OpenEXR dataWindow attribute is invalid".into(),
                    ));
                }
                self.data_window = Some(parse_openexr_box2i_size(value)?);
            }
            b"displayWindow" => {
                if self.display_window.is_some() {
                    return Err(Error::Decode(
                        "OpenEXR header contains duplicate displayWindow attribute".into(),
                    ));
                }
                if attr_type != b"box2i" || value.len() != 16 {
                    return Err(Error::Decode(
                        "OpenEXR displayWindow attribute is invalid".into(),
                    ));
                }
                self.display_window = Some(parse_openexr_box2i_size(value)?);
            }
            b"tiles" => {
                if self.tile_desc.is_some() {
                    return Err(Error::Decode(
                        "OpenEXR header contains duplicate tiles attribute".into(),
                    ));
                }
                if attr_type != b"tiledesc" || value.len() != 9 {
                    return Err(Error::Decode("OpenEXR tiles attribute is invalid".into()));
                }
                let tw = u64::from(u32::from_le_bytes([value[0], value[1], value[2], value[3]]));
                let th = u64::from(u32::from_le_bytes([value[4], value[5], value[6], value[7]]));
                self.tile_desc = Some(ExrTileDesc {
                    width: tw,
                    height: th,
                    level_mode: value[8] & 0x0f,
                    rounding_mode: value[8] >> 4,
                });
            }
            b"channels" => {
                if self.channel_bytes_per_pixel.is_some() {
                    return Err(Error::Decode(
                        "OpenEXR header contains duplicate channels attribute".into(),
                    ));
                }
                if attr_type != b"chlist" {
                    return Err(Error::Decode(
                        "OpenEXR channels attribute is invalid".into(),
                    ));
                }
                self.channel_bytes_per_pixel = Some(parse_openexr_channels_bpp(value)?);
            }
            b"compression" => {
                if self.compression.is_some() {
                    return Err(Error::Decode(
                        "OpenEXR header contains duplicate compression attribute".into(),
                    ));
                }
                if attr_type != b"compression" || value.len() != 1 {
                    return Err(Error::Decode(
                        "OpenEXR compression attribute is invalid".into(),
                    ));
                }
                self.compression = Some(value[0]);
            }
            b"type" => {
                if self.part_type.is_some() {
                    return Err(Error::Decode(
                        "OpenEXR header contains duplicate type attribute".into(),
                    ));
                }
                if attr_type != b"string" {
                    return Err(Error::Decode("OpenEXR type attribute is invalid".into()));
                }
                self.part_type = Some(value);
            }
            _ => {}
        }
        Ok(())
    }
}

fn validate_openexr_part_header(
    bytes: &[u8],
    mut offset: usize,
    is_single_layer_tiled: bool,
) -> Result<(usize, u64, u64), Error> {
    let mut part = OpenExrPartHeader::default();

    for _ in 0..MAX_EXR_ATTRIBUTES_PER_PART {
        let Some(&first) = bytes.get(offset) else {
            return Err(Error::Decode(
                "OpenEXR header exceeds safety limit or is truncated".into(),
            ));
        };
        if first == 0 {
            let is_tiled = match part.part_type {
                None => is_single_layer_tiled,
                Some(b"tiledimage") => true,
                Some(b"deepscanline" | b"deeptile") => {
                    return Err(Error::Decode(
                        "OpenEXR deep data images are not supported".into(),
                    ));
                }
                Some(_) => false,
            };
            let (chunks, layer_bytes) = check_openexr_part_limits(
                part.data_window,
                part.display_window,
                part.tile_desc,
                is_tiled,
                part.channel_bytes_per_pixel,
                part.compression,
            )?;
            return Ok((offset + 1, chunks, layer_bytes));
        }

        let name_end = read_cstr_end(bytes, offset, 256)
            .ok_or_else(|| Error::Decode("OpenEXR attribute name is invalid".into()))?;
        let name = &bytes[offset..name_end];
        let type_start = name_end + 1;
        let type_end = read_cstr_end(bytes, type_start, 256)
            .ok_or_else(|| Error::Decode("OpenEXR attribute type is invalid".into()))?;
        let attr_type = &bytes[type_start..type_end];
        let size_start = type_end + 1;
        let size_bytes: [u8; 4] = bytes
            .get(size_start..size_start + 4)
            .ok_or_else(|| Error::Decode("OpenEXR attribute size is truncated".into()))?
            .try_into()
            .expect("4-byte EXR attribute size");
        let value_size = usize::try_from(i32::from_le_bytes(size_bytes))
            .map_err(|_| Error::Decode("OpenEXR attribute size is negative".into()))?;
        let value_start = size_start + 4;
        let value_end = value_start
            .checked_add(value_size)
            .ok_or_else(|| Error::Decode("OpenEXR attribute offset overflowed".into()))?;
        let value = bytes
            .get(value_start..value_end)
            .ok_or_else(|| Error::Decode("OpenEXR attribute payload is truncated".into()))?;

        part.record_attribute(name, attr_type, value)?;
        offset = value_end;
    }

    Err(Error::Decode(
        "OpenEXR header exceeds attribute safety limit".into(),
    ))
}

/// Bound Radiance HDR (`#?RADIANCE` / `#?RGBE`) header size and dimensions
/// before `image::codecs::hdr::HdrDecoder::new` scans header lines.
fn validate_hdr_header(reader: &mut impl Read) -> Result<(), Error> {
    let mut buf = Vec::new();
    let limit = u64::try_from(MAX_TEXT_HEADER_BYTES).unwrap_or(u64::MAX) + 1;
    reader
        .take(limit)
        .read_to_end(&mut buf)
        .map_err(|error| Error::Decode(format!("could not inspect HDR header: {error}")))?;
    let hit_cap = buf.len() > MAX_TEXT_HEADER_BYTES;

    let mut pos = 0_usize;
    // Skip the signature line (`#?RADIANCE` / `#?RGBE`) just like
    // `image::codecs::hdr::HdrDecoder` before scanning for the empty terminator
    // line. `HdrDecoder::read_line_u8` splits strictly on `\n` without stripping
    // `\r`, so `\r\n` is NOT treated as the blank line.
    if buf.starts_with(b"#?") {
        let Some(first_nl) = buf.iter().position(|&b| b == b'\n') else {
            if hit_cap {
                return Err(Error::Decode("HDR header exceeds safety limit".into()));
            }
            return Ok(());
        };
        pos = first_nl + 1;
    }
    let mut saw_blank_line = false;
    while pos < buf.len() {
        let Some(rel_nl) = buf[pos..].iter().position(|&b| b == b'\n') else {
            break;
        };
        let line = &buf[pos..pos + rel_nl];
        pos += rel_nl + 1;
        if line.is_empty() {
            saw_blank_line = true;
            break;
        }
    }
    if !saw_blank_line {
        if hit_cap {
            return Err(Error::Decode("HDR header exceeds safety limit".into()));
        }
        return Ok(());
    }
    let Some(rel_nl) = buf[pos..].iter().position(|&b| b == b'\n') else {
        if hit_cap {
            return Err(Error::Decode("HDR header exceeds safety limit".into()));
        }
        return Ok(());
    };
    let res_line = &buf[pos..pos + rel_nl];
    let res_line = res_line.strip_suffix(b"\r").unwrap_or(res_line);
    let Ok(res_str) = std::str::from_utf8(res_line) else {
        return Ok(());
    };
    let parts: Vec<&str> = res_str.split_whitespace().collect();
    if parts.len() == 4 {
        let parse_dim = |text: &str| -> Result<u32, Error> {
            let value = text
                .parse::<u64>()
                .map_err(|_| Error::Decode("HDR resolution line is invalid".into()))?;
            u32::try_from(value)
                .map_err(|_| Error::Decode("HDR dimensions exceed safety limits".into()))
        };
        match (parts[0], parts[2]) {
            ("-Y" | "+Y", "+X" | "-X") => {
                let height = parse_dim(parts[1])?;
                let width = parse_dim(parts[3])?;
                validate_dimensions(width, height)?;
            }
            ("+X" | "-X", "-Y" | "+Y") => {
                let width = parse_dim(parts[1])?;
                let height = parse_dim(parts[3])?;
                validate_dimensions(width, height)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Bound PNM (`P1`-`P6`) and PAM (`P7`) header size and dimensions before
/// `image::codecs::pnm::PnmDecoder::new` reads header lines.
fn validate_pnm_header(reader: &mut impl Read) -> Result<(), Error> {
    let mut buf = Vec::new();
    let limit = u64::try_from(MAX_TEXT_HEADER_BYTES).unwrap_or(u64::MAX) + 1;
    reader
        .take(limit)
        .read_to_end(&mut buf)
        .map_err(|error| Error::Decode(format!("could not inspect PNM header: {error}")))?;
    let hit_cap = buf.len() > MAX_TEXT_HEADER_BYTES;
    if buf.len() < 3 || buf[0] != b'P' {
        return Ok(());
    }
    if buf[1] == b'7' && buf[2].is_ascii_whitespace() {
        return validate_pam_header_bytes(&buf, hit_cap);
    }
    if matches!(buf[1], b'1'..=b'6') {
        return validate_classic_pnm_header_bytes(&buf, buf[1], hit_cap);
    }
    Ok(())
}

fn validate_pam_header_bytes(buf: &[u8], hit_cap: bool) -> Result<(), Error> {
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;
    let mut saw_endhdr = false;
    let mut pos = 0_usize;
    while pos < buf.len() {
        let Some(rel_nl) = buf[pos..].iter().position(|&b| b == b'\n') else {
            break;
        };
        let line = &buf[pos..pos + rel_nl];
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        pos += rel_nl + 1;
        let Ok(text) = std::str::from_utf8(line) else {
            continue;
        };
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed == "ENDHDR" {
            saw_endhdr = true;
            break;
        }
        let mut parts = trimmed.split_ascii_whitespace();
        match (parts.next(), parts.next()) {
            (Some("WIDTH"), Some(val)) => {
                let n = val
                    .parse::<u64>()
                    .map_err(|_| Error::Decode("PAM WIDTH is invalid".into()))?;
                width =
                    Some(u32::try_from(n).map_err(|_| {
                        Error::Decode("PAM dimensions exceed safety limits".into())
                    })?);
            }
            (Some("HEIGHT"), Some(val)) => {
                let n = val
                    .parse::<u64>()
                    .map_err(|_| Error::Decode("PAM HEIGHT is invalid".into()))?;
                height =
                    Some(u32::try_from(n).map_err(|_| {
                        Error::Decode("PAM dimensions exceed safety limits".into())
                    })?);
            }
            (Some("DEPTH"), Some(val)) => {
                let depth = val
                    .parse::<u64>()
                    .map_err(|_| Error::Decode("PAM DEPTH is invalid".into()))?;
                if depth == 0 || depth > 4 {
                    return Err(Error::Decode("PAM channel depth is not supported".into()));
                }
            }
            _ => {}
        }
    }
    if !saw_endhdr {
        if hit_cap {
            return Err(Error::Decode("PAM header exceeds safety limit".into()));
        }
        return Ok(());
    }
    if let (Some(w), Some(h)) = (width, height) {
        validate_dimensions(w, h)?;
    }
    Ok(())
}

fn validate_classic_pnm_header_bytes(
    buf: &[u8],
    magic_digit: u8,
    hit_cap: bool,
) -> Result<(), Error> {
    let needed_tokens = if matches!(magic_digit, b'1' | b'4') {
        2
    } else {
        3
    };
    let mut tokens = Vec::with_capacity(needed_tokens);
    let mut pos = 2_usize;
    while pos < buf.len() && tokens.len() < needed_tokens {
        while pos < buf.len() {
            if buf[pos].is_ascii_whitespace() {
                pos += 1;
            } else if buf[pos] == b'#' {
                while pos < buf.len() && buf[pos] != b'\n' {
                    pos += 1;
                }
            } else {
                break;
            }
        }
        if pos >= buf.len() {
            break;
        }
        let start = pos;
        while pos < buf.len() && !buf[pos].is_ascii_whitespace() && buf[pos] != b'#' {
            pos += 1;
        }
        tokens.push(&buf[start..pos]);
    }
    if tokens.len() < needed_tokens {
        if hit_cap {
            return Err(Error::Decode("PNM header exceeds safety limit".into()));
        }
        return Ok(());
    }
    let parse_dim = |raw: &[u8]| -> Result<u32, Error> {
        let text = std::str::from_utf8(raw)
            .map_err(|_| Error::Decode("PNM header dimension is invalid".into()))?;
        let n = text
            .parse::<u64>()
            .map_err(|_| Error::Decode("PNM header dimension is invalid".into()))?;
        u32::try_from(n).map_err(|_| Error::Decode("PNM dimensions exceed safety limits".into()))
    };
    let width = parse_dim(tokens[0])?;
    let height = parse_dim(tokens[1])?;
    validate_dimensions(width, height)?;
    Ok(())
}

fn decode_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DECODE_DIMENSION);
    limits.max_image_height = Some(MAX_DECODE_DIMENSION);
    limits.max_alloc = Some(viewr_protocol::MAX_RGBA_BYTES);
    limits
}

fn validate_decoder_allocation(decoder: &impl image::ImageDecoder) -> Result<(), Error> {
    let (width, height) = decoder.dimensions();
    validate_dimensions(width, height)?;
    if decoder.total_bytes() > viewr_protocol::MAX_RGBA_BYTES {
        return Err(Error::Decode(
            "decoder output allocation exceeds safety limit".into(),
        ));
    }
    Ok(())
}

const JPEG_END_MARKER_TAIL: u64 = 4096;

/// A segment length is a `u16`, so a segment that covers the end-marker tail
/// starts at most this far before that tail.
const JPEG_SEGMENT_LOOKBACK: u64 = 65536;

/// Bytes that can contain both a covering segment header and the end marker.
const JPEG_EOI_SCAN_WINDOW: u64 = JPEG_END_MARKER_TAIL + JPEG_SEGMENT_LOOKBACK;

/// Do not inspect a JPEG larger than the decoded RGBA cap. The end-marker
/// check runs before decoder limits.
const JPEG_EOI_MAX_STREAM: u64 = viewr_protocol::MAX_RGBA_BYTES;

/// The end marker is a JPEG marker in the last 4 KiB. A byte pair inside a
/// comment or application segment does not prove the scan finished. Ordinary
/// trailing padding still has to stay inside that tail. A longer stream is
/// judged from the window that can hold that marker, not by reading every
/// entropy byte.
fn jpeg_stream_has_eoi<R: BufRead + Seek>(reader: &mut R) -> Result<bool, Error> {
    let stream_len = reader
        .seek(SeekFrom::End(0))
        .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
    if stream_len > JPEG_EOI_MAX_STREAM {
        return Ok(false);
    }
    if stream_len > JPEG_EOI_SCAN_WINDOW {
        return jpeg_tail_has_eoi(reader, stream_len);
    }
    reader
        .rewind()
        .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
    Ok(jpeg_eoi_offset(reader, stream_len)?
        .is_some_and(|offset| stream_len.saturating_sub(offset) <= JPEG_END_MARKER_TAIL))
}

fn jpeg_tail_has_eoi<R: Read + Seek>(reader: &mut R, stream_len: u64) -> Result<bool, Error> {
    reader
        .seek(SeekFrom::Start(0))
        .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
    let mut soi = [0u8; 2];
    if !read_or_end(reader, &mut soi)? || soi != [0xFF, 0xD8] {
        return Ok(false);
    }
    let start = stream_len - JPEG_EOI_SCAN_WINDOW;
    reader
        .seek(SeekFrom::Start(start))
        .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
    let window = usize::try_from(JPEG_EOI_SCAN_WINDOW)
        .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
    let mut suffix = vec![0u8; window];
    if !read_or_end(reader, &mut suffix)? {
        return Ok(false);
    }
    Ok(suffix_has_uncovered_eoi(&suffix))
}

/// `marker` has a two-byte length when it is not fill, a stuffed zero, or a
/// standalone marker.
fn jpeg_marker_has_length(marker: u8) -> bool {
    !matches!(marker, 0x00 | 0x01 | 0xD0..=0xD9 | 0xFF)
}

/// An end marker in the last 4 KiB counts only when no length-delimited
/// header in this window covers its first byte.
fn suffix_has_uncovered_eoi(suffix: &[u8]) -> bool {
    let tail_start = suffix.len().saturating_sub(JPEG_END_MARKER_TAIL as usize);
    let mut cover_end = 0usize;
    let mut found = false;
    let mut index = 0;
    while index + 1 < suffix.len() {
        if index >= cover_end
            && index >= tail_start
            && suffix[index] == 0xFF
            && suffix[index + 1] == 0xD9
        {
            found = true;
        }
        if index >= cover_end
            && index + 3 < suffix.len()
            && suffix[index] == 0xFF
            && jpeg_marker_has_length(suffix[index + 1])
        {
            let length = usize::from(u16::from_be_bytes([suffix[index + 2], suffix[index + 3]]));
            if length >= 2 {
                cover_end = cover_end.max(index.saturating_add(2).saturating_add(length));
            }
        }
        index += 1;
    }
    found
}

fn read_or_end<R: Read>(reader: &mut R, buf: &mut [u8]) -> Result<bool, Error> {
    match reader.read_exact(buf) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(Error::Decode(format!("open/decode failed: {error}"))),
    }
}

fn jpeg_eoi_offset<R: BufRead + Seek>(
    reader: &mut R,
    stream_len: u64,
) -> Result<Option<u64>, Error> {
    let mut header = [0u8; 2];
    if !read_or_end(reader, &mut header)? || header != [0xFF, 0xD8] {
        return Ok(None);
    }
    let mut position = 2u64;
    let mut pending = None;
    loop {
        let marker = match pending.take() {
            Some(marker) => marker,
            None => match next_jpeg_marker(reader, &mut position)? {
                Some(marker) => marker,
                None => return Ok(None),
            },
        };
        if marker == 0xD9 {
            return Ok(Some(position.saturating_sub(2)));
        }
        if marker == 0xDA {
            if !skip_jpeg_payload(reader, &mut position, stream_len)? {
                return Ok(None);
            }
            pending = scan_jpeg_entropy(reader, &mut position, stream_len)?;
            if pending.is_none() {
                return Ok(None);
            }
            continue;
        }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        if !skip_jpeg_payload(reader, &mut position, stream_len)? {
            return Ok(None);
        }
    }
}

fn next_jpeg_marker<R: Read>(reader: &mut R, position: &mut u64) -> Result<Option<u8>, Error> {
    let mut byte = [0u8; 1];
    if !read_or_end(reader, &mut byte)? || byte[0] != 0xFF {
        return Ok(None);
    }
    *position += 1;
    loop {
        if !read_or_end(reader, &mut byte)? {
            return Ok(None);
        }
        *position += 1;
        if byte[0] != 0xFF {
            return Ok(Some(byte[0]));
        }
    }
}

fn skip_jpeg_payload<R: Read + Seek>(
    reader: &mut R,
    position: &mut u64,
    stream_len: u64,
) -> Result<bool, Error> {
    let mut len_buf = [0u8; 2];
    if !read_or_end(reader, &mut len_buf)? {
        return Ok(false);
    }
    *position += 2;
    let length = u16::from_be_bytes(len_buf);
    if length < 2 {
        return Ok(false);
    }
    let payload = u64::from(length - 2);
    if position.saturating_add(payload) > stream_len {
        return Ok(false);
    }
    let offset = i64::try_from(payload)
        .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
    reader
        .seek_relative(offset)
        .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
    *position += payload;
    Ok(true)
}

fn scan_jpeg_entropy<R: Read + Seek>(
    reader: &mut R,
    position: &mut u64,
    stream_len: u64,
) -> Result<Option<u8>, Error> {
    let mut pending_ff = false;
    let mut buf = [0u8; 8192];
    while *position < stream_len {
        let remaining = usize::try_from(stream_len - *position).unwrap_or(buf.len());
        let want = remaining.min(buf.len());
        let read = reader
            .read(&mut buf[..want])
            .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
        if read == 0 {
            return Ok(None);
        }
        for (index, &byte) in buf[..read].iter().enumerate() {
            *position += 1;
            if pending_ff {
                pending_ff = false;
                if byte == 0x00 || (0xD0..=0xD7).contains(&byte) {
                    continue;
                }
                if byte == 0xFF {
                    pending_ff = true;
                    continue;
                }
                let leftover = read - index - 1;
                if leftover > 0 {
                    let back = i64::try_from(leftover)
                        .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
                    reader
                        .seek_relative(-back)
                        .map_err(|error| Error::Decode(format!("open/decode failed: {error}")))?;
                }
                return Ok(Some(byte));
            }
            pending_ff = byte == 0xFF;
        }
    }
    Ok(None)
}

/// Convert a non-negative CSS/SVG length to a whole pixel count of at least 1.
pub(crate) fn positive_f32_to_px(v: f32) -> u32 {
    let v = v.ceil().max(1.0);
    if v >= MAX_DECODE_DIMENSION as f32 {
        // Cap absurd sizes; viewports larger than this are not useful for a still viewer.
        MAX_DECODE_DIMENSION
    } else {
        // v is finite and >= 1.0 here, so the cast cannot be negative.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            v as u32
        }
    }
}

#[cfg(test)]
mod tests {
    mod jpeg_benchmark;

    use super::{
        CloseLatestJobQueueOnLastExit, ColorNormalizer, ColorProfileStatus, DecodeGate,
        DecodeGeneration, DecodePriority, DecodeRoute, DecodedImage, GenerationReader,
        LatestJobQueue, MAX_CONCURRENT_FILE_DECODES, MAX_DECODE_DIMENSION, MAX_ICC_PROFILE_BYTES,
        MAX_SVG_ATTRIBUTE_BYTES, MAX_SVG_ATTRIBUTES, MAX_SVG_GEOMETRY_TOKENS,
        MIN_CONCURRENT_FILE_DECODES, PNG_SIGNATURE, SourceImage, SourceOpen,
        acquire_decode_permit_from, background_decode_limit_for, decode_route,
        format_decode_milliseconds, max_concurrent_file_decodes_for, positive_f32_to_px,
        run_guarded_latest_queue, svg_geometry_tokens, try_schedule_background,
        validate_dimensions,
    };
    use crate::color::WorkingColorEncoding;
    use crate::ephemeral::TempWorkspace;
    use little_exif::exif_tag::ExifTag;
    use little_exif::metadata::Metadata;
    use std::fs;
    use std::io::{Cursor, Read, Write};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};
    use viewr_protocol::MAX_DECODE_PIXELS;

    #[test]
    fn svg_renders_to_declared_size() {
        let ws = TempWorkspace::new("decode_svg").unwrap();
        let path = ws.path().join("box.svg");
        fs::write(
            &path,
            r##"<svg width="40" height="30" xmlns="http://www.w3.org/2000/svg">
                <rect width="40" height="30" fill="#ff0000"/>
            </svg>"##,
        )
        .unwrap();

        let img = DecodedImage::load(&path).expect("svg decode");
        assert_eq!(img.width, 40);
        assert_eq!(img.height, 30);
        assert_eq!(img.rgba.len(), 40 * 30 * 4);
        assert_eq!(img.rgba[0], 255);
        assert_eq!(img.rgba[3], 255);
    }

    #[test]
    fn svg_rejects_external_image_resources_without_reading_them() {
        let ws = TempWorkspace::new("decode_svg_external_resource").unwrap();
        let private = ws.path().join("private.png");
        image::RgbaImage::from_pixel(1, 1, image::Rgba([211, 17, 29, 255]))
            .save(&private)
            .unwrap();
        let href = private.to_string_lossy().replace('\\', "/");
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"><image href="{href}" width="1" height="1"/></svg>"#
        );

        let error = DecodedImage::load_from_memory(svg.as_bytes())
            .err()
            .expect("external image href must be rejected");
        assert_eq!(
            error.to_string(),
            "could not open image: SVG embedded and external image resources are not supported"
        );
        assert!(!error.to_string().contains(&href));
    }

    #[test]
    fn svg_rejects_embedded_raster_resources_explicitly() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1">
            <image href="data:image/png;base64,iVBORw0KGgo=" width="1" height="1"/>
        </svg>"#;

        let error = DecodedImage::load_from_memory(svg)
            .err()
            .expect("embedded image href must be rejected");
        assert_eq!(
            error.to_string(),
            "could not open image: SVG embedded and external image resources are not supported"
        );
    }

    #[test]
    fn svg_rejects_image_elements_even_when_the_resource_url_is_malformed() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1">
            <image href="data:image/png;base64,%%%%" width="1" height="1"/>
        </svg>"#;

        let error = DecodedImage::load_from_memory(svg)
            .err()
            .expect("malformed embedded image href must be rejected");
        assert_eq!(
            error.to_string(),
            "could not open image: SVG embedded and external image resources are not supported"
        );
    }

    #[test]
    fn svg_rejects_prefixed_image_elements_before_resource_resolution() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:svg="http://www.w3.org/2000/svg" width="1" height="1">
            <svg:image href="data:image/png;base64,%%%%" width="1" height="1"/>
        </svg>"#;

        let error = DecodedImage::load_from_memory(svg)
            .err()
            .expect("prefixed image element must be rejected");
        assert_eq!(
            error.to_string(),
            "could not open image: SVG embedded and external image resources are not supported"
        );
    }

    #[test]
    fn svg_rejects_internal_entity_expansion_before_usvg_parsing() {
        let svg = br#"<!DOCTYPE svg [
            <!ENTITY a "1234567890">
            <!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;">
            <!ENTITY c "&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;">
        ]>
        <svg xmlns="http://www.w3.org/2000/svg" width="1" height="1">
            <text>&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;</text>
        </svg>"#;

        let error = DecodedImage::load_from_memory_with_extension(svg, "svg")
            .err()
            .expect("SVG document type must be rejected before entity expansion");
        assert_eq!(
            error.to_string(),
            "could not open image: SVG document type declarations are not supported"
        );
    }

    #[test]
    fn svg_rejects_nested_isolating_groups_that_exceed_the_layer_budget() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="4096" height="4096">
            <g opacity="0.9"><g opacity="0.9"><g opacity="0.9"><g opacity="0.9">
                <rect width="4096" height="4096" fill="#123456"/>
            </g></g></g></g>
        </svg>"##;

        let error = DecodedImage::load_from_memory(svg)
            .err()
            .expect("nested full-canvas layers must be rejected before allocation");
        assert_eq!(
            error.to_string(),
            "could not open image: SVG render layers exceed the memory safety limit"
        );
    }

    #[test]
    fn svg_renders_a_bounded_isolating_group() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="30">
            <g opacity="0.9"><rect width="40" height="30" fill="#ff0000"/></g>
        </svg>"##;

        let image = DecodedImage::load_from_memory(svg).expect("bounded SVG layer");
        assert_eq!((image.width, image.height), (40, 30));
        assert_eq!(image.rgba.len(), 40 * 30 * 4);
    }

    #[test]
    fn svg_rejects_features_with_unbounded_renderer_scratch_space() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1">
            <filter id="blur"><feGaussianBlur stdDeviation="1"/></filter>
            <rect width="1" height="1" filter="url(#blur)"/>
        </svg>"#;

        let error = DecodedImage::load_from_memory(svg)
            .err()
            .expect("filter scratch allocation must be rejected before parsing");
        assert_eq!(
            error.to_string(),
            "could not open image: SVG feature exceeds the supported safety profile"
        );
    }

    #[test]
    fn svg_rejects_preparse_expansion_features() {
        let inputs: [&[u8]; 5] = [
            br#"<svg xmlns="http://www.w3.org/2000/svg"><text>copied text</text></svg>"#,
            br#"<svg xmlns="http://www.w3.org/2000/svg"><style>rect { fill: red; }</style></svg>"#,
            br#"<svg xmlns="http://www.w3.org/2000/svg"><linearGradient id="g"><stop offset="0"/></linearGradient></svg>"#,
            br#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0H1" stroke-dasharray="1 1"/></svg>"#,
            br#"<svg xmlns="http://www.w3.org/2000/svg"><rect style="fill: red"/></svg>"#,
        ];

        for svg in inputs {
            let error = DecodedImage::load_from_memory(svg)
                .err()
                .expect("expansion-heavy SVG feature must be rejected before parsing");
            assert_eq!(
                error.to_string(),
                "could not open image: SVG feature exceeds the supported safety profile"
            );
        }
    }

    #[test]
    fn svg_rejects_strokes_before_tessellation() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20">
            <path d="M0 0C5 20 15 0 20 20" fill="none" stroke="black"/>
        </svg>"#;

        let error = DecodedImage::load_from_memory(svg)
            .err()
            .expect("stroked path must be rejected before tessellation");
        assert_eq!(
            error.to_string(),
            "could not open image: SVG feature exceeds the supported safety profile"
        );
    }

    #[test]
    fn svg_rejects_excessive_total_sibling_render_work() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="4096" height="4096">
            <g opacity="0.9"><rect width="4096" height="4096" fill="#123456"/></g>
            <g opacity="0.9"><rect width="4096" height="4096" fill="#123456"/></g>
            <g opacity="0.9"><rect width="4096" height="4096" fill="#123456"/></g>
            <g opacity="0.9"><rect width="4096" height="4096" fill="#123456"/></g>
            <g opacity="0.9"><rect width="4096" height="4096" fill="#123456"/></g>
        </svg>"##;

        let error = DecodedImage::load_from_memory(svg)
            .err()
            .expect("repeated full-canvas work must be rejected before allocation");
        assert_eq!(
            error.to_string(),
            "could not open image: SVG render work exceeds the supported safety limit"
        );
    }

    #[test]
    fn svg_rejects_marker_expansion_before_usvg_parsing() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1">
            <defs><marker id="dot"><path d="M0 0H1"/></marker></defs>
            <path d="M0 0H0H0H0" marker-mid="url(#dot)"/>
        </svg>"#;

        let error = DecodedImage::load_from_memory(svg)
            .err()
            .expect("marker-generated groups must be rejected before parsing");
        assert_eq!(
            error.to_string(),
            "could not open image: SVG feature exceeds the supported safety profile"
        );
    }

    #[test]
    fn svg_rejects_excessive_attribute_count_before_tree_allocation() {
        use std::fmt::Write as _;

        let mut svg = String::from(r#"<svg xmlns="http://www.w3.org/2000/svg""#);
        for index in 0..MAX_SVG_ATTRIBUTES {
            write!(svg, " a{index}=\"\"").unwrap();
        }
        svg.push_str(" extra=\"\"/>");

        let error = DecodedImage::load_from_memory(svg.as_bytes())
            .err()
            .expect("attribute-count amplification must be rejected before tree parsing");
        assert_eq!(
            error.to_string(),
            "could not open image: SVG markup exceeds the supported complexity limit"
        );
    }

    #[test]
    fn svg_rejects_excessive_attribute_bytes_before_tree_allocation() {
        let value = "x".repeat(MAX_SVG_ATTRIBUTE_BYTES + 1);
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" data-note="{value}"/>"#);

        let error = DecodedImage::load_from_memory(svg.as_bytes())
            .err()
            .expect("attribute-byte amplification must be rejected before tree parsing");
        assert_eq!(
            error.to_string(),
            "could not open image: SVG markup exceeds the supported complexity limit"
        );
    }

    #[test]
    fn svg_rejects_geometry_that_exceeds_the_command_budget() {
        let repeated_segments = "H0".repeat(MAX_SVG_GEOMETRY_TOKENS / 2 + 1);
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"><path d="M0 0{repeated_segments}"/></svg>"#
        );

        let error = DecodedImage::load_from_memory(svg.as_bytes())
            .err()
            .expect("oversized geometry must be rejected before parsing");
        assert_eq!(
            error.to_string(),
            "could not open image: SVG markup exceeds the supported complexity limit"
        );
    }

    #[test]
    fn svg_geometry_token_count_handles_compact_and_exponent_forms() {
        assert_eq!(svg_geometry_tokens(b"M0-1H.5 1e-3Z"), 7);
        assert_eq!(svg_geometry_tokens(b"l30.1.5.1-20z"), 6);
    }

    #[test]
    fn svg_rejects_gzip_before_parser_expansion() {
        let gzip_header = [0x1f, 0x8b, 0x08, 0x00];

        let error = DecodedImage::load_from_memory_with_extension(&gzip_header, "svg")
            .err()
            .expect("gzip-compressed SVG must be rejected before parsing");

        assert_eq!(
            error.to_string(),
            "could not open image: compressed SVG input is not supported"
        );
    }

    #[test]
    fn synthesized_hdr_icc_profiles_round_trip_their_transfer_function() {
        use jxl_color::{
            ColourSpace, EnumColourEncoding, Primaries, RenderingIntent, TransferFunction,
            WhitePoint,
        };

        for transfer_function in [TransferFunction::Pq, TransferFunction::Hlg] {
            let encoding = EnumColourEncoding {
                colour_space: ColourSpace::Rgb,
                white_point: WhitePoint::D65,
                primaries: Primaries::Bt2100,
                tf: transfer_function,
                rendering_intent: RenderingIntent::Relative,
            };
            let profile = jxl_color::icc::try_colour_encoding_to_icc(&encoding).unwrap();
            assert_eq!(jxl_color::icc::icc_tf(&profile), Some(transfer_function));
        }
    }

    #[test]
    fn non_image_is_decode_error() {
        let ws = TempWorkspace::new("decode_bad").unwrap();
        let path = ws.path().join("x.txt");
        fs::write(&path, b"not an image").unwrap();
        assert!(DecodedImage::load(&path).is_err());
    }

    #[test]
    fn png_round_trip_dimensions() {
        let ws = TempWorkspace::new("decode_png").unwrap();
        let path = ws.path().join("g.png");
        let img = image::RgbImage::from_fn(8, 6, |x, y| {
            image::Rgb([(x * 20) as u8, (y * 30) as u8, 100])
        });
        img.save(&path).unwrap();
        let decoded = DecodedImage::load(&path).expect("png");
        assert_eq!((decoded.width, decoded.height), (8, 6));
        assert_eq!(decoded.rgba.len(), 8 * 6 * 4);
        assert_eq!(decoded.color_profile, ColorProfileStatus::AssumedSrgb);
        assert_eq!(decoded.working_color, WorkingColorEncoding::SRGB_RGBA8);
        let proof = decoded
            .decode_proof
            .expect("a file decode records its route");
        assert_eq!(proof.route, DecodeRoute::InProcess);
        assert!(proof.duration < Duration::from_secs(30));
        let bytes = fs::read(&path).unwrap();
        assert!(
            DecodedImage::load_from_memory(&bytes)
                .unwrap()
                .decode_proof
                .is_none(),
            "an in-memory diagnostic decode is not an opened file"
        );
    }

    #[test]
    fn decode_route_follows_the_worker_extension_decision() {
        assert_eq!(
            decode_route(std::path::Path::new("photo.avif")),
            DecodeRoute::SandboxedWorker
        );
        assert_eq!(
            decode_route(std::path::Path::new("photo.HEIC")),
            DecodeRoute::SandboxedWorker
        );
        assert_eq!(
            decode_route(std::path::Path::new("photo.png")),
            DecodeRoute::InProcess
        );
        assert_eq!(
            decode_route(std::path::Path::new("photo.jxl")),
            DecodeRoute::InProcess
        );
    }

    #[test]
    fn decode_time_rounds_to_a_tenth_of_a_millisecond() {
        assert_eq!(
            format_decode_milliseconds(Duration::from_micros(6_940)),
            "6.9"
        );
        assert_eq!(
            format_decode_milliseconds(Duration::from_micros(6_950)),
            "7.0"
        );
        assert_eq!(format_decode_milliseconds(Duration::from_micros(40)), "0.0");
        assert_eq!(format_decode_milliseconds(Duration::from_micros(50)), "0.1");
        assert_eq!(
            format_decode_milliseconds(Duration::from_millis(12)),
            "12.0"
        );
        assert_eq!(format_decode_milliseconds(Duration::ZERO), "0.0");
        assert_eq!(format_decode_milliseconds(Duration::from_secs(3)), "3000.0");
    }

    #[test]
    fn display_p3_pixels_are_converted_to_srgb_without_changing_alpha() {
        let normalizer =
            ColorNormalizer::from_color_profile(&moxcms::ColorProfile::new_display_p3());
        let original = vec![210, 120, 35, 17, 40, 180, 210, 231];
        let source = SourceImage::new(original.clone(), 1, 2).unwrap();
        let image = normalizer.normalize(source).unwrap();

        assert_eq!(image.color_profile, ColorProfileStatus::ConvertedToSrgb);
        assert_eq!(image.working_color, WorkingColorEncoding::SRGB_RGBA8);
        assert_ne!(image.rgba, original);
        assert_eq!(image.rgba[3], 17);
        assert_eq!(image.rgba[7], 231);
        assert_eq!(
            [
                ColorProfileStatus::AssumedSrgb.label(),
                ColorProfileStatus::TaggedSrgb.label(),
                ColorProfileStatus::ConvertedToSrgb.label(),
                ColorProfileStatus::EmbeddedProfileFallback.label(),
                ColorProfileStatus::UnknownWorkerProfileFallback.label(),
            ],
            [
                "sRGB",
                "Embedded color metadata: sRGB",
                "Embedded ICC converted to sRGB",
                "Embedded color metadata unavailable; sRGB fallback",
                "Worker color space unknown; sRGB fallback",
            ]
        );

        assert!(SourceImage::new(vec![10, 20, 30, 255], 0, 1).is_err());
    }

    #[test]
    fn tagged_profiles_convert_to_published_srgb_reference_values() {
        // Reference values are derived from the published matrices and transfer
        // functions, not recorded from this library, so the test fails if the
        // conversion silently changes. sRGB, Display P3, and Adobe RGB all use
        // a D65 white point, so no chromatic adaptation is involved and a
        // neutral input must stay neutral.
        //
        // Display P3 shares the sRGB transfer function and white point, so its
        // neutral axis maps to itself exactly. Adobe RGB uses gamma 563/256, so
        // its mid gray lands one code value higher. The saturated cases fall
        // outside the sRGB gamut and clip, which is the documented behavior of
        // the bounded sRGB working path.
        struct Case {
            profile: fn() -> moxcms::ColorProfile,
            what: &'static str,
            input: [u8; 4],
            expected: [u8; 4],
        }
        // One code value of slack absorbs rounding in the library's fixed-point
        // path without admitting a wrong matrix or transfer function: the
        // saturated cases move by tens of code values.
        const TOLERANCE: i32 = 1;
        let cases = [
            Case {
                profile: moxcms::ColorProfile::new_display_p3,
                what: "Display P3 black",
                input: [0, 0, 0, 255],
                expected: [0, 0, 0, 255],
            },
            Case {
                profile: moxcms::ColorProfile::new_display_p3,
                what: "Display P3 white",
                input: [255, 255, 255, 255],
                expected: [255, 255, 255, 255],
            },
            Case {
                profile: moxcms::ColorProfile::new_display_p3,
                what: "Display P3 mid gray",
                input: [128, 128, 128, 200],
                expected: [128, 128, 128, 200],
            },
            Case {
                profile: moxcms::ColorProfile::new_display_p3,
                what: "Display P3 saturated orange",
                input: [210, 120, 35, 17],
                expected: [224, 114, 0, 17],
            },
            Case {
                profile: moxcms::ColorProfile::new_adobe_rgb,
                what: "Adobe RGB black",
                input: [0, 0, 0, 255],
                expected: [0, 0, 0, 255],
            },
            Case {
                profile: moxcms::ColorProfile::new_adobe_rgb,
                what: "Adobe RGB white",
                input: [255, 255, 255, 255],
                expected: [255, 255, 255, 255],
            },
            Case {
                profile: moxcms::ColorProfile::new_adobe_rgb,
                what: "Adobe RGB mid gray",
                input: [128, 128, 128, 255],
                expected: [129, 129, 129, 255],
            },
            Case {
                profile: moxcms::ColorProfile::new_adobe_rgb,
                what: "Adobe RGB saturated orange",
                input: [210, 120, 35, 255],
                expected: [236, 121, 16, 255],
            },
            Case {
                profile: moxcms::ColorProfile::new_srgb,
                what: "sRGB is its own destination",
                input: [210, 120, 35, 90],
                expected: [210, 120, 35, 90],
            },
        ];

        for case in cases {
            let normalizer = ColorNormalizer::from_color_profile(&(case.profile)());
            let image = normalizer
                .normalize(SourceImage::new(case.input.to_vec(), 1, 1).unwrap())
                .unwrap();
            for (channel, (actual, expected)) in
                image.rgba.iter().zip(case.expected.iter()).enumerate()
            {
                let drift = i32::from(*actual) - i32::from(*expected);
                assert!(
                    drift.abs() <= TOLERANCE,
                    "{}: channel {channel} was {actual}, expected {expected}",
                    case.what
                );
            }
            assert_eq!(image.rgba[3], case.expected[3], "{}: alpha", case.what);
            assert_eq!(image.working_color, WorkingColorEncoding::SRGB_RGBA8);
        }
    }

    #[test]
    fn a_cmyk_profile_falls_back_to_srgb_without_touching_pixels() {
        // A CMYK source cannot be carried through the RGBA8 sRGB working path.
        // The bounded fallback keeps the pixels exactly as decoded and says so,
        // rather than reinterpreting four ink channels as RGB.
        let mut cmyk = moxcms::ColorProfile::new_srgb();
        cmyk.color_space = moxcms::DataColorSpace::Cmyk;

        let normalizer = ColorNormalizer::from_color_profile(&cmyk);
        let original = vec![10, 20, 30, 40, 200, 150, 100, 255];
        let image = normalizer
            .normalize(SourceImage::new(original.clone(), 1, 2).unwrap())
            .unwrap();

        assert_eq!(
            image.color_profile,
            ColorProfileStatus::EmbeddedProfileFallback
        );
        assert_eq!(image.rgba, original);
        assert_eq!(image.working_color, WorkingColorEncoding::SRGB_RGBA8);

        // The same decision survives a round trip through encoded bytes, which
        // is the form an embedded profile actually arrives in.
        let encoded = cmyk.encode().expect("encode CMYK test profile");
        let from_bytes = ColorNormalizer::from_icc_profile(&encoded)
            .normalize(SourceImage::new(original.clone(), 1, 2).unwrap())
            .unwrap();
        assert_eq!(
            from_bytes.color_profile,
            ColorProfileStatus::EmbeddedProfileFallback
        );
        assert_eq!(from_bytes.rgba, original);
    }

    #[test]
    fn color_normalization_checks_cancellation_between_rows() {
        let normalizer =
            ColorNormalizer::from_color_profile(&moxcms::ColorProfile::new_display_p3());
        let source = SourceImage::new(vec![120; 4 * 4], 1, 4).unwrap();
        let current = AtomicU64::new(7);
        let checks = std::cell::Cell::new(0_u8);

        let error = normalizer
            .normalize_with_check(source, || {
                let next = checks.get() + 1;
                checks.set(next);
                if next == 3 {
                    current.store(8, std::sync::atomic::Ordering::Release);
                }
                DecodeGeneration::tracked(&current, 7).ensure_current()
            })
            .err()
            .expect("superseding a multi-row transform must cancel it");

        assert_eq!(error.kind(), std::io::ErrorKind::Interrupted);
        assert_eq!(checks.get(), 3);
    }

    #[test]
    fn invalid_or_incompatible_icc_profiles_fall_back_without_mutating_pixels() {
        for normalizer in [
            ColorNormalizer::from_icc_profile(b"not an ICC profile"),
            ColorNormalizer::from_color_profile(&moxcms::ColorProfile::new_gray_with_gamma(2.2)),
        ] {
            let image = normalizer
                .normalize(SourceImage::new(vec![10, 20, 30, 40], 1, 1).unwrap())
                .unwrap();
            assert_eq!(
                image.color_profile,
                ColorProfileStatus::EmbeddedProfileFallback
            );
            assert_eq!(image.rgba, vec![10, 20, 30, 40]);
        }

        let oversized_profile = vec![0; MAX_ICC_PROFILE_BYTES + 1];
        let image = ColorNormalizer::from_icc_profile(&oversized_profile)
            .normalize(SourceImage::new(vec![10, 20, 30, 40], 1, 1).unwrap())
            .unwrap();
        assert_eq!(
            image.color_profile,
            ColorProfileStatus::EmbeddedProfileFallback
        );
        assert_eq!(image.rgba, vec![10, 20, 30, 40]);
    }

    #[test]
    fn jpeg_xl_initialization_uses_the_shared_embedded_icc_limit() {
        fn varint(mut value: u64) -> Vec<u8> {
            let mut encoded = Vec::new();
            loop {
                let mut byte = (value & 0x7f) as u8;
                value >>= 7;
                if value != 0 {
                    byte |= 0x80;
                }
                encoded.push(byte);
                if value == 0 {
                    return encoded;
                }
            }
        }

        assert_eq!(MAX_ICC_PROFILE_BYTES, 10 * 1024 * 1024);
        let mut hostile = varint(u64::try_from(MAX_ICC_PROFILE_BYTES).unwrap() + 1);
        hostile.push(0); // Empty command stream.
        let error = jxl_color::icc::decode_icc(&hostile).unwrap_err();
        assert!(error.to_string().contains("ICC output_size too large"));

        let expanding_commands = 4_096_usize;
        let mut amplified = varint(129);
        amplified.extend(varint(u64::try_from(expanding_commands + 1).unwrap()));
        amplified.push(0); // No tag table.
        amplified.extend(std::iter::repeat_n(16, expanding_commands));
        amplified.extend([0; 128]);
        let error = jxl_color::icc::decode_icc(&amplified).unwrap_err();
        assert!(error.to_string().contains("exceeds declared output_size"));
    }

    #[test]
    fn oversized_compressed_png_icc_is_rejected_before_decoder_materialization() {
        let encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        let mut encoder = encoder;
        encoder
            .write_all(&vec![0_u8; MAX_ICC_PROFILE_BYTES + 1])
            .unwrap();
        let compressed = encoder.finish().unwrap();
        let mut payload = b"viewr-test\0\0".to_vec();
        payload.extend_from_slice(&compressed);
        let mut png = PNG_SIGNATURE.to_vec();
        png.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_be_bytes());
        png.extend_from_slice(b"iCCP");
        png.extend_from_slice(&payload);
        png.extend_from_slice(&[0; 4]);

        let Err(error) = DecodedImage::load_from_memory(&png) else {
            panic!("oversized ICC profile was accepted");
        };
        assert!(
            error
                .to_string()
                .contains("ICC profile exceeds safety limit")
        );
    }

    #[test]
    fn duplicate_png_icc_chunks_are_rejected_before_repeated_inflation() {
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(b"small profile").unwrap();
        let mut payload = b"viewr-test\0\0".to_vec();
        payload.extend_from_slice(&encoder.finish().unwrap());
        let mut png = PNG_SIGNATURE.to_vec();
        for _ in 0..2 {
            png.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_be_bytes());
            png.extend_from_slice(b"iCCP");
            png.extend_from_slice(&payload);
            png.extend_from_slice(&[0; 4]);
        }

        let Err(error) = DecodedImage::load_from_memory(&png) else {
            panic!("duplicate PNG ICC profiles were accepted");
        };
        assert!(error.to_string().contains("multiple embedded ICC profiles"));
    }

    #[test]
    fn webp_icc_headers_are_bounded_before_decoder_allocation() {
        let mut oversized = b"RIFF\0\0\0\0WEBP".to_vec();
        oversized.extend_from_slice(b"ICCP");
        oversized.extend_from_slice(&u32::MAX.to_le_bytes());
        let Err(error) = DecodedImage::load_from_memory(&oversized) else {
            panic!("oversized WebP ICC profile was accepted");
        };
        assert!(
            error
                .to_string()
                .contains("ICC profile exceeds safety limit")
        );

        let mut duplicate = b"RIFF\0\0\0\0WEBP".to_vec();
        for _ in 0..2 {
            duplicate.extend_from_slice(b"ICCP");
            duplicate.extend_from_slice(&0_u32.to_le_bytes());
        }
        let Err(error) = DecodedImage::load_from_memory(&duplicate) else {
            panic!("duplicate WebP ICC profiles were accepted");
        };
        assert!(error.to_string().contains("multiple embedded ICC profiles"));

        let mut oversized_exif = b"RIFF\0\0\0\0WEBP".to_vec();
        oversized_exif.extend_from_slice(b"EXIF");
        oversized_exif.extend_from_slice(
            &u32::try_from(crate::image_info::MAX_EXIF_BYTES + 1)
                .unwrap()
                .to_le_bytes(),
        );
        let Err(error) = DecodedImage::load_from_memory(&oversized_exif) else {
            panic!("oversized WebP EXIF payload was accepted");
        };
        assert!(
            error
                .to_string()
                .contains("EXIF payload exceeds safety limit")
        );
    }

    #[test]
    fn png_exif_headers_are_bounded_before_orientation_materialization() {
        let mut oversized = PNG_SIGNATURE.to_vec();
        oversized.extend_from_slice(
            &u32::try_from(crate::image_info::MAX_EXIF_BYTES + 1)
                .unwrap()
                .to_be_bytes(),
        );
        oversized.extend_from_slice(b"eXIf");
        let Err(error) = DecodedImage::load_from_memory(&oversized) else {
            panic!("oversized PNG EXIF payload was accepted");
        };
        assert!(
            error
                .to_string()
                .contains("EXIF payload exceeds safety limit")
        );

        let mut duplicate = PNG_SIGNATURE.to_vec();
        for _ in 0..2 {
            duplicate.extend_from_slice(&0_u32.to_be_bytes());
            duplicate.extend_from_slice(b"eXIf");
            duplicate.extend_from_slice(&[0; 4]);
        }
        let Err(error) = DecodedImage::load_from_memory(&duplicate) else {
            panic!("duplicate PNG EXIF payloads were accepted");
        };
        assert!(
            error
                .to_string()
                .contains("multiple embedded EXIF payloads")
        );
    }

    #[test]
    fn png_text_and_post_image_metadata_are_bounded_before_decoder_allocation() {
        for position in [b"IHDR".as_slice(), b"IDAT".as_slice()] {
            let mut png = PNG_SIGNATURE.to_vec();
            png.extend_from_slice(&0_u32.to_be_bytes());
            png.extend_from_slice(position);
            png.extend_from_slice(&[0; 4]);
            png.extend_from_slice(
                &u32::try_from(super::MAX_PNG_TEXT_BYTES + 1)
                    .unwrap()
                    .to_be_bytes(),
            );
            png.extend_from_slice(b"tEXt");
            let Err(error) = DecodedImage::load_from_memory(&png) else {
                panic!("oversized PNG text metadata was accepted");
            };
            assert!(
                error
                    .to_string()
                    .contains("text metadata exceeds safety limit")
            );
        }

        let mut png = PNG_SIGNATURE.to_vec();
        png.extend_from_slice(&0_u32.to_be_bytes());
        png.extend_from_slice(b"IDAT");
        png.extend_from_slice(&[0; 4]);
        png.extend_from_slice(
            &u32::try_from(crate::image_info::MAX_EXIF_BYTES + 1)
                .unwrap()
                .to_be_bytes(),
        );
        png.extend_from_slice(b"eXIf");
        let Err(error) = DecodedImage::load_from_memory(&png) else {
            panic!("oversized post-IDAT PNG EXIF payload was accepted");
        };
        assert!(
            error
                .to_string()
                .contains("EXIF payload exceeds safety limit")
        );
    }

    #[test]
    fn jpeg_exif_orientation_is_applied_for_all_eight_values() {
        let ws = TempWorkspace::new("decode_orientation").unwrap();
        let base_path = ws.path().join("base.jpg");
        let source = image::RgbImage::from_fn(7, 5, |x, y| {
            image::Rgb([
                (x * 31 + y * 7) as u8,
                (y * 43 + x * 5) as u8,
                (x * 17 + y * 29) as u8,
            ])
        });
        source.save(&base_path).unwrap();

        // Decode once without orientation so the expected images use exactly
        // the same JPEG pixels. Writing EXIF does not alter the JPEG scan data.
        let base = DecodedImage::load(&base_path).unwrap();

        for exif_value in 1..=8u8 {
            let oriented_path = ws.path().join(format!("orientation-{exif_value}.jpg"));
            fs::copy(&base_path, &oriented_path).unwrap();
            let mut metadata = Metadata::new();
            metadata.set_tag(ExifTag::Orientation(vec![u16::from(exif_value)]));
            metadata.write_to_file(&oriented_path).unwrap();

            let mut expected = image::DynamicImage::ImageRgba8(
                image::RgbaImage::from_raw(base.width, base.height, base.rgba.clone()).unwrap(),
            );
            expected
                .apply_orientation(image::metadata::Orientation::from_exif(exif_value).unwrap());
            let expected = expected.into_rgba8();

            let decoded = DecodedImage::load(&oriented_path).unwrap();
            assert_eq!(
                (decoded.width, decoded.height),
                expected.dimensions(),
                "orientation {exif_value} dimensions"
            );
            assert_eq!(
                decoded.rgba,
                expected.into_raw(),
                "orientation {exif_value} pixels"
            );

            let bytes = fs::read(&oriented_path).unwrap();
            let memory_decoded = DecodedImage::load_from_memory(&bytes).unwrap();
            assert_eq!(
                (memory_decoded.width, memory_decoded.height),
                (decoded.width, decoded.height),
                "orientation {exif_value} memory dimensions"
            );
            assert_eq!(
                memory_decoded.rgba, decoded.rgba,
                "orientation {exif_value} memory pixels"
            );
        }
    }

    #[test]
    fn missing_file_is_decode_error() {
        let path = PathBuf::from("definitely_missing_viewr_image_xyz.png");
        assert!(DecodedImage::load(&path).is_err());
    }

    #[test]
    fn load_from_memory_png_and_svg() {
        use std::io::Cursor;
        let rgb = image::RgbImage::from_pixel(4, 3, image::Rgb([1, 2, 3]));
        let mut png = Cursor::new(Vec::new());
        rgb.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let img = DecodedImage::load_from_memory(png.get_ref()).expect("png mem");
        assert_eq!((img.width, img.height), (4, 3));

        let svg = br##"<svg width="12" height="8" xmlns="http://www.w3.org/2000/svg">
            <rect width="12" height="8" fill="#00ff00"/>
        </svg>"##;
        let s = DecodedImage::load_from_memory(svg).expect("svg mem");
        assert_eq!((s.width, s.height), (12, 8));
    }

    #[test]
    fn load_from_memory_routes_jxl_signatures_to_bounded_decoder() {
        for bytes in [
            super::JXL_CODESTREAM_SIGNATURE,
            super::JXL_CONTAINER_SIGNATURE,
        ] {
            let error = DecodedImage::load_from_memory(bytes).err().unwrap();
            assert!(error.to_string().contains("JXL decoder"));
        }
    }

    #[test]
    fn decode_jxl_enforces_alloc_tracker_limits_on_hostile_frame_grid() {
        // Fuzz artifact from decode_memory: a 115-byte JXL codestream whose
        // header passes dimension checks while a frame grid requests ~4 GiB
        // unless JxlDecoder::set_limits bounds its AllocTracker.
        const HOSTILE_JXL: &[u8] = &[
            255, 10, 8, 31, 16, 9, 194, 255, 255, 255, 255, 255, 255, 255, 116, 0, 0, 0, 71, 14,
            255, 74, 14, 14, 14, 14, 14, 14, 108, 102, 111, 114, 14, 14, 14, 40, 14, 14, 14, 41,
            14, 14, 16, 14, 56, 178, 16, 9, 14, 57, 0, 0, 0, 0, 71, 14, 14, 14, 30, 14, 14, 14, 14,
            31, 0, 117, 246, 9, 254, 6, 255, 246, 255, 255, 255, 0, 255, 0, 7, 0, 16, 16, 16, 16,
            16, 16, 16, 252, 255, 255, 255, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
            16, 16, 16, 16, 24, 16, 16, 0, 147, 248,
        ];
        let error = DecodedImage::load_from_memory_with_extension(HOSTILE_JXL, "jxl")
            .err()
            .expect("hostile JXL frame grid must be rejected by decoder limits");
        assert!(
            error.to_string().contains("failed to decode JXL"),
            "unexpected error: {error}"
        );
        assert!(
            DecodedImage::load_from_memory(HOSTILE_JXL).is_err(),
            "magic-byte JXL decode must also reject the hostile grid"
        );
    }

    #[test]
    fn jxl_container_skips_brob_boxes_and_extracts_codestream_only() {
        let mut container = Vec::new();
        // Signature box
        container.extend_from_slice(super::JXL_CONTAINER_SIGNATURE);
        // Hostile brob box containing invalid/unbounded Brotli payload
        let brob_payload = b"Exif\xff\xff\xff\xff\xff\xff";
        container.extend_from_slice(&u32::try_from(8 + brob_payload.len()).unwrap().to_be_bytes());
        container.extend_from_slice(b"brob");
        container.extend_from_slice(brob_payload);
        // Partial codestream boxes jxlp #0 and last jxlp #1
        let part0 = b"\xff\x0a\x01\x02";
        container.extend_from_slice(&u32::try_from(12 + part0.len()).unwrap().to_be_bytes());
        container.extend_from_slice(b"jxlp");
        container.extend_from_slice(&0u32.to_be_bytes());
        container.extend_from_slice(part0);
        let part1 = b"\x03\x04";
        container.extend_from_slice(&u32::try_from(12 + part1.len()).unwrap().to_be_bytes());
        container.extend_from_slice(b"jxlp");
        container.extend_from_slice(&(0x8000_0001u32).to_be_bytes());
        container.extend_from_slice(part1);

        let extracted = super::extract_jxl_codestream_from_container(&container).unwrap();
        assert_eq!(extracted, b"\xff\x0a\x01\x02\x03\x04");
    }

    #[test]
    fn openexr_header_validator_rejects_oversized_data_window_behind_tiny_display_window() {
        let mut exr = Vec::new();
        exr.extend_from_slice(&super::OPENEXR_MAGIC);
        exr.extend_from_slice(&2u32.to_le_bytes()); // version 2, scanline, single-part
        // displayWindow = 1x1
        exr.extend_from_slice(b"displayWindow\0box2i\0");
        exr.extend_from_slice(&16i32.to_le_bytes());
        for v in [0i32, 0, 0, 0] {
            exr.extend_from_slice(&v.to_le_bytes());
        }
        // dataWindow = 1_000_000_000 x 16
        exr.extend_from_slice(b"dataWindow\0box2i\0");
        exr.extend_from_slice(&16i32.to_le_bytes());
        for v in [0i32, 0, 999_999_999, 15] {
            exr.extend_from_slice(&v.to_le_bytes());
        }
        exr.push(0); // end of header

        let err = DecodedImage::load_from_memory_with_extension(&exr, "exr")
            .err()
            .expect("oversized OpenEXR dataWindow must be rejected");
        assert!(
            err.to_string().contains("dataWindow exceeds safety limits"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn svg_semi_transparent_fill_is_unpremultiplied_to_straight_rgba() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4">
            <rect width="4" height="4" fill="rgb(255,0,0)" fill-opacity="0.5"/>
        </svg>"#;
        let decoded = DecodedImage::load_from_memory_with_extension(svg, "svg").unwrap();
        assert_eq!((decoded.width, decoded.height), (4, 4));
        let px = &decoded.rgba[0..4];
        assert!(
            px[0] >= 253 && px[1] == 0 && px[2] == 0 && (126..=129).contains(&px[3]),
            "expected straight red at ~50% alpha, got {px:?}"
        );
    }

    #[test]
    fn memory_extension_dispatch_reaches_every_declared_core_decoder() {
        for extension in crate::fs::CORE_EXTENSIONS {
            let error = DecodedImage::load_from_memory_with_extension(b"malformed", extension)
                .err()
                .unwrap();
            let crate::Error::Decode(message) = error else {
                panic!("memory decode returned a non-decode error")
            };
            assert_ne!(message, "unsupported core image format", "{extension}");
        }
        assert!(DecodedImage::load_from_memory_with_extension(b"data", "unknown").is_err());
    }

    #[test]
    fn memory_extension_dispatch_decodes_extension_only_format() {
        use std::io::Cursor;
        let rgb = image::RgbImage::from_pixel(3, 2, image::Rgb([4, 5, 6]));
        let mut tga = Cursor::new(Vec::new());
        rgb.write_to(&mut tga, image::ImageFormat::Tga).unwrap();

        let decoded = DecodedImage::load_from_memory_with_extension(tga.get_ref(), ".TGA")
            .expect("TGA decode selected by extension");
        assert_eq!((decoded.width, decoded.height), (3, 2));
    }

    #[test]
    fn positive_f32_to_px_clamps_and_ceils() {
        assert_eq!(positive_f32_to_px(0.0), 1);
        assert_eq!(positive_f32_to_px(-3.0), 1);
        assert_eq!(positive_f32_to_px(1.1), 2);
        assert_eq!(positive_f32_to_px(10.0), 10);
        assert_eq!(
            positive_f32_to_px(f32::from(u16::MAX) + 100.0),
            u32::from(u16::MAX)
        );
    }

    #[test]
    fn dimension_validation_rejects_zero_and_excessive_outputs() {
        assert_eq!(validate_dimensions(4, 3).unwrap(), 48);
        assert!(validate_dimensions(0, 3).is_err());
        assert!(validate_dimensions(3, 0).is_err());
        assert!(validate_dimensions(MAX_DECODE_DIMENSION + 1, 1).is_err());

        let height =
            u32::try_from(MAX_DECODE_PIXELS / u64::from(MAX_DECODE_DIMENSION) + 1).unwrap();
        assert!(validate_dimensions(MAX_DECODE_DIMENSION, height).is_err());
    }

    #[test]
    fn oversized_core_header_is_rejected_before_pixel_allocation() {
        let mut bmp = b"BM".to_vec();
        bmp.extend_from_slice(&54_u32.to_le_bytes());
        bmp.extend_from_slice(&[0; 4]);
        bmp.extend_from_slice(&54_u32.to_le_bytes());
        bmp.extend_from_slice(&40_u32.to_le_bytes());
        bmp.extend_from_slice(&50_000_i32.to_le_bytes());
        bmp.extend_from_slice(&50_000_i32.to_le_bytes());
        bmp.extend_from_slice(&1_u16.to_le_bytes());
        bmp.extend_from_slice(&24_u16.to_le_bytes());
        bmp.extend_from_slice(&[0; 24]);

        let Err(error) = DecodedImage::load_from_memory_with_extension(&bmp, "bmp") else {
            panic!("oversized BMP header was accepted");
        };
        assert!(
            error.to_string().contains("dimensions exceed safety limit"),
            "unexpected oversized-header error: {error}"
        );
    }

    #[test]
    fn oversized_svg_is_rejected_before_raster_allocation() {
        let svg = br#"<svg width="20000" height="20000" xmlns="http://www.w3.org/2000/svg"/>"#;
        let error = DecodedImage::load_from_memory(svg).err().unwrap();
        assert!(error.to_string().contains("safety limit"));
    }

    #[test]
    fn superseded_load_is_cancelled_before_file_access() {
        let generation = AtomicU64::new(2);
        let result = DecodedImage::load_if_current(
            std::path::Path::new("path-that-must-not-be-opened.png"),
            &generation,
            1,
        )
        .unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn foreground_decode_retains_the_exact_source_object() {
        let workspace = TempWorkspace::new("decode_source_identity").unwrap();
        let path = workspace.path().join("source.png");
        let original = workspace.path().join("original.png");
        image::RgbImage::from_pixel(2, 2, image::Rgb([7, 8, 9]))
            .save(&path)
            .unwrap();
        let generation = AtomicU64::new(1);

        let loaded = DecodedImage::load_if_current(&path, &generation, 1)
            .unwrap()
            .expect("current decode must complete");
        assert_eq!(&loaded.image.rgba[..4], &[7, 8, 9, 255]);
        assert_eq!(
            loaded.source.matches_path(&path),
            crate::fs::ImageSourceMatch::Same
        );

        std::fs::rename(&path, &original).unwrap();
        image::RgbImage::from_pixel(2, 2, image::Rgb([7, 8, 9]))
            .save(&path)
            .unwrap();
        assert_eq!(
            loaded.source.matches_path(&path),
            crate::fs::ImageSourceMatch::Changed,
            "identical bytes in a replacement object must not inherit intent"
        );
    }

    #[test]
    fn explicit_refresh_rebinds_a_scanned_path_to_its_new_regular_object() {
        let workspace = TempWorkspace::new("decode_scan_refresh").unwrap();
        let path = workspace.path().join("source.png");
        let original = workspace.path().join("original.png");
        let replacement = workspace.path().join("replacement.png");
        image::RgbImage::from_pixel(2, 2, image::Rgb([255, 0, 0]))
            .save(&path)
            .unwrap();
        image::RgbImage::from_pixel(2, 2, image::Rgb([0, 0, 255]))
            .save(&replacement)
            .unwrap();
        let original_source = crate::fs::ImageSource::open_regular(&path).unwrap();
        let original_provenance = original_source.scan_provenance().unwrap();
        std::fs::rename(&path, &original).unwrap();
        std::fs::rename(&replacement, &path).unwrap();
        let generation = AtomicU64::new(1);

        assert!(
            DecodedImage::load_scanned_if_current(&path, original_provenance, &generation, 1)
                .is_err()
        );
        let refreshed = DecodedImage::load_refreshed_regular_if_current(&path, &generation, 1)
            .unwrap()
            .unwrap();

        assert_eq!(&refreshed.image.rgba[..4], &[0, 0, 255, 255]);
        let refreshed_provenance = refreshed.source.scan_provenance().unwrap();
        assert!(crate::fs::ImageSource::open_scanned(&path, refreshed_provenance).is_ok());
    }

    #[test]
    fn foreground_decode_rejects_an_in_place_rewrite_before_publish() {
        let workspace = TempWorkspace::new("decode_source_version").unwrap();
        let path = workspace.path().join("source.png");
        let replacement = workspace.path().join("replacement.png");
        image::RgbImage::from_pixel(2, 2, image::Rgb([255, 0, 0]))
            .save(&path)
            .unwrap();
        image::RgbImage::from_pixel(3, 2, image::Rgb([0, 0, 255]))
            .save(&replacement)
            .unwrap();
        let replacement_bytes = std::fs::read(&replacement).unwrap();

        let loaded = DecodedImage::load_file_if_current_with_hook(
            &path,
            DecodeGeneration::unconditional(),
            SourceOpen::Direct,
            || std::fs::write(&path, replacement_bytes).unwrap(),
        )
        .unwrap();

        assert!(loaded.is_none());
    }

    #[test]
    fn superseded_background_load_is_cancelled_before_file_access() {
        let generation = AtomicU64::new(2);
        let result = DecodedImage::load_background_if_current(
            std::path::Path::new("path-that-must-not-be-opened.png"),
            &generation,
            1,
        )
        .unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn generation_reader_interrupts_a_decode_after_supersession() {
        let generation = AtomicU64::new(7);
        let mut reader = GenerationReader::new(
            Cursor::new(b"still-decoding"),
            DecodeGeneration::tracked(&generation, 7),
        );
        let mut first = [0_u8; 1];
        reader.read_exact(&mut first).unwrap();
        assert_eq!(first, [b's']);

        generation.store(8, std::sync::atomic::Ordering::Release);
        let error = reader.read(&mut first).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::Other);
        let error = std::io::Seek::seek_relative(&mut reader, -1).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::Other);
        assert!(reader.read_exact(&mut first).is_err());
        assert_eq!(reader.inner.position(), 1);
    }

    #[test]
    fn generation_reader_rejects_bytes_superseded_during_buffer_fill() {
        use std::io::{BufRead, BufReader};

        struct Supersede<'a>(&'a AtomicU64);

        impl Read for Supersede<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.0.store(8, std::sync::atomic::Ordering::Release);
                (&[0xff, 0xd8][..]).read(buf)
            }
        }

        let generation = AtomicU64::new(7);
        let mut reader = GenerationReader::new(
            BufReader::new(Supersede(&generation)),
            DecodeGeneration::tracked(&generation, 7),
        );
        assert_eq!(
            reader.fill_buf().unwrap_err().kind(),
            std::io::ErrorKind::Other
        );
        assert_eq!(reader.inner.buffer(), &[0xff, 0xd8]);
    }

    #[test]
    fn sandboxed_extension_without_worker_is_error() {
        let ws = TempWorkspace::new("decode_avif").unwrap();
        let path = ws.path().join("x.avif");
        fs::write(&path, b"not really avif").unwrap();
        // Worker binary is absent in unit tests; path still routes through sandbox.
        assert!(DecodedImage::load(&path).is_err());
    }

    #[test]
    fn foreground_queue_replaces_work_that_has_not_started() {
        let queue = LatestJobQueue::default();
        let (completed, receiver) = mpsc::channel();
        let first = completed.clone();
        assert!(
            queue
                .replace(Box::new(move || first.send(1).unwrap()))
                .is_ok()
        );
        assert!(
            queue
                .replace(Box::new(move || completed.send(2).unwrap()))
                .is_ok()
        );

        queue.take().expect("latest queued job")();
        assert_eq!(receiver.recv().unwrap(), 2);
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn guarded_latest_queue_closes_and_drops_pending_work_after_worker_panic() {
        struct DropCounter(Arc<AtomicUsize>);

        impl Drop for DropCounter {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::AcqRel);
            }
        }

        let queue = Arc::new(LatestJobQueue::default());
        let (started_tx, started_rx) = mpsc::channel();
        let (panic_tx, panic_rx) = mpsc::channel();
        assert!(
            queue
                .replace(Box::new(move || {
                    started_tx.send(()).unwrap();
                    panic_rx.recv().unwrap();
                    panic!("expected guarded worker failure");
                }))
                .is_ok()
        );

        let worker_queue = Arc::clone(&queue);
        let worker = std::thread::spawn(move || {
            run_guarded_latest_queue(worker_queue, Arc::new(AtomicUsize::new(1)));
        });
        started_rx.recv().unwrap();

        let dropped = Arc::new(AtomicUsize::new(0));
        let pending_counter = DropCounter(Arc::clone(&dropped));
        assert!(
            queue
                .replace(Box::new(move || drop(pending_counter)))
                .is_ok()
        );
        panic_tx.send(()).unwrap();
        assert!(worker.join().is_err());

        assert_eq!(dropped.load(Ordering::Acquire), 1);
        assert!(queue.take().is_none());

        let rejected_counter = DropCounter(Arc::clone(&dropped));
        let rejected = queue.replace(Box::new(move || drop(rejected_counter)));
        assert!(rejected.is_err());
        drop(rejected);
        assert_eq!(dropped.load(Ordering::Acquire), 2);
    }

    #[test]
    fn a_shared_queue_survives_one_lost_worker_and_closes_when_the_last_one_dies() {
        let queue = Arc::new(LatestJobQueue::default());
        let live_workers = Arc::new(AtomicUsize::new(2));
        let first = CloseLatestJobQueueOnLastExit {
            queue: Arc::clone(&queue),
            live_workers: Arc::clone(&live_workers),
        };
        let second = CloseLatestJobQueueOnLastExit {
            queue: Arc::clone(&queue),
            live_workers: Arc::clone(&live_workers),
        };

        drop(first);
        // One surviving worker still serves the queue, so work is still accepted.
        assert!(queue.replace(Box::new(|| {})).is_ok());
        assert_eq!(live_workers.load(Ordering::Acquire), 1);

        drop(second);
        // With no worker left, accepting work would strand the event loop.
        assert!(queue.replace(Box::new(|| {})).is_err());
        assert_eq!(live_workers.load(Ordering::Acquire), 0);
    }

    #[test]
    fn a_panicking_worker_closes_its_queue_so_the_next_submission_reports_the_loss() {
        let queue = Arc::new(LatestJobQueue::default());
        let (started_tx, started_rx) = mpsc::channel();
        assert!(
            queue
                .replace(Box::new(move || {
                    started_tx.send(()).unwrap();
                    panic!("expected supervised worker failure");
                }))
                .is_ok()
        );

        let worker_queue = Arc::clone(&queue);
        let live_workers = Arc::new(AtomicUsize::new(1));
        let worker_live = Arc::clone(&live_workers);
        let worker =
            std::thread::spawn(move || run_guarded_latest_queue(worker_queue, worker_live));
        started_rx.recv().unwrap();
        assert!(worker.join().is_err());

        assert_eq!(live_workers.load(Ordering::Acquire), 0);
        // schedule_* turns this rejection into a message the viewer can show,
        // instead of an operation that stays busy with no result to deliver.
        assert!(queue.replace(Box::new(|| {})).is_err());
    }

    #[test]
    fn background_queue_rejects_work_when_capacity_is_exhausted() {
        let (sender, _receiver) = mpsc::sync_channel(2);
        assert!(try_schedule_background(&sender, Box::new(|| {})));
        assert!(try_schedule_background(&sender, Box::new(|| {})));
        assert!(!try_schedule_background(&sender, Box::new(|| {})));
    }

    #[test]
    fn decode_concurrency_follows_cores_with_a_ram_safe_ceiling() {
        assert_eq!(
            max_concurrent_file_decodes_for(1),
            MIN_CONCURRENT_FILE_DECODES
        );
        assert_eq!(
            max_concurrent_file_decodes_for(2),
            MIN_CONCURRENT_FILE_DECODES
        );
        assert_eq!(max_concurrent_file_decodes_for(4), 3);
        assert_eq!(
            max_concurrent_file_decodes_for(8),
            MAX_CONCURRENT_FILE_DECODES
        );
        assert_eq!(
            max_concurrent_file_decodes_for(32),
            MAX_CONCURRENT_FILE_DECODES
        );
    }

    #[test]
    fn decode_gate_reserves_a_foreground_slot_and_preserves_total_cap() {
        assert_eq!(background_decode_limit_for(1), 1);
        assert_eq!(background_decode_limit_for(2), 1);
        assert_eq!(background_decode_limit_for(6), 5);

        let gate = Arc::new(DecodeGate::new(MIN_CONCURRENT_FILE_DECODES));
        // Background fills its full bounded share (limit - 1 = 1), leaving one
        // slot reserved for foreground work.
        let first_background =
            acquire_decode_permit_from(Arc::clone(&gate), DecodePriority::Background);
        assert_eq!(gate.state.lock().unwrap().active, 1);
        assert_eq!(gate.state.lock().unwrap().active_background, 1);

        // A second background worker must block instead of taking the reserved
        // foreground slot.
        let blocked_bg_gate = Arc::clone(&gate);
        let (bg_acquired, bg_order) = mpsc::channel();
        let blocked_bg = std::thread::spawn(move || {
            let _permit = acquire_decode_permit_from(blocked_bg_gate, DecodePriority::Background);
            bg_acquired.send("background").unwrap();
        });
        assert!(
            bg_order.recv_timeout(Duration::from_millis(25)).is_err(),
            "background must not consume the reserved foreground slot"
        );

        // Foreground acquires the reserved slot immediately while background
        // stays held, reaching the exact total concurrency cap without waiting.
        let active_foreground =
            acquire_decode_permit_from(Arc::clone(&gate), DecodePriority::Foreground);
        assert_eq!(
            gate.state.lock().unwrap().active,
            MIN_CONCURRENT_FILE_DECODES
        );
        assert_eq!(
            gate.peak_active.load(Ordering::Acquire),
            MIN_CONCURRENT_FILE_DECODES
        );

        // A second foreground waiter outranks the already-waiting background job.
        let (fg_acquired, fg_order) = mpsc::channel();
        let (release_fg, fg_release) = mpsc::channel();
        let fg_gate = Arc::clone(&gate);
        let second_fg = std::thread::spawn(move || {
            let _permit = acquire_decode_permit_from(fg_gate, DecodePriority::Foreground);
            fg_acquired.send("foreground").unwrap();
            fg_release.recv().unwrap();
        });
        let deadline = Instant::now() + Duration::from_secs(1);
        while gate.state.lock().unwrap().waiting_foreground == 0 {
            assert!(
                Instant::now() < deadline,
                "foreground did not reach decode gate"
            );
            std::thread::yield_now();
        }

        drop(active_foreground);
        assert_eq!(
            fg_order.recv_timeout(Duration::from_secs(1)).unwrap(),
            "foreground"
        );
        assert!(bg_order.try_recv().is_err());

        // Releasing the foreground permit frees the reserved slot, while the
        // held first background permit still fills the background lane.
        release_fg.send(()).unwrap();
        second_fg.join().unwrap();
        assert!(
            bg_order.recv_timeout(Duration::from_millis(25)).is_err(),
            "background must remain capped at background_limit while first background runs"
        );

        // Dropping the first background permit lets the queued background run.
        drop(first_background);
        assert_eq!(
            bg_order.recv_timeout(Duration::from_secs(1)).unwrap(),
            "background"
        );
        blocked_bg.join().unwrap();
        assert_eq!(gate.state.lock().unwrap().active, 0);
        assert_eq!(gate.state.lock().unwrap().active_background, 0);
    }

    #[test]
    fn superseded_generation_exits_before_acquiring_a_decode_permit() {
        let generation = AtomicU64::new(2);
        let hook_ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let hook_flag = Arc::clone(&hook_ran);
        let missing = std::path::Path::new("definitely-missing-superseded.jpg");
        assert!(
            DecodedImage::load_if_current(missing, &generation, 1)
                .unwrap()
                .is_none()
        );
        assert!(
            DecodedImage::load_refreshed_regular_if_current(missing, &generation, 1)
                .unwrap()
                .is_none()
        );
        assert!(
            DecodedImage::load_background_if_current_with_hook(
                missing,
                &generation,
                1,
                move || {
                    hook_flag.store(true, Ordering::Release);
                }
            )
            .unwrap()
            .is_none()
        );
        assert!(
            !hook_ran.load(Ordering::Acquire),
            "superseded background decode must exit before acquiring a permit or running its hook"
        );
    }

    #[test]
    fn decode_gate_wakes_background_when_last_foreground_waiter_acquires() {
        let gate = std::sync::Arc::new(DecodeGate::new(3));
        assert_eq!(gate.limit, 3);
        assert_eq!(gate.background_limit, 2);

        let fg1 =
            acquire_decode_permit_from(std::sync::Arc::clone(&gate), DecodePriority::Foreground);
        let fg2 =
            acquire_decode_permit_from(std::sync::Arc::clone(&gate), DecodePriority::Foreground);
        let fg3 =
            acquire_decode_permit_from(std::sync::Arc::clone(&gate), DecodePriority::Foreground);

        let (fg4_entered_tx, fg4_entered_rx) = std::sync::mpsc::channel();
        let (fg4_release_tx, fg4_release_rx) = std::sync::mpsc::channel();
        let fg4_gate = std::sync::Arc::clone(&gate);
        let fg4_thread = std::thread::spawn(move || {
            let permit = acquire_decode_permit_from(fg4_gate, DecodePriority::Foreground);
            fg4_entered_tx.send(()).unwrap();
            fg4_release_rx.recv().unwrap();
            drop(permit);
        });

        // Wait until fg4 is parked as waiting_foreground == 1.
        let deadline = Instant::now() + Duration::from_secs(2);
        while gate.state.lock().unwrap().waiting_foreground == 0 {
            assert!(
                Instant::now() < deadline,
                "foreground waiter did not register"
            );
            std::thread::yield_now();
        }

        let (bg_entered_tx, bg_entered_rx) = std::sync::mpsc::channel();
        let bg_gate = std::sync::Arc::clone(&gate);
        let bg_thread = std::thread::spawn(move || {
            let permit = acquire_decode_permit_from(bg_gate, DecodePriority::Background);
            bg_entered_tx.send(()).unwrap();
            drop(permit);
        });

        // Give the background thread a moment to observe the full gate and park.
        std::thread::sleep(Duration::from_millis(20));
        assert!(bg_entered_rx.try_recv().is_err());

        // Free two foreground slots so fg4 acquires while one spare slot remains
        // for bg_thread even while fg3 and fg4 stay held.
        drop(fg1);
        drop(fg2);
        fg4_entered_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("fg4 must acquire freed foreground permit");
        bg_entered_rx.recv_timeout(Duration::from_secs(1)).expect(
            "background waiter must wake once waiting_foreground drains with spare capacity",
        );

        bg_thread.join().unwrap();
        fg4_release_tx.send(()).unwrap();
        fg4_thread.join().unwrap();
        drop(fg3);
        assert_eq!(gate.state.lock().unwrap().active, 0);
        assert_eq!(gate.state.lock().unwrap().active_background, 0);
        assert_eq!(gate.peak_active.load(Ordering::Acquire), 3);

        // Verify global gate helpers stay consistent.
        assert!(super::max_background_file_decodes() >= 1);
        assert!(super::max_background_file_decodes() <= super::max_concurrent_file_decodes());
        super::reset_peak_active_file_decodes();
        assert!(super::peak_active_file_decodes() <= super::max_concurrent_file_decodes());
    }

    #[test]
    fn jpeg_without_end_marker_is_damaged_and_does_not_offer_retry() {
        let image = image::RgbImage::from_fn(128, 128, |x, y| {
            image::Rgb([((x * 17) % 251) as u8, ((y * 29) % 251) as u8, 200])
        });
        let mut full = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut full), image::ImageFormat::Jpeg)
            .expect("encode JPEG");
        assert!(
            DecodedImage::load_from_memory(&full).is_ok(),
            "complete JPEG fixture"
        );
        let mut padded = full.clone();
        padded.extend_from_slice(&[0u8; 128]);
        assert!(
            DecodedImage::load_from_memory(&padded).is_ok(),
            "marker still inside the final 4 KiB"
        );
        let mut buried = full.clone();
        buried.extend(std::iter::repeat_n(0u8, 4096));
        match DecodedImage::load_from_memory(&buried) {
            Err(error) => {
                let failure = crate::presentation::explain_open_failure(
                    crate::locale::Language::English,
                    &error,
                );
                assert_eq!(
                    failure.cause,
                    crate::presentation::OpenFailureCause::Damaged
                );
                assert!(!failure.allows_retry(), "{error}");
            }
            Ok(_) => panic!("end marker more than 4 KiB from the end decoded"),
        }

        // A cut of a few bytes can still decode as a full image. Some of
        // those images differ from the complete file and do not end in the
        // grey fill. The end marker is the proof the scan reached its end.
        for cut in [1usize, 2, 3, 8, 16, full.len() / 10, full.len() / 2] {
            let end = full.len() - cut;
            match DecodedImage::load_from_memory(&full[..end]) {
                Err(error) => {
                    let failure = crate::presentation::explain_open_failure(
                        crate::locale::Language::English,
                        &error,
                    );
                    assert_eq!(
                        failure.cause,
                        crate::presentation::OpenFailureCause::Damaged,
                        "minus {cut}: {error}"
                    );
                    assert_eq!(failure.sentence, "The file is damaged or incomplete.");
                    assert!(!failure.allows_retry(), "minus {cut}: {error}");
                }
                Ok(_) => panic!("JPEG missing its end marker decoded at minus {cut}"),
            }
        }
    }

    #[test]
    fn jpeg_end_marker_inside_a_comment_does_not_finish_a_cut_scan() {
        let image = image::RgbImage::from_fn(8, 8, |x, y| {
            image::Rgb([(x * 30) as u8, (y * 30) as u8, 40])
        });
        let mut full = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut full), image::ImageFormat::Jpeg)
            .expect("encode JPEG");
        assert!(full.starts_with(&[0xFF, 0xD8]));
        assert!(full.ends_with(&[0xFF, 0xD9]));
        let mut payload = b"padding ".to_vec();
        payload.extend_from_slice(&[0xFF, 0xD9]);
        let length = u16::try_from(payload.len() + 2).expect("comment length");
        let mut commented = Vec::with_capacity(full.len() + payload.len() + 4);
        commented.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xFE]);
        commented.extend_from_slice(&length.to_be_bytes());
        commented.extend_from_slice(&payload);
        commented.extend_from_slice(&full[2..]);
        assert!(
            DecodedImage::load_from_memory(&commented).is_ok(),
            "a comment byte pair does not hide a real end marker"
        );
        commented.truncate(commented.len() - 2);
        assert!(
            commented.windows(2).any(|pair| pair == [0xFF, 0xD9]),
            "the cut fixture still contains the comment byte pair"
        );
        match DecodedImage::load_from_memory(&commented) {
            Err(error) => {
                let failure = crate::presentation::explain_open_failure(
                    crate::locale::Language::English,
                    &error,
                );
                assert_eq!(failure.sentence, "The file is damaged or incomplete.");
                assert!(!failure.allows_retry(), "{error}");
            }
            Ok(_) => panic!("comment end-marker bytes decoded a cut JPEG"),
        }
    }

    #[test]
    fn jpeg_scan_keeps_bytes_after_a_mid_buffer_marker() {
        let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xDA, 0x00, 0x02];
        bytes.extend(std::iter::repeat_n(0x11u8, 64));
        bytes.extend_from_slice(&[0xFF, 0x00, 0xFF, 0xD0]);
        bytes.extend(std::iter::repeat_n(0x22u8, 32));
        bytes.extend_from_slice(&[
            0xFF, 0xC4, 0x00, 0x02, 0xFF, 0xDA, 0x00, 0x02, 0x44, 0xFF, 0xD9,
        ]);
        let mut reader = std::io::Cursor::new(bytes);
        assert!(
            super::jpeg_stream_has_eoi(&mut reader).expect("marker walk"),
            "a marker inside one read must leave the following bytes readable"
        );
    }

    #[test]
    fn jpeg_tail_judges_a_long_scan_without_reading_the_middle() {
        use std::io::{Seek, SeekFrom};

        const LEN: u64 = super::JPEG_EOI_SCAN_WINDOW + 80_000;
        struct Sparse {
            pos: u64,
            middle_reads: u64,
        }
        impl Read for Sparse {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.pos >= LEN || buf.is_empty() {
                    return Ok(0);
                }
                let n = buf
                    .len()
                    .min(usize::try_from(LEN - self.pos).unwrap_or(buf.len()));
                let tail = LEN - super::JPEG_EOI_SCAN_WINDOW;
                for (offset, slot) in buf.iter_mut().enumerate().take(n) {
                    let at = self.pos + u64::try_from(offset).unwrap_or(0);
                    if at >= 8 * 1024 && at < tail {
                        self.middle_reads += 1;
                    }
                    *slot = match at {
                        0 => 0xFF,
                        1 => 0xD8,
                        position if position + 2 == LEN => 0xFF,
                        position if position + 1 == LEN => 0xD9,
                        _ => 0x11,
                    };
                }
                self.pos += u64::try_from(n).unwrap_or(0);
                Ok(n)
            }
        }
        impl Seek for Sparse {
            fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
                let next = match pos {
                    SeekFrom::Start(offset) => offset,
                    SeekFrom::End(offset) => LEN
                        .checked_add_signed(offset)
                        .ok_or_else(|| std::io::Error::other("seek"))?,
                    SeekFrom::Current(offset) => self
                        .pos
                        .checked_add_signed(offset)
                        .ok_or_else(|| std::io::Error::other("seek"))?,
                };
                self.pos = next;
                Ok(self.pos)
            }
        }

        let sparse = Sparse {
            pos: 0,
            middle_reads: 0,
        };
        let mut reader = std::io::BufReader::new(sparse);
        assert!(
            super::jpeg_stream_has_eoi(&mut reader).expect("tail check"),
            "the end marker in a long scan is in the tail"
        );
        assert_eq!(reader.get_ref().middle_reads, 0);

        let mut covered = vec![0x11u8; usize::try_from(LEN).unwrap()];
        covered[0] = 0xFF;
        covered[1] = 0xD8;
        let comment_at = covered.len() - 32;
        covered[comment_at] = 0xFF;
        covered[comment_at + 1] = 0xFE;
        let comment_len = 30u16;
        covered[comment_at + 2..comment_at + 4].copy_from_slice(&comment_len.to_be_bytes());
        covered[comment_at + 8] = 0xFF;
        covered[comment_at + 9] = 0xD9;
        let mut covered_reader = std::io::Cursor::new(covered);
        assert!(
            !super::jpeg_stream_has_eoi(&mut covered_reader).expect("covered tail"),
            "a comment byte pair in the tail does not finish a long scan"
        );
    }

    #[test]
    fn jpeg_larger_than_the_decode_cap_is_damaged_without_a_full_scan() {
        use std::io::{Seek, SeekFrom};

        struct Claimed {
            reads: AtomicUsize,
        }
        impl Read for Claimed {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.reads.fetch_add(1, Ordering::Relaxed);
                if buf.len() >= 2 {
                    buf[0] = 0xFF;
                    buf[1] = 0xD8;
                    return Ok(2);
                }
                Ok(0)
            }
        }
        impl Seek for Claimed {
            fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
                match pos {
                    SeekFrom::End(0) => Ok(viewr_protocol::MAX_RGBA_BYTES + 1),
                    SeekFrom::Start(0) => Ok(0),
                    other => Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        format!("unexpected seek: {other:?}"),
                    )),
                }
            }
        }

        let claimed = Claimed {
            reads: AtomicUsize::new(0),
        };
        let mut reader = std::io::BufReader::new(claimed);
        let found = super::jpeg_stream_has_eoi(&mut reader).expect("size check");
        assert!(!found);
        assert_eq!(reader.get_ref().reads.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn truncated_webp_and_tiff_are_damaged() {
        let image = image::RgbImage::from_pixel(32, 24, image::Rgb([12, 34, 56]));
        for format in [image::ImageFormat::WebP, image::ImageFormat::Tiff] {
            let mut full = Vec::new();
            image
                .write_to(&mut Cursor::new(&mut full), format)
                .unwrap_or_else(|error| panic!("encode {format:?}: {error}"));
            assert!(
                DecodedImage::load_from_memory(&full).is_ok(),
                "{format:?} fixture"
            );
            let half = &full[..full.len() / 2];
            match DecodedImage::load_from_memory(half) {
                Err(error) => {
                    let failure = crate::presentation::explain_open_failure(
                        crate::locale::Language::English,
                        &error,
                    );
                    assert_eq!(
                        failure.cause,
                        crate::presentation::OpenFailureCause::Damaged,
                        "{format:?}: {error}"
                    );
                    assert_eq!(failure.sentence, "The file is damaged or incomplete.");
                    assert!(!failure.allows_retry(), "{format:?}");
                }
                Ok(_) => panic!("truncated {format:?} at 50% unexpectedly decoded"),
            }
        }
    }

    #[test]
    fn truncated_ico_is_damaged_and_does_not_offer_retry() {
        let image = image::RgbImage::from_pixel(16, 16, image::Rgb([9, 8, 7]));
        let mut full = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut full), image::ImageFormat::Ico)
            .expect("encode ICO");
        assert!(
            DecodedImage::load_from_memory_with_extension(&full, "ico").is_ok(),
            "complete ICO fixture"
        );
        let half = &full[..full.len() / 2];
        match DecodedImage::load_from_memory_with_extension(half, "ico") {
            Err(error) => {
                let failure = crate::presentation::explain_open_failure(
                    crate::locale::Language::English,
                    &error,
                );
                assert_eq!(
                    failure.cause,
                    crate::presentation::OpenFailureCause::Damaged,
                    "{error}"
                );
                assert_eq!(failure.sentence, "The file is damaged or incomplete.");
                assert!(!failure.allows_retry(), "{error}");
            }
            Ok(_) => panic!("truncated ICO unexpectedly decoded"),
        }
    }

    #[test]
    fn suffix_has_uncovered_eoi_ignores_marker_bytes_inside_covered_segment() {
        // A valid COM/APP1 segment whose payload happens to contain 0xFF 0xFE 0xFF 0xFF
        // must not extend cover_end past the real EOI that follows the segment.
        let mut suffix = vec![0x11_u8; super::JPEG_EOI_SCAN_WINDOW as usize];
        let seg_start = suffix.len() - 64;
        suffix[seg_start] = 0xFF;
        suffix[seg_start + 1] = 0xE1; // APP1
        let seg_len = 20_u16; // covers [seg_start .. seg_start + 22)
        suffix[seg_start + 2..seg_start + 4].copy_from_slice(&seg_len.to_be_bytes());
        // Embedded fake marker header inside the APP1 payload that would claim
        // length 0xFFFF and cover the real EOI if inspected while covered.
        suffix[seg_start + 6] = 0xFF;
        suffix[seg_start + 7] = 0xFE;
        suffix[seg_start + 8] = 0xFF;
        suffix[seg_start + 9] = 0xFF;
        // Real EOI after the APP1 segment ends.
        let eoi = suffix.len() - 2;
        suffix[eoi] = 0xFF;
        suffix[eoi + 1] = 0xD9;
        assert!(super::suffix_has_uncovered_eoi(&suffix));
    }

    #[test]
    fn png_allows_more_than_4096_idat_chunks_while_bounding_metadata_chunks() {
        let mut many_idat = PNG_SIGNATURE.to_vec();
        for _ in 0..(super::MAX_CONTAINER_CHUNKS + 16) {
            many_idat.extend_from_slice(&0_u32.to_be_bytes());
            many_idat.extend_from_slice(b"IDAT");
            many_idat.extend_from_slice(&0_u32.to_be_bytes());
        }
        many_idat.extend_from_slice(&0_u32.to_be_bytes());
        many_idat.extend_from_slice(b"IEND");
        many_idat.extend_from_slice(&0_u32.to_be_bytes());
        assert!(super::enforce_embedded_metadata_limits(Cursor::new(many_idat)).is_ok());

        let mut many_text = PNG_SIGNATURE.to_vec();
        for _ in 0..=(super::MAX_CONTAINER_CHUNKS) {
            many_text.extend_from_slice(&0_u32.to_be_bytes());
            many_text.extend_from_slice(b"tEXt");
            many_text.extend_from_slice(&0_u32.to_be_bytes());
        }
        many_text.extend_from_slice(&0_u32.to_be_bytes());
        many_text.extend_from_slice(b"IEND");
        many_text.extend_from_slice(&0_u32.to_be_bytes());
        assert!(super::enforce_embedded_metadata_limits(Cursor::new(many_text)).is_err());
    }

    #[test]
    fn jpeg_metadata_preflight_bounds_exif_icc_comments_and_segments() {
        // Oversized cumulative APP2 ICC_PROFILE segments (> MAX_ICC_PROFILE_BYTES).
        let mut oversized_icc = vec![0xFF, 0xD8];
        let payload_len = 60_000_usize;
        let chunk_payload = payload_len - 14;
        let count = (MAX_ICC_PROFILE_BYTES / chunk_payload) + 2;
        for seq in 0..count {
            oversized_icc.extend_from_slice(&[0xFF, 0xE2]);
            let seg_len = u16::try_from(payload_len + 2).unwrap();
            oversized_icc.extend_from_slice(&seg_len.to_be_bytes());
            oversized_icc.extend_from_slice(b"ICC_PROFILE\0");
            oversized_icc.push(u8::try_from((seq % 255) + 1).unwrap());
            oversized_icc.push(255);
            oversized_icc.resize(oversized_icc.len() + chunk_payload, 0);
        }
        oversized_icc.extend_from_slice(&[0xFF, 0xD9]);
        let err = super::enforce_embedded_metadata_limits(Cursor::new(oversized_icc)).unwrap_err();
        assert!(err.to_string().contains("JPEG ICC profile"), "{err}");

        // Oversized cumulative COM segments (> 2 MiB).
        let mut oversized_com = vec![0xFF, 0xD8];
        for _ in 0..40 {
            oversized_com.extend_from_slice(&[0xFF, 0xFE]);
            let seg_len = u16::try_from(60_000 + 2).unwrap();
            oversized_com.extend_from_slice(&seg_len.to_be_bytes());
            oversized_com.resize(oversized_com.len() + 60_000, b'A');
        }
        oversized_com.extend_from_slice(&[0xFF, 0xD9]);
        let err = super::enforce_embedded_metadata_limits(Cursor::new(oversized_com)).unwrap_err();
        assert!(err.to_string().contains("JPEG comment"), "{err}");
    }

    #[test]
    fn webp_anmf_preflight_rejects_mismatched_alph_vp8_and_vp8l_dimensions() {
        let build_webp = |anmf_payload: &[u8]| -> Vec<u8> {
            let mut webp = Vec::new();
            webp.extend_from_slice(b"RIFF");
            let riff_len =
                u32::try_from(4 + 18 + 8 + anmf_payload.len() + (anmf_payload.len() % 2)).unwrap();
            webp.extend_from_slice(&riff_len.to_le_bytes());
            webp.extend_from_slice(b"WEBP");
            // Animated 8x8 VP8X header so ANMF frame bounds (4x4) pass canvas validation.
            webp.extend_from_slice(b"VP8X");
            webp.extend_from_slice(&10_u32.to_le_bytes());
            webp.extend_from_slice(&[0x12, 0, 0, 0, 7, 0, 0, 7, 0, 0]);
            webp.extend_from_slice(b"ANMF");
            webp.extend_from_slice(&u32::try_from(anmf_payload.len()).unwrap().to_le_bytes());
            webp.extend_from_slice(anmf_payload);
            if anmf_payload.len() % 2 == 1 {
                webp.push(0);
            }
            webp
        };

        // ANMF declares 4x4, ALPH followed by VP8 keyframe declaring 8x8 -> must fail.
        let mut anmf_alph_mismatch = vec![0_u8; 16];
        anmf_alph_mismatch[6] = 3; // width = 4
        anmf_alph_mismatch[9] = 3; // height = 4
        anmf_alph_mismatch.extend_from_slice(b"ALPH");
        anmf_alph_mismatch.extend_from_slice(&2_u32.to_le_bytes());
        anmf_alph_mismatch.extend_from_slice(&[1, 0]);
        anmf_alph_mismatch.extend_from_slice(b"VP8 ");
        anmf_alph_mismatch.extend_from_slice(&10_u32.to_le_bytes());
        anmf_alph_mismatch.extend_from_slice(&[0, 0, 0, 0x9d, 0x01, 0x2a, 8, 0, 8, 0]);
        let err =
            super::enforce_embedded_metadata_limits(Cursor::new(build_webp(&anmf_alph_mismatch)))
                .unwrap_err();
        assert!(err.to_string().contains("VP8 bitstream"), "{err}");

        // ANMF ALPH followed by VP8L instead of VP8 -> must fail.
        let mut anmf_alph_bad_next = vec![0_u8; 16];
        anmf_alph_bad_next[6] = 3;
        anmf_alph_bad_next[9] = 3;
        anmf_alph_bad_next.extend_from_slice(b"ALPH");
        anmf_alph_bad_next.extend_from_slice(&2_u32.to_le_bytes());
        anmf_alph_bad_next.extend_from_slice(&[1, 0]);
        anmf_alph_bad_next.extend_from_slice(b"VP8L");
        anmf_alph_bad_next.extend_from_slice(&5_u32.to_le_bytes());
        anmf_alph_bad_next.extend_from_slice(&[0x2f, 3, 0, 0, 0]);
        let err =
            super::enforce_embedded_metadata_limits(Cursor::new(build_webp(&anmf_alph_bad_next)))
                .unwrap_err();
        assert!(err.to_string().contains("VP8 frame"), "{err}");

        // ANMF declares 4x4, VP8L declares 8x8 -> must fail.
        let mut anmf_vp8l_mismatch = vec![0_u8; 16];
        anmf_vp8l_mismatch[6] = 3;
        anmf_vp8l_mismatch[9] = 3;
        anmf_vp8l_mismatch.extend_from_slice(b"VP8L");
        anmf_vp8l_mismatch.extend_from_slice(&5_u32.to_le_bytes());
        let bits = 7_u32 | (7_u32 << 14);
        anmf_vp8l_mismatch.push(0x2f);
        anmf_vp8l_mismatch.extend_from_slice(&bits.to_le_bytes());
        let err =
            super::enforce_embedded_metadata_limits(Cursor::new(build_webp(&anmf_vp8l_mismatch)))
                .unwrap_err();
        assert!(err.to_string().contains("VP8L bitstream"), "{err}");
    }

    #[test]
    fn openexr_preflight_rejects_dwa_deep_and_ripmap_chunk_explosions() {
        let push_attr = |buf: &mut Vec<u8>, name: &[u8], kind: &[u8], value: &[u8]| {
            buf.extend_from_slice(name);
            buf.push(0);
            buf.extend_from_slice(kind);
            buf.push(0);
            buf.extend_from_slice(&i32::try_from(value.len()).unwrap().to_le_bytes());
            buf.extend_from_slice(value);
        };
        let box2i = |w: i32, h: i32| -> [u8; 16] {
            let mut out = [0_u8; 16];
            out[8..12].copy_from_slice(&(w - 1).to_le_bytes());
            out[12..16].copy_from_slice(&(h - 1).to_le_bytes());
            out
        };

        // DWAB compression (9) rejected before decoder.
        let mut dwab = super::OPENEXR_MAGIC.to_vec();
        dwab.extend_from_slice(&2_u32.to_le_bytes());
        push_attr(&mut dwab, b"dataWindow", b"box2i", &box2i(64, 64));
        push_attr(&mut dwab, b"compression", b"compression", &[9]);
        dwab.push(0);
        let err = super::validate_openexr_header(&mut Cursor::new(dwab)).unwrap_err();
        assert!(err.to_string().contains("DWA/DWAB"), "{err}");

        // Deep data flag (0x0800) rejected.
        let mut deep = super::OPENEXR_MAGIC.to_vec();
        deep.extend_from_slice(&(2_u32 | 0x0800).to_le_bytes());
        deep.push(0);
        let err = super::validate_openexr_header(&mut Cursor::new(deep)).unwrap_err();
        assert!(err.to_string().contains("deep data"), "{err}");

        // RipMap (levelMode = 2) with 1x1 tiles on 512x512 exceeds MAX_EXR_CHUNKS
        // even though single-level 512*512 = 262_144 sits right at the limit.
        let mut ripmap = super::OPENEXR_MAGIC.to_vec();
        ripmap.extend_from_slice(&(2_u32 | 0x0200).to_le_bytes());
        push_attr(&mut ripmap, b"dataWindow", b"box2i", &box2i(512, 512));
        let mut tiledesc = [0_u8; 9];
        tiledesc[0..4].copy_from_slice(&1_u32.to_le_bytes());
        tiledesc[4..8].copy_from_slice(&1_u32.to_le_bytes());
        tiledesc[8] = 2; // RIPMAP_LEVELS
        push_attr(&mut ripmap, b"tiles", b"tiledesc", &tiledesc);
        ripmap.push(0);
        let err = super::validate_openexr_header(&mut Cursor::new(ripmap)).unwrap_err();
        assert!(err.to_string().contains("chunk count"), "{err}");

        // Multi-part EXR whose combined chunk count exceeds MAX_EXR_CHUNKS is rejected.
        let mut multipart = super::OPENEXR_MAGIC.to_vec();
        multipart.extend_from_slice(&(2_u32 | 0x1000).to_le_bytes());
        let mut one_level_tile = [0_u8; 9];
        one_level_tile[0..4].copy_from_slice(&1_u32.to_le_bytes());
        one_level_tile[4..8].copy_from_slice(&1_u32.to_le_bytes());
        for _ in 0..2 {
            push_attr(&mut multipart, b"type", b"string", b"tiledimage");
            push_attr(&mut multipart, b"dataWindow", b"box2i", &box2i(400, 400));
            push_attr(&mut multipart, b"tiles", b"tiledesc", &one_level_tile);
            multipart.push(0);
        }
        multipart.push(0);
        let err = super::validate_openexr_header(&mut Cursor::new(multipart)).unwrap_err();
        assert!(err.to_string().contains("total chunk count"), "{err}");
    }

    #[test]
    fn hdr_and_pnm_header_preflights_bound_header_bytes_and_dimensions() {
        let mut huge_hdr_header = b"#?RADIANCE\n".to_vec();
        huge_hdr_header.resize(super::MAX_TEXT_HEADER_BYTES + 128, b'a');
        let err = super::validate_hdr_header(&mut Cursor::new(huge_hdr_header)).unwrap_err();
        assert!(err.to_string().contains("HDR header"), "{err}");

        // `\r\n` is NOT treated as the blank header terminator by `image`'s
        // HdrDecoder, so a `\r\n` followed by an oversized header must be caught.
        let mut crlf_bypass = b"#?RADIANCE\n\r\n".to_vec();
        crlf_bypass.resize(super::MAX_TEXT_HEADER_BYTES + 128, b'b');
        let err = super::validate_hdr_header(&mut Cursor::new(crlf_bypass)).unwrap_err();
        assert!(err.to_string().contains("HDR header"), "{err}");

        let huge_hdr_dims = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 99999 +X 99999\n";
        assert!(super::validate_hdr_header(&mut Cursor::new(&huge_hdr_dims[..])).is_err());

        let mut huge_pam = b"P7\n".to_vec();
        huge_pam.resize(super::MAX_TEXT_HEADER_BYTES + 128, b'#');
        let err = super::validate_pnm_header(&mut Cursor::new(huge_pam)).unwrap_err();
        assert!(err.to_string().contains("PAM header"), "{err}");

        let huge_pam_dims = b"P7\nWIDTH 99999\nHEIGHT 99999\nDEPTH 4\nMAXVAL 255\nENDHDR\n";
        assert!(super::validate_pnm_header(&mut Cursor::new(&huge_pam_dims[..])).is_err());

        let mut huge_ppm_comment = b"P6\n# ".to_vec();
        huge_ppm_comment.resize(super::MAX_TEXT_HEADER_BYTES + 128, b'c');
        let err = super::validate_pnm_header(&mut Cursor::new(huge_ppm_comment)).unwrap_err();
        assert!(err.to_string().contains("PNM header"), "{err}");
    }

    #[test]
    fn webp_anmf_preflight_blocks_unpadded_final_and_odd_multiframe_bypasses() {
        let build_anmf_alph_non_vp8 = |anmf_len: u32, payload_len: usize| {
            let mut webp = Vec::new();
            webp.extend_from_slice(b"RIFF");
            webp.extend_from_slice(&0_u32.to_le_bytes());
            webp.extend_from_slice(b"WEBP");
            webp.extend_from_slice(b"VP8X");
            webp.extend_from_slice(&10_u32.to_le_bytes());
            webp.extend_from_slice(&[0x12, 0, 0, 0, 3, 0, 0, 3, 0, 0]); // animated 4x4
            webp.extend_from_slice(b"ANMF");
            webp.extend_from_slice(&anmf_len.to_le_bytes());
            // 16-byte ANMF header: 4x4 frame.
            let mut hdr = [0_u8; 16];
            hdr[6..9].copy_from_slice(&[3, 0, 0]);
            hdr[9..12].copy_from_slice(&[3, 0, 0]);
            webp.extend_from_slice(&hdr);
            // ALPH sub-chunk (2 bytes) + invalid VP8L follower (9 bytes) -> odd total 16 + 10 + 17 = 43.
            webp.extend_from_slice(b"ALPH");
            webp.extend_from_slice(&2_u32.to_le_bytes());
            webp.extend_from_slice(&[1, 0]);
            webp.extend_from_slice(b"VP8L");
            let rem = payload_len.saturating_sub(16 + 10 + 8);
            webp.extend_from_slice(&(rem as u32).to_le_bytes());
            webp.extend(std::iter::repeat_n(0_u8, rem));
            let riff_len = (webp.len() - 8) as u32;
            webp[4..8].copy_from_slice(&riff_len.to_le_bytes());
            webp
        };

        // Bypass A: final odd-length ANMF with NO trailing pad byte (`next > file_len`
        // while `end == file_len`) must still validate and reject `ALPH + VP8L`.
        let unpadded_odd_final = build_anmf_alph_non_vp8(43, 43);
        let err = super::enforce_webp_icc_limit(&mut Cursor::new(unpadded_odd_final)).unwrap_err();
        assert!(err.to_string().contains("VP8 frame"), "{err}");

        // Bypass B: odd-length ANMF followed by another chunk must be rejected
        // because `image-webp` does not round odd ANMF lengths when stepping frames.
        let mut odd_multiframe = Vec::new();
        odd_multiframe.extend_from_slice(b"RIFF");
        odd_multiframe.extend_from_slice(&0_u32.to_le_bytes());
        odd_multiframe.extend_from_slice(b"WEBP");
        odd_multiframe.extend_from_slice(b"VP8X");
        odd_multiframe.extend_from_slice(&10_u32.to_le_bytes());
        odd_multiframe.extend_from_slice(&[0x12, 0, 0, 0, 1, 0, 0, 1, 0, 0]); // animated 2x2
        odd_multiframe.extend_from_slice(b"ANMF");
        odd_multiframe.extend_from_slice(&35_u32.to_le_bytes()); // odd length
        let mut hdr = [0_u8; 16];
        hdr[6..9].copy_from_slice(&[1, 0, 0]); // 2x2
        hdr[9..12].copy_from_slice(&[1, 0, 0]);
        odd_multiframe.extend_from_slice(&hdr);
        odd_multiframe.extend_from_slice(b"VP8 ");
        odd_multiframe.extend_from_slice(&11_u32.to_le_bytes());
        let mut vp8 = [0_u8; 11];
        vp8[3..6].copy_from_slice(&[0x9d, 0x01, 0x2a]);
        vp8[6..8].copy_from_slice(&2_u16.to_le_bytes());
        vp8[8..10].copy_from_slice(&2_u16.to_le_bytes());
        odd_multiframe.extend_from_slice(&vp8);
        odd_multiframe.push(0); // trailing pad byte followed by another chunk
        odd_multiframe.extend_from_slice(b"ANMF");
        odd_multiframe.extend_from_slice(&24_u32.to_le_bytes());
        odd_multiframe.extend_from_slice(&[0_u8; 24]);
        let riff_len = (odd_multiframe.len() - 8) as u32;
        odd_multiframe[4..8].copy_from_slice(&riff_len.to_le_bytes());
        let err = super::enforce_webp_icc_limit(&mut Cursor::new(odd_multiframe)).unwrap_err();
        assert!(err.to_string().contains("even"), "{err}");

        // Truncated ANMF chunk (declared length exceeds EOF) must fail closed.
        let truncated = build_anmf_alph_non_vp8(200, 44);
        let err = super::enforce_webp_icc_limit(&mut Cursor::new(truncated)).unwrap_err();
        assert!(err.to_string().contains("truncated"), "{err}");
    }

    #[test]
    fn openexr_preflight_rejects_oversized_tile_and_rle_blocks() {
        // 1x1 dataWindow with 20,000x20,000 tiles would allow a 2 GiB chunk pre-allocation.
        let huge_tile = super::ExrTileDesc {
            width: 20_000,
            height: 20_000,
            level_mode: 0,
            rounding_mode: 0,
        };
        let err = super::check_openexr_part_limits(
            Some((1, 1)),
            None,
            Some(huge_tile),
            true,
            Some(16),
            Some(0),
        )
        .unwrap_err();
        assert!(err.to_string().contains("safety limits"), "{err}");

        // RLE compression (1) with a 2 MiB block could amplify 64x into 128 MiB+.
        let large_rle_tile = super::ExrTileDesc {
            width: 512,
            height: 256,
            level_mode: 0,
            rounding_mode: 0,
        };
        let err = super::check_openexr_part_limits(
            Some((512, 256)),
            None,
            Some(large_rle_tile),
            true,
            Some(16),
            Some(1),
        )
        .unwrap_err();
        assert!(err.to_string().contains("safety limits"), "{err}");

        // Scanline EXR (`is_tiled = false`) with a dummy small `tiles` attribute must
        // still enforce the scanline RLE block limit (65535 * 256 = 16 MiB > 1 MiB).
        let dummy_small_tile = super::ExrTileDesc {
            width: 16,
            height: 1,
            level_mode: 0,
            rounding_mode: 0,
        };
        let err = super::check_openexr_part_limits(
            Some((65_535, 1)),
            None,
            Some(dummy_small_tile),
            false,
            Some(256),
            Some(1),
        )
        .unwrap_err();
        assert!(err.to_string().contains("safety limits"), "{err}");

        // Normal 64x64 RGBA f32 RLE tile (64 KiB) remains accepted.
        let small_rle_tile = super::ExrTileDesc {
            width: 64,
            height: 64,
            level_mode: 0,
            rounding_mode: 0,
        };
        assert!(
            super::check_openexr_part_limits(
                Some((256, 256)),
                Some((256, 256)),
                Some(small_rle_tile),
                true,
                Some(16),
                Some(1),
            )
            .is_ok()
        );
    }

    #[test]
    fn svg_rejects_huge_stroke_before_group_layer_tessellation_and_caps_scanline_work() {
        use std::fmt::Write as _;

        let stroked_group = br#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">
            <g opacity="0.5"><path stroke="black" stroke-width="1e12" fill="none" d="M 0 0 C 10 0 0 10 10 10"/></g>
        </svg>"#;
        let Err(err) = DecodedImage::load_svg_bytes(stroked_group) else {
            panic!("huge stroke inside isolated group must be rejected");
        };
        assert!(err.to_string().contains("safety profile"), "{err}");

        // Tall path with many full-height diagonal segments exceeds scanline edge work.
        let mut tall_diag = String::from(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="8000"><path fill="black" d="M 0 0"#,
        );
        for index in 0..700 {
            let x = (index % 90) + 5;
            let y = if index % 2 == 0 { 7999 } else { 0 };
            let _ = write!(tall_diag, " L {x} {y}");
        }
        tall_diag.push_str(r#" Z"/></svg>"#);
        let Err(err) = DecodedImage::load_svg_bytes(tall_diag.as_bytes()) else {
            panic!("tall high-segment SVG path must be rejected");
        };
        assert!(err.to_string().contains("safety limit"), "{err}");
    }

    #[test]
    fn progressive_jpeg_inter_scan_metadata_flood_is_rejected() {
        let mut jpeg = Vec::new();
        jpeg.extend_from_slice(&[0xff, 0xd8, 0x00]); // SOI + non-0xFF padding byte
        // Minimal SOF2 (progressive) 1x1 marker.
        jpeg.extend_from_slice(&[0xff, 0xc2, 0x00, 0x0b, 8, 0, 1, 0, 1, 1, 1, 0x11, 0]);
        // Minimal SOS header + entropy bytes containing 0xFF 0x00 stuffing and 0xFF 0x01 TEM.
        jpeg.extend_from_slice(&[0xff, 0xda, 0x00, 0x08, 1, 1, 0, 0, 63, 0]);
        jpeg.extend_from_slice(&[0x12, 0xff, 0x00, 0xff, 0x01, 0x34]);
        // Inter-scan APP2 ICC_PROFILE segments totaling > 10 MiB (with 0x00 padding between markers).
        let chunk_payload = 60_000_usize;
        let seg_len = u16::try_from(2 + 14 + chunk_payload).unwrap();
        for seq in 1..=180_u8 {
            jpeg.push(0x00);
            jpeg.extend_from_slice(&[0xff, 0xe2]);
            jpeg.extend_from_slice(&seg_len.to_be_bytes());
            jpeg.extend_from_slice(b"ICC_PROFILE\0");
            jpeg.extend_from_slice(&[seq, 180]);
            jpeg.extend(std::iter::repeat_n(0_u8, chunk_payload));
        }
        jpeg.extend_from_slice(&[0xff, 0xd9]); // EOI

        let err = super::enforce_jpeg_metadata_limit(&mut Cursor::new(jpeg)).unwrap_err();
        assert!(err.to_string().contains("ICC profile"), "{err}");

        // Multi-scan non-interleaved baseline SOF0 (3 components, SOS has 1 component) must
        // also enforce inter-scan metadata limits.
        let mut baseline_multiscan = Vec::new();
        baseline_multiscan.extend_from_slice(&[0xff, 0xd8]);
        baseline_multiscan.extend_from_slice(&[
            0xff, 0xc0, 0x00, 0x11, 8, 0, 1, 0, 1, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0,
        ]);
        baseline_multiscan.extend_from_slice(&[0xff, 0xda, 0x00, 0x08, 1, 1, 0, 0, 63, 0]);
        baseline_multiscan.extend_from_slice(&[0x12, 0x34]);
        for seq in 1..=180_u8 {
            baseline_multiscan.extend_from_slice(&[0xff, 0xe2]);
            baseline_multiscan.extend_from_slice(&seg_len.to_be_bytes());
            baseline_multiscan.extend_from_slice(b"ICC_PROFILE\0");
            baseline_multiscan.extend_from_slice(&[seq, 180]);
            baseline_multiscan.extend(std::iter::repeat_n(0_u8, chunk_payload));
        }
        baseline_multiscan.extend_from_slice(&[0xff, 0xd9]);
        let err =
            super::enforce_jpeg_metadata_limit(&mut Cursor::new(baseline_multiscan)).unwrap_err();
        assert!(err.to_string().contains("ICC profile"), "{err}");
    }

    #[test]
    fn openexr_preflight_rejects_duplicate_padded_and_oversized_display_window_attrs() {
        let push_attr = |buf: &mut Vec<u8>, name: &[u8], kind: &[u8], value: &[u8]| {
            buf.extend_from_slice(name);
            buf.push(0);
            buf.extend_from_slice(kind);
            buf.push(0);
            buf.extend_from_slice(&i32::try_from(value.len()).unwrap().to_le_bytes());
            buf.extend_from_slice(value);
        };
        let box2i = |w: i32, h: i32| -> [u8; 16] {
            let mut out = [0_u8; 16];
            out[8..12].copy_from_slice(&(w - 1).to_le_bytes());
            out[12..16].copy_from_slice(&(h - 1).to_le_bytes());
            out
        };

        // Duplicate `compression` attribute must fail closed.
        let mut dup = super::OPENEXR_MAGIC.to_vec();
        dup.extend_from_slice(&2_u32.to_le_bytes());
        push_attr(&mut dup, b"dataWindow", b"box2i", &box2i(16, 16));
        push_attr(&mut dup, b"compression", b"compression", &[0]);
        push_attr(&mut dup, b"compression", b"compression", &[9]);
        dup.push(0);
        let err = super::validate_openexr_header(&mut Cursor::new(dup)).unwrap_err();
        assert!(err.to_string().contains("duplicate compression"), "{err}");

        // Padded 2-byte `compression` attribute must fail closed instead of being skipped.
        let mut padded = super::OPENEXR_MAGIC.to_vec();
        padded.extend_from_slice(&2_u32.to_le_bytes());
        push_attr(&mut padded, b"dataWindow", b"box2i", &box2i(16, 16));
        push_attr(&mut padded, b"compression", b"compression", &[9, 0]);
        padded.push(0);
        let err = super::validate_openexr_header(&mut Cursor::new(padded)).unwrap_err();
        assert!(
            err.to_string().contains("compression attribute is invalid"),
            "{err}"
        );

        // Oversized `displayWindow` behind a tiny `dataWindow` must fail closed.
        let mut big_display = super::OPENEXR_MAGIC.to_vec();
        big_display.extend_from_slice(&2_u32.to_le_bytes());
        push_attr(&mut big_display, b"dataWindow", b"box2i", &box2i(16, 16));
        push_attr(
            &mut big_display,
            b"displayWindow",
            b"box2i",
            &box2i(100_000, 100_000),
        );
        big_display.push(0);
        let err = super::validate_openexr_header(&mut Cursor::new(big_display)).unwrap_err();
        assert!(err.to_string().contains("displayWindow"), "{err}");
    }

    #[test]
    fn tiff_and_bigtiff_preflight_bounds_ifd_cycles_and_oversized_tags() {
        // Classic LE TIFF claiming a 256 MiB SampleFormat (tag 339) in a ~26-byte file.
        let mut sample_format_bomb = Vec::new();
        sample_format_bomb.extend_from_slice(b"II\x2a\x00");
        sample_format_bomb.extend_from_slice(&8_u32.to_le_bytes());
        sample_format_bomb.extend_from_slice(&1_u16.to_le_bytes()); // 1 IFD entry
        sample_format_bomb.extend_from_slice(&339_u16.to_le_bytes()); // SampleFormat
        sample_format_bomb.extend_from_slice(&3_u16.to_le_bytes()); // SHORT (2 bytes)
        sample_format_bomb.extend_from_slice(&(128_u32 * 1024 * 1024).to_le_bytes());
        sample_format_bomb.extend_from_slice(&0_u32.to_le_bytes());
        sample_format_bomb.extend_from_slice(&0_u32.to_le_bytes()); // next IFD = 0
        let err =
            super::enforce_embedded_metadata_limits(Cursor::new(sample_format_bomb)).unwrap_err();
        assert!(err.to_string().contains("safety limit"), "{err}");

        // Classic BE TIFF with oversized ICC profile tag (34675).
        let mut icc_bomb = Vec::new();
        icc_bomb.extend_from_slice(b"MM\x00\x2a");
        icc_bomb.extend_from_slice(&8_u32.to_be_bytes());
        icc_bomb.extend_from_slice(&1_u16.to_be_bytes());
        icc_bomb.extend_from_slice(&34_675_u16.to_be_bytes()); // ICC profile
        icc_bomb.extend_from_slice(&7_u16.to_be_bytes()); // UNDEFINED
        icc_bomb.extend_from_slice(&(20_u32 * 1024 * 1024).to_be_bytes());
        icc_bomb.extend_from_slice(&0_u32.to_be_bytes());
        icc_bomb.extend_from_slice(&0_u32.to_be_bytes());
        let err = super::enforce_embedded_metadata_limits(Cursor::new(icc_bomb)).unwrap_err();
        assert!(err.to_string().contains("ICC profile"), "{err}");

        // Classic LE TIFF with an IFD cycle (IFD at 8 points back to 8).
        let mut cycle = Vec::new();
        cycle.extend_from_slice(b"II\x2a\x00");
        cycle.extend_from_slice(&8_u32.to_le_bytes());
        cycle.extend_from_slice(&0_u16.to_le_bytes());
        cycle.extend_from_slice(&8_u32.to_le_bytes());
        let err = super::enforce_embedded_metadata_limits(Cursor::new(cycle)).unwrap_err();
        assert!(err.to_string().contains("cycle"), "{err}");

        // BigTIFF with external tag offset pointing past EOF.
        let mut bigtiff_oob = Vec::new();
        bigtiff_oob.extend_from_slice(b"II\x2b\x00");
        bigtiff_oob.extend_from_slice(&8_u16.to_le_bytes()); // offset byte size
        bigtiff_oob.extend_from_slice(&0_u16.to_le_bytes()); // reserved
        bigtiff_oob.extend_from_slice(&16_u64.to_le_bytes()); // first IFD at 16
        bigtiff_oob.extend_from_slice(&1_u64.to_le_bytes()); // 1 entry
        bigtiff_oob.extend_from_slice(&270_u16.to_le_bytes()); // ImageDescription
        bigtiff_oob.extend_from_slice(&2_u16.to_le_bytes()); // ASCII
        bigtiff_oob.extend_from_slice(&4096_u64.to_le_bytes()); // > 8 inline, exceeds EOF
        bigtiff_oob.extend_from_slice(&64_u64.to_le_bytes());
        bigtiff_oob.extend_from_slice(&0_u64.to_le_bytes()); // next IFD = 0
        let err = super::enforce_embedded_metadata_limits(Cursor::new(bigtiff_oob)).unwrap_err();
        assert!(err.to_string().contains("file bounds"), "{err}");

        // BigTIFF with unknown field_type (0) must be rejected so `tiff` 0.11 cannot desync.
        let mut bigtiff_unknown_type = Vec::new();
        bigtiff_unknown_type.extend_from_slice(b"II\x2b\x00");
        bigtiff_unknown_type.extend_from_slice(&8_u16.to_le_bytes());
        bigtiff_unknown_type.extend_from_slice(&0_u16.to_le_bytes());
        bigtiff_unknown_type.extend_from_slice(&16_u64.to_le_bytes());
        bigtiff_unknown_type.extend_from_slice(&1_u64.to_le_bytes());
        bigtiff_unknown_type.extend_from_slice(&270_u16.to_le_bytes());
        bigtiff_unknown_type.extend_from_slice(&0_u16.to_le_bytes()); // unknown type
        bigtiff_unknown_type.extend_from_slice(&0_u64.to_le_bytes());
        bigtiff_unknown_type.extend_from_slice(&0_u64.to_le_bytes());
        bigtiff_unknown_type.extend_from_slice(&0_u64.to_le_bytes());
        let err =
            super::enforce_embedded_metadata_limits(Cursor::new(bigtiff_unknown_type)).unwrap_err();
        assert!(err.to_string().contains("unknown type"), "{err}");

        // Classic TIFF using LONG8 (type 16, 8 bytes/elem) with count=4 = 32 external bytes
        // pointing past EOF must be rejected rather than treated as 4 inline bytes.
        let mut classic_long8 = Vec::new();
        classic_long8.extend_from_slice(b"II\x2a\x00");
        classic_long8.extend_from_slice(&8_u32.to_le_bytes());
        classic_long8.extend_from_slice(&1_u16.to_le_bytes());
        classic_long8.extend_from_slice(&270_u16.to_le_bytes());
        classic_long8.extend_from_slice(&16_u16.to_le_bytes()); // LONG8 (8 bytes)
        classic_long8.extend_from_slice(&4_u32.to_le_bytes());
        classic_long8.extend_from_slice(&64_u32.to_le_bytes());
        classic_long8.extend_from_slice(&0_u32.to_le_bytes());
        let err = super::enforce_embedded_metadata_limits(Cursor::new(classic_long8)).unwrap_err();
        assert!(err.to_string().contains("file bounds"), "{err}");

        // Valid synthetic 2-page TIFF passes preflight and rewinds cleanly.
        let mut valid_tiff = Cursor::new(Vec::new());
        {
            let mut encoder = tiff::encoder::TiffEncoder::new(&mut valid_tiff).unwrap();
            let pixels = [255_u8; 4 * 4 * 4];
            encoder
                .write_image::<tiff::encoder::colortype::RGBA8>(4, 4, &pixels)
                .unwrap();
            encoder
                .write_image::<tiff::encoder::colortype::RGBA8>(4, 4, &pixels)
                .unwrap();
        }
        let mut cursor = Cursor::new(valid_tiff.into_inner());
        super::enforce_tiff_metadata_limits(&mut cursor).unwrap();
        assert_eq!(cursor.position(), 0);
    }

    #[test]
    fn webp_vp8l_preflight_rejects_bad_version_and_oversized_chunk() {
        let wrap_vp8l = |payload: &[u8]| -> Vec<u8> {
            let mut webp = b"RIFF".to_vec();
            let padded = payload.len() + (payload.len() % 2);
            let riff_len = u32::try_from(4 + 8 + padded).unwrap();
            webp.extend_from_slice(&riff_len.to_le_bytes());
            webp.extend_from_slice(b"WEBP");
            webp.extend_from_slice(b"VP8L");
            webp.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_le_bytes());
            webp.extend_from_slice(payload);
            if !payload.len().is_multiple_of(2) {
                webp.push(0);
            }
            webp
        };

        // Non-zero VP8L version bits (bits 29..32 = 1) must be rejected.
        let mut bad_ver = vec![0x2f];
        let bits = (1_u32 << 29) | 7 | (7 << 14);
        bad_ver.extend_from_slice(&bits.to_le_bytes());
        let err =
            super::enforce_embedded_metadata_limits(Cursor::new(wrap_vp8l(&bad_ver))).unwrap_err();
        assert!(err.to_string().contains("VP8L version"), "{err}");

        // Tiny 2x2 VP8L frame with > 8 KiB bitstream must be rejected.
        let mut huge_vp8l = vec![0x2f];
        let tiny_bits = 1_u32 | (1_u32 << 14); // 2x2, version 0
        huge_vp8l.extend_from_slice(&tiny_bits.to_le_bytes());
        huge_vp8l.resize(16_384, 0);
        let err = super::enforce_embedded_metadata_limits(Cursor::new(wrap_vp8l(&huge_vp8l)))
            .unwrap_err();
        assert!(
            err.to_string().contains("VP8L chunk exceeds safety limit"),
            "{err}"
        );
    }

    #[test]
    fn tiff_preflight_rejects_jpeg_compression_variants() {
        // Classic little-endian TIFF with Compression = 7 (ModernJPEG)
        let mut le_modern = Vec::new();
        le_modern.extend_from_slice(b"II\x2a\x00");
        le_modern.extend_from_slice(&8_u32.to_le_bytes());
        le_modern.extend_from_slice(&1_u16.to_le_bytes());
        le_modern.extend_from_slice(&259_u16.to_le_bytes()); // Compression
        le_modern.extend_from_slice(&3_u16.to_le_bytes()); // SHORT
        le_modern.extend_from_slice(&1_u32.to_le_bytes());
        le_modern.extend_from_slice(&7_u16.to_le_bytes());
        le_modern.extend_from_slice(&0_u16.to_le_bytes());
        le_modern.extend_from_slice(&0_u32.to_le_bytes());
        let err = super::enforce_embedded_metadata_limits(Cursor::new(le_modern)).unwrap_err();
        assert!(err.to_string().contains("JPEG-compressed TIFF"), "{err}");

        // Classic big-endian TIFF with Compression = 7 (left-aligned SHORT)
        let mut be_modern = Vec::new();
        be_modern.extend_from_slice(b"MM\x00\x2a");
        be_modern.extend_from_slice(&8_u32.to_be_bytes());
        be_modern.extend_from_slice(&1_u16.to_be_bytes());
        be_modern.extend_from_slice(&259_u16.to_be_bytes());
        be_modern.extend_from_slice(&3_u16.to_be_bytes());
        be_modern.extend_from_slice(&1_u32.to_be_bytes());
        be_modern.extend_from_slice(&7_u16.to_be_bytes());
        be_modern.extend_from_slice(&0_u16.to_be_bytes());
        be_modern.extend_from_slice(&0_u32.to_be_bytes());
        let err = super::enforce_embedded_metadata_limits(Cursor::new(be_modern)).unwrap_err();
        assert!(err.to_string().contains("JPEG-compressed TIFF"), "{err}");

        // BigTIFF with Compression = 6 (OldJPEG) as LONG8
        let mut bigtiff_old = Vec::new();
        bigtiff_old.extend_from_slice(b"II\x2b\x00");
        bigtiff_old.extend_from_slice(&8_u16.to_le_bytes());
        bigtiff_old.extend_from_slice(&0_u16.to_le_bytes());
        bigtiff_old.extend_from_slice(&16_u64.to_le_bytes());
        bigtiff_old.extend_from_slice(&1_u64.to_le_bytes());
        bigtiff_old.extend_from_slice(&259_u16.to_le_bytes());
        bigtiff_old.extend_from_slice(&16_u16.to_le_bytes()); // LONG8
        bigtiff_old.extend_from_slice(&1_u64.to_le_bytes());
        bigtiff_old.extend_from_slice(&6_u64.to_le_bytes());
        bigtiff_old.extend_from_slice(&0_u64.to_le_bytes());
        let err = super::enforce_embedded_metadata_limits(Cursor::new(bigtiff_old)).unwrap_err();
        assert!(err.to_string().contains("JPEG-compressed TIFF"), "{err}");

        // Non-scalar Compression count = 2 must be rejected.
        let mut multi_comp = Vec::new();
        multi_comp.extend_from_slice(b"II\x2a\x00");
        multi_comp.extend_from_slice(&8_u32.to_le_bytes());
        multi_comp.extend_from_slice(&1_u16.to_le_bytes());
        multi_comp.extend_from_slice(&259_u16.to_le_bytes());
        multi_comp.extend_from_slice(&3_u16.to_le_bytes());
        multi_comp.extend_from_slice(&2_u32.to_le_bytes());
        multi_comp.extend_from_slice(&[1, 0, 7, 0]);
        multi_comp.extend_from_slice(&0_u32.to_le_bytes());
        let err = super::enforce_embedded_metadata_limits(Cursor::new(multi_comp)).unwrap_err();
        assert!(err.to_string().contains("single scalar"), "{err}");
    }

    #[test]
    fn webp_alph_preflight_bounds_top_level_and_animated_alpha_chunks() {
        let append_chunk = |out: &mut Vec<u8>, fourcc: &[u8; 4], payload: &[u8]| {
            out.extend_from_slice(fourcc);
            out.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_le_bytes());
            out.extend_from_slice(payload);
            if !payload.len().is_multiple_of(2) {
                out.push(0);
            }
        };
        let wrap_riff = |body: &[u8]| -> Vec<u8> {
            let mut webp = b"RIFF".to_vec();
            webp.extend_from_slice(&u32::try_from(4 + body.len()).unwrap().to_le_bytes());
            webp.extend_from_slice(b"WEBP");
            webp.extend_from_slice(body);
            webp
        };
        let vp8x_1x1 = |flags: u8| -> [u8; 10] { [flags, 0, 0, 0, 0, 0, 0, 0, 0, 0] };

        // Top-level lossless ALPH bomb (1x1 canvas, 8 KiB lossless ALPH payload).
        let mut body = Vec::new();
        append_chunk(&mut body, b"VP8X", &vp8x_1x1(0x10));
        let mut huge_alph = vec![0x01]; // compression = 1 (lossless)
        huge_alph.resize(8_192, 0);
        append_chunk(&mut body, b"ALPH", &huge_alph);
        let err =
            super::enforce_embedded_metadata_limits(Cursor::new(wrap_riff(&body))).unwrap_err();
        assert!(
            err.to_string()
                .contains("lossless alpha chunk exceeds safety limit"),
            "{err}"
        );

        // Top-level uncompressed ALPH with wrong length for 1x1 canvas.
        let mut bad_raw_body = Vec::new();
        append_chunk(&mut bad_raw_body, b"VP8X", &vp8x_1x1(0x10));
        append_chunk(&mut bad_raw_body, b"ALPH", &[0x00, 0xff, 0xff]);
        let err = super::enforce_embedded_metadata_limits(Cursor::new(wrap_riff(&bad_raw_body)))
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("uncompressed alpha chunk length does not match"),
            "{err}"
        );

        // Animated ANMF containing lossless ALPH bomb on a 1x1 frame.
        let mut anmf_payload = vec![0_u8; 16]; // 1x1 frame (width-1=0, height-1=0)
        append_chunk(&mut anmf_payload, b"ALPH", &huge_alph);
        append_chunk(
            &mut anmf_payload,
            b"VP8 ",
            &[0, 0, 0, 0x9d, 0x01, 0x2a, 1, 0, 1, 0],
        );
        let mut anim_body = Vec::new();
        append_chunk(&mut anim_body, b"VP8X", &vp8x_1x1(0x12));
        append_chunk(&mut anim_body, b"ANMF", &anmf_payload);
        let err = super::enforce_embedded_metadata_limits(Cursor::new(wrap_riff(&anim_body)))
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("lossless alpha chunk exceeds safety limit"),
            "{err}"
        );

        // Valid small uncompressed ALPH + VP8 inside ANMF passes preflight.
        let mut valid_anmf = vec![0_u8; 16];
        append_chunk(&mut valid_anmf, b"ALPH", &[0x00, 0xff]);
        append_chunk(
            &mut valid_anmf,
            b"VP8 ",
            &[0, 0, 0, 0x9d, 0x01, 0x2a, 1, 0, 1, 0],
        );
        let mut valid_body = Vec::new();
        append_chunk(&mut valid_body, b"VP8X", &vp8x_1x1(0x12));
        append_chunk(&mut valid_body, b"ANMF", &valid_anmf);
        super::enforce_embedded_metadata_limits(Cursor::new(wrap_riff(&valid_body))).unwrap();
    }

    #[test]
    fn webp_preflight_blocks_duplicate_vp8x_and_non_animated_anmf_smuggling() {
        let append_chunk = |out: &mut Vec<u8>, fourcc: &[u8; 4], payload: &[u8]| {
            out.extend_from_slice(fourcc);
            out.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_le_bytes());
            out.extend_from_slice(payload);
            if !payload.len().is_multiple_of(2) {
                out.push(0);
            }
        };
        let wrap_riff = |body: &[u8]| -> Vec<u8> {
            let mut webp = b"RIFF".to_vec();
            webp.extend_from_slice(&u32::try_from(4 + body.len()).unwrap().to_le_bytes());
            webp.extend_from_slice(b"WEBP");
            webp.extend_from_slice(body);
            webp
        };
        let vp8x_1x1 = |flags: u8| -> [u8; 10] { [flags, 0, 0, 0, 0, 0, 0, 0, 0, 0] };
        let mut huge_alph = vec![0x01];
        huge_alph.resize(8_192, 0);

        // Bypass check 1: duplicate VP8X inflating canvas dimensions must be rejected.
        let mut dup_vp8x_body = Vec::new();
        append_chunk(&mut dup_vp8x_body, b"VP8X", &vp8x_1x1(0x10));
        let vp8x_8k = [0x10_u8, 0, 0, 0, 0xff, 0x1f, 0, 0xff, 0x1f, 0];
        append_chunk(&mut dup_vp8x_body, b"VP8X", &vp8x_8k);
        append_chunk(&mut dup_vp8x_body, b"ALPH", &huge_alph);
        let err = super::enforce_embedded_metadata_limits(Cursor::new(wrap_riff(&dup_vp8x_body)))
            .unwrap_err();
        assert!(
            err.to_string().contains("VP8X header must appear once"),
            "{err}"
        );

        // Bypass check 2: ANMF in a non-animated VP8X container must be rejected.
        let mut valid_anmf = vec![0_u8; 16];
        append_chunk(&mut valid_anmf, b"ALPH", &[0x00, 0xff]);
        append_chunk(
            &mut valid_anmf,
            b"VP8 ",
            &[0, 0, 0, 0x9d, 0x01, 0x2a, 1, 0, 1, 0],
        );
        let mut smuggled_anmf = Vec::new();
        append_chunk(&mut smuggled_anmf, b"VP8X", &vp8x_1x1(0x10));
        append_chunk(&mut smuggled_anmf, b"ANMF", &valid_anmf);
        let err = super::enforce_embedded_metadata_limits(Cursor::new(wrap_riff(&smuggled_anmf)))
            .unwrap_err();
        assert!(err.to_string().contains("animated VP8X header"), "{err}");

        // Bypass check 3: ANMF frame exceeding VP8X canvas bounds must be rejected.
        let mut big_anmf = vec![0_u8; 16];
        big_anmf[6..9].copy_from_slice(&[7, 0, 0]);
        big_anmf[9..12].copy_from_slice(&[7, 0, 0]);
        append_chunk(&mut big_anmf, b"ALPH", &[0x01, 0x00]);
        append_chunk(
            &mut big_anmf,
            b"VP8 ",
            &[0, 0, 0, 0x9d, 0x01, 0x2a, 8, 0, 8, 0],
        );
        let mut oob_body = Vec::new();
        append_chunk(&mut oob_body, b"VP8X", &vp8x_1x1(0x12));
        append_chunk(&mut oob_body, b"ANMF", &big_anmf);
        let err =
            super::enforce_embedded_metadata_limits(Cursor::new(wrap_riff(&oob_body))).unwrap_err();
        assert!(
            err.to_string().contains("exceeds VP8X canvas bounds"),
            "{err}"
        );
    }

    #[test]
    fn fuzz_auxiliary_decoders_covers_all_parser_branches_without_panicking() {
        for selector in 0..5_u8 {
            super::fuzz_auxiliary_decoders(selector, b"not a valid image payload");
        }
        // Minimal valid JPEG SOI + EOI exercises the JPEG rating reader branch.
        super::fuzz_auxiliary_decoders(3, &[0xff, 0xd8, 0xff, 0xd9]);
        // Valid 1x1 PNG exercises animation branch safely.
        let mut png = Vec::new();
        image::DynamicImage::new_rgba8(1, 1)
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        super::fuzz_auxiliary_decoders(0, &png);
    }

    #[test]
    fn rgb_expansion_preserves_rows_and_partial_blocks() {
        for width in [1023, 1024, 1025] {
            let rgb = image::RgbImage::from_fn(width, 3, |x, y| {
                image::Rgb([x as u8, (x >> 8) as u8, y as u8])
            });
            let input = image::DynamicImage::ImageRgb8(rgb);
            let expected = input.to_rgba8();
            let actual = super::SourceImage::from_dynamic_image(input).unwrap();
            assert_eq!((actual.width, actual.height), expected.dimensions());
            assert_eq!(actual.rgba, expected.into_raw());
        }
    }

    #[test]
    fn source_image_from_dynamic_image_handles_rgb_luma_and_rgba_accurately() {
        let rgb = image::RgbImage::from_raw(2, 1, vec![10, 20, 30, 40, 50, 60]).unwrap();
        let from_rgb =
            super::SourceImage::from_dynamic_image(image::DynamicImage::ImageRgb8(rgb)).unwrap();
        assert_eq!((from_rgb.width, from_rgb.height), (2, 1));
        assert_eq!(from_rgb.rgba, vec![10, 20, 30, 255, 40, 50, 60, 255]);

        let luma = image::GrayImage::from_raw(2, 1, vec![17, 240]).unwrap();
        let from_luma =
            super::SourceImage::from_dynamic_image(image::DynamicImage::ImageLuma8(luma)).unwrap();
        assert_eq!((from_luma.width, from_luma.height), (2, 1));
        assert_eq!(from_luma.rgba, vec![17, 17, 17, 255, 240, 240, 240, 255]);

        let rgba = image::RgbaImage::from_raw(1, 2, vec![1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        let from_rgba =
            super::SourceImage::from_dynamic_image(image::DynamicImage::ImageRgba8(rgba)).unwrap();
        assert_eq!((from_rgba.width, from_rgba.height), (1, 2));
        assert_eq!(from_rgba.rgba, vec![1, 2, 3, 4, 5, 6, 7, 8]);
    }

    fn inject_jpeg_segment(jpeg: &[u8], marker: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(jpeg.len() + payload.len() + 4);
        out.extend_from_slice(&jpeg[..2]);
        out.push(0xFF);
        out.push(marker);
        let seg_len = u16::try_from(payload.len() + 2).expect("segment length fits in u16");
        out.extend_from_slice(&seg_len.to_be_bytes());
        out.extend_from_slice(payload);
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    fn exif_orientation_payload(orientation: u16) -> Vec<u8> {
        let mut payload = b"Exif\0\0II".to_vec();
        payload.extend_from_slice(&42_u16.to_le_bytes());
        payload.extend_from_slice(&8_u32.to_le_bytes());
        payload.extend_from_slice(&1_u16.to_le_bytes());
        payload.extend_from_slice(&0x0112_u16.to_le_bytes());
        payload.extend_from_slice(&3_u16.to_le_bytes());
        payload.extend_from_slice(&1_u32.to_le_bytes());
        payload.extend_from_slice(&orientation.to_le_bytes());
        payload.extend_from_slice(&[0, 0]);
        payload
    }

    fn synthetic_gradient_jpeg(width: u32, height: u32) -> Vec<u8> {
        let img = image::RgbImage::from_fn(width, height, |x, y| {
            let r = ((x * 255) / width.max(1)) as u8;
            let g = ((y * 255) / height.max(1)) as u8;
            let b = if x < width / 4 && y < height / 4 {
                235
            } else {
                ((x.wrapping_add(y) * 17) % 180) as u8
            };
            image::Rgb([r, g, b])
        });
        let mut bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
            .unwrap();
        bytes
    }

    #[test]
    fn speculative_jpeg_reads_the_entropy_body_once_for_both_decode_paths() {
        use std::io::{Seek, SeekFrom};

        struct CountBodyReads<'a> {
            bytes: Cursor<&'a [u8]>,
            midpoint: u64,
            passes: usize,
            read_bytes: usize,
        }

        impl Read for CountBodyReads<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let start = self.bytes.position();
                let len = self.bytes.read(buf)?;
                self.read_bytes += len;
                if (start..self.bytes.position()).contains(&self.midpoint) {
                    self.passes += 1;
                }
                Ok(len)
            }
        }

        impl Seek for CountBodyReads<'_> {
            fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
                self.bytes.seek(pos)
            }
        }

        let jpeg = crate::busy_latency::encode_marked_jpeg(640, 480, 3).unwrap();
        // Keep the midpoint outside both buffered header reads and the EOI probe.
        let midpoint = jpeg.len() as u64 / 2;
        assert!(midpoint > 2 * super::JPEG_EOI_SCAN_WINDOW);
        for (hint, reduced_from) in [
            (super::JpegScaleHint::for_neighbor_viewport(144), None),
            (
                super::JpegScaleHint::for_min_long_edge(144),
                Some((640, 480)),
            ),
        ] {
            let mut source = CountBodyReads {
                bytes: Cursor::new(&jpeg),
                midpoint,
                passes: 0,
                read_bytes: 0,
            };
            let decoded = DecodedImage::load_scaled_jpeg_or_full(
                std::path::Path::new("marked.jpg"),
                &mut source,
                hint,
                DecodeGeneration::unconditional(),
            )
            .unwrap();
            assert_eq!(source.passes, 1);
            // The header and the SOI recheck can each fill one buffer.
            // Skipping individual segments must not reload that buffer.
            let overhead =
                2 * super::DECODE_READ_BUFFER_BYTES + super::JPEG_EOI_SCAN_WINDOW as usize;
            assert!(
                source.read_bytes <= jpeg.len() + overhead,
                "{} bytes read for {}-byte JPEG",
                source.read_bytes,
                jpeg.len()
            );
            assert_eq!(decoded.reduced_from, reduced_from);
            if reduced_from.is_none() {
                let full = DecodedImage::load_from_memory(&jpeg).unwrap();
                assert_eq!(decoded.image.rgba, full.rgba);
            } else {
                assert_eq!((decoded.image.width, decoded.image.height), (160, 120));
            }
        }
    }

    #[test]
    fn choose_jpeg_dct_scale_covers_camera_and_boundary_sizes() {
        use super::{JpegScaleHint, choose_jpeg_dct_scale};
        use zune_core::options::JpegScale;

        let thumb = JpegScaleHint::for_min_long_edge(144);
        assert_eq!(
            choose_jpeg_dct_scale(6000, 4000, thumb),
            Some(JpegScale::Eighth)
        );
        assert_eq!(
            choose_jpeg_dct_scale(1600, 1200, thumb),
            Some(JpegScale::Eighth)
        );
        assert_eq!(
            choose_jpeg_dct_scale(800, 608, thumb),
            Some(JpegScale::Quarter)
        );
        assert_eq!(choose_jpeg_dct_scale(800, 600, thumb), None);
        assert_eq!(choose_jpeg_dct_scale(256, 256, thumb), None);
        assert_eq!(
            choose_jpeg_dct_scale(288, 288, thumb),
            Some(JpegScale::Half)
        );
        assert_eq!(choose_jpeg_dct_scale(160, 160, thumb), None);
        // Non-MCU-multiple dimensions fall back cleanly to full decode.
        assert_eq!(choose_jpeg_dct_scale(1602, 1200, thumb), None);
        assert_eq!(choose_jpeg_dct_scale(1600, 1208, thumb), None);
        assert_eq!(choose_jpeg_dct_scale(0, 1200, thumb), None);

        let collage = JpegScaleHint::for_display_limits(4096, 4 * 1024 * 1024);
        assert_eq!(
            choose_jpeg_dct_scale(6000, 4000, collage),
            Some(JpegScale::Half)
        );
        assert_eq!(
            choose_jpeg_dct_scale(9504, 6336, collage),
            Some(JpegScale::ThreeEighths)
        );
        assert_eq!(choose_jpeg_dct_scale(1600, 1200, collage), None);
        assert_eq!(
            choose_jpeg_dct_scale(1600, 1200, JpegScaleHint::for_display_limits(4096, 0)),
            None
        );
    }

    #[test]
    fn collage_jpeg_scale_uses_the_last_whole_pixel_that_fits() {
        use super::{JpegScaleHint, choose_jpeg_dct_scale};
        use zune_core::options::JpegScale;

        // Half size leaves 64 spare pixels under the collage cap. A wider
        // preview needs another 2040 pixels, so full decode buys no detail.
        let collage = JpegScaleHint::for_display_limits(4096, 4 * 1024 * 1024);
        let wider = JpegScaleHint::for_display_limits(4096, 2057 * 2040);
        for (width, height) in [(4112, 4080), (4080, 4112)] {
            assert_eq!(
                choose_jpeg_dct_scale(width, height, collage),
                Some(JpegScale::Half)
            );
            assert_eq!(choose_jpeg_dct_scale(width, height, wider), None);
        }

        let jpeg = synthetic_gradient_jpeg(320, 240);
        let decoded = DecodedImage::load_scaled_jpeg_or_full(
            std::path::Path::new("collage.jpg"),
            Cursor::new(jpeg),
            JpegScaleHint::for_display_limits(4096, 160 * 120 + 1),
            DecodeGeneration::unconditional(),
        )
        .unwrap();
        assert_eq!(decoded.reduced_from, Some((320, 240)));
        assert_eq!((decoded.image.width, decoded.image.height), (160, 120));
    }

    #[test]
    fn scaled_jpeg_matches_full_decode_across_orientations_color_and_grayscale() {
        let base = synthetic_gradient_jpeg(1600, 1200);
        let thumb_hint = super::JpegScaleHint::for_min_long_edge(144);
        let collage_hint = super::JpegScaleHint::for_display_limits(800, 480_000);

        for orientation in 1_u16..=8 {
            let oriented = inject_jpeg_segment(&base, 0xE1, &exif_orientation_payload(orientation));
            let full = DecodedImage::load_from_memory(&oriented).unwrap();
            let (scaled, full_dims) = DecodedImage::try_decode_jpeg_scaled(
                &oriented,
                thumb_hint,
                super::DecodeGeneration::unconditional(),
            )
            .unwrap()
            .expect("1600x1200 JPEG is eligible for 1/8 scaling");
            let expected_dims = if orientation >= 5 {
                (150, 200)
            } else {
                (200, 150)
            };
            let expected_full = if orientation >= 5 {
                (1200, 1600)
            } else {
                (1600, 1200)
            };
            assert_eq!(full_dims, expected_full, "orientation={orientation}");
            assert_eq!(
                (scaled.width, scaled.height),
                expected_dims,
                "orientation={orientation}"
            );

            let (tw, th) = if orientation >= 5 { (54, 72) } else { (72, 54) };
            let full_img = image::RgbaImage::from_raw(full.width, full.height, full.rgba).unwrap();
            let scaled_img =
                image::RgbaImage::from_raw(scaled.width, scaled.height, scaled.rgba).unwrap();
            let full_thumb =
                image::imageops::resize(&full_img, tw, th, image::imageops::FilterType::Triangle);
            let scaled_thumb =
                image::imageops::resize(&scaled_img, tw, th, image::imageops::FilterType::Triangle);
            let mean_abs: f64 = full_thumb
                .as_raw()
                .iter()
                .zip(scaled_thumb.as_raw().iter())
                .map(|(a, b)| f64::from(a.abs_diff(*b)))
                .sum::<f64>()
                / full_thumb.as_raw().len() as f64;
            assert!(
                mean_abs < 3.0,
                "orientation={orientation} mean_abs={mean_abs:.2}"
            );
        }

        // Collage scale matches full decode closely at display size.
        let full = DecodedImage::load_from_memory(&base).unwrap();
        let (collage, collage_full) = DecodedImage::try_decode_jpeg_scaled(
            &base,
            collage_hint,
            super::DecodeGeneration::unconditional(),
        )
        .unwrap()
        .expect("collage scaling applies to 1600x1200");
        assert_eq!(collage_full, (1600, 1200));
        assert_eq!((collage.width, collage.height), (800, 600));
        let full_img = image::RgbaImage::from_raw(full.width, full.height, full.rgba).unwrap();
        let collage_img =
            image::RgbaImage::from_raw(collage.width, collage.height, collage.rgba).unwrap();
        let full_small =
            image::imageops::resize(&full_img, 640, 480, image::imageops::FilterType::Triangle);
        let collage_small = image::imageops::resize(
            &collage_img,
            640,
            480,
            image::imageops::FilterType::Triangle,
        );
        let collage_mean_abs: f64 = full_small
            .as_raw()
            .iter()
            .zip(collage_small.as_raw().iter())
            .map(|(a, b)| f64::from(a.abs_diff(*b)))
            .sum::<f64>()
            / full_small.as_raw().len() as f64;
        assert!(
            collage_mean_abs < 2.0,
            "collage_mean_abs={collage_mean_abs:.2}"
        );
    }

    #[test]
    fn scaled_jpeg_preserves_icc_grayscale_fallback_and_truncation_guards() {
        let base = synthetic_gradient_jpeg(1600, 1200);
        let thumb_hint = super::JpegScaleHint::for_min_long_edge(144);

        // Embedded ICC profile is normalized on the scaled path.
        let p3_icc = moxcms::ColorProfile::new_display_p3()
            .encode()
            .expect("encode display p3 ICC");
        let mut icc_payload = b"ICC_PROFILE\0\x01\x01".to_vec();
        icc_payload.extend_from_slice(&p3_icc);
        let with_icc = inject_jpeg_segment(&base, 0xE2, &icc_payload);
        let (icc_scaled, _) = DecodedImage::try_decode_jpeg_scaled(
            &with_icc,
            thumb_hint,
            super::DecodeGeneration::unconditional(),
        )
        .unwrap()
        .expect("ICC JPEG scales");
        assert_eq!((icc_scaled.width, icc_scaled.height), (200, 150));
        assert!(matches!(
            icc_scaled.color_profile,
            ColorProfileStatus::ConvertedToSrgb
        ));

        // Grayscale JPEG scales cleanly.
        let gray =
            image::GrayImage::from_fn(1600, 1200, |x, y| image::Luma([((x + y) % 256) as u8]));
        let mut gray_bytes = Vec::new();
        gray.write_to(&mut Cursor::new(&mut gray_bytes), image::ImageFormat::Jpeg)
            .unwrap();
        let (gray_scaled, _) = DecodedImage::try_decode_jpeg_scaled(
            &gray_bytes,
            thumb_hint,
            super::DecodeGeneration::unconditional(),
        )
        .unwrap()
        .expect("grayscale JPEG scales");
        assert_eq!((gray_scaled.width, gray_scaled.height), (200, 150));

        // Non-16-multiple JPEG falls back transparently to full decode.
        let odd = synthetic_gradient_jpeg(1602, 1200);
        let odd_decoded = DecodedImage::load_scaled_jpeg_or_full(
            std::path::Path::new("odd.jpg"),
            Cursor::new(&odd),
            thumb_hint,
            super::DecodeGeneration::unconditional(),
        )
        .unwrap();
        assert_eq!(
            (odd_decoded.image.width, odd_decoded.image.height),
            (1602, 1200)
        );
        assert!(odd_decoded.reduced_from.is_none());

        // Truncated JPEG without EOI fails closed.
        let truncated = &base[..base.len() - 2];
        let err = DecodedImage::load_scaled_jpeg_or_full(
            std::path::Path::new("cut.jpg"),
            Cursor::new(truncated),
            thumb_hint,
            super::DecodeGeneration::unconditional(),
        )
        .err()
        .expect("truncated JPEG must fail");
        assert!(err.to_string().contains("damaged or incomplete"), "{err}");

        // Misnamed PNG carrying a .jpg extension falls back through core decoding.
        let mut png_bytes = Vec::new();
        image::DynamicImage::new_rgba8(12, 8)
            .write_to(&mut Cursor::new(&mut png_bytes), image::ImageFormat::Png)
            .unwrap();
        let misnamed = DecodedImage::load_scaled_jpeg_or_full(
            std::path::Path::new("fake.jpg"),
            Cursor::new(&png_bytes),
            thumb_hint,
            super::DecodeGeneration::unconditional(),
        )
        .unwrap();
        assert_eq!((misnamed.image.width, misnamed.image.height), (12, 8));
        assert!(misnamed.reduced_from.is_none());
    }

    fn build_dcf_exif_app1(color_space: u16, interop_index: [u8; 4]) -> Vec<u8> {
        let mut tiff = Vec::new();
        // Little-endian TIFF header + IFD0 offset at 8.
        tiff.extend_from_slice(b"II\x2A\x00");
        tiff.extend_from_slice(&8u32.to_le_bytes());
        // IFD0 at 8: 1 entry -> ExifIFDPointer (0x8769) pointing to offset 26.
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x8769u16.to_le_bytes());
        tiff.extend_from_slice(&4u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&26u32.to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        // ExifIFD at 26: 2 entries -> ColorSpace (0xA001) and InteropIFDPointer (0xA005) at 56.
        assert_eq!(tiff.len(), 26);
        tiff.extend_from_slice(&2u16.to_le_bytes());
        tiff.extend_from_slice(&0xA001u16.to_le_bytes());
        tiff.extend_from_slice(&3u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&color_space.to_le_bytes());
        tiff.extend_from_slice(&0u16.to_le_bytes());
        tiff.extend_from_slice(&0xA005u16.to_le_bytes());
        tiff.extend_from_slice(&4u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&56u32.to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        // InteropIFD at 56: 1 entry -> InteropIndex (0x0001) ASCII 4 bytes inline.
        assert_eq!(tiff.len(), 56);
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x0001u16.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        tiff.extend_from_slice(&4u32.to_le_bytes());
        tiff.extend_from_slice(&interop_index);
        tiff.extend_from_slice(&0u32.to_le_bytes());

        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(&tiff);
        app1
    }

    #[test]
    fn dcf_adobe_rgb_jpeg_converts_to_srgb_on_full_and_scaled_paths() {
        // Pure green (0, 200, 0) in Adobe RGB maps to a noticeably brighter,
        // more saturated green in sRGB than untagged sRGB (0, 200, 0).
        let img = image::RgbImage::from_pixel(32, 32, image::Rgb([0, 200, 0]));
        let mut base = Vec::new();
        img.write_to(&mut Cursor::new(&mut base), image::ImageFormat::Jpeg)
            .unwrap();
        let dcf_app1 = build_dcf_exif_app1(0xFFFF, *b"R03\0");
        let with_dcf = inject_jpeg_segment(&base, 0xE1, &dcf_app1);

        let untagged = DecodedImage::load_from_memory(&base).unwrap();
        assert!(matches!(
            untagged.color_profile,
            ColorProfileStatus::AssumedSrgb
        ));

        let converted = DecodedImage::load_from_memory(&with_dcf).unwrap();
        assert!(matches!(
            converted.color_profile,
            ColorProfileStatus::ConvertedToSrgb
        ));
        // Adobe RGB green has wider chromaticity; converting to sRGB shifts RGB values.
        assert_ne!(&converted.rgba[..3], &untagged.rgba[..3]);

        // R98 (sRGB DCF) must remain AssumedSrgb.
        let srgb_app1 = build_dcf_exif_app1(1, *b"R98\0");
        let with_r98 = inject_jpeg_segment(&base, 0xE1, &srgb_app1);
        let r98_decoded = DecodedImage::load_from_memory(&with_r98).unwrap();
        assert!(matches!(
            r98_decoded.color_profile,
            ColorProfileStatus::AssumedSrgb
        ));

        // Scaled JPEG path honors DCF Adobe RGB too.
        let large_base = synthetic_gradient_jpeg(1600, 1200);
        let large_dcf = inject_jpeg_segment(&large_base, 0xE1, &dcf_app1);
        let (scaled, full_dims) = DecodedImage::try_decode_jpeg_scaled(
            &large_dcf,
            super::JpegScaleHint::for_min_long_edge(400),
            super::DecodeGeneration::unconditional(),
        )
        .unwrap()
        .expect("large DCF JPEG scales");
        assert_eq!(full_dims, (1600, 1200));
        assert!(matches!(
            scaled.color_profile,
            ColorProfileStatus::ConvertedToSrgb
        ));
    }

    #[test]
    fn neighbor_viewport_hint_only_scales_large_sensor_jpegs() {
        let hint = super::JpegScaleHint::for_neighbor_viewport(1920);
        // 1600x1200 = 7.68 MiB RGBA (< 32 MiB threshold) -> stay full resolution.
        assert_eq!(super::choose_jpeg_dct_scale(1600, 1200, hint), None);
        // 4096x2048 = 33.5 MiB RGBA (> 32 MiB) -> 1/2 scale (2048x1024 covers 1920).
        assert_eq!(
            super::choose_jpeg_dct_scale(4096, 2048, hint),
            Some(zune_jpeg::JpegScale::Half)
        );
        // 8192x5456 (multiple of 16, 179 MiB RGBA) -> 1/4 scale (2048x1364 covers 1920).
        assert_eq!(
            super::choose_jpeg_dct_scale(8192, 5456, hint),
            Some(zune_jpeg::JpegScale::Quarter)
        );
        // Non-16-multiple height stays on full decode.
        assert_eq!(super::choose_jpeg_dct_scale(8192, 5464, hint), None);
    }

    #[test]
    fn scaled_jpeg_gates_sample_ratios_and_memory_budget() {
        use super::{scaled_jpeg_budget_ok, scaled_jpeg_sample_ratio_supported};
        use zune_jpeg::SampleRatios;

        assert!(scaled_jpeg_sample_ratio_supported(SampleRatios::None));
        assert!(scaled_jpeg_sample_ratio_supported(SampleRatios::H));
        assert!(scaled_jpeg_sample_ratio_supported(SampleRatios::V));
        assert!(scaled_jpeg_sample_ratio_supported(SampleRatios::HV));
        assert!(!scaled_jpeg_sample_ratio_supported(SampleRatios::Generic(
            3, 1
        )));
        assert!(!scaled_jpeg_sample_ratio_supported(SampleRatios::Generic(
            3, 2
        )));

        // 9 bytes/pixel (6 scratch + 3 RGB) must fit inside MAX_RGBA_BYTES.
        assert!(scaled_jpeg_budget_ok(8000, 6000));
        assert!(!scaled_jpeg_budget_ok(16384, 16384));
        assert!(!scaled_jpeg_budget_ok(u32::MAX, 2));

        // Single-scan baseline JPEG is accepted; progressive SOF2 and multi-scan
        // baseline SOS (Ns < Nf) are rejected before coefficient allocation.
        let baseline = synthetic_gradient_jpeg(64, 64);
        assert!(super::jpeg_is_single_scan_baseline(&baseline));

        let mut progressive = baseline.clone();
        if let Some(pos) = progressive.windows(2).position(|w| w == [0xFF, 0xC0]) {
            progressive[pos + 1] = 0xC2;
        }
        assert!(!super::jpeg_is_single_scan_baseline(&progressive));
        assert!(
            DecodedImage::try_decode_jpeg_scaled(
                &progressive,
                super::JpegScaleHint::for_min_long_edge(16),
                super::DecodeGeneration::unconditional(),
            )
            .unwrap()
            .is_none()
        );

        let mut multi_scan = baseline;
        if let Some(pos) = multi_scan.windows(2).position(|w| w == [0xFF, 0xDA]) {
            // Change SOS component count Ns (offset +4 after marker + 2-byte length) to 1.
            multi_scan[pos + 4] = 1;
        }
        assert!(!super::jpeg_is_single_scan_baseline(&multi_scan));
    }

    #[test]
    fn opacity_detection_checks_decoded_color_type_not_extension() {
        let dir = tempfile::TempDir::new().unwrap();
        // Transparent PNG misnamed with .jpg extension must still report transparency.
        let mut img = image::RgbaImage::new(2, 2);
        img.put_pixel(0, 0, image::Rgba([255, 0, 0, 0]));
        img.put_pixel(1, 0, image::Rgba([0, 255, 0, 255]));
        img.put_pixel(0, 1, image::Rgba([0, 0, 255, 255]));
        img.put_pixel(1, 1, image::Rgba([255, 255, 0, 255]));
        let fake_jpg = dir.path().join("misnamed.jpg");
        img.save_with_format(&fake_jpg, image::ImageFormat::Png)
            .unwrap();
        let loaded_fake = DecodedImage::load_file_if_current(
            &fake_jpg,
            super::DecodeGeneration::unconditional(),
            super::SourceOpen::Direct,
        )
        .unwrap()
        .expect("misnamed transparent PNG loads");
        assert!(loaded_fake.has_transparency);

        // 32-bit RGBA BMP with transparent alpha pixel must report transparency.
        let bmp_path = dir.path().join("alpha32.bmp");
        let mut bmp = Vec::new();
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&(122_u32 + 4).to_le_bytes()); // file size
        bmp.extend_from_slice(&0_u32.to_le_bytes()); // reserved
        bmp.extend_from_slice(&122_u32.to_le_bytes()); // pixel offset
        // BITMAPV4HEADER (108 bytes)
        bmp.extend_from_slice(&108_u32.to_le_bytes());
        bmp.extend_from_slice(&1_i32.to_le_bytes()); // width
        bmp.extend_from_slice(&1_i32.to_le_bytes()); // height
        bmp.extend_from_slice(&1_u16.to_le_bytes()); // planes
        bmp.extend_from_slice(&32_u16.to_le_bytes()); // bpp
        bmp.extend_from_slice(&3_u32.to_le_bytes()); // BI_BITFIELDS
        bmp.extend_from_slice(&4_u32.to_le_bytes()); // image size
        bmp.resize(14 + 40, 0);
        bmp.extend_from_slice(&0x00FF_0000_u32.to_le_bytes()); // R mask
        bmp.extend_from_slice(&0x0000_FF00_u32.to_le_bytes()); // G mask
        bmp.extend_from_slice(&0x0000_00FF_u32.to_le_bytes()); // B mask
        bmp.extend_from_slice(&0xFF00_0000_u32.to_le_bytes()); // A mask
        bmp.resize(122, 0);
        bmp.extend_from_slice(&[0x10, 0x20, 0x30, 0x00]); // BGRA with alpha = 0
        std::fs::write(&bmp_path, &bmp).unwrap();
        let loaded_bmp = DecodedImage::load_file_if_current(
            &bmp_path,
            super::DecodeGeneration::unconditional(),
            super::SourceOpen::Direct,
        )
        .unwrap()
        .expect("32-bit RGBA BMP loads");
        assert!(loaded_bmp.has_transparency);
    }

    #[test]
    fn large_previewless_raw_propagates_format_refusal_instead_of_none() {
        let dir = tempfile::TempDir::new().unwrap();
        let raw_path = dir.path().join("empty_large.dng");
        let mut data = Vec::with_capacity(1024 * 1024 + 128);
        data.extend_from_slice(b"II");
        data.extend_from_slice(&42_u16.to_le_bytes());
        data.extend_from_slice(&8_u32.to_le_bytes());
        data.extend_from_slice(&0_u16.to_le_bytes());
        data.extend_from_slice(&0_u32.to_le_bytes());
        data.resize(1024 * 1024 + 128, 0);
        std::fs::write(&raw_path, &data).unwrap();

        let err = match DecodedImage::load_file_if_current(
            &raw_path,
            super::DecodeGeneration::unconditional(),
            super::SourceOpen::Direct,
        ) {
            Err(err) => err,
            Ok(Some(_)) => panic!("previewless DNG must not decode"),
            Ok(None) => panic!("previewless >1 MiB DNG error must not be swallowed as Ok(None)"),
        };
        let msg = err.to_string();
        assert!(
            msg.contains("viewr-format raw") || msg.contains("viewr-decode"),
            "unexpected error for >1 MiB previewless DNG: {msg}"
        );
    }
}
