//! Bounded in-memory neighbor decode cache (privacy-safe: never on disk).
//!
//! When the user arrows through a folder, next/previous images should already
//! be decoded in RAM. This is an LRU of [`DecodedImage`] keyed by path, with no
//! thumbnail database, no history file, cleared when the process exits.

use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::decode::{DecodedImage, LoadedImage};
use crate::job::{JobPoll, OneShotJob, try_schedule_one_shot};

/// Default number of decoded full images kept around the current one.
pub const DEFAULT_CAPACITY: usize = 5;
/// Default decoded-neighbor RAM budget: 256 MiB.
pub const DEFAULT_MAX_BYTES: usize = 256 * 1024 * 1024;
const MAX_SAFE_FILENAME_CHARS: usize = 96;
const MAX_ACTIVE_JOBS: usize = 4;
// Collage jobs briefly hold a full decode before producing a bounded display
// image. Limit that overlap independently of ordinary neighbor prefetch.
const MAX_ACTIVE_COLLAGE_JOBS: usize = 2;
/// Neighbors decoded ahead in the direction of travel during single steps.
/// Culling moves one way through a folder, so the next steps matter more than
/// the ones behind.
pub(crate) const NEIGHBORS_AHEAD: usize = 3;
/// Expanded lookahead during unidirectional burst stepping (`streak >= 2`).
/// With [`NEIGHBORS_BEHIND`] = 1, the total window stays at `5` (`DEFAULT_CAPACITY`).
pub(crate) const BURST_NEIGHBORS_AHEAD: usize = 4;
/// Neighbors kept behind, so one step back is still instant.
pub(crate) const NEIGHBORS_BEHIND: usize = 1;
const BURST_STEP_THRESHOLD: u8 = 2;

/// Direction and unidirectional burst momentum of recent folder navigation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NavigationVelocity {
    heading: Heading,
    streak: u8,
}

impl NavigationVelocity {
    /// Record a catalog step from `from` to `to`, growing same-direction
    /// momentum or resetting cleanly when direction reverses.
    pub(crate) fn record_step(&mut self, from: usize, to: usize) {
        let Some(step_heading) = Heading::between(from, to) else {
            return;
        };
        if step_heading == self.heading {
            self.streak = self.streak.saturating_add(1);
        } else {
            self.heading = step_heading;
            self.streak = 0;
        }
    }

    /// Active direction of travel.
    #[must_use]
    pub(crate) const fn heading(self) -> Heading {
        self.heading
    }

    /// Number of neighbors to prefetch ahead of the current selection.
    #[must_use]
    pub(crate) const fn neighbors_ahead(self) -> usize {
        if self.streak >= BURST_STEP_THRESHOLD {
            BURST_NEIGHBORS_AHEAD
        } else {
            NEIGHBORS_AHEAD
        }
    }

    /// Number of neighbors to keep behind the current selection.
    #[must_use]
    #[allow(
        clippy::unused_self,
        reason = "method symmetry with neighbors_ahead on NavigationVelocity"
    )]
    pub(crate) const fn neighbors_behind(self) -> usize {
        NEIGHBORS_BEHIND
    }
}

/// Direction of the most recent folder step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Heading {
    #[default]
    Forward,
    Backward,
}

impl Heading {
    /// Heading of a step between catalog indices, or `None` when it stays put,
    /// as when a successor takes the place of a file moved to Trash.
    #[must_use]
    pub(crate) fn between(from: usize, to: usize) -> Option<Self> {
        match to.cmp(&from) {
            std::cmp::Ordering::Greater => Some(Self::Forward),
            std::cmp::Ordering::Less => Some(Self::Backward),
            std::cmp::Ordering::Equal => None,
        }
    }
}

/// Stable, path-free failure categories for speculative decode diagnostics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PrefetchFailure {
    /// The checked image decoder rejected the source.
    Decode,
    /// A worker unwound before publishing a result in unwind-enabled builds.
    WorkerPanicked,
    /// The accepted executor closure was dropped without running.
    WorkerDisconnected,
}

impl PrefetchFailure {
    /// Privacy-safe diagnostic category suitable for local logs.
    #[must_use]
    pub(crate) const fn diagnostic_name(self) -> &'static str {
        match self {
            Self::Decode => "decode failed",
            Self::WorkerPanicked => "worker panicked",
            Self::WorkerDisconnected => "worker disconnected",
        }
    }
}

type PrefetchResult = Result<Option<LoadedImage>, PrefetchFailure>;

/// Event-loop-owned identity and cancellation state for one speculative decode.
#[derive(Debug)]
struct PrefetchJobContext {
    path: PathBuf,
    generation: u64,
    cancellation: Arc<AtomicU64>,
    foreground_proven: bool,
    collage: bool,
}

/// One current-generation completion whose path came from owner context.
pub(crate) struct PrefetchCompletion {
    path: PathBuf,
    result: PrefetchResult,
    foreground_proven: bool,
}

impl PrefetchCompletion {
    /// Consume the completion for event-loop destination and terminal policy.
    pub(crate) fn into_parts(self) -> (PathBuf, PrefetchResult, bool) {
        (self.path, self.result, self.foreground_proven)
    }
}

/// Non-blocking collection of all terminal owners observed in one poll.
pub(crate) struct PrefetchPoll {
    completions: Vec<PrefetchCompletion>,
    made_progress: bool,
}

impl PrefetchPoll {
    /// Whether any owner completed, disconnected, or was discarded as stale.
    #[must_use]
    pub(crate) const fn made_progress(&self) -> bool {
        self.made_progress
    }

    /// Consume the poll and return publishable current-generation completions.
    #[must_use]
    pub(crate) fn into_completions(self) -> Vec<PrefetchCompletion> {
        self.completions
    }
}

/// What to do when a decoded speculative neighbor cannot fit into the cache.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PrefetchNonRetainedDisposition {
    /// Permanently suppress for the playlist generation (oversized or overview mode).
    Terminal,
    /// Fits the cache alone, but lost priority to nearer neighbors on this selection.
    /// Defer until selection changes so stepping closer makes it eligible again.
    DeferForSelection,
}

/// Classify a non-retained neighbor completion so budget-deferred neighbors do
/// not re-decode in a tight loop while the selection remains unchanged.
#[must_use]
pub(crate) const fn prefetch_non_retained_disposition(
    overview_active: bool,
    image_bytes: usize,
    cache_max_bytes: usize,
) -> PrefetchNonRetainedDisposition {
    if overview_active || image_bytes > cache_max_bytes {
        PrefetchNonRetainedDisposition::Terminal
    } else {
        PrefetchNonRetainedDisposition::DeferForSelection
    }
}

/// Per-playlist scheduling state for speculative neighbor decodes.
///
/// Paths with terminal outcomes remain suppressed until the playlist changes or
/// a successful foreground presentation proves that the path is usable again.
/// Paths that fit the cache alone but lose priority to nearer neighbors are
/// deferred only until the active selection changes.
#[derive(Default)]
pub(crate) struct PrefetchSchedule {
    generation: u64,
    active: Vec<OneShotJob<PrefetchJobContext, PrefetchResult>>,
    terminal: HashSet<PathBuf>,
    budget_anchor: Option<PathBuf>,
    budget_deferred: HashSet<PathBuf>,
}

impl PrefetchSchedule {
    /// Whether a path can start a speculative decode in the current generation.
    #[must_use]
    pub(crate) fn is_eligible(&self, path: &Path) -> bool {
        self.active.len() < MAX_ACTIVE_JOBS
            && !self.terminal.contains(path)
            && !self.budget_deferred.contains(path)
            && !self.active.iter().any(|job| {
                job.context().generation == self.generation && job.context().path == path
            })
    }

    /// Clear selection-scoped budget deferrals whenever the active selection moves.
    pub(crate) fn sync_selection(&mut self, selected: Option<&Path>) {
        if self.budget_anchor.as_deref() != selected {
            self.budget_anchor = selected.map(Path::to_path_buf);
            self.budget_deferred.clear();
        }
    }

    /// Defer `path` for the current selection without making it permanently terminal.
    pub(crate) fn defer_for_current_selection(&mut self, path: &Path) {
        self.budget_deferred.insert(path.to_owned());
    }

    /// Clear selection-scoped budget deferrals when folder membership shrinks
    /// and may free cache room for surviving neighbors.
    pub(crate) fn clear_budget_deferrals(&mut self) {
        self.budget_deferred.clear();
    }

    /// Submit one bounded speculative decode and own its only result endpoint.
    ///
    /// Returns `false` without retaining state when the path is ineligible or
    /// the shared bounded executor rejects the closure.
    pub(crate) fn request<N, S>(&mut self, path: PathBuf, notify: N, schedule: S) -> bool
    where
        N: FnOnce() + Send + 'static,
        S: FnOnce(Box<dyn FnOnce() + Send>) -> bool,
    {
        self.request_with(path, notify, schedule, |path, cancellation| {
            DecodedImage::load_background_if_current(path, cancellation, 0)
                .map_err(|_| PrefetchFailure::Decode)
        })
    }

    /// Submit a speculative neighbor decode, using reduced-IDCT JPEG scaling for
    /// large-sensor JPEGs (> 32 MiB full RGBA) covering `viewport_long_edge`.
    pub(crate) fn request_neighbor_for_viewport<N, S>(
        &mut self,
        path: PathBuf,
        viewport_long_edge: u32,
        notify: N,
        schedule: S,
    ) -> bool
    where
        N: FnOnce() + Send + 'static,
        S: FnOnce(Box<dyn FnOnce() + Send>) -> bool,
    {
        if viewport_long_edge == 0 {
            return self.request(path, notify, schedule);
        }
        let hint = crate::decode::JpegScaleHint::for_neighbor_viewport(viewport_long_edge);
        self.request_with(path, notify, schedule, move |path, cancellation| {
            DecodedImage::load_background_scaled_if_current_with_hook(
                path,
                hint,
                cancellation,
                0,
                || {},
            )
            .map_err(|_| PrefetchFailure::Decode)
        })
    }

    /// Submit a scan-bound speculative neighbor decode, using reduced-IDCT JPEG
    /// scaling for large-sensor JPEGs (> 32 MiB full RGBA) covering `viewport_long_edge`.
    pub(crate) fn request_scanned_neighbor_for_viewport<N, S>(
        &mut self,
        path: PathBuf,
        provenance: crate::fs::ScanProvenance,
        viewport_long_edge: u32,
        notify: N,
        schedule: S,
    ) -> bool
    where
        N: FnOnce() + Send + 'static,
        S: FnOnce(Box<dyn FnOnce() + Send>) -> bool,
    {
        if viewport_long_edge == 0 {
            return self.request_scanned(path, provenance, notify, schedule);
        }
        let hint = crate::decode::JpegScaleHint::for_neighbor_viewport(viewport_long_edge);
        self.request_with(path, notify, schedule, move |path, cancellation| {
            DecodedImage::load_scanned_background_scaled_if_current_with_hook(
                path,
                provenance,
                hint,
                cancellation,
                0,
                || {},
            )
            .map_err(|_| PrefetchFailure::Decode)
        })
    }

    /// Submit a speculative decode bound to the regular object observed by scanning.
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
        self.request_with(path, notify, schedule, move |path, cancellation| {
            DecodedImage::load_scanned_background_if_current(path, provenance, cancellation, 0)
                .map_err(|_| PrefetchFailure::Decode)
        })
    }

    /// Decode a collage slot and retain only its bounded display image.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "test helper wrapper; production callers pass adapter limits via request_collage_with_limits"
        )
    )]
    pub(crate) fn request_collage<N, S>(
        &mut self,
        path: PathBuf,
        max_pixels: u64,
        notify: N,
        schedule: S,
    ) -> bool
    where
        N: FnOnce() + Send + 'static,
        S: FnOnce(Box<dyn FnOnce() + Send>) -> bool,
    {
        self.request_collage_with_limits(path, u32::MAX, max_pixels, notify, schedule)
    }

    /// Decode a collage slot while honoring adapter edge and pixel ceilings.
    pub(crate) fn request_collage_with_limits<N, S>(
        &mut self,
        path: PathBuf,
        max_edge: u32,
        max_pixels: u64,
        notify: N,
        schedule: S,
    ) -> bool
    where
        N: FnOnce() + Send + 'static,
        S: FnOnce(Box<dyn FnOnce() + Send>) -> bool,
    {
        if self.collage_in_flight() >= MAX_ACTIVE_COLLAGE_JOBS {
            return false;
        }
        let scale_hint = crate::decode::JpegScaleHint::for_display_limits(max_edge, max_pixels);
        self.submit(path, notify, schedule, true, move |path, cancellation| {
            collage_decode(
                DecodedImage::load_background_scaled_if_current_with_hook(
                    path,
                    scale_hint,
                    cancellation,
                    0,
                    || {},
                ),
                max_edge,
                max_pixels,
                cancellation,
            )
        })
    }

    /// Decode a collage slot only from the file identity admitted by scanning.
    pub(crate) fn request_collage_scanned_with_limits<N, S>(
        &mut self,
        path: PathBuf,
        provenance: crate::fs::ScanProvenance,
        max_edge: u32,
        max_pixels: u64,
        notify: N,
        schedule: S,
    ) -> bool
    where
        N: FnOnce() + Send + 'static,
        S: FnOnce(Box<dyn FnOnce() + Send>) -> bool,
    {
        if self.collage_in_flight() >= MAX_ACTIVE_COLLAGE_JOBS {
            return false;
        }
        let scale_hint = crate::decode::JpegScaleHint::for_display_limits(max_edge, max_pixels);
        self.submit(path, notify, schedule, true, move |path, cancellation| {
            collage_decode(
                DecodedImage::load_scanned_background_scaled_if_current_with_hook(
                    path,
                    provenance,
                    scale_hint,
                    cancellation,
                    0,
                    || {},
                ),
                max_edge,
                max_pixels,
                cancellation,
            )
        })
    }

    fn collage_in_flight(&self) -> usize {
        self.active
            .iter()
            .filter(|job| job.context().collage)
            .count()
    }

    fn request_with<N, S, W>(&mut self, path: PathBuf, notify: N, schedule: S, worker: W) -> bool
    where
        N: FnOnce() + Send + 'static,
        S: FnOnce(Box<dyn FnOnce() + Send>) -> bool,
        W: FnOnce(&Path, &AtomicU64) -> PrefetchResult + Send + 'static,
    {
        self.submit(path, notify, schedule, false, worker)
    }

    fn submit<N, S, W>(
        &mut self,
        path: PathBuf,
        notify: N,
        schedule: S,
        collage: bool,
        worker: W,
    ) -> bool
    where
        N: FnOnce() + Send + 'static,
        S: FnOnce(Box<dyn FnOnce() + Send>) -> bool,
        W: FnOnce(&Path, &AtomicU64) -> PrefetchResult + Send + 'static,
    {
        if !self.is_eligible(&path) {
            return false;
        }
        let cancellation = Arc::new(AtomicU64::new(0));
        let context = PrefetchJobContext {
            path: path.clone(),
            generation: self.generation,
            cancellation: Arc::clone(&cancellation),
            foreground_proven: false,
            collage,
        };
        let worker_path = path;
        try_schedule_one_shot(
            context,
            notify,
            schedule,
            move || {
                catch_unwind(AssertUnwindSafe(|| worker(&worker_path, &cancellation)))
                    .unwrap_or(Err(PrefetchFailure::WorkerPanicked))
            },
            |owner| self.active.push(owner),
        )
    }

    /// Poll all owner endpoints once without blocking the event loop.
    #[must_use]
    pub(crate) fn poll(&mut self) -> PrefetchPoll {
        let mut completions = Vec::new();
        let mut made_progress = false;
        let mut index = 0;
        while index < self.active.len() {
            let result = match self.active[index].poll() {
                JobPoll::Pending => {
                    index += 1;
                    continue;
                }
                JobPoll::Ready(result) => result,
                JobPoll::Disconnected => Err(PrefetchFailure::WorkerDisconnected),
            };
            let job = self.active.swap_remove(index);
            let context = job.into_context();
            made_progress = true;
            if context.generation == self.generation {
                completions.push(PrefetchCompletion {
                    path: context.path,
                    result,
                    foreground_proven: context.foreground_proven,
                });
            }
        }

        PrefetchPoll {
            completions,
            made_progress,
        }
    }

    /// Record the event-loop policy outcome for a collected current result.
    ///
    /// Returns whether this completion created an effective terminal transition
    /// after accounting for a trusted foreground presentation.
    pub(crate) fn record_outcome(
        &mut self,
        path: &Path,
        terminal: bool,
        foreground_proven: bool,
    ) -> bool {
        let effective_terminal = terminal && !foreground_proven;
        if effective_terminal {
            self.terminal.insert(path.to_owned());
        }
        effective_terminal
    }

    /// Start a new playlist generation and cancel prior speculative work.
    ///
    /// Stale owners remain bounded and observable until their workers publish or
    /// disconnect. Their results can never enter the new generation.
    pub(crate) fn reset(&mut self) {
        for job in &self.active {
            job.context().cancellation.store(1, Ordering::Release);
        }
        self.generation = self.generation.wrapping_add(1);
        self.terminal.clear();
        self.budget_anchor = None;
        self.budget_deferred.clear();
    }

    /// Allow a path again after a successful trusted presentation.
    pub(crate) fn allow(&mut self, path: &Path) {
        self.terminal.remove(path);
        self.budget_deferred.remove(path);
        if let Some(job) = self
            .active
            .iter_mut()
            .find(|job| job.context().generation == self.generation && job.context().path == path)
        {
            job.context().cancellation.store(1, Ordering::Release);
            job.context_mut().foreground_proven = true;
        }
    }

    /// Clear prior terminal suppression for a newly requested foreground path.
    ///
    /// When `cancel_in_flight` is false, a full-resolution speculative neighbor
    /// decode already running for `path` is allowed to race to completion and
    /// present immediately via [`PrefetchDestination::PresentSelected`]. Collage
    /// jobs produce downscaled display images and are always cancelled, as are
    /// explicit reload requests (`cancel_in_flight == true`).
    pub(crate) fn prepare_for_foreground_load(&mut self, path: &Path, cancel_in_flight: bool) {
        self.terminal.remove(path);
        self.budget_deferred.remove(path);
        if let Some(job) = self
            .active
            .iter_mut()
            .find(|job| job.context().generation == self.generation && job.context().path == path)
            && (cancel_in_flight || job.context().collage)
        {
            job.context().cancellation.store(1, Ordering::Release);
            job.context_mut().foreground_proven = true;
        }
    }

    /// Cancel in-flight speculative jobs whose paths are no longer in `keep`.
    pub(crate) fn cancel_superseded_except(&mut self, keep: &HashSet<&Path>) {
        for job in &mut self.active {
            if job.context().generation == self.generation
                && !keep.contains(job.context().path.as_path())
            {
                job.context().cancellation.store(1, Ordering::Release);
            }
        }
    }

    /// Number of accepted jobs whose owner endpoints are still active.
    #[must_use]
    pub(crate) fn in_flight_len(&self) -> usize {
        self.active.len()
    }

    /// Whether no accepted speculative job remains active.
    #[must_use]
    pub(crate) fn is_idle(&self) -> bool {
        self.active.is_empty()
    }
}

fn collage_decode(
    result: Result<Option<LoadedImage>, crate::error::Error>,
    max_edge: u32,
    max_pixels: u64,
    cancellation: &AtomicU64,
) -> PrefetchResult {
    let Some(mut loaded) = result.map_err(|_| PrefetchFailure::Decode)? else {
        return Ok(None);
    };
    let image =
        crate::mosaic::prepare_display_image_for_limits(loaded.image, max_edge, max_pixels, || {
            cancellation.load(Ordering::Acquire) != 0
        })
        .map_err(|_| PrefetchFailure::Decode)?;
    let Some(image) = image else {
        return Ok(None);
    };
    loaded.image = image;
    Ok(Some(loaded))
}

/// Where a completed speculative decode may apply.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PrefetchDestination {
    PresentSelected,
    CacheNeighbor,
    Ignore,
}

/// Pure destination policy for a finished prefetch job. Collage jobs retain
/// display-sized images, so even a selected photo awaiting its full decode must
/// stay in the collage cache instead of becoming the foreground image.
#[must_use]
pub(crate) fn prefetch_destination(
    selected: Option<&Path>,
    selected_is_pending_or_failed: bool,
    collage_active: bool,
    path_in_playlist: bool,
    path: &Path,
) -> PrefetchDestination {
    if selected == Some(path) {
        if selected_is_pending_or_failed && !collage_active {
            PrefetchDestination::PresentSelected
        } else if collage_active && path_in_playlist {
            PrefetchDestination::CacheNeighbor
        } else {
            PrefetchDestination::Ignore
        }
    } else if path_in_playlist {
        PrefetchDestination::CacheNeighbor
    } else {
        PrefetchDestination::Ignore
    }
}

/// Opaque in-process key for UI and GPU identity. Never use this hash to
/// authorize a file operation or identify a modified file at the same path.
///
/// Hashes the retained path bytes so two same-named files from different folders
/// stay distinct without embedding directory components in debug-facing names.
#[must_use]
pub(crate) fn ui_path_key(path: &Path) -> u64 {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    hasher.finish()
}

/// Stable path-free texture name for in-process GPU/UI caches.
#[must_use]
pub(crate) fn path_free_texture_id(prefix: &str, path: &Path) -> String {
    format!("{prefix}:{:016x}", ui_path_key(path))
}

/// Privacy-safe filename for UI status and opt-in diagnostics.
///
/// Directories are removed, control characters are replaced, and output is
/// bounded. Non-Unicode names use a stable placeholder.
#[must_use]
pub fn privacy_safe_file_name(path: &Path) -> String {
    let Some(name) = path.file_name() else {
        return "<unknown filename>".into();
    };
    let Some(name) = name.to_str() else {
        return "<non-Unicode filename>".into();
    };
    let name = name
        .chars()
        .take(MAX_SAFE_FILENAME_CHARS)
        .map(|character| {
            if filename_character_is_unsafe(character) {
                '?'
            } else {
                character
            }
        })
        .collect::<String>();
    if name.is_empty() {
        "<empty filename>".into()
    } else {
        name
    }
}

fn filename_character_is_unsafe(character: char) -> bool {
    character.is_control()
        || (character.is_whitespace() && character != ' ')
        || matches!(
            character,
            '\u{061c}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2066}'..='\u{206f}'
        )
}

/// LRU cache of fully decoded images for instant navigation.
pub struct PrefetchCache {
    capacity: usize,
    max_bytes: usize,
    current_bytes: usize,
    order: VecDeque<PathBuf>,
    images: HashMap<PathBuf, Arc<DecodedImage>>,
}

impl Default for PrefetchCache {
    fn default() -> Self {
        Self::with_limits(DEFAULT_CAPACITY, DEFAULT_MAX_BYTES)
    }
}

impl PrefetchCache {
    /// Create an entry-bounded cache using the default byte budget.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self::with_limits(capacity, DEFAULT_MAX_BYTES)
    }

    /// Create a cache bounded by both entry count and decoded RGBA bytes.
    #[must_use]
    pub fn with_limits(capacity: usize, max_bytes: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            max_bytes,
            current_bytes: 0,
            order: VecDeque::new(),
            images: HashMap::new(),
        }
    }

    /// Number of cached images.
    #[must_use]
    pub fn len(&self) -> usize {
        self.images.len()
    }

    /// Total decoded pixel bytes currently retained.
    #[must_use]
    pub const fn bytes(&self) -> usize {
        self.current_bytes
    }

    /// Include the displayed pixels once, even when the cache shares them.
    pub(crate) fn bytes_with_displayed(&self, displayed: Option<&DecodedImage>) -> usize {
        let extra = displayed.filter(|image| {
            !self
                .images
                .values()
                .any(|cached| std::ptr::eq(cached.as_ref(), *image))
        });
        self.bytes()
            .saturating_add(extra.map_or(0, |image| image.rgba.len()))
    }

    /// True when empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.images.is_empty()
    }

    /// Look up a path without changing LRU order.
    #[must_use]
    pub fn peek(&self, path: &Path) -> Option<&DecodedImage> {
        self.images.get(path).map(Arc::as_ref)
    }

    /// Clone shared ownership without changing LRU order or copying pixels.
    #[must_use]
    pub(crate) fn get_shared(&self, path: &Path) -> Option<Arc<DecodedImage>> {
        self.images.get(path).map(Arc::clone)
    }

    /// Take shared ownership of a cached image (removes it from the cache).
    pub fn take(&mut self, path: &Path) -> Option<Arc<DecodedImage>> {
        let img = self.images.remove(path)?;
        self.current_bytes = self.current_bytes.saturating_sub(img.rgba.len());
        self.order.retain(|p| p != path);
        Some(img)
    }

    /// Insert or replace, evicting least-recently-used entries until both
    /// limits hold. Returns whether the new image remains cached. An image larger
    /// than the complete byte budget is not cached.
    pub fn insert(&mut self, path: PathBuf, image: impl Into<Arc<DecodedImage>>) -> bool {
        if let Some(replaced) = self.images.remove(&path) {
            self.current_bytes = self.current_bytes.saturating_sub(replaced.rgba.len());
            self.order.retain(|p| p != &path);
        }
        let image = image.into();
        let image_bytes = image.rgba.len();
        if image_bytes > self.max_bytes {
            return false;
        }
        let retained_path = path.clone();
        self.order.push_back(path.clone());
        self.current_bytes = self.current_bytes.saturating_add(image_bytes);
        self.images.insert(path, image);
        self.enforce_limits();
        self.images.contains_key(&retained_path)
    }

    /// Insert a speculative neighbor decode ranked against `window`, the current
    /// neighbor paths in priority order. Room is made by evicting entries
    /// outside the window first, least recently used first, then window
    /// entries ranked after the new one, farthest first. A decode that could
    /// fit only by evicting a nearer neighbor, or that is itself outside the
    /// window and does not fit, is not cached, so a far decode never displaces
    /// the next image when large photos exhaust the byte budget.
    #[must_use]
    pub(crate) const fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    pub(crate) fn insert_ranked(
        &mut self,
        path: PathBuf,
        image: impl Into<Arc<DecodedImage>>,
        window: &[PathBuf],
    ) -> bool {
        let image = image.into();
        let image_bytes = image.rgba.len();
        if image_bytes > self.max_bytes {
            return false;
        }
        let rank = |candidate: &Path| window.iter().position(|entry| entry == candidate);
        let new_rank = rank(&path);
        let existing_bytes = self
            .images
            .get(&path)
            .map_or(0, |existing| existing.rgba.len());
        let mut simulated_len = self
            .images
            .len()
            .saturating_sub(usize::from(self.images.contains_key(&path)));
        let mut simulated_bytes = self.current_bytes.saturating_sub(existing_bytes);
        let mut planned_victims: Vec<PathBuf> = Vec::new();
        while simulated_len + 1 > self.capacity
            || simulated_bytes.saturating_add(image_bytes) > self.max_bytes
        {
            let outside = self
                .order
                .iter()
                .find(|candidate| {
                    *candidate != &path
                        && !planned_victims.contains(*candidate)
                        && rank(candidate).is_none()
                })
                .cloned();
            let victim = outside.or_else(|| {
                let new_rank = new_rank?;
                self.order
                    .iter()
                    .filter(|candidate| {
                        *candidate != &path && !planned_victims.contains(*candidate)
                    })
                    .filter_map(|candidate| rank(candidate).map(|ranked| (ranked, candidate)))
                    .filter(|(ranked, _)| *ranked > new_rank)
                    .max_by_key(|(ranked, _)| *ranked)
                    .map(|(_, candidate)| candidate.clone())
            });
            let Some(victim) = victim.filter(|_| new_rank.is_some()) else {
                return false;
            };
            let victim_bytes = self
                .images
                .get(&victim)
                .map_or(0, |evicted| evicted.rgba.len());
            simulated_len = simulated_len.saturating_sub(1);
            simulated_bytes = simulated_bytes.saturating_sub(victim_bytes);
            planned_victims.push(victim);
        }
        if let Some(replaced) = self.images.remove(&path) {
            self.current_bytes = self.current_bytes.saturating_sub(replaced.rgba.len());
            self.order.retain(|candidate| candidate != &path);
        }
        for victim in planned_victims {
            if let Some(evicted) = self.images.remove(&victim) {
                self.current_bytes = self.current_bytes.saturating_sub(evicted.rgba.len());
            }
            self.order.retain(|candidate| candidate != &victim);
        }
        self.current_bytes = self.current_bytes.saturating_add(image_bytes);
        self.order.push_back(path.clone());
        self.images.insert(path, image);
        true
    }

    /// Insert only when both limits already have room, without evicting another
    /// full decode. This keeps a mosaic from repeatedly decoding images that
    /// displace one another at the byte boundary.
    pub(crate) fn insert_if_fits(
        &mut self,
        path: PathBuf,
        image: impl Into<Arc<DecodedImage>>,
    ) -> bool {
        let image = image.into();
        let replaced_bytes = self.images.get(&path).map_or(0, |old| old.rgba.len());
        let next_len = self.images.len() + usize::from(!self.images.contains_key(&path));
        let next_bytes = self
            .current_bytes
            .saturating_sub(replaced_bytes)
            .saturating_add(image.rgba.len());
        if next_len > self.capacity || next_bytes > self.max_bytes {
            return false;
        }
        if let Some(replaced) = self.images.remove(&path) {
            self.current_bytes = self.current_bytes.saturating_sub(replaced.rgba.len());
            self.order.retain(|candidate| candidate != &path);
        }
        self.current_bytes = self.current_bytes.saturating_add(image.rgba.len());
        self.order.push_back(path.clone());
        self.images.insert(path, image);
        true
    }

    /// Change both bounds and immediately evict oldest entries until they hold.
    pub(crate) fn set_limits(&mut self, capacity: usize, max_bytes: usize) {
        self.capacity = capacity.max(1);
        self.max_bytes = max_bytes;
        self.enforce_limits();
    }

    /// Retain only paths accepted by `keep`, preserving their relative LRU order.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&Path) -> bool) {
        self.images.retain(|path, image| {
            let retained = keep(path);
            if !retained {
                self.current_bytes = self.current_bytes.saturating_sub(image.rgba.len());
            }
            retained
        });
        let images = &self.images;
        self.order.retain(|path| images.contains_key(path));
    }

    /// True if this path is already fully decoded in the cache.
    #[must_use]
    pub fn contains(&self, path: &Path) -> bool {
        self.images.contains_key(path)
    }

    /// Drop everything (e.g. when the folder playlist is replaced).
    pub fn clear(&mut self) {
        self.order.clear();
        self.images.clear();
        self.current_bytes = 0;
    }

    fn enforce_limits(&mut self) {
        while self.images.len() > self.capacity || self.current_bytes > self.max_bytes {
            if let Some(old) = self.order.pop_front() {
                if let Some(evicted) = self.images.remove(&old) {
                    self.current_bytes = self.current_bytes.saturating_sub(evicted.rgba.len());
                }
            } else {
                break;
            }
        }
    }
}

/// Neighbor decode is speculative. It must not take decoder capacity from the
/// image the user is already waiting to see, except when the collage asked for
/// a group of complete photos.
#[must_use]
pub(crate) const fn neighbor_decode_may_start(
    selected_is_loading: bool,
    mosaic_active: bool,
) -> bool {
    mosaic_active || !selected_is_loading
}

/// Drop neighbors that a submitted Trash or permanent-delete already owns.
#[must_use]
pub(crate) fn exclude_blocked_neighbors(
    neighbors: Vec<PathBuf>,
    blocked: &HashSet<PathBuf>,
) -> Vec<PathBuf> {
    neighbors
        .into_iter()
        .filter(|path| !blocked.contains(path))
        .collect()
}

/// Indices to prefetch around `current`, clamped to `len`, in priority order:
/// up to `ahead` positions in the direction of travel, nearest first, then up
/// to `behind` positions the other way, nearest first. Excludes `current`.
#[must_use]
pub(crate) fn neighbor_indices(
    current: usize,
    len: usize,
    heading: Heading,
    ahead: usize,
    behind: usize,
) -> Vec<usize> {
    if current >= len {
        return Vec::new();
    }
    let step = |distance: usize, later: bool| {
        if later {
            current.checked_add(distance).filter(|index| *index < len)
        } else {
            current.checked_sub(distance)
        }
    };
    let leads_later = heading == Heading::Forward;
    (1..=ahead)
        .map_while(|distance| step(distance, leads_later))
        .chain((1..=behind).map_while(|distance| step(distance, !leads_later)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_ACTIVE_COLLAGE_JOBS, MAX_ACTIVE_JOBS, PrefetchCache, PrefetchDestination,
        PrefetchFailure, PrefetchSchedule, exclude_blocked_neighbors, neighbor_decode_may_start,
        neighbor_indices, path_free_texture_id, prefetch_destination, privacy_safe_file_name,
    };
    use crate::color::WorkingColorEncoding;
    use crate::decode::DecodedImage;
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    #[test]
    fn prefetch_destination_never_presents_a_collage_preview() {
        let selected = Path::new("selected.png");
        assert_eq!(
            prefetch_destination(Some(selected), true, false, true, selected),
            PrefetchDestination::PresentSelected
        );
        assert_eq!(
            prefetch_destination(Some(selected), false, false, true, selected),
            PrefetchDestination::Ignore
        );
        assert_eq!(
            prefetch_destination(
                Some(selected),
                false,
                false,
                true,
                Path::new("neighbor.png")
            ),
            PrefetchDestination::CacheNeighbor
        );
        assert_eq!(
            prefetch_destination(Some(selected), true, false, false, Path::new("stale.png")),
            PrefetchDestination::Ignore
        );
        assert_eq!(
            prefetch_destination(Some(selected), true, true, true, selected),
            PrefetchDestination::CacheNeighbor
        );
        assert_eq!(
            prefetch_destination(Some(selected), false, true, true, selected),
            PrefetchDestination::CacheNeighbor
        );
    }

    #[test]
    fn texture_ids_are_stable_and_path_free() {
        let left = PathBuf::from("private").join("album").join("one.png");
        let right = PathBuf::from("other").join("folder").join("one.png");
        let same_left = PathBuf::from("private").join("album").join("one.png");

        let left_id = path_free_texture_id("thumb", &left);
        let right_id = path_free_texture_id("thumb", &right);
        let same_id = path_free_texture_id("thumb", &same_left);

        assert_eq!(left_id, same_id);
        assert_ne!(left_id, right_id);
        assert!(left_id.starts_with("thumb:"));
        assert!(!left_id.contains("private"));
        assert!(!left_id.contains("album"));
        assert!(!left_id.contains("one.png"));
        assert!(!right_id.contains("other"));
        assert!(!right_id.contains("folder"));
    }

    fn tiny(id: u8) -> DecodedImage {
        DecodedImage {
            rgba: vec![id, 0, 0, 255],
            width: 1,
            height: 1,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        }
    }

    fn bytes(id: u8, len: usize) -> DecodedImage {
        DecodedImage {
            rgba: vec![id; len],
            width: 1,
            height: 1,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        }
    }

    #[test]
    fn displayed_pixels_shared_with_cache_are_counted_once() {
        let mut cache = PrefetchCache::with_limits(2, 64);
        let displayed = Arc::new(bytes(1, 16));
        assert!(cache.insert("a".into(), Arc::clone(&displayed)));
        assert_eq!(cache.bytes_with_displayed(None), 16);
        assert_eq!(cache.bytes_with_displayed(Some(&displayed)), 16);
        assert_eq!(cache.bytes_with_displayed(Some(&bytes(1, 16))), 32);
    }

    #[test]
    fn neighbor_indices_lead_in_the_direction_of_travel() {
        use super::Heading::{Backward, Forward};
        assert_eq!(neighbor_indices(5, 20, Forward, 3, 1), vec![6, 7, 8, 4]);
        assert_eq!(neighbor_indices(5, 20, Backward, 3, 1), vec![4, 3, 2, 6]);
        assert_eq!(neighbor_indices(0, 5, Forward, 3, 1), vec![1, 2, 3]);
        assert_eq!(neighbor_indices(4, 5, Forward, 3, 1), vec![3]);
        assert_eq!(neighbor_indices(1, 5, Backward, 3, 1), vec![0, 2]);
        assert_eq!(neighbor_indices(2, 5, Forward, 1, 1), vec![3, 1]);
        assert_eq!(neighbor_indices(0, 0, Forward, 3, 1), [] as [usize; 0]);
        assert_eq!(neighbor_indices(9, 5, Forward, 3, 1), [] as [usize; 0]);
        assert_eq!(super::Heading::between(3, 5), Some(Forward));
        assert_eq!(super::Heading::between(5, 3), Some(Backward));
        assert_eq!(super::Heading::between(4, 4), None);
    }

    #[test]
    fn navigation_velocity_expands_ahead_during_unidirectional_burst_and_resets_on_reverse() {
        use super::{
            BURST_NEIGHBORS_AHEAD,
            Heading::{Backward, Forward},
            NEIGHBORS_AHEAD, NEIGHBORS_BEHIND, NavigationVelocity,
        };

        let mut velocity = NavigationVelocity::default();
        assert_eq!(velocity.heading(), Forward);
        assert_eq!(velocity.neighbors_ahead(), NEIGHBORS_AHEAD);
        assert_eq!(velocity.neighbors_behind(), NEIGHBORS_BEHIND);

        // First forward step builds streak to 1 (still standard lookahead).
        velocity.record_step(0, 1);
        assert_eq!(velocity.heading(), Forward);
        assert_eq!(velocity.neighbors_ahead(), NEIGHBORS_AHEAD);

        // Same-index no-op leaves heading and streak untouched.
        velocity.record_step(1, 1);
        assert_eq!(velocity.neighbors_ahead(), NEIGHBORS_AHEAD);

        // Second consecutive forward step hits burst threshold -> 4 ahead (+1 behind = 5).
        velocity.record_step(1, 2);
        assert_eq!(velocity.heading(), Forward);
        assert_eq!(velocity.neighbors_ahead(), BURST_NEIGHBORS_AHEAD);
        assert_eq!(
            velocity.neighbors_ahead() + velocity.neighbors_behind(),
            super::DEFAULT_CAPACITY
        );

        // Continuing forward keeps burst lookahead without overflow.
        for step in 0..300_usize {
            velocity.record_step(step, step + 1);
        }
        assert_eq!(velocity.neighbors_ahead(), BURST_NEIGHBORS_AHEAD);

        // Reversing direction resets streak cleanly to 0 and drops ahead back to 3.
        velocity.record_step(10, 9);
        assert_eq!(velocity.heading(), Backward);
        assert_eq!(velocity.neighbors_ahead(), NEIGHBORS_AHEAD);

        // Two more backward steps expand backward lookahead to 4.
        velocity.record_step(9, 8);
        assert_eq!(velocity.neighbors_ahead(), NEIGHBORS_AHEAD);
        velocity.record_step(8, 7);
        assert_eq!(velocity.heading(), Backward);
        assert_eq!(velocity.neighbors_ahead(), BURST_NEIGHBORS_AHEAD);
    }

    #[test]
    fn ranked_insert_never_lets_a_far_decode_evict_the_next_image() {
        let window: Vec<PathBuf> = ["next", "second", "third", "behind"]
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let size = 16;
        let image = || bytes(1, size);
        let mut cache = PrefetchCache::with_limits(8, size * 2);
        assert!(cache.insert_ranked(PathBuf::from("next"), image(), &window));
        assert!(cache.insert_ranked(PathBuf::from("second"), image(), &window));
        assert!(
            !cache.insert_ranked(PathBuf::from("third"), image(), &window),
            "a farther decode must not evict a nearer one"
        );
        assert!(cache.contains(Path::new("next")) && cache.contains(Path::new("second")));

        let mut cache = PrefetchCache::with_limits(8, size * 2);
        assert!(cache.insert_ranked(PathBuf::from("third"), image(), &window));
        assert!(cache.insert_ranked(PathBuf::from("second"), image(), &window));
        assert!(cache.insert_ranked(PathBuf::from("next"), image(), &window));
        assert!(
            !cache.contains(Path::new("third")) && cache.contains(Path::new("next")),
            "a nearer decode evicts the farthest ranked entry"
        );

        let mut cache = PrefetchCache::with_limits(2, usize::MAX);
        assert!(cache.insert(PathBuf::from("stale"), image()));
        assert!(cache.insert_ranked(PathBuf::from("third"), image(), &window));
        assert!(cache.insert_ranked(PathBuf::from("next"), image(), &window));
        assert!(
            !cache.contains(Path::new("stale")) && cache.contains(Path::new("third")),
            "entries outside the window are evicted before any ranked neighbor"
        );
        assert!(
            !cache.insert_ranked(PathBuf::from("elsewhere"), image(), &window),
            "a decode outside the window never evicts to make room"
        );
        let mut cache = PrefetchCache::with_limits(8, size * 2);
        assert!(
            !cache.insert_ranked(PathBuf::from("next"), bytes(2, size * 3), &window),
            "an image larger than the whole budget is never cached"
        );
        assert!(cache.is_empty());
    }

    #[test]
    fn speculative_decode_waits_for_the_selected_image() {
        assert!(!neighbor_decode_may_start(true, false));
        assert!(neighbor_decode_may_start(false, false));
        assert!(neighbor_decode_may_start(true, true));
        assert!(neighbor_decode_may_start(false, true));
    }

    #[test]
    fn blocked_neighbors_are_not_speculatively_decoded() {
        let blocked = HashSet::from([PathBuf::from("trash-me.png")]);
        assert_eq!(
            exclude_blocked_neighbors(
                vec![
                    PathBuf::from("keep.png"),
                    PathBuf::from("trash-me.png"),
                    PathBuf::from("next.png"),
                ],
                &blocked,
            ),
            vec![PathBuf::from("keep.png"), PathBuf::from("next.png")]
        );
    }

    #[test]
    fn lru_evicts_oldest() {
        let mut c = PrefetchCache::with_capacity(2);
        c.insert(PathBuf::from("a"), tiny(1));
        c.insert(PathBuf::from("b"), tiny(2));
        c.insert(PathBuf::from("c"), tiny(3));
        assert_eq!(c.len(), 2);
        assert!(!c.contains(std::path::Path::new("a")));
        assert!(c.contains(std::path::Path::new("b")));
        assert!(c.contains(std::path::Path::new("c")));
    }

    #[test]
    fn take_removes_entry() {
        let mut c = PrefetchCache::with_capacity(3);
        c.insert(PathBuf::from("a"), tiny(9));
        let img = c.take(std::path::Path::new("a")).unwrap();
        assert_eq!(img.rgba[0], 9);
        assert!(c.is_empty());
        assert_eq!(c.bytes(), 0);
    }

    #[test]
    fn take_returns_the_same_shared_decode_without_copying_pixels() {
        let mut cache = PrefetchCache::with_limits(3, 16);
        let image = Arc::new(bytes(7, 8));

        assert!(cache.insert(PathBuf::from("a"), Arc::clone(&image)));
        assert_eq!(cache.bytes(), 8);
        let taken = cache.take(std::path::Path::new("a")).unwrap();

        assert!(Arc::ptr_eq(&taken, &image));
        assert_eq!(taken.rgba.as_ptr(), image.rgba.as_ptr());
        assert!(cache.is_empty());
        assert_eq!(cache.bytes(), 0);
    }

    #[test]
    fn taking_the_selected_alias_restores_unique_edit_ownership() {
        let mut cache = PrefetchCache::with_limits(3, 16);
        let mut displayed = Arc::new(bytes(4, 8));
        assert!(cache.insert(PathBuf::from("a"), Arc::clone(&displayed)));
        assert!(Arc::get_mut(&mut displayed).is_none());

        drop(cache.take(std::path::Path::new("a")));

        assert!(Arc::get_mut(&mut displayed).is_some());
        assert!(cache.is_empty());
        assert_eq!(cache.bytes(), 0);
    }

    #[test]
    fn byte_budget_evicts_oldest_even_below_entry_capacity() {
        let mut cache = PrefetchCache::with_limits(5, 10);
        cache.insert(PathBuf::from("a"), bytes(1, 6));
        cache.insert(PathBuf::from("b"), bytes(2, 6));
        assert!(!cache.contains(std::path::Path::new("a")));
        assert!(cache.contains(std::path::Path::new("b")));
        assert_eq!(cache.bytes(), 6);
    }

    #[test]
    fn single_image_larger_than_budget_is_not_retained() {
        let mut cache = PrefetchCache::with_limits(5, 4);
        assert!(!cache.insert(PathBuf::from("large"), bytes(1, 5)));
        assert!(cache.is_empty());
        assert_eq!(cache.bytes(), 0);
    }

    #[test]
    fn schedule_caps_owners_and_rejected_work_stays_retryable() {
        let mut schedule = PrefetchSchedule::default();
        let queued = Arc::new(Mutex::new(Vec::new()));
        for index in 0..MAX_ACTIVE_JOBS {
            let queued = Arc::clone(&queued);
            assert!(schedule.request_with(
                PathBuf::from(format!("{index}.png")),
                || {},
                move |task| {
                    queued.lock().unwrap().push(task);
                    true
                },
                |_, _| Ok(None),
            ));
        }
        assert_eq!(schedule.in_flight_len(), MAX_ACTIVE_JOBS);
        assert!(!schedule.request_with(
            PathBuf::from("overflow.png"),
            || {},
            |_| true,
            |_, _| Ok(None),
        ));

        let notifications = Arc::new(AtomicUsize::new(0));
        let notified = Arc::clone(&notifications);
        let mut rejected = PrefetchSchedule::default();
        let path = PathBuf::from("retry.png");
        assert!(!rejected.request_with(
            path.clone(),
            move || {
                notified.fetch_add(1, Ordering::AcqRel);
            },
            |task| {
                drop(task);
                false
            },
            |_, _| Ok(None),
        ));
        assert!(rejected.is_idle());
        assert!(rejected.is_eligible(&path));
        assert_eq!(notifications.load(Ordering::Acquire), 0);
    }

    #[test]
    fn collage_caps_full_decode_overlap_and_retries_after_completion() {
        let mut schedule = PrefetchSchedule::default();
        for index in 0..MAX_ACTIVE_COLLAGE_JOBS {
            assert!(schedule.request_collage(
                PathBuf::from(format!("photo-{index}.png")),
                100_000,
                || {},
                |task| {
                    drop(task);
                    true
                },
            ));
        }
        assert_eq!(schedule.in_flight_len(), MAX_ACTIVE_COLLAGE_JOBS);
        assert!(!schedule.request_collage(PathBuf::from("next.png"), 100_000, || {}, |_| true,));
        assert_eq!(
            schedule.poll().into_completions().len(),
            MAX_ACTIVE_COLLAGE_JOBS
        );
        assert!(schedule.request_collage(
            PathBuf::from("next.png"),
            100_000,
            || {},
            |task| {
                drop(task);
                true
            },
        ));

        let mut mixed = PrefetchSchedule::default();
        assert!(mixed.request(
            PathBuf::from("neighbor-a.png"),
            || {},
            |task| {
                drop(task);
                true
            },
        ));
        assert!(mixed.request(
            PathBuf::from("neighbor-b.png"),
            || {},
            |task| {
                drop(task);
                true
            },
        ));
        assert!(mixed.request_collage(
            PathBuf::from("collage.png"),
            100_000,
            || {},
            |task| {
                drop(task);
                true
            },
        ));
        assert_eq!(mixed.collage_in_flight(), 1);
    }

    #[test]
    fn production_request_maps_decoder_errors_to_a_stable_path_free_category() {
        let workspace = crate::ephemeral::TempWorkspace::new("prefetch-missing").unwrap();
        let missing = workspace.path().join("private-missing.png");
        let notifications = Arc::new(AtomicUsize::new(0));
        let notified = Arc::clone(&notifications);
        let mut schedule = PrefetchSchedule::default();

        assert!(schedule.request(
            missing,
            move || {
                notified.fetch_add(1, Ordering::AcqRel);
            },
            |task| {
                task();
                true
            },
        ));

        assert_eq!(notifications.load(Ordering::Acquire), 1);
        let completion = schedule.poll().into_completions().pop().unwrap();
        let (_, result, _) = completion.into_parts();
        assert!(matches!(result, Err(PrefetchFailure::Decode)));
        assert_eq!(PrefetchFailure::Decode.diagnostic_name(), "decode failed");
        assert_eq!(
            PrefetchFailure::WorkerPanicked.diagnostic_name(),
            "worker panicked"
        );
        assert_eq!(
            PrefetchFailure::WorkerDisconnected.diagnostic_name(),
            "worker disconnected"
        );
    }

    #[test]
    fn collage_request_retains_a_display_image_and_leaves_full_decode_available() {
        let workspace = crate::ephemeral::TempWorkspace::new("collage-prefetch").unwrap();
        let path = workspace.path().join("large.png");
        image::RgbaImage::from_pixel(1200, 800, image::Rgba([40, 90, 180, 255]))
            .save(&path)
            .unwrap();
        let mut schedule = PrefetchSchedule::default();
        assert!(schedule.request_collage(
            path.clone(),
            100_000,
            || {},
            |task| {
                task();
                true
            }
        ));
        let completion = schedule.poll().into_completions().pop().unwrap();
        let (completed_path, result, _) = completion.into_parts();
        assert_eq!(completed_path, path);
        let displayed = result.unwrap().unwrap();
        assert!(u64::from(displayed.image.width) * u64::from(displayed.image.height) <= 100_000);
        assert_eq!(&displayed.image.rgba[..4], &[40, 90, 180, 255]);
        let full = DecodedImage::load(&path).unwrap();
        assert_eq!((full.width, full.height), (1200, 800));
    }

    #[test]
    fn stale_completion_cannot_publish_for_same_path_in_new_generation() {
        let mut schedule = PrefetchSchedule::default();
        let queued = Arc::new(Mutex::new(Vec::new()));
        let path = PathBuf::from("shared.png");
        let old_cancelled = Arc::new(AtomicBool::new(false));
        let observed_old_cancel = Arc::clone(&old_cancelled);
        let old_queue = Arc::clone(&queued);
        assert!(schedule.request_with(
            path.clone(),
            || {},
            move |task| {
                old_queue.lock().unwrap().push(task);
                true
            },
            move |_, cancellation| {
                observed_old_cancel
                    .store(cancellation.load(Ordering::Acquire) != 0, Ordering::Release);
                Err(PrefetchFailure::Decode)
            },
        ));
        schedule.reset();
        let current_queue = Arc::clone(&queued);
        assert!(schedule.request_with(
            path.clone(),
            || {},
            move |task| {
                current_queue.lock().unwrap().push(task);
                true
            },
            |_, _| Ok(None),
        ));

        let old_task = queued.lock().unwrap().remove(0);
        old_task();
        let stale = schedule.poll();
        assert!(stale.made_progress());
        assert!(stale.into_completions().is_empty());
        assert!(old_cancelled.load(Ordering::Acquire));
        assert_eq!(schedule.in_flight_len(), 1);

        let current_task = queued.lock().unwrap().remove(0);
        current_task();
        let mut current = schedule.poll().into_completions();
        assert_eq!(current.len(), 1);
        let (completed_path, result, superseded) = current.pop().unwrap().into_parts();
        assert_eq!(completed_path, path);
        assert!(matches!(result, Ok(None)));
        assert!(!superseded);
        assert!(schedule.is_idle());
    }

    #[test]
    fn foreground_success_cancels_and_supersedes_only_the_same_current_job() {
        let mut schedule = PrefetchSchedule::default();
        let selected = PathBuf::from("selected.png");
        let neighbor = PathBuf::from("neighbor.png");
        let queued = Arc::new(Mutex::new(Vec::new()));
        let selected_cancelled = Arc::new(AtomicBool::new(false));
        let selected_observation = Arc::clone(&selected_cancelled);
        let worker_queue = Arc::clone(&queued);
        assert!(schedule.request_with(
            selected.clone(),
            || {},
            move |task| {
                worker_queue.lock().unwrap().push(task);
                true
            },
            move |_, cancellation| {
                selected_observation
                    .store(cancellation.load(Ordering::Acquire) != 0, Ordering::Release);
                Err(PrefetchFailure::Decode)
            },
        ));
        let neighbor_cancelled = Arc::new(AtomicBool::new(false));
        let neighbor_observation = Arc::clone(&neighbor_cancelled);
        let neighbor_queue = Arc::clone(&queued);
        assert!(schedule.request_with(
            neighbor.clone(),
            || {},
            move |task| {
                neighbor_queue.lock().unwrap().push(task);
                true
            },
            move |_, cancellation| {
                neighbor_observation
                    .store(cancellation.load(Ordering::Acquire) != 0, Ordering::Release);
                Ok(None)
            },
        ));

        schedule.allow(&selected);
        while let Some(task) = queued.lock().unwrap().pop() {
            task();
        }
        let mut selected_completion = None;
        let mut neighbor_completion = None;
        for completion in schedule.poll().into_completions() {
            let parts = completion.into_parts();
            if parts.0 == selected {
                selected_completion = Some(parts);
            } else if parts.0 == neighbor {
                neighbor_completion = Some(parts);
            }
        }
        let (completed_path, result, foreground_proven) = selected_completion.unwrap();
        let (_, neighbor_result, neighbor_foreground_proven) = neighbor_completion.unwrap();

        assert_eq!(completed_path, selected);
        assert!(matches!(result, Err(PrefetchFailure::Decode)));
        assert!(matches!(neighbor_result, Ok(None)));
        assert!(selected_cancelled.load(Ordering::Acquire));
        assert!(!neighbor_cancelled.load(Ordering::Acquire));
        assert!(foreground_proven);
        assert!(!neighbor_foreground_proven);
        assert!(!schedule.record_outcome(&completed_path, true, foreground_proven));
        assert!(schedule.is_eligible(&completed_path));
    }

    #[test]
    fn terminal_failure_is_suppressed_until_foreground_success_or_reset() {
        let mut schedule = PrefetchSchedule::default();
        let path = PathBuf::from("broken.png");
        assert!(schedule.request_with(
            path.clone(),
            || {},
            |task| {
                task();
                true
            },
            |_, _| Err(PrefetchFailure::Decode),
        ));
        let completion = schedule.poll().into_completions().pop().unwrap();
        let (completed_path, _, foreground_proven) = completion.into_parts();
        assert!(schedule.record_outcome(&completed_path, true, foreground_proven));
        assert!(!schedule.is_eligible(&path));

        schedule.allow(&path);
        assert!(schedule.is_eligible(&path));
        assert!(schedule.request_with(
            path.clone(),
            || {},
            |task| {
                task();
                true
            },
            |_, _| Err(PrefetchFailure::Decode),
        ));
        let completion = schedule.poll().into_completions().pop().unwrap();
        let (completed_path, _, foreground_proven) = completion.into_parts();
        assert!(schedule.record_outcome(&completed_path, true, foreground_proven));
        schedule.reset();
        assert!(schedule.is_eligible(&path));
    }

    #[test]
    fn dropped_and_panicking_workers_have_stable_terminal_failures() {
        let mut dropped = PrefetchSchedule::default();
        assert!(dropped.request_with(
            PathBuf::from("dropped.png"),
            || {},
            |task| {
                drop(task);
                true
            },
            |_, _| Ok(None),
        ));
        let completion = dropped.poll().into_completions().pop().unwrap();
        let (_, result, _) = completion.into_parts();
        assert!(matches!(result, Err(PrefetchFailure::WorkerDisconnected)));

        let mut panicked = PrefetchSchedule::default();
        assert!(panicked.request_with(
            PathBuf::from("panicked.png"),
            || {},
            |task| {
                task();
                true
            },
            |_, _| panic!("worker panic"),
        ));
        let completion = panicked.poll().into_completions().pop().unwrap();
        let (_, result, _) = completion.into_parts();
        assert!(matches!(result, Err(PrefetchFailure::WorkerPanicked)));
    }

    #[test]
    fn privacy_safe_filename_is_bounded_control_safe_and_path_free() {
        let path = PathBuf::from("private-folder").join(format!(
            "bad\n\u{202e}hidden\u{2028}{} .png",
            "x".repeat(200)
        ));
        let name = privacy_safe_file_name(&path);

        assert!(!name.contains("private-folder"));
        assert!(!name.chars().any(char::is_control));
        assert!(!name.contains('\u{202e}'));
        assert!(!name.contains('\u{2028}'));
        assert!(name.starts_with("bad??hidden?"));
        assert!(name.chars().count() <= 96);
    }

    #[test]
    fn privacy_safe_filename_handles_non_unicode_names() {
        #[cfg(unix)]
        let path = {
            use std::ffi::OsString;
            use std::os::unix::ffi::OsStringExt;
            PathBuf::from(OsString::from_vec(vec![0xff]))
        };
        #[cfg(windows)]
        let path = {
            use std::ffi::OsString;
            use std::os::windows::ffi::OsStringExt;
            PathBuf::from(OsString::from_wide(&[0xd800]))
        };

        assert_eq!(privacy_safe_file_name(&path), "<non-Unicode filename>");
    }

    #[test]
    fn replacement_and_clear_keep_byte_accounting_exact() {
        let mut cache = PrefetchCache::with_limits(5, 20);
        cache.insert(PathBuf::from("a"), bytes(1, 4));
        cache.insert(PathBuf::from("a"), bytes(2, 7));
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.bytes(), 7);
        cache.clear();
        assert!(cache.is_empty());
        assert_eq!(cache.bytes(), 0);
    }

    #[test]
    fn changing_limits_and_retaining_paths_preserves_exact_accounting() {
        let mut cache = PrefetchCache::with_limits(4, 40);
        let shared = Arc::new(bytes(1, 8));
        cache.insert(PathBuf::from("a"), Arc::clone(&shared));
        cache.insert(PathBuf::from("b"), bytes(2, 8));
        cache.insert(PathBuf::from("c"), bytes(3, 8));
        assert!(Arc::ptr_eq(
            &cache.get_shared(std::path::Path::new("a")).unwrap(),
            &shared
        ));

        cache.retain(|path| path != std::path::Path::new("b"));
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.bytes(), 16);
        cache.set_limits(1, 8);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.bytes(), 8);
        assert!(cache.contains(std::path::Path::new("c")));
        cache.set_limits(4, 0);
        assert!(cache.is_empty());
        assert_eq!(cache.bytes(), 0);
    }

    #[test]
    fn no_eviction_insert_rejects_pressure_without_displacing_existing_images() {
        let mut cache = PrefetchCache::with_limits(2, 10);
        assert!(cache.insert_if_fits(PathBuf::from("a"), bytes(1, 6)));
        assert!(!cache.insert_if_fits(PathBuf::from("b"), bytes(2, 6)));
        assert!(cache.contains(std::path::Path::new("a")));
        assert!(!cache.contains(std::path::Path::new("b")));
        assert_eq!(cache.bytes(), 6);
        assert!(cache.insert_if_fits(PathBuf::from("a"), bytes(3, 4)));
        assert_eq!(cache.peek(std::path::Path::new("a")).unwrap().rgba[0], 3);
        assert_eq!(cache.bytes(), 4);
    }

    #[test]
    fn reserved_mosaic_selection_survives_restoring_normal_limits() {
        let mut cache = PrefetchCache::with_limits(8, 32);
        for index in 0_u8..8 {
            assert!(cache.insert_if_fits(PathBuf::from(format!("{index}.png")), bytes(index, 4)));
        }
        let selected_path = std::path::Path::new("0.png");
        let selected = cache.take(selected_path).unwrap();
        cache.set_limits(super::DEFAULT_CAPACITY, super::DEFAULT_MAX_BYTES);
        assert!(cache.insert(selected_path.to_owned(), selected));
        assert!(cache.contains(selected_path));
        assert_eq!(cache.peek(selected_path).unwrap().rgba[0], 0);
    }

    #[test]
    fn failed_insert_ranked_does_not_evict_lower_ranked_neighbors() {
        let mut cache = PrefetchCache::with_limits(4, 256);
        let window = vec![
            PathBuf::from("rank0"),
            PathBuf::from("rank1"),
            PathBuf::from("rank2"),
            PathBuf::from("rank3"),
        ];
        assert!(cache.insert_ranked(PathBuf::from("rank0"), bytes(0, 200), &window));
        assert!(cache.insert_ranked(PathBuf::from("rank2"), bytes(2, 30), &window));
        assert!(cache.insert_ranked(PathBuf::from("rank3"), bytes(3, 20), &window));
        // rank1 (100 bytes) cannot fit without evicting rank0 (200 bytes), so
        // insertion must fail without destructively evicting rank2 and rank3.
        assert!(!cache.insert_ranked(PathBuf::from("rank1"), bytes(1, 100), &window));
        assert!(cache.contains(std::path::Path::new("rank0")));
        assert!(cache.contains(std::path::Path::new("rank2")));
        assert!(cache.contains(std::path::Path::new("rank3")));
        assert!(!cache.contains(std::path::Path::new("rank1")));
        assert_eq!(cache.bytes(), 250);
    }

    #[test]
    fn prepare_for_foreground_load_keeps_full_neighbor_but_cancels_collage_or_refresh() {
        let mut schedule = PrefetchSchedule::default();
        let neighbor = PathBuf::from("neighbor.jpg");
        let collage_path = PathBuf::from("collage.jpg");
        let neighbor_cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let collage_cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let queued = Arc::new(std::sync::Mutex::new(Vec::new()));

        let q1 = Arc::clone(&queued);
        let nc = Arc::clone(&neighbor_cancelled);
        assert!(schedule.submit(
            neighbor.clone(),
            || {},
            move |task| {
                q1.lock().unwrap().push(task);
                true
            },
            false,
            move |_, cancel| {
                nc.store(
                    cancel.load(std::sync::atomic::Ordering::Acquire) != 0,
                    std::sync::atomic::Ordering::Release,
                );
                Ok(None)
            },
        ));
        let q2 = Arc::clone(&queued);
        let cc = Arc::clone(&collage_cancelled);
        assert!(schedule.submit(
            collage_path.clone(),
            || {},
            move |task| {
                q2.lock().unwrap().push(task);
                true
            },
            true,
            move |_, cancel| {
                cc.store(
                    cancel.load(std::sync::atomic::Ordering::Acquire) != 0,
                    std::sync::atomic::Ordering::Release,
                );
                Ok(None)
            },
        ));

        // Normal foreground selection preserves an in-flight full neighbor
        // decode, while cancelling downscaled collage decodes.
        schedule.prepare_for_foreground_load(&neighbor, false);
        schedule.prepare_for_foreground_load(&collage_path, false);

        let tasks: Vec<_> = queued.lock().unwrap().drain(..).collect();
        for task in tasks {
            task();
        }
        assert!(
            !neighbor_cancelled.load(std::sync::atomic::Ordering::Acquire),
            "full-resolution in-flight neighbor prefetch should continue racing"
        );
        assert!(
            collage_cancelled.load(std::sync::atomic::Ordering::Acquire),
            "collage prefetch must be cancelled before foreground selection"
        );
        let _ = schedule.poll();

        // Explicit refresh cancels even a full-resolution in-flight neighbor.
        let refresh_cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let rc = Arc::clone(&refresh_cancelled);
        let q3 = Arc::clone(&queued);
        assert!(schedule.submit(
            neighbor.clone(),
            || {},
            move |task| {
                q3.lock().unwrap().push(task);
                true
            },
            false,
            move |_, cancel| {
                rc.store(
                    cancel.load(std::sync::atomic::Ordering::Acquire) != 0,
                    std::sync::atomic::Ordering::Release,
                );
                Ok(None)
            },
        ));
        schedule.prepare_for_foreground_load(&neighbor, true);
        queued.lock().unwrap().pop().unwrap()();
        assert!(refresh_cancelled.load(std::sync::atomic::Ordering::Acquire));
    }

    #[test]
    fn budget_deferred_neighbors_do_not_loop_and_clear_on_selection_change() {
        assert_eq!(
            super::prefetch_non_retained_disposition(false, 96, 256),
            super::PrefetchNonRetainedDisposition::DeferForSelection
        );
        assert_eq!(
            super::prefetch_non_retained_disposition(false, 257, 256),
            super::PrefetchNonRetainedDisposition::Terminal
        );
        assert_eq!(
            super::prefetch_non_retained_disposition(true, 96, 256),
            super::PrefetchNonRetainedDisposition::Terminal
        );

        let a = PathBuf::from("a.jpg");
        let b = PathBuf::from("b.jpg");
        let c = PathBuf::from("c.jpg");
        let d = PathBuf::from("d.jpg");
        let window = vec![b.clone(), c.clone(), d.clone()];

        // Three 96-byte frames in a 256-byte cache: `b` and `c` fit; `d` loses priority.
        let make_frame = || DecodedImage {
            rgba: vec![0_u8; 96],
            width: 24,
            height: 1,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: crate::color::WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        let mut cache = PrefetchCache::with_limits(5, 256);
        assert!(cache.insert_ranked(b.clone(), make_frame(), &window));
        assert!(cache.insert_ranked(c.clone(), make_frame(), &window));
        assert!(!cache.insert_ranked(d.clone(), make_frame(), &window));

        let mut schedule = PrefetchSchedule::default();
        schedule.sync_selection(Some(&a));
        assert!(schedule.is_eligible(&d));
        schedule.defer_for_current_selection(&d);
        assert!(!schedule.is_eligible(&d));

        // Staying on the same selection keeps `d` deferred so kick_prefetch cannot loop.
        schedule.sync_selection(Some(&a));
        assert!(!schedule.is_eligible(&d));

        // Stepping to `b` clears selection-scoped deferrals so `d` is eligible again.
        schedule.sync_selection(Some(&b));
        assert!(schedule.is_eligible(&d));

        // Removing folder entries also clears deferrals without stepping selection.
        schedule.defer_for_current_selection(&d);
        assert!(!schedule.is_eligible(&d));
        schedule.clear_budget_deferrals();
        assert!(schedule.is_eligible(&d));
    }
}
