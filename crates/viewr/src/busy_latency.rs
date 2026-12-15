//! Local qualification helpers for selected-photo latency under busy thumbnails.
//!
//! Normal viewer launches never instantiate this module. It supplies:
//! - Synthetic local JPEGs with distinct visible color markers and stable IDs.
//! - An explicit thread rendezvous so late completions and held background work
//!   are repeatable without sleeps or private photos.
//! - Deterministic latency summaries (median, p95, worst, sample count) and the
//!   opt-in probe state machine used by the standalone qualification example.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::decode::DecodedImage;
use crate::error::Error;
use crate::performance::{GpuAdapterReport, duration_us};

/// Edge length (in pixels) of the solid visible marker patch in synthetic JPEGs.
pub const MARKER_PATCH_EDGE: u32 = 128;

/// Highest stable ID supported by the 4x4x4 high-contrast RGB marker palette.
pub const MARKER_MAX_ID: u32 = 63;

const MARKER_LEVELS: [u8; 4] = [20, 92, 164, 236];
const MARKER_TOLERANCE: u8 = 16;
const RENDEZVOUS_SAFETY_CEILING: Duration = Duration::from_secs(10);

/// High-contrast RGB triplet uniquely identifying `id` (wrapped to `0..=63`).
#[must_use]
pub const fn marker_rgb_for_id(id: u32) -> [u8; 3] {
    let wrapped = id % 64;
    let r = MARKER_LEVELS[(wrapped & 0b11) as usize];
    let g = MARKER_LEVELS[((wrapped >> 2) & 0b11) as usize];
    let b = MARKER_LEVELS[((wrapped >> 4) & 0b11) as usize];
    [r, g, b]
}

/// Generate a synthetic local JPEG with a visible marker patch for `id` and
/// high-frequency texture across the remaining pixels so decode performs real
/// Huffman, IDCT, and color conversion work.
///
/// # Errors
/// Returns [`Error::Decode`] if the dimensions are invalid or the JPEG cannot
/// be written.
pub fn write_marked_jpeg(path: &Path, width: u32, height: u32, id: u32) -> Result<(), Error> {
    if width < 16 || height < 16 {
        return Err(Error::Decode(
            "marked JPEG dimensions must be at least 16x16".into(),
        ));
    }
    let marker = marker_rgb_for_id(id);
    let patch_w = MARKER_PATCH_EDGE.min(width);
    let patch_h = MARKER_PATCH_EDGE.min(height);
    let seed = id.wrapping_mul(0x9E37_79B9);
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    for y in 0..height {
        let row_mix = y.wrapping_mul(2_654_435_761) ^ seed;
        for x in 0..width {
            if x < patch_w && y < patch_h {
                rgb.extend_from_slice(&marker);
            } else {
                // Deterministic pseudo-random texture mixed with smooth waves so
                // JPEG compression stays realistic (several hundred KiB to MiB)
                // without pulling in a random-number crate.
                let mut h = x.wrapping_mul(2_246_822_519) ^ row_mix;
                h ^= h >> 15;
                h = h.wrapping_mul(3_266_489_917);
                h ^= h >> 13;
                let r = ((x.wrapping_add(y) ^ (h >> 16)) & 0xFF) as u8;
                let g = ((x.wrapping_mul(3).wrapping_add(id * 17) ^ (h >> 8)) & 0xFF) as u8;
                let b = ((y.wrapping_mul(5).wrapping_add(id * 29) ^ h) & 0xFF) as u8;
                rgb.push(r);
                rgb.push(g);
                rgb.push(b);
            }
        }
    }
    let file = File::create(path)
        .map_err(|error| Error::Decode(format!("create marked JPEG failed: {error}")))?;
    let mut writer = BufWriter::new(file);
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, 90);
    encoder
        .encode(&rgb, width, height, image::ExtendedColorType::Rgb8)
        .map_err(|error| Error::Decode(format!("encode marked JPEG failed: {error}")))?;
    Ok(())
}

/// Check whether `image` displays the visible color marker for `expected_id`.
#[must_use]
pub fn verify_decoded_marker(image: &DecodedImage, expected_id: u32) -> bool {
    let expected = marker_rgb_for_id(expected_id);
    let patch_w = MARKER_PATCH_EDGE.min(image.width);
    let patch_h = MARKER_PATCH_EDGE.min(image.height);
    if patch_w < 8 || patch_h < 8 {
        return false;
    }
    let sample_points = [
        (patch_w / 4, patch_h / 4),
        (patch_w / 2, patch_h / 2),
        ((patch_w * 3) / 4, patch_h / 4),
        (patch_w / 4, (patch_h * 3) / 4),
        ((patch_w * 3) / 4, (patch_h * 3) / 4),
    ];
    for (x, y) in sample_points {
        let Some(offset) = usize::try_from(y)
            .ok()
            .and_then(|row| row.checked_mul(image.width as usize))
            .and_then(|base| base.checked_add(x as usize))
            .and_then(|px| px.checked_mul(4))
        else {
            return false;
        };
        let Some(pixel) = image.rgba.get(offset..offset + 3) else {
            return false;
        };
        if pixel[0].abs_diff(expected[0]) > MARKER_TOLERANCE
            || pixel[1].abs_diff(expected[1]) > MARKER_TOLERANCE
            || pixel[2].abs_diff(expected[2]) > MARKER_TOLERANCE
        {
            return false;
        }
    }
    true
}

/// Identify which candidate stable ID matches the visible marker in `image`.
#[must_use]
pub fn identify_decoded_marker(image: &DecodedImage, candidates: &[u32]) -> Option<u32> {
    candidates
        .iter()
        .copied()
        .find(|&id| verify_decoded_marker(image, id))
}

/// Distribution summary for a slice of microsecond latency samples.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LatencySummary {
    /// Number of collected samples.
    pub samples: usize,
    /// Median duration in microseconds.
    pub median_us: u64,
    /// Nearest-rank 95th percentile duration in microseconds.
    pub p95_us: u64,
    /// Worst (maximum) duration in microseconds.
    pub worst_us: u64,
}

impl LatencySummary {
    /// Compute median, nearest-rank p95, and worst duration from raw samples.
    #[must_use]
    pub fn from_samples_us(samples: &[u64]) -> Self {
        if samples.is_empty() {
            return Self::default();
        }
        let mut sorted = samples.to_vec();
        sorted.sort_unstable();
        let n = sorted.len();
        let median_us = if n % 2 == 1 {
            sorted[n / 2]
        } else {
            u64::midpoint(sorted[n / 2 - 1], sorted[n / 2])
        };
        let p95_rank = (n * 95).div_ceil(100);
        let p95_index = p95_rank.saturating_sub(1).min(n - 1);
        Self {
            samples: n,
            median_us,
            p95_us: sorted[p95_index],
            worst_us: sorted[n - 1],
        }
    }
}

#[derive(Default)]
struct RendezvousState {
    armed: bool,
    released: bool,
    epoch: u64,
    held_now: usize,
    entered_total: usize,
}

/// Explicit thread rendezvous that holds background or test workers in flight
/// until released. When disarmed, [`Self::enter`] returns immediately.
#[derive(Default)]
pub struct WorkRendezvous {
    state: Mutex<RendezvousState>,
    changed: Condvar,
}

impl WorkRendezvous {
    /// Create a disarmed rendezvous that passes workers through without blocking.
    #[must_use]
    pub fn new_disarmed() -> Self {
        Self::default()
    }

    /// Arm a fresh hold epoch; workers entering while armed block until release.
    pub fn arm(&self) -> u64 {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.epoch = state.epoch.wrapping_add(1);
        state.armed = true;
        state.released = false;
        state.held_now = 0;
        state.entered_total = 0;
        let epoch = state.epoch;
        self.changed.notify_all();
        epoch
    }

    /// Block the calling worker if armed, bounded by a safety timeout ceiling.
    pub fn enter(&self) {
        self.enter_with_timeout(RENDEZVOUS_SAFETY_CEILING);
    }

    /// Block the calling worker while armed, up to `max_wait`.
    pub fn enter_with_timeout(&self, max_wait: Duration) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.armed || state.released {
            return;
        }
        let epoch = state.epoch;
        state.held_now += 1;
        state.entered_total += 1;
        self.changed.notify_all();

        let deadline = Instant::now() + max_wait;
        while state.armed && !state.released && state.epoch == epoch {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let (next_state, wait_result) = self
                .changed
                .wait_timeout(state, remaining)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state = next_state;
            if wait_result.timed_out() {
                break;
            }
        }
        state.held_now = state.held_now.saturating_sub(1);
        self.changed.notify_all();
    }

    /// Wait until at least `min_held` workers are actively waiting inside the
    /// rendezvous or `timeout` elapses. Returns the observed held count.
    #[must_use]
    pub fn wait_until_held(&self, min_held: usize, timeout: Duration) -> usize {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let deadline = Instant::now() + timeout;
        while state.armed && !state.released && state.held_now < min_held {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let (next_state, wait_result) = self
                .changed
                .wait_timeout(state, remaining)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state = next_state;
            if wait_result.timed_out() {
                break;
            }
        }
        state.held_now
    }

    /// Release all currently held workers and disarm the rendezvous.
    pub fn release(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.released = true;
        state.armed = false;
        self.changed.notify_all();
    }

    /// Number of workers currently parked in the rendezvous.
    #[must_use]
    pub fn held_now(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .held_now
    }

    /// Total workers that entered the current or most recent armed epoch.
    #[must_use]
    pub fn entered_total(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entered_total
    }
}

/// Which navigation qualification scenario the opt-in probe executes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusyLatencyMode {
    /// Filmstrip closed and queue settled idle before each navigation step.
    Idle,
    /// Filmstrip open with normal filmstrip thumbnail decodes in flight.
    BusyNatural,
    /// Filmstrip open with normal filmstrip jobs deliberately held in flight.
    BusyHeld,
    /// Fast A -> B -> C keyboard navigation while filmstrip jobs are held.
    FastAbc,
    /// Folder switch to a second folder while Folder A's filmstrip jobs are held.
    FolderSwitch,
}

impl BusyLatencyMode {
    /// Stable lowercase identifier for JSON reports.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::BusyNatural => "busy_natural",
            Self::BusyHeld => "busy_held",
            Self::FastAbc => "fast_abc",
            Self::FolderSwitch => "folder_switch",
        }
    }

    /// Whether the filmstrip panel is open during this mode.
    #[must_use]
    pub const fn filmstrip_open(self) -> bool {
        !matches!(self, Self::Idle)
    }

    /// Whether this mode deliberately holds filmstrip jobs at a rendezvous.
    #[must_use]
    pub const fn uses_rendezvous(self) -> bool {
        matches!(self, Self::BusyHeld | Self::FastAbc | Self::FolderSwitch)
    }
}

/// Inputs for one explicit local busy-latency qualification run.
#[derive(Clone, Debug)]
pub struct BusyLatencyConfig {
    /// Scenario to run.
    pub mode: BusyLatencyMode,
    /// Explicitly stated OS cache condition (`first_launch_new_files` or `warmed_os_page_cache`).
    pub cache_condition: String,
    /// Initial file to open.
    pub initial_path: PathBuf,
    /// Expected visible marker ID of `initial_path`.
    pub initial_id: u32,
    /// Stable marker ID for every generated file across all test folders.
    pub path_ids: HashMap<PathBuf, u32>,
    /// Ordered folder indices to visit in `Idle`, `BusyNatural`, and `BusyHeld`.
    pub navigation_indices: Vec<usize>,
    /// Pairs of `(b_index, c_index)` for fast A -> B -> C navigation in `FastAbc`.
    pub fast_abc_pairs: Vec<(usize, usize)>,
    /// Target file and marker ID for `FolderSwitch`.
    pub folder_switch_target: Option<(PathBuf, u32)>,
    /// Duration normal filmstrip jobs stay held at the rendezvous per step.
    pub hold_duration: Duration,
    /// Hard wall-clock deadline for the entire probe process.
    pub timeout: Duration,
}

/// Machine-readable report emitted by one explicit busy-latency probe run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BusyLatencyReport {
    /// Scenario mode name.
    pub mode: String,
    /// Stated cache condition for this process.
    pub cache_condition: String,
    /// Selected wgpu adapter backend.
    pub adapter_backend: String,
    /// Selected wgpu adapter name.
    pub adapter_name: String,
    /// Selected wgpu adapter device type.
    pub adapter_device_type: String,
    /// Total concurrent file-decode permit limit on this host.
    pub concurrency_limit: usize,
    /// Background concurrent file-decode permit limit on this host.
    pub background_decode_limit: usize,
    /// Input-to-first-correct-visible-image latency summary.
    pub input_to_first_correct_visible: LatencySummary,
    /// Input-to-first-acknowledged-frame responsiveness summary.
    pub input_responsiveness: LatencySummary,
    /// Pure foreground decode-time summary (from `DecodeProof`).
    pub decode: LatencySummary,
    /// Presented frames showing a superseded selection or mismatched marker.
    pub stale_frames: u64,
    /// Frames that presented without advancing to a truthful loading or target state.
    pub stalled_frames: u64,
    /// Frames whose decoded visible pixels disagreed with `presented_path`.
    pub wrong_marker_frames: u64,
    /// Peak resident working set observed during the run, in bytes.
    pub peak_resident_bytes: u64,
    /// High-water mark of in-flight filmstrip thumbnail jobs.
    pub peak_active_thumbnails: usize,
    /// High-water mark of simultaneously held `DecodeGate` permits.
    pub peak_active_decodes: usize,
    /// Highest number of filmstrip workers simultaneously observed held in flight.
    pub held_workers_observed: usize,
    /// Number of filmstrip thumbnail textures uploaded during the run.
    pub background_thumbnails_completed: usize,
}

impl BusyLatencyReport {
    /// Serialize the path-free report as one stable JSON line.
    #[must_use]
    pub fn to_json(&self) -> String {
        format!(
            concat!(
                "{{\"mode\":{},\"cache_condition\":{},",
                "\"adapter_backend\":{},\"adapter_name\":{},\"adapter_device_type\":{},",
                "\"concurrency_limit\":{},\"background_decode_limit\":{},",
                "\"input_to_first_correct_visible\":{{\"samples\":{},\"median_us\":{},\"p95_us\":{},\"worst_us\":{}}},",
                "\"input_responsiveness\":{{\"samples\":{},\"median_us\":{},\"p95_us\":{},\"worst_us\":{}}},",
                "\"decode\":{{\"samples\":{},\"median_us\":{},\"p95_us\":{},\"worst_us\":{}}},",
                "\"stale_frames\":{},\"stalled_frames\":{},\"wrong_marker_frames\":{},",
                "\"peak_resident_bytes\":{},\"peak_active_thumbnails\":{},\"peak_active_decodes\":{},",
                "\"held_workers_observed\":{},\"background_thumbnails_completed\":{}}}"
            ),
            json_escape(&self.mode),
            json_escape(&self.cache_condition),
            json_escape(&self.adapter_backend),
            json_escape(&self.adapter_name),
            json_escape(&self.adapter_device_type),
            self.concurrency_limit,
            self.background_decode_limit,
            self.input_to_first_correct_visible.samples,
            self.input_to_first_correct_visible.median_us,
            self.input_to_first_correct_visible.p95_us,
            self.input_to_first_correct_visible.worst_us,
            self.input_responsiveness.samples,
            self.input_responsiveness.median_us,
            self.input_responsiveness.p95_us,
            self.input_responsiveness.worst_us,
            self.decode.samples,
            self.decode.median_us,
            self.decode.p95_us,
            self.decode.worst_us,
            self.stale_frames,
            self.stalled_frames,
            self.wrong_marker_frames,
            self.peak_resident_bytes,
            self.peak_active_thumbnails,
            self.peak_active_decodes,
            self.held_workers_observed,
            self.background_thumbnails_completed,
        )
    }
}

fn json_escape(value: &str) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{00}'..='\u{1f}' => {
                let _ = write!(out, "\\u{:04x}", u32::from(ch));
            }
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// Phase of one explicit busy-latency probe run inside `App`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BusyProbePhase {
    WaitingInitial,
    ReadyForNextStep,
    ArmingHold {
        started: Instant,
        min_held: usize,
    },
    WaitingStep {
        started: Instant,
        target_path: PathBuf,
        expected_id: u32,
        superseded_path: Option<PathBuf>,
        presented_at_step_start: Option<PathBuf>,
        forbidden_ids: HashSet<u32>,
        input_ack_recorded: bool,
        awaiting_c_index: Option<usize>,
        b_sent_at: Option<Instant>,
    },
    VerifyingPostRelease {
        target_path: PathBuf,
        expected_id: u32,
        superseded_path: Option<PathBuf>,
        forbidden_ids: HashSet<u32>,
        wait_until: Instant,
        post_release_frame_seen: bool,
    },
    WaitingBackgroundDrain {
        deadline: Instant,
    },
    Done,
}

/// Live state owned by `App` during an explicit busy-latency qualification run.
pub(crate) struct BusyLatencyProbe {
    pub(crate) config: BusyLatencyConfig,
    pub(crate) deadline: Instant,
    pub(crate) rendezvous: Arc<WorkRendezvous>,
    pub(crate) phase: BusyProbePhase,
    pub(crate) pending_indices: VecDeque<usize>,
    pub(crate) pending_abc: VecDeque<(usize, usize)>,
    pub(crate) pending_folder_switch: Option<(PathBuf, u32)>,
    pub(crate) visible_samples_us: Vec<u64>,
    pub(crate) responsiveness_samples_us: Vec<u64>,
    pub(crate) decode_samples_us: Vec<u64>,
    pub(crate) stale_frames: u64,
    pub(crate) stalled_frames: u64,
    pub(crate) wrong_marker_frames: u64,
    pub(crate) peak_resident_bytes: u64,
    pub(crate) peak_active_thumbnails: usize,
    pub(crate) peak_active_decodes: usize,
    pub(crate) held_workers_observed: usize,
    pub(crate) background_thumbnails_completed: usize,
    pub(crate) outcome: Option<Result<BusyLatencyReport, String>>,
}

impl BusyLatencyProbe {
    /// Construct a fresh probe state machine from `config`.
    #[must_use]
    pub(crate) fn new(config: BusyLatencyConfig, started_at: Instant) -> Self {
        let deadline = started_at + config.timeout;
        let pending_indices = config.navigation_indices.iter().copied().collect();
        let pending_abc = config.fast_abc_pairs.iter().copied().collect();
        let pending_folder_switch = config.folder_switch_target.clone();
        Self {
            config,
            deadline,
            rendezvous: Arc::new(WorkRendezvous::new_disarmed()),
            phase: BusyProbePhase::WaitingInitial,
            pending_indices,
            pending_abc,
            pending_folder_switch,
            visible_samples_us: Vec::new(),
            responsiveness_samples_us: Vec::new(),
            decode_samples_us: Vec::new(),
            stale_frames: 0,
            stalled_frames: 0,
            wrong_marker_frames: 0,
            peak_resident_bytes: 0,
            peak_active_thumbnails: 0,
            peak_active_decodes: 0,
            held_workers_observed: 0,
            background_thumbnails_completed: 0,
            outcome: None,
        }
    }

    /// Record high-water marks of active thumbnails and file decodes.
    pub(crate) fn sample_activity(&mut self, active_thumbnails: usize, active_decodes_peak: usize) {
        self.peak_active_thumbnails = self.peak_active_thumbnails.max(active_thumbnails);
        self.peak_active_decodes = self.peak_active_decodes.max(active_decodes_peak);
    }

    /// Inspect a presented frame, updating responsiveness, visible latency, and
    /// stale/wrong-marker frame counters. Returns `true` when the active step
    /// reached its verified target frame.
    pub(crate) fn observe_presented_frame(
        &mut self,
        presented_path: Option<&Path>,
        selected_path: Option<&Path>,
        selected_is_loading: bool,
        current_image: Option<&DecodedImage>,
        now: Instant,
    ) -> bool {
        // Every presented image must match the visible marker for its own path.
        if let (Some(path), Some(image)) = (presented_path, current_image)
            && let Some(&path_id) = self.config.path_ids.get(path)
            && !verify_decoded_marker(image, path_id)
        {
            self.wrong_marker_frames = self.wrong_marker_frames.saturating_add(1);
            self.stale_frames = self.stale_frames.saturating_add(1);
        }

        match &mut self.phase {
            BusyProbePhase::WaitingStep {
                started,
                target_path,
                expected_id,
                superseded_path,
                presented_at_step_start,
                forbidden_ids,
                input_ack_recorded,
                awaiting_c_index,
                ..
            } => {
                if awaiting_c_index.is_some() {
                    return false;
                }
                if !*input_ack_recorded {
                    self.responsiveness_samples_us
                        .push(duration_us(now.saturating_duration_since(*started)));
                    *input_ack_recorded = true;
                }
                if let Some(superseded) = superseded_path.as_deref()
                    && presented_path == Some(superseded)
                    && presented_at_step_start.as_deref() != Some(superseded)
                {
                    self.stale_frames = self.stale_frames.saturating_add(1);
                }
                if let Some(image) = current_image
                    && presented_path == Some(target_path.as_path())
                {
                    if verify_decoded_marker(image, *expected_id) {
                        self.visible_samples_us
                            .push(duration_us(now.saturating_duration_since(*started)));
                        if let Some(proof) = image.decode_proof {
                            self.decode_samples_us.push(duration_us(proof.duration));
                        }
                        return true;
                    }
                    self.wrong_marker_frames = self.wrong_marker_frames.saturating_add(1);
                    self.stale_frames = self.stale_frames.saturating_add(1);
                    return false;
                }
                if let Some(image) = current_image
                    && !forbidden_ids.is_empty()
                    && selected_path == Some(target_path.as_path())
                    && !selected_is_loading
                {
                    let ids: Vec<u32> = forbidden_ids.iter().copied().collect();
                    if identify_decoded_marker(image, &ids).is_some() {
                        self.stale_frames = self.stale_frames.saturating_add(1);
                    }
                }
                if !selected_is_loading && presented_path != Some(target_path.as_path()) {
                    self.stalled_frames = self.stalled_frames.saturating_add(1);
                }
                false
            }
            BusyProbePhase::VerifyingPostRelease {
                target_path,
                expected_id,
                superseded_path,
                forbidden_ids,
                post_release_frame_seen,
                ..
            } => {
                if let Some(superseded) = superseded_path.as_deref()
                    && presented_path == Some(superseded)
                {
                    self.stale_frames = self.stale_frames.saturating_add(1);
                }
                if presented_path != Some(target_path.as_path()) {
                    self.stale_frames = self.stale_frames.saturating_add(1);
                } else if let Some(image) = current_image {
                    if !verify_decoded_marker(image, *expected_id) {
                        self.wrong_marker_frames = self.wrong_marker_frames.saturating_add(1);
                        self.stale_frames = self.stale_frames.saturating_add(1);
                    }
                    let ids: Vec<u32> = forbidden_ids.iter().copied().collect();
                    if !ids.is_empty() && identify_decoded_marker(image, &ids).is_some() {
                        self.stale_frames = self.stale_frames.saturating_add(1);
                    }
                }
                *post_release_frame_seen = true;
                false
            }
            _ => false,
        }
    }

    /// Build the final path-free report.
    #[must_use]
    pub(crate) fn build_report(
        &self,
        adapter: GpuAdapterReport,
        concurrency_limit: usize,
        background_decode_limit: usize,
    ) -> BusyLatencyReport {
        BusyLatencyReport {
            mode: self.config.mode.as_str().to_owned(),
            cache_condition: self.config.cache_condition.clone(),
            adapter_backend: adapter.backend,
            adapter_name: adapter.name,
            adapter_device_type: adapter.device_type,
            concurrency_limit,
            background_decode_limit,
            input_to_first_correct_visible: LatencySummary::from_samples_us(
                &self.visible_samples_us,
            ),
            input_responsiveness: LatencySummary::from_samples_us(&self.responsiveness_samples_us),
            decode: LatencySummary::from_samples_us(&self.decode_samples_us),
            stale_frames: self.stale_frames,
            stalled_frames: self.stalled_frames,
            wrong_marker_frames: self.wrong_marker_frames,
            peak_resident_bytes: self.peak_resident_bytes,
            peak_active_thumbnails: self.peak_active_thumbnails,
            peak_active_decodes: self.peak_active_decodes,
            held_workers_observed: self.held_workers_observed,
            background_thumbnails_completed: self.background_thumbnails_completed,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use super::{
        BusyLatencyConfig, BusyLatencyMode, BusyLatencyProbe, BusyProbePhase, LatencySummary,
        MARKER_MAX_ID, WorkRendezvous, identify_decoded_marker, marker_rgb_for_id,
        verify_decoded_marker, write_marked_jpeg,
    };
    use crate::decode::DecodedImage;
    use crate::ephemeral::TempWorkspace;
    use crate::performance::GpuAdapterReport;
    use crate::prefetch::{PrefetchDestination, PrefetchSchedule, prefetch_destination};
    use crate::session::Session;
    use crate::thumbs::ThumbnailSchedule;
    use crate::work_currency::selected_work_is_current;

    #[test]
    fn marked_jpeg_round_trips_distinct_visible_markers_for_stable_ids() {
        let ws = TempWorkspace::new("marked-jpeg").unwrap();
        let ids = [0_u32, 1, 7, 19, 42, MARKER_MAX_ID];
        let mut decoded_images = Vec::new();
        for &id in &ids {
            let path = ws.path().join(format!("photo-{id:03}.jpg"));
            write_marked_jpeg(&path, 256, 256, id).unwrap();
            let decoded = DecodedImage::load(&path).unwrap();
            assert!(
                verify_decoded_marker(&decoded, id),
                "marker mismatch for {id}"
            );
            assert_eq!(identify_decoded_marker(&decoded, &ids), Some(id));
            decoded_images.push((id, decoded));
        }
        // Every ID's marker must be rejected as every other ID.
        for (id, decoded) in &decoded_images {
            for &other in &ids {
                if other != *id {
                    assert!(
                        !verify_decoded_marker(decoded, other),
                        "marker {id} collided with {other}"
                    );
                }
            }
        }
        assert_ne!(marker_rgb_for_id(0), marker_rgb_for_id(1));
        assert!(write_marked_jpeg(&ws.path().join("tiny.jpg"), 8, 8, 0).is_err());
    }

    #[test]
    fn latency_summary_reports_exact_median_p95_and_worst() {
        assert_eq!(
            LatencySummary::from_samples_us(&[]),
            LatencySummary::default()
        );
        assert_eq!(
            LatencySummary::from_samples_us(&[42]),
            LatencySummary {
                samples: 1,
                median_us: 42,
                p95_us: 42,
                worst_us: 42,
            }
        );
        let odd = LatencySummary::from_samples_us(&[900, 100, 300, 700, 500]);
        assert_eq!(odd.samples, 5);
        assert_eq!(odd.median_us, 500);
        assert_eq!(odd.p95_us, 900);
        assert_eq!(odd.worst_us, 900);

        let twenty: Vec<u64> = (1..=20).map(|v| v * 100).collect();
        let summary = LatencySummary::from_samples_us(&twenty);
        assert_eq!(summary.samples, 20);
        assert_eq!(summary.median_us, 1050);
        assert_eq!(summary.p95_us, 1900);
        assert_eq!(summary.worst_us, 2000);
    }

    #[test]
    fn work_rendezvous_holds_workers_and_releases_cleanly() {
        let rendezvous = Arc::new(WorkRendezvous::new_disarmed());
        // Disarmed rendezvous passes through without blocking.
        rendezvous.enter();
        assert_eq!(rendezvous.held_now(), 0);

        rendezvous.arm();
        let mut handles = Vec::new();
        for _ in 0..3 {
            let rv = Arc::clone(&rendezvous);
            handles.push(std::thread::spawn(move || {
                rv.enter();
            }));
        }
        assert_eq!(rendezvous.wait_until_held(3, Duration::from_secs(2)), 3);
        assert_eq!(rendezvous.entered_total(), 3);
        rendezvous.release();
        for handle in handles {
            handle.join().unwrap();
        }
        assert_eq!(rendezvous.held_now(), 0);
    }

    #[test]
    fn fast_abc_late_completion_with_rendezvous_cannot_replace_selected_image() {
        let ws = TempWorkspace::new("fast-abc-rendezvous").unwrap();
        let path_a = ws.path().join("photo-a.jpg");
        let path_b = ws.path().join("photo-b.jpg");
        let path_c = ws.path().join("photo-c.jpg");
        write_marked_jpeg(&path_a, 256, 256, 1).unwrap();
        write_marked_jpeg(&path_b, 256, 256, 2).unwrap();
        write_marked_jpeg(&path_c, 256, 256, 3).unwrap();

        let mut session = Session {
            selected_path: Some(path_a.clone()),
            ..Default::default()
        };
        // Present A first.
        let img_a = DecodedImage::load(&path_a).unwrap();
        assert!(verify_decoded_marker(&img_a, 1));
        session.set_presented(path_a);

        // Select B and hold B's decode right before publish via an explicit rendezvous.
        let gen_b = session
            .generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        session.selected_path = Some(path_b.clone());
        let b_rendezvous = Arc::new(WorkRendezvous::new_disarmed());
        b_rendezvous.arm();
        let b_rv_worker = Arc::clone(&b_rendezvous);
        let b_gen_arc = Arc::clone(&session.generation);
        let b_path_worker = path_b.clone();
        let b_handle = std::thread::spawn(move || {
            DecodedImage::load_if_current_with_before_publish(
                &b_path_worker,
                &b_gen_arc,
                gen_b,
                move || {
                    b_rv_worker.enter();
                },
            )
        });
        assert_eq!(
            b_rendezvous.wait_until_held(1, Duration::from_secs(5)),
            1,
            "B decode must reach rendezvous before C is selected"
        );

        // User rapidly presses Right again to select C while B is in flight.
        let gen_c = session
            .generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        session.selected_path = Some(path_c.clone());
        let loaded_c = DecodedImage::load_if_current(&path_c, &session.generation, gen_c)
            .unwrap()
            .expect("C must decode cleanly");
        assert!(verify_decoded_marker(&loaded_c.image, 3));
        assert!(selected_work_is_current(
            gen_c,
            &path_c,
            session.generation.load(Ordering::Acquire),
            session.selected_path.as_deref(),
        ));
        session.set_presented(path_c.clone());

        // Release B's late completion AFTER C is already presented.
        b_rendezvous.release();
        let b_result = b_handle.join().unwrap().unwrap();
        // B must be cancelled by generation currency AND rejected by event-loop currency.
        assert!(
            b_result.is_none(),
            "superseded B must not publish after C replaced its generation"
        );
        assert!(!selected_work_is_current(
            gen_b,
            &path_b,
            session.generation.load(Ordering::Acquire),
            session.selected_path.as_deref(),
        ));
        assert_eq!(session.selected_path.as_deref(), Some(path_c.as_path()));
        assert_eq!(session.presented_path.as_deref(), Some(path_c.as_path()));
        assert!(verify_decoded_marker(&loaded_c.image, 3));
    }

    #[test]
    fn folder_switch_with_held_thumbnails_and_prefetch_cannot_leak_old_folder() {
        let ws = TempWorkspace::new("folder-switch-rendezvous").unwrap();
        let folder_a = ws.path().join("folder-a");
        let folder_b = ws.path().join("folder-b");
        std::fs::create_dir(&folder_a).unwrap();
        std::fs::create_dir(&folder_b).unwrap();

        // Overlapping filenames across folders with completely distinct markers.
        let a_paths: Vec<PathBuf> = (0..4)
            .map(|i| {
                let p = folder_a.join(format!("photo-{i:03}.jpg"));
                write_marked_jpeg(&p, 256, 256, i + 1).unwrap();
                p
            })
            .collect();
        let b_zero = folder_b.join("photo-000.jpg");
        write_marked_jpeg(&b_zero, 256, 256, 40).unwrap();

        let thumb_rv = Arc::new(WorkRendezvous::new_disarmed());
        thumb_rv.arm();
        let mut thumbs = ThumbnailSchedule::default();
        let rv_hook = Arc::clone(&thumb_rv);
        thumbs.set_background_decode_hook(Some(Arc::new(move || rv_hook.enter())));

        let mut worker_handles = Vec::new();
        for path in &a_paths {
            let scheduled = thumbs.request(
                path.clone(),
                || {},
                |job| {
                    worker_handles.push(std::thread::spawn(job));
                    true
                },
            );
            assert!(scheduled);
        }
        assert!(
            thumb_rv.wait_until_held(2, Duration::from_secs(5)) >= 2,
            "Folder A thumbnails must be held in flight"
        );

        let mut prefetch = PrefetchSchedule::default();
        let mut prefetch_handles = Vec::new();
        assert!(prefetch.request(
            a_paths[1].clone(),
            || {},
            |job| {
                prefetch_handles.push(std::thread::spawn(job));
                true
            },
        ));

        // Switch to Folder B while Folder A thumbnails and prefetch are still pending.
        thumbs.reset();
        prefetch.reset();
        let mut session = Session::default();
        let gen_b = session
            .generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        session.selected_path = Some(b_zero.clone());

        // Release Folder A's held background work and join all old workers.
        thumb_rv.release();
        for handle in worker_handles {
            handle.join().unwrap();
        }
        for handle in prefetch_handles {
            handle.join().unwrap();
        }

        // Folder B's visible set contains only b_zero; ZERO Folder A thumbnails or
        // prefetches may publish into Folder B.
        let visible_b: HashSet<PathBuf> = [b_zero.clone()].into_iter().collect();
        let thumb_poll = thumbs.poll(&visible_b);
        assert!(thumb_poll.made_progress);
        assert!(
            thumb_poll.completions.is_empty(),
            "old folder thumbnails must never publish into Folder B"
        );
        let prefetch_poll = prefetch.poll();
        assert!(prefetch_poll.made_progress());
        assert!(
            prefetch_poll.into_completions().is_empty(),
            "old folder prefetch must never publish into Folder B"
        );
        assert_eq!(
            prefetch_destination(Some(&b_zero), true, false, false, &a_paths[0]),
            PrefetchDestination::Ignore
        );

        // Folder B's selected image decodes with Folder B's distinct marker.
        let loaded_b = DecodedImage::load_if_current(&b_zero, &session.generation, gen_b)
            .unwrap()
            .expect("Folder B image must decode");
        assert!(verify_decoded_marker(&loaded_b.image, 40));
        assert!(!verify_decoded_marker(&loaded_b.image, 1));
    }

    #[test]
    fn busy_probe_detects_stale_and_wrong_marker_frames_and_serializes_report() {
        let ws = TempWorkspace::new("probe-check").unwrap();
        let p_a = ws.path().join("a.jpg");
        let p_b = ws.path().join("b.jpg");
        let p_c = ws.path().join("c.jpg");
        write_marked_jpeg(&p_a, 128, 128, 1).unwrap();
        write_marked_jpeg(&p_b, 128, 128, 2).unwrap();
        write_marked_jpeg(&p_c, 128, 128, 3).unwrap();
        let img_a = DecodedImage::load(&p_a).unwrap();
        let img_b = DecodedImage::load(&p_b).unwrap();
        let img_c = DecodedImage::load(&p_c).unwrap();

        let mut path_ids = HashMap::new();
        path_ids.insert(p_a.clone(), 1);
        path_ids.insert(p_b.clone(), 2);
        path_ids.insert(p_c.clone(), 3);

        let started = Instant::now();
        let mut probe = BusyLatencyProbe::new(
            BusyLatencyConfig {
                mode: BusyLatencyMode::FastAbc,
                cache_condition: "first_launch_new_files".into(),
                initial_path: p_a.clone(),
                initial_id: 1,
                path_ids,
                navigation_indices: Vec::new(),
                fast_abc_pairs: vec![(1, 2)],
                folder_switch_target: None,
                hold_duration: Duration::from_millis(50),
                timeout: Duration::from_secs(10),
            },
            started,
        );
        assert!(BusyLatencyMode::BusyHeld.filmstrip_open());
        assert!(BusyLatencyMode::BusyHeld.uses_rendezvous());
        assert!(!BusyLatencyMode::Idle.filmstrip_open());
        assert!(!BusyLatencyMode::BusyNatural.uses_rendezvous());

        probe.phase = BusyProbePhase::WaitingStep {
            started,
            target_path: p_c.clone(),
            expected_id: 3,
            superseded_path: Some(p_b.clone()),
            presented_at_step_start: Some(p_a.clone()),
            forbidden_ids: [1].into_iter().collect(),
            input_ack_recorded: false,
            awaiting_c_index: None,
            b_sent_at: None,
        };

        // Truthful loading state while A is still displayed does not count as stale.
        assert!(!probe.observe_presented_frame(
            Some(&p_a),
            Some(&p_c),
            true,
            Some(&img_a),
            started + Duration::from_millis(2),
        ));
        assert_eq!(probe.stale_frames, 0);
        assert_eq!(probe.responsiveness_samples_us.len(), 1);

        // Wrong pixels shown under C's name must be flagged as both wrong marker and stale.
        assert!(!probe.observe_presented_frame(
            Some(&p_c),
            Some(&p_c),
            false,
            Some(&img_b),
            started + Duration::from_millis(4),
        ));
        assert!(probe.wrong_marker_frames >= 1);
        assert!(probe.stale_frames >= 1);

        // Correct C pixels complete the step cleanly.
        assert!(probe.observe_presented_frame(
            Some(&p_c),
            Some(&p_c),
            false,
            Some(&img_c),
            started + Duration::from_millis(10),
        ));
        assert_eq!(probe.visible_samples_us.len(), 1);
        assert_eq!(probe.decode_samples_us.len(), 1);

        probe.sample_activity(4, 3);
        let report = probe.build_report(
            GpuAdapterReport {
                backend: "dx12".into(),
                name: "Test GPU".into(),
                device_type: "discrete-gpu".into(),
                driver: "1.0".into(),
            },
            6,
            5,
        );
        let json = report.to_json();
        assert!(json.contains("\"mode\":\"fast_abc\""));
        assert!(json.contains("\"cache_condition\":\"first_launch_new_files\""));
        assert!(json.contains("\"peak_active_thumbnails\":4"));
        assert!(json.contains("\"peak_active_decodes\":3"));
    }

    #[test]
    fn busy_probe_detects_post_release_overwrite_by_superseded_path() {
        let ws = TempWorkspace::new("probe-post-release").unwrap();
        let p_b = ws.path().join("b.jpg");
        let p_c = ws.path().join("c.jpg");
        write_marked_jpeg(&p_b, 128, 128, 2).unwrap();
        write_marked_jpeg(&p_c, 128, 128, 3).unwrap();
        let img_b = DecodedImage::load(&p_b).unwrap();
        let started = Instant::now();
        let mut probe = BusyLatencyProbe::new(
            BusyLatencyConfig {
                mode: BusyLatencyMode::FastAbc,
                cache_condition: "warmed_os_page_cache".into(),
                initial_path: p_c.clone(),
                initial_id: 3,
                path_ids: HashMap::from([(p_b.clone(), 2), (p_c.clone(), 3)]),
                navigation_indices: Vec::new(),
                fast_abc_pairs: Vec::new(),
                folder_switch_target: None,
                hold_duration: Duration::from_millis(20),
                timeout: Duration::from_secs(5),
            },
            started,
        );
        probe.phase = BusyProbePhase::VerifyingPostRelease {
            target_path: p_c.clone(),
            expected_id: 3,
            superseded_path: Some(p_b.clone()),
            forbidden_ids: HashSet::new(),
            wait_until: started + Duration::from_millis(20),
            post_release_frame_seen: false,
        };
        let _ = probe.observe_presented_frame(
            Some(&p_b),
            Some(&p_c),
            false,
            Some(&img_b),
            started + Duration::from_millis(12),
        );
        assert!(probe.stale_frames >= 1);
    }
}
