//! The application: a message loop of our own on winit's event loop. For Phase 0
//! it opens a window, sets up the GPU renderer, and clears each frame to the
//! theme background. The Elm-style shape (one state, messages, update, render)
//! is borrowed without depending on a UI framework.
#![allow(unsafe_code)]

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::crop::{
    CropRatio, adjust_crop_rect, crop_drag_rect, crop_handle_from_uv, crop_keyboard_delta,
    crop_ratio_for_source, default_crop_rect, fit_crop_rect_to_ratio, reduced_crop_ratio,
    resize_crop_rect_from_pointer,
};
use crate::performance::{
    PERFORMANCE_IDLE_OBSERVATION, PERFORMANCE_PROBE_TIMEOUT, PerformanceProbe,
    schedule_performance_wake,
};
use crate::ratings::{
    RatingAssignment, RatingFilter, RatingObservation, RatingState, RatingWriteCapability,
    RatingWriteError,
};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::window::{Window, WindowAttributes, WindowId};

use crate::crop_state::{
    CropRecoveryIdentity, crop_disconnect_message, crop_failure_message,
    crop_preview_disconnect_message, crop_recovery_blocker, crop_recovery_matches,
    crop_source_blocker, preview_retry_blocker,
};
use crate::curate::{GuardedActionError, TrashRestoreDisposition, TrashedFile};
use crate::curation_state::{
    CurationCloseDisposition, CurationKind, CurationRecovery, CurationTerminalState,
    GuardedSourceAction, RestoreOutcomeCounts, TrashAdmission, TrashDrain, TrashFrameTiming,
    TrashQueueProgress, TrashTiming, curation_close_disposition, curation_recovery_message,
    curation_status, guarded_source_action_failure_message, permanent_delete_action,
    permanent_delete_confirmed, permanent_delete_description, permanent_delete_success_message,
    queued_trash_abandoned_message, queued_trash_spawn_failure, removal_unready_message,
    restore_result_message, rollback_trash_queue, single_trash_result_message, submit_next_trash,
    trash_admission,
};
use crate::current_work::{
    ActiveModeAllowance, BlockedAction, BrowseTarget, CurrentWork, blocked_action_message,
    browse_work_blocker, crop_work, curation_action_preflight, curation_work, current_work_blocker,
    image_preparation_work, open_source_work_blocker, spot_heal_source_blocker, spot_heal_work,
    trash_submission_work_blocker,
};
use crate::decode::{DecodedImage, LoadedImage};
use crate::edit_state::{
    CanvasTool, EditAction, canvas_tool, edit_transaction_failure_message, within_click_distance,
};
use crate::entry_state::{
    CatalogSpelling, FolderScanDisposition, FolderScanSuccess, MissingSelectionNotice, PathEntry,
    catalog_path_set_contains, catalog_spelling, committed_scan_entry_is_admissible,
    folder_scan_blocks_interaction, folder_scan_disposition, folder_scan_failure_class,
    folder_scan_user_message, missing_selection_notice, missing_selection_notice_text, path_entry,
    removal_names_path, selected_file_index_by, selected_scan_is_current,
    sibling_scan_still_applies, unmatched_sibling_scan_adopts_catalog,
};
use crate::error::Error;
use crate::gpu::{FrameResult, ImagePreview, Renderer};
use crate::job::{JobPoll, OneShotJob};
#[cfg(test)]
use crate::keyboard_route::route_consumed_keyboard_key;
use crate::keyboard_route::{
    DeletionShortcut, EscapeAction, EscapeContext, compare_key_reaches_app,
    compare_tab_switches_pane, deletion_shortcut, escape_action, escape_press_reaches_app,
    is_fullscreen_toggle_key, is_loupe_trigger_key, is_space_key, is_trash_shortcut_key,
    loupe_release_must_unwind, mosaic_key_reaches_app, rating_assignment_for_key,
    rating_keys_apply, repeated_viewer_action_allowed, route_consumed_keyboard_key_with_modifiers,
    single_key_shortcut_allowed, space_press_starts_hold, space_release_must_unwind,
    space_tap_fits, widget_popup_owns_event,
};
use crate::locale::{Language, Localized, tr};
use crate::playlist::{
    FilterSelection, Playlist, PlaylistReconcile, ScanPurpose, filter_selection_changes_source,
};
use crate::prefetch::{
    self, PrefetchCache, PrefetchDestination, exclude_blocked_neighbors, neighbor_decode_may_start,
    path_free_texture_id, prefetch_destination,
};
use crate::presentation::{
    ImageReuseEligibility, NavigationImagePlan, PresentationKind, PresentedFrameTransition,
    decode_failure_toast, deferred_preview_failure_needs_unshowable_notice,
    durable_presentation_error, explain_open_failure, external_edit_pending_after_frame_transition,
    failure_notice, image_open_in_progress, keep_folder_notice_over_open_failure,
    navigation_image_plan, preview_job_matches,
};
use crate::rating_state::{
    PresentedRatingTransition, RatingCloseDisposition, RatingDiscoveryTransition,
    RatingRecoveryTransition, RatingWriteTerminal, SettledWriteView, auxiliary_disconnect_message,
    next_index_after_accepted_rating, next_presented_rating, next_rating_recovery_state,
    rating_after_auxiliary_disconnect, rating_close_disposition, rating_discovery_transition,
    rating_key_refusal, rating_key_refusal_message, rating_recovery_after_presentation,
    rating_recovery_blocker, rating_write_failure_message, rating_write_target_is_current,
    reconcile_rating_write, settled_write_view, show_settled_rating_outcome,
};
use crate::save_state::{
    CloseDisposition, SaveCloseDisposition, SaveStartBlocker, SaveTerminalState, WindowLossResult,
    close_disposition, folder_scan_blocks_save, save_close_disposition, save_start_blocker,
    save_start_blocker_message, suggested_save_path,
};
use crate::session::{
    ForegroundLoadFailure, ForegroundLoadFailureDisposition, ForegroundRetryPlan,
    classify_foreground_none_outcome, foreground_retry_plan, resolve_foreground_load_failure,
};
use crate::theme::{
    ImageBackground, Preference, PreferenceRecovery, appearance_save_failure_message,
};
use crate::thumbs::{self, ThumbnailCompletion};
use crate::ui::FilmstripItem;
use crate::ui::{ToastAnnouncement, ToastView};
use crate::work_currency::{loaded_work_is_current, presented_work_is_current};

/// Start viewr: create the event loop and run the application to completion.
///
/// # Errors
/// Returns [`Error`] if the event loop cannot be created or fails while running.
pub fn run() -> Result<(), Error> {
    run_with_image(std::env::args_os().nth(1).map(PathBuf::from))
}

/// Start the GUI with an optional initial image path (from the CLI).
///
/// # Errors
/// Returns [`Error`] if the event loop cannot be created or fails while running.
pub fn run_with_image(image_path: Option<PathBuf>) -> Result<(), Error> {
    run_internal(image_path, None, None).map(|_| ())
}

/// Run an explicit local-only GUI performance probe and return its measurements.
///
/// The probe opens `image_path`, samples a bounded set of folder positions, then
/// exits automatically. Normal viewer launches never collect these measurements.
///
/// # Errors
/// Returns [`Error`] if the event loop, renderer, image load, or memory sampling
/// prevents the probe from producing a complete report.
pub fn run_performance_probe(
    image_path: PathBuf,
    application_started: Instant,
) -> Result<crate::performance::PerformanceReport, Error> {
    run_internal(
        Some(image_path),
        Some(PerformanceProbe::new(application_started)),
        None,
    )?
    .0
    .ok_or_else(|| Error::Platform("performance probe ended without a report".into()))
}

/// Run an explicit local-only busy-thumbnail navigation qualification probe.
///
/// Used only by standalone local qualification runs; normal viewer launches
/// never instantiate this probe or attach thumbnail hold hooks.
///
/// # Errors
/// Returns [`Error`] if the event loop, renderer, or qualification scenario
/// fails before producing a complete report.
pub fn run_busy_latency_probe(
    mut config: crate::busy_latency::BusyLatencyConfig,
) -> Result<crate::busy_latency::BusyLatencyReport, Error> {
    let canonicalize = |path: PathBuf| crate::fs::canonical_file_path(&path).unwrap_or(path);
    config.initial_path = canonicalize(config.initial_path);
    config.path_ids = config
        .path_ids
        .into_iter()
        .map(|(path, id)| (canonicalize(path), id))
        .collect();
    if let Some((path, id)) = config.folder_switch_target.take() {
        config.folder_switch_target = Some((canonicalize(path), id));
    }
    let initial_path = config.initial_path.clone();
    let probe = crate::busy_latency::BusyLatencyProbe::new(config, Instant::now());
    run_internal(Some(initial_path), None, Some(probe))?
        .1
        .ok_or_else(|| Error::Platform("busy latency probe ended without a report".into()))
}

#[allow(
    clippy::too_many_lines,
    reason = "startup assembles the complete explicit application state in one place"
)]
fn run_internal(
    image_path: Option<PathBuf>,
    performance_probe: Option<PerformanceProbe>,
    busy_latency_probe: Option<crate::busy_latency::BusyLatencyProbe>,
) -> Result<
    (
        Option<crate::performance::PerformanceReport>,
        Option<crate::busy_latency::BusyLatencyReport>,
    ),
    Error,
> {
    // A desktop viewer that cannot reach a window says so before starting the
    // event loop, instead of aborting inside the dynamic loader.
    crate::startup::preflight().map_err(Error::Launch)?;
    let event_loop = build_event_loop()?;
    // A viewer is idle most of the time; wait for events rather than spin.
    event_loop.set_control_flow(ControlFlow::Wait);
    let event_proxy = event_loop.create_proxy();
    if let Some(deadline) = performance_probe.as_ref().map(|probe| probe.deadline) {
        schedule_performance_wake(event_proxy.clone(), "viewr-performance-deadline", deadline)
            .map_err(Error::Platform)?;
    }
    if let Some(deadline) = busy_latency_probe.as_ref().map(|probe| probe.deadline) {
        schedule_performance_wake(event_proxy.clone(), "viewr-busy-probe-deadline", deadline)
            .map_err(Error::Platform)?;
    }
    #[cfg(target_os = "macos")]
    crate::macos::install_open_file_handler(event_proxy.clone())
        .map_err(|message| Error::Platform(message.to_owned()))?;
    let image_path = image_path.map(|path| crate::fs::canonical_file_path(&path).unwrap_or(path));
    let show_filmstrip_on_start = performance_probe.is_some()
        || busy_latency_probe
            .as_ref()
            .is_some_and(|probe| probe.config.mode.filmstrip_open());
    let mut thumbnail_schedule = thumbs::ThumbnailSchedule::default();
    if let Some(probe) = busy_latency_probe.as_ref() {
        crate::decode::reset_peak_active_file_decodes();
        if probe.config.mode.uses_rendezvous() {
            let rv = Arc::clone(&probe.rendezvous);
            thumbnail_schedule.set_background_decode_hook(Some(Arc::new(move || rv.enter())));
        }
    }
    let appearance = crate::theme::load_preference();
    let appearance_recovery = appearance.recovery();
    if let Some(recovery) = appearance_recovery {
        log::warn!(
            "appearance preference fallback: {}",
            recovery.diagnostic_name()
        );
    }
    let folder_sort = crate::folder_sort_preference::load();
    let folder_sort_recovery = folder_sort.recovery();
    if let Some(recovery) = folder_sort_recovery {
        log::warn!(
            "folder sort preference fallback: {}",
            recovery.diagnostic_name()
        );
    }
    let language = crate::locale::load();
    let language_recovery = language.recovery();
    if let Some(recovery) = language_recovery {
        log::warn!(
            "language preference fallback: {}",
            recovery.diagnostic_name()
        );
    }
    let mut app = App {
        session: crate::session::Session {
            selected_path: image_path,
            ..Default::default()
        },
        renderer: None,
        display_monitor: None,
        display_hints: initial_display_hints(),
        display_profile_usable: false,
        playlist: None,
        playlist_scope: None,
        folder_sort: folder_sort.sort(),
        language_preference: language.preference(),
        language: language.preference().resolve(),
        folder_scan_job: None,
        folder_membership_dirty: false,
        rating_scan_worker: None,
        rating_generation: 0,
        rating_write_disclosed: false,
        pending_rating_write: None,
        rating_write_worker: None,
        close_after_rating_write: false,
        rating_recovery_unsettled: false,
        current_rating_capability: RatingWriteCapability::UnsafeSource,
        system_accessibility: crate::system_accessibility::SystemAccessibility::default(),
        accessibility_query: None,
        accessibility_refresh_pending: false,
        presented_rating: RatingState::Loading,
        transform: Transform::default(),
        custom_crop_ratio: (3, 5),
        heal: HealTool::default(),
        tools_before_heal: None,
        is_fullscreen: false,
        cap_fit_at_actual_size: false,
        advance_after_rating: false,
        pair_raw_jpeg: false,
        mosaic: MosaicView::default(),
        compare: CompareView::default(),
        last_trashed: Vec::new(),
        last_trashed_scope: None,
        current_image: None,
        current_preview: None,
        current_source: None,
        current_image_reuse: ImageReuseEligibility::Ineligible,
        animation: None,
        pages: None,
        image_details: None,
        opened_decode_proof: None,
        auxiliary_job: None,
        open_with_job: None,
        #[cfg(target_os = "linux")]
        open_with_dialog_job: None,
        coherence_watch: None,
        unsaved_crop: false,
        pending_gone_notice: false,
        last_coherence_action: None,
        pending_save: None,
        save_job: None,
        copy_job: None,
        close_after_save: false,
        save_recovery_unsettled: false,
        crop_job: None,
        crop_recovery_unsettled: false,
        preview_job: None,
        preview_recovery_unsettled: false,
        preview_load_retry_blocked: false,
        curation_worker: None,
        pending_trash: VecDeque::new(),
        trash_timing: None,
        trash_frame: None,
        close_after_curation: false,
        curation_recovery: CurationRecovery::default(),
        show_image_info: false,
        show_tools_panel: false,
        tools_panel_open: true,
        tools_panel_side: crate::chrome::DockSide::Left,
        show_filmstrip_panel: show_filmstrip_on_start,
        filmstrip_panel_open: true,
        image_info_side: crate::chrome::DockSide::Right,
        // Privacy default: Save As strips EXIF/GPS unless the user opts in.
        retain_exif: false,
        bg_override: ImageBackground::default(),
        presented_has_transparency: false,
        presented_reduced_from: None,
        theme_preference: appearance.preference(),
        preference_recovery_notice: startup_preference_recovery_notice(
            appearance_recovery,
            folder_sort_recovery,
            language_recovery,
        ),
        show_about: false,
        show_keyboard_shortcuts: false,
        show_update: false,
        show_preferences: false,
        show_file_associations: false,
        print_dialog: None,
        resize_dialog: None,
        resize_job: None,
        crop_guide: crate::guides::CompositionGuide::RuleOfThirds,
        view_guide: crate::guides::CompositionGuide::Off,
        guide_orientation: crate::guides::GuideOrientation::default(),
        inspect: crate::inspect::InspectState::default(),
        loupe: crate::inspect::LoupeState::default(),
        presented_histogram: OnceCell::new(),
        next_dialog_id: 1,
        print_slot_generation: Arc::new(std::sync::atomic::AtomicU64::new(1)),
        print_export_job: None,
        print_slot_job: None,
        close_after_print_export: false,
        open_path_text: String::new(),
        open_path_error: None,
        save_path_text: String::new(),
        save_path_edited_for: None,
        save_path_error: None,
        external_edit_pending: false,
        source_gone: false,
        is_clipboard_image: false,
        modifiers: ModifiersState::default(),
        toast: StatusToast::default(),
        dng_recovery_generation: None,
        egui_repaint_at: None,
        cursor_pos: (0.0, 0.0),
        last_click: None,
        space_held: false,
        space_dragged: false,
        mouse_left_down: false,
        mouse_right_down: false,
        right_click_start: None,
        context_menu_pos: None,
        thumbnail_schedule,
        thumb_textures: HashMap::new(),
        prefetch: PrefetchCache::with_limits(
            prefetch::DEFAULT_CAPACITY,
            prefetch::DEFAULT_MAX_BYTES,
        ),
        prefetch_sources: HashMap::new(),
        prefetch_meta: HashMap::new(),
        prefetch_schedule: prefetch::PrefetchSchedule::default(),
        navigation_velocity: prefetch::NavigationVelocity::default(),
        event_proxy,
        performance_probe,
        busy_latency_probe,
        startup_failure: None,
        window_loss_result: WindowLossResult::Clean,
    };
    if let Some(path) = app.session.selected_path.clone() {
        app.open_path_request(path);
    }
    event_loop.run_app(&mut app)?;
    if let Some(failure) = app.startup_failure.take() {
        return Err(failure);
    }
    if app.window_loss_result == WindowLossResult::FileWorkFailed {
        return Err(Error::Shutdown);
    }
    let perf_report = if let Some(probe) = app.performance_probe {
        Some(
            probe
                .outcome
                .unwrap_or_else(|| Err("performance probe exited before completion".into()))
                .map_err(Error::Platform)?,
        )
    } else {
        None
    };
    let busy_report = if let Some(probe) = app.busy_latency_probe {
        probe.rendezvous.release();
        Some(
            probe
                .outcome
                .unwrap_or_else(|| Err("busy latency probe exited before completion".into()))
                .map_err(Error::Platform)?,
        )
    } else {
        None
    };
    Ok((perf_report, busy_report))
}

/// Create the event loop, pinned to the backend viewr resolved for this host.
///
/// Pinning matters when `WAYLAND_DISPLAY` survives from an earlier session:
/// winit would bind Wayland and fail, while the X server named by `DISPLAY` is
/// running. A failure is reported as one packaged sentence with no path from
/// the machine that built viewr.
fn build_event_loop() -> Result<EventLoop<UserEvent>, Error> {
    let mut builder = EventLoop::<UserEvent>::with_user_event();
    #[cfg(target_os = "linux")]
    {
        use winit::platform::wayland::EventLoopBuilderExtWayland as _;
        use winit::platform::x11::EventLoopBuilderExtX11 as _;

        match crate::startup::preferred_backend() {
            Some(crate::startup::DisplaySession::X11) => {
                builder.with_x11();
            }
            Some(crate::startup::DisplaySession::Wayland) => {
                builder.with_wayland();
            }
            _ => {}
        }
    }
    builder.build().map_err(|error| {
        Error::Launch(crate::startup::host_event_loop_failure_message(
            &error.to_string(),
        ))
    })
}

/// Host color-management facts that do not change after the window backend is chosen.
fn initial_display_hints() -> crate::display_state::DisplayHints {
    crate::display_state::DisplayHints {
        os: crate::display_state::current_os(),
        advanced_color: None,
        session: host_display_session(),
    }
}

fn host_display_session() -> crate::display_state::DisplaySession {
    #[cfg(target_os = "linux")]
    {
        let support = crate::startup::resolve_window_support();
        let backend = match support.session {
            crate::startup::DisplaySession::Wayland => {
                crate::display_state::LinuxWindowBackend::Wayland
            }
            crate::startup::DisplaySession::X11 => crate::display_state::LinuxWindowBackend::X11,
            crate::startup::DisplaySession::None => crate::display_state::LinuxWindowBackend::None,
        };
        let wayland_reachable = match support.session {
            crate::startup::DisplaySession::Wayland => true,
            crate::startup::DisplaySession::X11 => {
                !support.compositor_unreachable
                    && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
            }
            crate::startup::DisplaySession::None => false,
        };
        crate::display_state::linux_session(backend, wayland_reachable)
    }
    #[cfg(not(target_os = "linux"))]
    {
        crate::display_state::DisplaySession::Native
    }
}

/// Application-level events delivered from native platform integrations.
pub(crate) enum UserEvent {
    /// Background work completed and the event loop should poll its channels.
    Wake,
    /// A software OpenGL upload found the owned X11 window already destroyed.
    #[cfg(target_os = "linux")]
    NativeDrawableLost,
    /// An operating-system assistive technology requested the accessibility
    /// tree or invoked an accessible control.
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    AccessKit(accesskit_winit::Event),
    /// Finder or Launch Services requested that viewr open this file.
    #[cfg_attr(
        not(target_os = "macos"),
        allow(
            dead_code,
            reason = "constructed only by the macOS Launch Services bridge"
        )
    )]
    OpenFile(PathBuf),
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
impl From<accesskit_winit::Event> for UserEvent {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::AccessKit(event)
    }
}

struct FolderScanContext {
    purpose: Option<ScanPurpose>,
    cancel: Arc<AtomicBool>,
}

enum MissingSelectionRemoval {
    Advance(PathBuf),
    ScanFolder,
    FilterEmpty,
}

impl Drop for FolderScanContext {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

struct RatingScanWorker {
    generation: u64,
    cancel: Arc<AtomicBool>,
    result_rx: Receiver<RatingScanCompletion>,
}

struct RatingScanCompletion {
    ratings: Vec<(PathBuf, RatingState)>,
    worker_duration: Duration,
    stages: Option<crate::ratings::RatingScanStages>,
}

struct PendingRatingWrite {
    path: PathBuf,
    assignment: RatingAssignment,
}

fn cancel_pending_rating_for_source_change(
    pending_rating_write: &mut Option<PendingRatingWrite>,
) -> bool {
    pending_rating_write.take().is_some()
}

struct RatingWriteWorker {
    path: PathBuf,
    assignment: RatingAssignment,
    result_rx: Receiver<Result<crate::ratings::VerifiedRatingWrite, RatingWriteError>>,
    join: JoinHandle<()>,
}

/// Exact identity of one installed playlist. Restores may rejoin only this view.
#[derive(Debug)]
struct PlaylistScope;

#[derive(Default)]
struct MosaicView {
    page: Option<crate::mosaic::MosaicPage>,
    page_paths: Vec<PathBuf>,
    uploaded_paths: Vec<Option<PathBuf>>,
    unavailable_paths: HashSet<PathBuf>,
    memory_limited: bool,
    display_limited: bool,
}

impl MosaicView {
    fn is_active(&self) -> bool {
        self.page.is_some()
    }
}

type ComparePreviewJob =
    OneShotJob<(PathBuf, Arc<AtomicBool>), Result<Option<crate::gpu_image::ImagePreview>, String>>;

struct WakeOnDrop(EventLoopProxy<UserEvent>);

impl Drop for WakeOnDrop {
    fn drop(&mut self) {
        let _ = self.0.send_event(UserEvent::Wake);
    }
}

#[derive(Default)]
struct CompareView {
    pair: Option<crate::compare::ComparePair>,
    pane_paths: [Option<PathBuf>; 2],
    camera: crate::compare::CompareCamera,
    uploaded_paths: [Option<PathBuf>; 2],
    pane_observations: [Option<(PathBuf, crate::ratings::RatingObservation)>; 2],
    observe_jobs: [Option<OneShotJob<PathBuf, crate::ratings::RatingObservation>>; 2],
    preview_jobs: [Option<ComparePreviewJob>; 2],
    prepared_previews: [Option<(PathBuf, crate::gpu_image::ImagePreview)>; 2],
    pending_rating: Option<(PathBuf, RatingAssignment)>,
    coherence_job: Option<OneShotJob<(), Vec<PathBuf>>>,
    unavailable_paths: HashSet<PathBuf>,
    memory_limited: bool,
    display_limited: bool,
    dragging_side: Option<crate::compare::CompareSide>,
}

impl CompareView {
    fn cancel_preview_jobs(&mut self) {
        for slot in &mut self.preview_jobs {
            if let Some(job) = slot.take() {
                job.context().1.store(true, Ordering::Release);
            }
        }
    }

    fn clear_slot_preview(&mut self, slot: usize) {
        if let Some(job) = self.preview_jobs[slot].take() {
            job.context().1.store(true, Ordering::Release);
        }
        self.prepared_previews[slot] = None;
    }

    fn take_prepared_preview(&mut self, path: &Path) -> Option<crate::gpu_image::ImagePreview> {
        for entry in &mut self.prepared_previews {
            if entry
                .as_ref()
                .is_some_and(|(candidate, _)| candidate.as_path() == path)
            {
                return entry.take().map(|(_, preview)| preview);
            }
        }
        None
    }

    fn is_active(&self) -> bool {
        self.pair.is_some()
    }

    fn slot_for_path(&self, path: &Path) -> Option<usize> {
        self.pane_paths
            .iter()
            .position(|candidate| candidate.as_deref() == Some(path))
    }

    fn focused_uploaded_path(&self) -> Option<&Path> {
        let pair = self.pair.as_ref()?;
        self.uploaded_paths[pair.focused.slot()].as_deref()
    }

    fn cached_observation(&self, path: &Path) -> Option<crate::ratings::RatingObservation> {
        self.pane_observations.iter().find_map(|entry| {
            entry
                .as_ref()
                .filter(|(candidate, _)| candidate.as_path() == path)
                .map(|(_, observation)| *observation)
        })
    }

    fn set_cached_observation(
        &mut self,
        path: &Path,
        observation: crate::ratings::RatingObservation,
    ) {
        for slot in 0..2 {
            if self.pane_paths[slot].as_deref() == Some(path) {
                self.pane_observations[slot] = Some((path.to_path_buf(), observation));
            }
        }
    }

    fn clear_cached_observation(&mut self, path: &Path) {
        for slot in &mut self.pane_observations {
            if slot
                .as_ref()
                .is_some_and(|(candidate, _)| candidate.as_path() == path)
            {
                *slot = None;
            }
        }
    }
}

struct CropJobContext {
    recovery: CropRecovery,
    cancel: Arc<AtomicBool>,
}

enum CropJobResult {
    Completed(DecodedImage),
    Failed(String),
    Cancelled,
}

struct PreviewJobContext {
    path: PathBuf,
    generation: u64,
    kind: PresentationKind,
    source: Option<Arc<crate::fs::ImageSource>>,
    crop_recovery: Option<CropRecovery>,
    known_has_transparency: Option<bool>,
    reduced_from: Option<(u32, u32)>,
}

enum PreviewJobResult {
    Prepared(Arc<DecodedImage>, ImagePreview),
    Failed(String),
    Cancelled,
}

#[derive(Clone)]
struct RemovalContext {
    path: PathBuf,
    playlist_index: usize,
    scope: Option<Arc<PlaylistScope>>,
    rating: RatingState,
    provenance: Option<crate::fs::ScanProvenance>,
}

struct RestoreContext {
    submitted: usize,
    scope: Option<Arc<PlaylistScope>>,
}

enum CurationContext {
    Trash(RemovalContext),
    PermanentDelete(RemovalContext),
    Restore(RestoreContext),
}

impl CurationContext {
    const fn kind(&self) -> CurationKind {
        match self {
            Self::Trash(_) => CurationKind::Trash,
            Self::PermanentDelete(_) => CurationKind::PermanentDelete,
            Self::Restore(_) => CurationKind::Restore,
        }
    }

    const fn submitted(&self) -> usize {
        match self {
            Self::Trash(_) | Self::PermanentDelete(_) => 1,
            Self::Restore(context) => context.submitted,
        }
    }

    fn removal_path(&self) -> Option<&Path> {
        match self {
            Self::Trash(context) | Self::PermanentDelete(context) => Some(&context.path),
            Self::Restore(_) => None,
        }
    }

    fn removal_context(&self) -> Option<&RemovalContext> {
        match self {
            Self::Trash(context) | Self::PermanentDelete(context) => Some(context),
            Self::Restore(_) => None,
        }
    }
}

struct RestoredEntryEvidence {
    path: PathBuf,
    rating: RatingState,
    provenance: Option<crate::fs::ScanProvenance>,
}

enum CurationCompletion {
    Trash {
        result: Result<crate::curate::TrashReceipt, GuardedActionError>,
    },
    PermanentDelete {
        result: Result<(), GuardedActionError>,
    },
    Restore {
        outcome: crate::curate::TrashRestoreOutcome,
        evidence: Vec<RestoredEntryEvidence>,
        elapsed: Duration,
    },
}

struct CurationWorker {
    context: CurationContext,
    result_rx: Receiver<CurationCompletion>,
    join: Option<JoinHandle<()>>,
}

impl CurationWorker {
    fn status(&self, language: Language, closing: bool, pending_trash: usize) -> String {
        let submitted = if matches!(self.context, CurationContext::Trash(_)) {
            self.context.submitted().saturating_add(pending_trash)
        } else {
            self.context.submitted()
        };
        curation_status(language, self.context.kind(), submitted, closing)
    }
}

struct PendingTrash {
    queued_at: Option<Instant>,
    context: RemovalContext,
    source: Arc<crate::fs::ImageSource>,
}

struct AuxiliaryLoadContext {
    path: PathBuf,
    generation: u64,
}

#[cfg(target_os = "linux")]
type OpenWithCheckOutput = Result<std::fs::File, crate::fs::ImageSourceMatch>;
#[cfg(not(target_os = "linux"))]
type OpenWithCheckOutput = crate::fs::ImageSourceMatch;

struct OpenWithContext {
    path: PathBuf,
    generation: u64,
    cancel: Arc<AtomicBool>,
}

struct CoherenceWatch {
    path: PathBuf,
    cancel: Arc<AtomicBool>,
    latest: Arc<Mutex<Option<crate::file_coherence::CoherenceObservation>>>,
}

enum AuxiliarySequence {
    None,
    Animation(crate::animated::DecodedAnimation),
    Pages(crate::pages::DecodedPages),
}

type AuxiliaryLoadResult = (
    Result<AuxiliarySequence, String>,
    crate::image_info::ImageDetails,
    RatingObservation,
);

type SaveResult = Result<crate::edit::MetadataDisposition, String>;

struct SaveRequest {
    source_path: PathBuf,
    source_image: Arc<DecodedImage>,
    source: Option<Arc<crate::fs::ImageSource>>,
    pixel_transform: crate::edit::PixelTransform,
}

struct PendingSave {
    source_path: Option<PathBuf>,
    source_image: Arc<DecodedImage>,
    source: Option<Arc<crate::fs::ImageSource>>,
    destination: crate::edit::SaveDestination,
    pixel_transform: crate::edit::PixelTransform,
    options: crate::edit::SaveOptions,
}

fn cancel_pending_save_for_source_change(pending_save: &mut Option<PendingSave>) -> bool {
    pending_save.take().is_some()
}

struct CropRecovery {
    source_path: PathBuf,
    source_generation: u64,
    source_image: Arc<DecodedImage>,
    transform: Transform,
    animation: Option<crate::animated::AnimationPlayback>,
    pages: Option<crate::pages::PageCursor>,
    auxiliary_job: Option<OneShotJob<AuxiliaryLoadContext, AuxiliaryLoadResult>>,
}

struct RestoredCropEditState {
    transform: Transform,
    animation: Option<crate::animated::AnimationPlayback>,
    pages: Option<crate::pages::PageCursor>,
    auxiliary_job: Option<OneShotJob<AuxiliaryLoadContext, AuxiliaryLoadResult>>,
}

impl CropRecovery {
    fn into_restored_edit_state(self) -> RestoredCropEditState {
        let Self {
            mut transform,
            animation,
            pages,
            auxiliary_job,
            ..
        } = self;
        transform.crop_start = None;
        RestoredCropEditState {
            transform,
            animation,
            pages,
            auxiliary_job,
        }
    }
}

enum WorkerPoll<T> {
    Pending,
    Ready(T),
    Disconnected,
}

fn read_system_accessibility() -> crate::system_accessibility::SystemAccessibility {
    crate::system_accessibility::SystemAccessibility::from_reading(
        crate::display_probe::read_system_accessibility(),
    )
}

fn poll_worker<T>(receiver: &Receiver<T>) -> WorkerPoll<T> {
    match receiver.try_recv() {
        Ok(result) => WorkerPoll::Ready(result),
        Err(mpsc::TryRecvError::Empty) => WorkerPoll::Pending,
        Err(mpsc::TryRecvError::Disconnected) => WorkerPoll::Disconnected,
    }
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // independent mode flags for view/crop tools
struct Transform {
    zoom: f32,
    offset_x: f32,
    offset_y: f32,
    rotation_steps: i32,
    flip_h: bool,
    flip_v: bool,
    is_panning: bool,
    last_cursor: Option<(f64, f64)>,
    crop_rect: Option<[f32; 4]>,
    is_cropping: bool,
    crop_ratio: CropRatio,
    crop_straighten_degrees: f32,
    crop_start: Option<(f32, f32)>,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            offset_x: 0.0,
            offset_y: 0.0,
            rotation_steps: 0,
            flip_h: false,
            flip_v: false,
            is_panning: false,
            last_cursor: None,
            crop_rect: None,
            is_cropping: false,
            crop_ratio: CropRatio::Free,
            crop_straighten_degrees: 0.0,
            crop_start: None,
        }
    }
}

const EDIT_HISTORY_BYTES: usize = 64 * 1024 * 1024;
const DEFAULT_HEAL_BRUSH_RADIUS: u32 = 18;

struct HealTool {
    active: bool,
    brush_radius: u32,
    feather_percent: u8,
    stroke: Vec<crate::heal::StrokePoint>,
    painting: bool,
    worker: Option<HealWorker>,
    refresh: Option<HealRefresh>,
    history: crate::heal::PatchHistory,
}

struct HealWorker {
    result_rx: Receiver<HealWorkerOutput>,
    cancel: Arc<AtomicBool>,
    apply_result: bool,
    replacing_latest: bool,
}

struct HealWorkerOutput {
    result: Result<crate::heal::SpotHealResult, String>,
    job: Option<crate::heal::SpotHealJob>,
}

struct HealRefresh {
    job: crate::heal::SpotHealJob,
    candidate_index: usize,
    candidate_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HealStrokeUpdate {
    Added,
    Unchanged,
    LeftImage,
    TooManyPoints,
}

fn log_guarded_action_failure(action: GuardedSourceAction, error: &GuardedActionError) {
    let action = match action {
        GuardedSourceAction::Trash => "trash",
        GuardedSourceAction::PermanentDelete => "permanent_delete",
    };
    if matches!(
        error,
        GuardedActionError::OperationFailed(_) | GuardedActionError::Trash(_)
    ) {
        log::error!(
            "source-bound file action failed: action={action}, category={}",
            error.category()
        );
    } else {
        log::warn!(
            "source-bound file action rejected: action={action}, category={}",
            error.category()
        );
    }
}

fn spawn_curation_thread<T: Send + 'static>(
    name: &'static str,
    work: impl FnOnce() -> T + Send + 'static,
    wake: impl FnOnce() + Send + 'static,
) -> Result<(Receiver<T>, JoinHandle<()>), ()> {
    let (sender, receiver) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            match outcome {
                Ok(result) => {
                    let _ = sender.send(result);
                    drop(sender);
                    wake();
                }
                Err(payload) => {
                    drop(sender);
                    wake();
                    std::panic::resume_unwind(payload);
                }
            }
        })
        .map(|join| (receiver, join))
        .map_err(|_| ())
}

fn commit_presented_heal<E>(
    image: &mut DecodedImage,
    history: &mut crate::heal::PatchHistory,
    refresh: &mut Option<HealRefresh>,
    result: &crate::heal::SpotHealResult,
    job: Option<crate::heal::SpotHealJob>,
    replacing_latest: bool,
    present: impl FnOnce(&DecodedImage, &crate::heal::ImagePatch) -> Result<(), E>,
) -> Result<(), crate::heal::PatchPresentationError<E>> {
    let inverse = crate::heal::apply_presented_patch(image, &result.patch, present)?;
    if !replacing_latest {
        history.record(inverse);
    }
    *refresh = job.and_then(|job| {
        (result.candidate_count > 1).then_some(HealRefresh {
            job,
            candidate_index: result.candidate_index,
            candidate_count: result.candidate_count,
        })
    });
    Ok(())
}

fn heal_success_message(
    language: Language,
    replacing_latest: bool,
    candidate_index: usize,
    candidate_count: usize,
) -> Localized {
    if replacing_latest {
        language.fill(
            tr!("Heal source {index} of {count}"),
            &[
                ("index", &(candidate_index + 1).to_string()),
                ("count", &candidate_count.to_string()),
            ],
        )
    } else {
        language.localize(tr!(
            "Spot healed in memory. Use Save As to keep it; Undo is available."
        ))
    }
}

fn startup_preference_recovery_notice(
    appearance: Option<PreferenceRecovery>,
    folder_sort: Option<crate::folder_sort_preference::Recovery>,
    language: Option<crate::locale::Recovery>,
) -> Option<&'static str> {
    match (appearance, folder_sort, language) {
        (None, None, None) => None,
        (Some(recovery), None, None) => Some(recovery.notice()),
        (None, Some(recovery), None) => Some(recovery.notice()),
        (None, None, Some(recovery)) => Some(recovery.notice()),
        _ => Some("Could not restore some saved preferences. Using safe system defaults for them."),
    }
}

fn append_heal_stroke_point(
    stroke: &mut Vec<crate::heal::StrokePoint>,
    point: Option<crate::heal::StrokePoint>,
    brush_radius: u32,
) -> HealStrokeUpdate {
    let Some(point) = point else {
        return HealStrokeUpdate::LeftImage;
    };
    let spacing = (brush_radius as f32 * 0.2).max(1.0);
    if stroke
        .last()
        .is_some_and(|last| (point.x - last.x).hypot(point.y - last.y) < spacing)
    {
        return HealStrokeUpdate::Unchanged;
    }
    if stroke.len() >= crate::heal::MAX_STROKE_POINTS {
        return HealStrokeUpdate::TooManyPoints;
    }
    stroke.push(point);
    HealStrokeUpdate::Added
}

impl Default for HealTool {
    fn default() -> Self {
        Self {
            active: false,
            brush_radius: DEFAULT_HEAL_BRUSH_RADIUS,
            feather_percent: crate::heal::DEFAULT_FEATHER_PERCENT,
            stroke: Vec::new(),
            painting: false,
            worker: None,
            refresh: None,
            history: crate::heal::PatchHistory::new(EDIT_HISTORY_BYTES),
        }
    }
}

impl HealTool {
    fn reset_for_image(&mut self) {
        self.cancel_worker();
        self.stroke.clear();
        self.painting = false;
        self.refresh = None;
        self.history.clear();
    }

    fn is_busy(&self) -> bool {
        self.worker.is_some()
    }

    fn cancel_worker(&mut self) {
        if let Some(worker) = self.worker.as_mut() {
            worker.apply_result = false;
            worker.cancel.store(true, Ordering::Relaxed);
        }
    }
}

/// How long an ordinary outcome toast stays in chrome.
const TOAST_DURATION: Duration = Duration::from_secs(3);

/// Chrome outcome message. A timed toast expires on its own; a navigation
/// notice has no deadline and stays until the user moves to another image or
/// source, or a newer message replaces it.
#[derive(Debug, Default)]
struct StatusToast {
    message: Option<String>,
    announcement: ToastAnnouncement,
    until: Option<Instant>,
    /// A timed outcome that names the current photo. Navigation clears it
    /// before the ordinary three-second deadline.
    clear_on_navigation: bool,
}

impl StatusToast {
    fn show(&mut self, message: impl Into<String>, announcement: ToastAnnouncement, now: Instant) {
        self.message = Some(message.into());
        self.announcement = announcement;
        self.until = Some(now + TOAST_DURATION);
        self.clear_on_navigation = false;
    }

    fn show_image_outcome(
        &mut self,
        message: impl Into<String>,
        announcement: ToastAnnouncement,
        now: Instant,
    ) {
        self.show(message, announcement, now);
        self.clear_on_navigation = true;
    }

    fn show_until_navigation(&mut self, message: impl Into<String>) {
        self.message = Some(message.into());
        self.announcement = ToastAnnouncement::Visual;
        self.until = None;
        self.clear_on_navigation = false;
    }

    fn expire(&mut self, now: Instant) {
        if self.until.is_some_and(|until| now > until) {
            *self = Self::default();
        }
    }

    fn dismiss_navigation_notice(&mut self) {
        if self.until.is_none() || self.clear_on_navigation {
            *self = Self::default();
        }
    }

    /// Clear a rating sentence once a different photo is actually presented.
    /// Folder-scan notices and ordinary timed outcomes stay.
    fn dismiss_image_outcome(&mut self) {
        if self.clear_on_navigation {
            *self = Self::default();
        }
    }

    fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    fn view(&self) -> Option<ToastView> {
        self.message.as_ref().map(|text| ToastView {
            text: text.clone(),
            announcement: self.announcement,
        })
    }

    const fn deadline(&self) -> Option<Instant> {
        self.until
    }
}

type ClipboardJob = OneShotJob<(), Result<egui::ColorImage, crate::edit::ClipboardCopyError>>;

struct AdoptedScanSelection {
    selected_path: Option<PathBuf>,
    followed_rename: bool,
    paired_redirect: bool,
}

enum CopyPublish {
    Copied,
    TooLarge,
    Failed,
}

struct PrintSlotData {
    name: String,
    image: Arc<DecodedImage>,
    offset_x: f32,
    offset_y: f32,
    texture: Option<egui::TextureHandle>,
    out_of_gamut_percent: Option<f32>,
}

#[allow(clippy::struct_excessive_bools)] // independent UI control states for Print preview
struct PrintDialogState {
    dialog_id: u64,
    source_path: Option<PathBuf>,
    multi_photo: bool,
    stock: crate::print_layout::PaperStock,
    custom_width_text: String,
    custom_height_text: String,
    orientation: crate::print_layout::PageOrientation,
    sizing: crate::ui::PrintSizingChoice,
    unit: crate::print_layout::MeasurementUnit,
    width_text: String,
    height_text: String,
    lock_aspect: bool,
    gap_text: String,
    trim_marks: bool,
    slots: Vec<PrintSlotData>,
    selected_slot: usize,
    next_folder_offset: usize,
    printer_page_size_pt: Option<crate::print_layout::PageSizePt>,
    printer_printable_rect_pt: Option<crate::print_layout::PrintableRectPt>,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    printer_devmode_bytes: Option<Vec<u8>>,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    printer_devnames_bytes: Option<Vec<u8>>,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    printer_devmode_plan_dirty: bool,
    notice: Option<crate::ui::PrintNotice>,
    soft_proof_profile: Option<crate::color::SoftProofProfile>,
    soft_proof_grayscale: bool,
    soft_proof_intent: crate::color::SoftProofIntent,
    soft_proof_gamut_warning: bool,
    soft_proof_out_of_gamut_percent: Option<f32>,
}

struct PrintSlotJobContext {
    path: PathBuf,
    dialog_id: u64,
}

struct ResizeJobContext {
    path: PathBuf,
    generation: u64,
    dialog_id: u64,
}

struct ResizeDialogState {
    dialog_id: u64,
    cancel: Arc<AtomicBool>,
    source_size: (u32, u32),
    width_text: String,
    height_text: String,
    lock_aspect: bool,
    filter: crate::edit::ResizeFilter,
}

impl ResizeDialogState {
    fn new(dialog_id: u64, source_size: (u32, u32)) -> Self {
        Self {
            dialog_id,
            cancel: Arc::new(AtomicBool::new(false)),
            source_size,
            width_text: source_size.0.to_string(),
            height_text: source_size.1.to_string(),
            lock_aspect: true,
            filter: crate::edit::ResizeFilter::Lanczos3,
        }
    }

    fn parsed_target(&self, language: crate::locale::Language) -> Result<(u32, u32), String> {
        let invalid = || {
            language
                .fill(
                    tr!("Enter integer pixel dimensions from 1 to {max}."),
                    &[("max", &crate::edit::MAX_RESIZE_EDGE.to_string())],
                )
                .into_string()
        };
        let Ok(width) = self.width_text.trim().parse::<u32>() else {
            return Err(invalid());
        };
        let Ok(height) = self.height_text.trim().parse::<u32>() else {
            return Err(invalid());
        };
        if width == 0
            || height == 0
            || width > crate::edit::MAX_RESIZE_EDGE
            || height > crate::edit::MAX_RESIZE_EDGE
        {
            return Err(invalid());
        }
        if u64::from(width) * u64::from(height) > crate::edit::MAX_RESIZE_PIXELS {
            return Err(language
                .text(tr!("Target dimensions cannot exceed 64 megapixels."))
                .to_owned());
        }
        Ok((width, height))
    }

    fn to_ui(&self, language: crate::locale::Language, busy: bool) -> crate::ui::ResizeUiState {
        crate::ui::ResizeUiState {
            source_size: self.source_size,
            width_text: self.width_text.clone(),
            height_text: self.height_text.clone(),
            lock_aspect: self.lock_aspect,
            filter: self.filter,
            validation_error: self.parsed_target(language).err(),
            busy,
        }
    }
}

impl PrintDialogState {
    fn new(
        dialog_id: u64,
        source_path: Option<PathBuf>,
        name: String,
        image: Arc<DecodedImage>,
        texture: Option<egui::TextureHandle>,
    ) -> Self {
        let stock = crate::print_layout::PaperStock::Photo4x6In;
        let orientation = if image.height > image.width {
            crate::print_layout::PageOrientation::Portrait
        } else {
            crate::print_layout::PageOrientation::Landscape
        };
        let unit = stock.preferred_unit();
        Self {
            dialog_id,
            source_path,
            multi_photo: false,
            stock,
            custom_width_text: "4.0".to_owned(),
            custom_height_text: "6.0".to_owned(),
            orientation,
            sizing: crate::ui::PrintSizingChoice::Fit,
            unit,
            width_text: "1.8".to_owned(),
            height_text: "1.8".to_owned(),
            lock_aspect: false,
            gap_text: "0.1".to_owned(),
            trim_marks: false,
            slots: vec![PrintSlotData {
                name,
                image,
                offset_x: 0.0,
                offset_y: 0.0,
                texture,
                out_of_gamut_percent: None,
            }],
            selected_slot: 0,
            next_folder_offset: 1,
            printer_page_size_pt: None,
            printer_printable_rect_pt: None,
            printer_devmode_bytes: None,
            printer_devnames_bytes: None,
            printer_devmode_plan_dirty: false,
            notice: None,
            soft_proof_profile: None,
            soft_proof_grayscale: false,
            soft_proof_intent: crate::color::SoftProofIntent::default(),
            soft_proof_gamut_warning: false,
            soft_proof_out_of_gamut_percent: None,
        }
    }

    fn sync_soft_proof_out_of_gamut(&mut self) {
        self.soft_proof_out_of_gamut_percent = if self.soft_proof_profile.is_some() {
            self.slots
                .get(if self.multi_photo {
                    self.selected_slot
                } else {
                    0
                })
                .or_else(|| self.slots.first())
                .and_then(|slot| slot.out_of_gamut_percent)
        } else {
            None
        };
    }

    fn effective_page_and_printable(
        &self,
    ) -> (
        crate::print_layout::PageSizePt,
        crate::print_layout::PrintableRectPt,
    ) {
        if let (Some(page), Some(printable)) =
            (self.printer_page_size_pt, self.printer_printable_rect_pt)
        {
            (page, printable)
        } else {
            (
                self.stock.page_size(self.orientation),
                self.stock.default_printable_rect(self.orientation),
            )
        }
    }

    fn parse_nonnegative(text: &str) -> Option<f64> {
        let normalized = text.trim().replace(',', ".");
        let value = normalized.parse::<f64>().ok()?;
        (value.is_finite() && value >= 0.0).then_some(value)
    }

    fn compute_plan(
        &self,
    ) -> (
        Result<crate::print_layout::ResolvedPrintPlan, crate::print_layout::PrintValidationError>,
        bool,
    ) {
        if matches!(self.stock, crate::print_layout::PaperStock::Custom { .. }) {
            let valid = crate::print_layout::parse_print_dimension(&self.custom_width_text)
                .zip(crate::print_layout::parse_print_dimension(
                    &self.custom_height_text,
                ))
                .and_then(|(cw, ch)| {
                    crate::print_layout::PaperStock::validate_custom_pt(
                        self.unit.to_points(cw),
                        self.unit.to_points(ch),
                    )
                    .ok()
                });
            if valid.is_none() {
                return (
                    Err(crate::print_layout::PrintValidationError::InvalidExactDimensions),
                    true,
                );
            }
        }
        let (page, printable) = self.effective_page_and_printable();
        if self.multi_photo {
            return self.compute_multi_photo_plan(page, printable);
        }

        let Some(first) = self.slots.first() else {
            return (
                Err(crate::print_layout::PrintValidationError::InvalidSourceImage),
                false,
            );
        };
        let mode = match self.sizing {
            crate::ui::PrintSizingChoice::Fit => crate::print_layout::PrintSizingMode::Fit,
            crate::ui::PrintSizingChoice::FillCrop => {
                crate::print_layout::PrintSizingMode::FillCrop {
                    offset_x: first.offset_x,
                    offset_y: first.offset_y,
                }
            }
            crate::ui::PrintSizingChoice::ExactSize => {
                let Some(w_val) = crate::print_layout::parse_print_dimension(&self.width_text)
                else {
                    return (
                        Err(crate::print_layout::PrintValidationError::InvalidExactDimensions),
                        true,
                    );
                };
                let h_val = if self.lock_aspect {
                    w_val
                } else if let Some(h) =
                    crate::print_layout::parse_print_dimension(&self.height_text)
                {
                    h
                } else {
                    return (
                        Err(crate::print_layout::PrintValidationError::InvalidExactDimensions),
                        true,
                    );
                };
                let width_pt = self.unit.to_points(w_val);
                let height_pt = self.unit.to_points(h_val);
                if !width_pt.is_finite()
                    || !height_pt.is_finite()
                    || width_pt > crate::print_layout::MAX_PAPER_EDGE_PT
                    || height_pt > crate::print_layout::MAX_PAPER_EDGE_PT
                {
                    return (
                        Err(crate::print_layout::PrintValidationError::InvalidExactDimensions),
                        true,
                    );
                }
                crate::print_layout::PrintSizingMode::ExactSize {
                    width_pt,
                    height_pt,
                    lock_aspect: self.lock_aspect,
                    offset_x: first.offset_x,
                    offset_y: first.offset_y,
                }
            }
        };
        let plan = crate::print_layout::plan_single_photo(
            (first.image.width, first.image.height),
            page,
            printable,
            self.orientation,
            mode,
        );
        (plan, false)
    }

    fn compute_multi_photo_plan(
        &self,
        page: crate::print_layout::PageSizePt,
        printable: crate::print_layout::PrintableRectPt,
    ) -> (
        Result<crate::print_layout::ResolvedPrintPlan, crate::print_layout::PrintValidationError>,
        bool,
    ) {
        let Some(exact_width) = crate::print_layout::parse_print_dimension(&self.width_text) else {
            return (
                Err(crate::print_layout::PrintValidationError::InvalidExactDimensions),
                true,
            );
        };
        let Some(exact_height) = crate::print_layout::parse_print_dimension(&self.height_text)
        else {
            return (
                Err(crate::print_layout::PrintValidationError::InvalidExactDimensions),
                true,
            );
        };
        let tile_width_pt = self.unit.to_points(exact_width);
        let tile_height_pt = self.unit.to_points(exact_height);
        if !tile_width_pt.is_finite()
            || !tile_height_pt.is_finite()
            || tile_width_pt > crate::print_layout::MAX_PAPER_EDGE_PT
            || tile_height_pt > crate::print_layout::MAX_PAPER_EDGE_PT
        {
            return (
                Err(crate::print_layout::PrintValidationError::InvalidExactDimensions),
                true,
            );
        }
        let Some(gap_val) = Self::parse_nonnegative(&self.gap_text) else {
            return (
                Err(crate::print_layout::PrintValidationError::InvalidExactDimensions),
                true,
            );
        };
        let gap_pt = self.unit.to_points(gap_val);
        if !gap_pt.is_finite() || gap_pt > crate::print_layout::MAX_PAPER_EDGE_PT {
            return (
                Err(crate::print_layout::PrintValidationError::InvalidExactDimensions),
                true,
            );
        }
        let slots = self
            .slots
            .iter()
            .map(|slot| crate::print_layout::MultiPhotoSlotSpec {
                source_size: (slot.image.width, slot.image.height),
                offset_x: slot.offset_x,
                offset_y: slot.offset_y,
            })
            .collect();
        let plan = crate::print_layout::plan_multi_photo_sheet(
            &crate::print_layout::MultiPhotoSheetConfig {
                page_size_pt: page,
                printable_rect_pt: printable,
                orientation: self.orientation,
                tile_width_pt,
                tile_height_pt,
                gap_pt,
                trim_marks: self.trim_marks,
                slots,
            },
        );
        (plan, false)
    }

    fn to_ui(&self, playlist: Option<&Playlist>, busy: bool) -> crate::ui::PrintUiState {
        let (plan, numeric_input_invalid) = self.compute_plan();
        let can_add_folder_photo = playlist.is_some_and(|list| {
            list.visible_projection()
                .iter()
                .filter(|&&idx| {
                    list.files
                        .get(idx)
                        .is_some_and(|p| !crate::fs::is_deferred_camera_raw(p))
                })
                .count()
                > 1
        });
        crate::ui::PrintUiState {
            multi_photo: self.multi_photo,
            stock: self.stock,
            custom_width_text: self.custom_width_text.clone(),
            custom_height_text: self.custom_height_text.clone(),
            orientation: self.orientation,
            sizing: self.sizing,
            unit: self.unit,
            width_text: self.width_text.clone(),
            height_text: self.height_text.clone(),
            lock_aspect: self.lock_aspect,
            gap_text: self.gap_text.clone(),
            trim_marks: self.trim_marks,
            slots: self
                .slots
                .iter()
                .map(|slot| crate::ui::PrintSlotUi {
                    name: slot.name.clone(),
                    source_size: (slot.image.width, slot.image.height),
                    offset_x: slot.offset_x,
                    offset_y: slot.offset_y,
                    texture: slot.texture.clone(),
                })
                .collect(),
            selected_slot: self.selected_slot.min(self.slots.len().saturating_sub(1)),
            can_add_folder_photo,
            plan,
            numeric_input_invalid,
            notice: self.notice.clone(),
            busy,
            soft_proof_label: self
                .soft_proof_profile
                .as_ref()
                .map(crate::color::SoftProofProfile::display_label),
            soft_proof_grayscale: self.soft_proof_grayscale,
            soft_proof_intent: self.soft_proof_intent,
            soft_proof_gamut_warning: self.soft_proof_gamut_warning,
            soft_proof_out_of_gamut_percent: self.soft_proof_out_of_gamut_percent,
        }
    }
}

/// The whole application state. Deliberately small.
#[allow(clippy::struct_excessive_bools)] // independent UI/session mode bits
struct App {
    renderer: Option<Renderer>,
    display_monitor: Option<crate::display_state::MonitorIdentity>,
    display_hints: crate::display_state::DisplayHints,
    display_profile_usable: bool,
    session: crate::session::Session,
    playlist: Option<Playlist>,
    playlist_scope: Option<Arc<PlaylistScope>>,
    /// Persisted default folder order used by the current playlist.
    folder_sort: crate::fs::FolderSort,
    /// Persisted user-interface language and its resolved bundled catalog.
    language_preference: crate::locale::Preference,
    language: crate::locale::Language,
    folder_scan_job: Option<
        OneShotJob<
            FolderScanContext,
            Result<Vec<crate::fs::ScannedImage>, crate::fs::ScanImagesError>,
        >,
    >,
    /// Watcher asked for another membership pass while a scan was already running.
    folder_membership_dirty: bool,
    /// Cancellable, generation-tagged in-memory rating discovery for one folder.
    rating_scan_worker: Option<RatingScanWorker>,
    /// Monotonic owner token for folder rating results.
    rating_generation: u64,
    /// Session-only acknowledgement of embedded source mutation.
    rating_write_disclosed: bool,
    /// First write awaiting explicit disclosure confirmation.
    pending_rating_write: Option<PendingRatingWrite>,
    /// At most one atomic rating replacement transaction.
    rating_write_worker: Option<RatingWriteWorker>,
    /// A normal close request waiting for rating replacement to reconcile.
    close_after_rating_write: bool,
    /// An indeterminate source mutation that requires a trusted reload boundary.
    rating_recovery_unsettled: bool,
    /// Write capability associated with the currently presented source.
    current_rating_capability: RatingWriteCapability,
    /// Operating-system high contrast and text size applied to the interface.
    system_accessibility: crate::system_accessibility::SystemAccessibility,
    /// A background read of those settings, when the read can block.
    accessibility_query: Option<Receiver<crate::system_accessibility::SystemAccessibility>>,
    /// A newer settings event arrived while the background read was in flight.
    accessibility_refresh_pending: bool,
    /// Rating associated with the last source whose pixels were presented.
    presented_rating: RatingState,
    transform: Transform,
    /// Last custom crop ratio entered during this process session.
    custom_crop_ratio: (u16, u16),
    heal: HealTool,
    /// Tools visibility captured when Spot Heal opened the dock.
    tools_before_heal: Option<(bool, bool)>,
    is_fullscreen: bool,
    /// Session-only cap that keeps windowed Fit from enlarging. Not saved.
    cap_fit_at_actual_size: bool,
    /// Session-only cull step after an accepted rating. Not saved.
    advance_after_rating: bool,
    /// Session-only exact-stem RAW+JPEG pair collapse. Not saved.
    pair_raw_jpeg: bool,
    /// Transient, memory-bounded full-image mosaic. Never persisted.
    mosaic: MosaicView,
    compare: CompareView,
    last_trashed: Vec<TrashedFile>,
    last_trashed_scope: Option<Arc<PlaylistScope>>,
    current_image: Option<Arc<DecodedImage>>,
    current_preview: Option<ImagePreview>,
    /// Live handle for the exact source object that supplied the displayed pixels.
    current_source: Option<Arc<crate::fs::ImageSource>>,
    /// Whether the displayed pixels are a pristine source decode safe to cache.
    current_image_reuse: ImageReuseEligibility,
    /// Timed frames for the current GIF, WebP, or APNG.
    animation: Option<crate::animated::AnimationPlayback>,
    /// Still pages for the current multi-page TIFF or multi-size ICO.
    pages: Option<crate::pages::PageCursor>,
    /// Best-effort facts for the current Image Information panel.
    image_details: Option<crate::image_info::ImageDetails>,
    /// Measured local decode for the opened image. Not a preference.
    opened_decode_proof: Option<crate::decode::DecodeProof>,
    /// Replace-latest animation and metadata result for the current source.
    auxiliary_job: Option<OneShotJob<AuxiliaryLoadContext, AuxiliaryLoadResult>>,
    /// Generation-cancellable source verification before the native Open With chooser.
    open_with_job: Option<OneShotJob<OpenWithContext, OpenWithCheckOutput>>,
    #[cfg(target_os = "linux")]
    /// Non-blocking Linux desktop-portal `OpenFile` request.
    open_with_dialog_job: Option<
        OneShotJob<(PathBuf, crate::open_with::PortalWait), crate::open_with::OpenWithOutcome>,
    >,
    coherence_watch: Option<CoherenceWatch>,
    /// A crop has been applied to the presented pixels and is not on disk.
    unsaved_crop: bool,
    /// A gone source is waiting for the folder refresh before speaking.
    pending_gone_notice: bool,
    last_coherence_action: Option<crate::file_coherence::CoherenceAction>,
    /// Captured existing destination awaiting object-bound overwrite consent.
    pending_save: Option<PendingSave>,
    /// At most one explicit Save As encode with bounded completion ownership.
    save_job: Option<OneShotJob<(), SaveResult>>,
    /// At most one exact-point PDF export job with bounded completion ownership.
    print_export_job: Option<OneShotJob<(), Result<(), String>>>,
    /// Monotonic id counter for session-only modal background jobs.
    next_dialog_id: u64,
    /// Shared cancellation token bumped whenever Print preview closes.
    print_slot_generation: Arc<std::sync::atomic::AtomicU64>,
    /// Optional background decode for appending a folder image to Print preview.
    print_slot_job: Option<OneShotJob<PrintSlotJobContext, Result<LoadedImage, String>>>,
    /// A normal close request waiting for an explicit Print PDF export to finish.
    close_after_print_export: bool,
    /// At most one clipboard copy of the on-screen image.
    copy_job: Option<ClipboardJob>,
    /// A normal close request waiting for Save As to reach a terminal state.
    close_after_save: bool,
    /// An indeterminate Save As worker loss that requires a process restart.
    save_recovery_unsettled: bool,
    /// At most one full-resolution crop with bounded completion ownership.
    crop_job: Option<OneShotJob<CropJobContext, CropJobResult>>,
    /// An indeterminate crop worker loss that requires a process restart.
    crop_recovery_unsettled: bool,
    /// Replace-latest over-limit preview with bounded completion ownership.
    preview_job: Option<OneShotJob<PreviewJobContext, PreviewJobResult>>,
    /// A lost preview executor completion that requires a process restart.
    preview_recovery_unsettled: bool,
    /// The current load cannot retry because it requires the lost preview executor.
    preview_load_retry_blocked: bool,
    /// At most one source-bound Trash, permanent-delete, or restore operation.
    curation_worker: Option<CurationWorker>,
    /// Fully presented sources accepted behind the serialized Trash worker.
    pending_trash: VecDeque<PendingTrash>,
    trash_timing: Option<TrashTiming>,
    trash_frame: Option<TrashFrameTiming>,
    /// A normal close request waiting for destructive work to reconcile.
    close_after_curation: bool,
    /// Durable, operation-bound guidance after indeterminate worker loss.
    curation_recovery: CurationRecovery,
    show_image_info: bool,
    /// Whether the tools dock reserves any viewport space.
    show_tools_panel: bool,
    /// Whether the docked tools panel is expanded.
    tools_panel_open: bool,
    /// Horizontal edge used by the tools dock.
    tools_panel_side: crate::chrome::DockSide,
    /// Whether folder previews reserve any viewport space.
    show_filmstrip_panel: bool,
    /// Whether the docked folder-preview panel is expanded.
    filmstrip_panel_open: bool,
    /// Horizontal edge used by Image Information.
    image_info_side: crate::chrome::DockSide,
    /// When true, Save As copies EXIF from the source. Default **false** (strip).
    retain_exif: bool,
    /// Session-only image background. Not a persisted preference.
    bg_override: ImageBackground,
    /// True when the presented working buffer has any alpha byte below 255.
    presented_has_transparency: bool,
    /// Full source pixel dimensions when the presented frame is a reduced-IDCT preview upgrading to full resolution.
    presented_reduced_from: Option<(u32, u32)>,
    /// Persisted application-chrome and default-canvas appearance.
    theme_preference: Preference,
    /// Abnormal preference fallback to announce once the first window is ready.
    preference_recovery_notice: Option<&'static str>,
    /// Whether the accessible About window is open.
    show_about: bool,
    /// Whether the keyboard shortcut catalog is open.
    show_keyboard_shortcuts: bool,
    /// Whether the accessible local update-instructions window is open.
    show_update: bool,
    /// Whether the accessible persistent-preferences window is open.
    show_preferences: bool,
    /// Whether the accessible opt-in file-association guide is open.
    show_file_associations: bool,
    /// Session-only actual-size Print preview modal state.
    print_dialog: Option<PrintDialogState>,
    /// Session-only in-memory Image Resize modal state.
    resize_dialog: Option<ResizeDialogState>,
    /// At most one off-UI-thread Image Resize worker.
    resize_job: Option<OneShotJob<ResizeJobContext, Result<DecodedImage, String>>>,
    /// Composition guide overlay active during Crop mode.
    crop_guide: crate::guides::CompositionGuide,
    /// Composition guide overlay active during normal viewing.
    view_guide: crate::guides::CompositionGuide,
    /// Flip / rotation orientation shared across asymmetric composition guides.
    guide_orientation: crate::guides::GuideOrientation,
    /// Optical inspection GPU overlay flags.
    inspect: crate::inspect::InspectState,
    /// Hold-to-inspect 100% loupe snapshot state.
    loupe: crate::inspect::LoupeState,
    /// Cached RGB/luminance histogram for the currently presented image.
    presented_histogram: OnceCell<Option<Arc<crate::inspect::ImageHistogram>>>,
    /// Session-only path entry and recovery feedback, never persisted.
    open_path_text: String,
    open_path_error: Option<Localized>,
    /// Session-only Save As destination. Never stored as a preference.
    save_path_text: String,
    /// Source the typed destination belongs to. Another image uses the suggestion.
    save_path_edited_for: Option<PathBuf>,
    save_path_error: Option<Localized>,
    window_loss_result: WindowLossResult,
    /// Whether another app may have changed the source since the last accepted decode.
    external_edit_pending: bool,
    /// Whether the selected path no longer names the presented file.
    source_gone: bool,
    /// Whether the currently displayed pixels were pasted directly from the OS clipboard.
    is_clipboard_image: bool,
    /// Latest keyboard modifiers (for Shift+Delete, etc.).
    modifiers: ModifiersState,
    /// Outcome message shown in chrome when chrome is visible.
    toast: StatusToast,
    /// Generation of the missing-selection DNG or ARW load whose preview is not known yet.
    dng_recovery_generation: Option<u64>,
    /// Deadline requested by egui for delayed UI state such as tooltips.
    egui_repaint_at: Option<Instant>,
    /// Latest cursor position in physical pixels.
    cursor_pos: (f64, f64),
    /// Last click time/pos for double-click fit toggle.
    last_click: Option<(Instant, (f64, f64))>,
    /// Spacebar currently held (temporary hand / pan tool).
    space_held: bool,
    /// Whether a pan occurred while Space was held (skip reset on release).
    space_dragged: bool,
    /// Left mouse button currently down.
    mouse_left_down: bool,
    /// Right mouse button currently down.
    mouse_right_down: bool,
    /// Position where right click started.
    right_click_start: Option<(f64, f64)>,
    /// Screen position of the right-click context menu, if open.
    context_menu_pos: Option<[f32; 2]>,
    /// Bounded owner for thumbnail generations, jobs, and terminal failures.
    thumbnail_schedule: thumbs::ThumbnailSchedule,
    /// Uploaded egui textures for filmstrip cells.
    thumb_textures: HashMap<PathBuf, egui::TextureHandle>,
    /// In-memory neighbor full-decode cache (never written to disk).
    prefetch: PrefetchCache,
    /// Source handles paired with every path retained by the decoded-image cache.
    prefetch_sources: HashMap<PathBuf, Arc<crate::fs::ImageSource>>,
    /// Precomputed opacity and reduced-preview metadata paired with cached images.
    prefetch_meta: HashMap<PathBuf, (bool, Option<(u32, u32)>)>,
    /// Bounded owners, generations, cancellation, and terminal prefetch state.
    prefetch_schedule: prefetch::PrefetchSchedule,
    /// Direction and burst velocity of recent folder navigation; prefetch leads this way.
    navigation_velocity: prefetch::NavigationVelocity,
    /// Wakes the event loop when background work finishes before a window exists.
    event_proxy: EventLoopProxy<UserEvent>,
    /// Explicit developer/CI performance probe; absent from normal launches.
    performance_probe: Option<PerformanceProbe>,
    /// Explicit local busy-thumbnail latency probe; absent from normal launches.
    busy_latency_probe: Option<crate::busy_latency::BusyLatencyProbe>,
    /// Why the window or its GPU surface never appeared. Reported on exit so a
    /// failed launch is never a silent success.
    startup_failure: Option<Error>,
}

fn primary_modifier_pressed(modifiers: ModifiersState) -> bool {
    #[cfg(target_os = "macos")]
    {
        modifiers.super_key()
    }
    #[cfg(not(target_os = "macos"))]
    {
        modifiers.control_key()
    }
}

/// Crop keyboard fine-tune modifier. macOS binds Ctrl+Arrows to Mission Control
/// and Spaces by default, so accept Option (Alt) alongside Ctrl there.
fn crop_fine_tune_pressed(modifiers: ModifiersState) -> bool {
    #[cfg(target_os = "macos")]
    {
        modifiers.alt_key() || modifiers.control_key()
    }
    #[cfg(not(target_os = "macos"))]
    {
        modifiers.control_key()
    }
}

fn application_shortcuts_blocked<const N: usize>(owners: [bool; N]) -> bool {
    owners.into_iter().any(|owner| owner)
}

fn modal_dispatch_allows(
    owns_dispatch: &mut bool,
    modal_open: bool,
    action: &crate::ui::UiAction,
    action_allowed: fn(&crate::ui::UiAction) -> bool,
) -> bool {
    *owns_dispatch |= modal_open;
    !*owns_dispatch || action_allowed(action)
}

const fn filmstrip_is_available(projected_count: usize) -> bool {
    projected_count > 1
}

fn restore_targets_active_playlist(
    playlist: Option<&Playlist>,
    active: Option<&Arc<PlaylistScope>>,
    trashed: Option<&Arc<PlaylistScope>>,
) -> bool {
    playlist.is_some() && same_playlist_scope(active, trashed)
}

fn inspect_restored_entries(
    outcome: &mut crate::curate::TrashRestoreOutcome,
) -> Vec<RestoredEntryEvidence> {
    outcome.restored.sort_by_key(|record| record.playlist_index);
    outcome
        .restored
        .iter()
        .map(|record| {
            let path = record.receipt.original_path().to_owned();
            let restored_source = record.receipt.open_restored_source();
            let rating = restored_source
                .as_ref()
                .map_or(RatingState::Unreadable, |source| {
                    crate::ratings::observe_source(source, &path).state
                });
            let provenance = restored_source
                .as_ref()
                .and_then(crate::fs::ImageSource::scan_provenance)
                .or_else(|| {
                    record
                        .receipt
                        .restore_source()
                        .and_then(crate::fs::ImageSource::current_scan_provenance)
                });
            RestoredEntryEvidence {
                path,
                rating,
                provenance,
            }
        })
        .collect()
}

fn same_playlist_scope(
    active: Option<&Arc<PlaylistScope>>,
    trashed: Option<&Arc<PlaylistScope>>,
) -> bool {
    active
        .zip(trashed)
        .is_some_and(|(active, trashed)| Arc::ptr_eq(active, trashed))
}

fn rebase_preserved_trash_action(
    records: &mut [TrashedFile],
    active: Option<&Arc<PlaylistScope>>,
    trashed: Option<&Arc<PlaylistScope>>,
    removed_indices: &[usize],
) {
    if same_playlist_scope(active, trashed) {
        crate::curate::rebase_trashed_file_indices_after_current_removals(records, removed_indices);
    }
}

fn image_is_fully_displayed(source: Option<(u32, u32)>, displayed: Option<(u32, u32)>) -> bool {
    source.is_some() && source == displayed
}

fn validate_performance_report(
    report: crate::performance::PerformanceReport,
) -> Result<crate::performance::PerformanceReport, String> {
    if report.decoded_cache_entries > prefetch::DEFAULT_CAPACITY {
        return Err(format!(
            "decoded cache retained {} entries; limit is {}",
            report.decoded_cache_entries,
            prefetch::DEFAULT_CAPACITY
        ));
    }
    if report.decoded_cache_bytes > u64::try_from(prefetch::DEFAULT_MAX_BYTES).unwrap_or(u64::MAX) {
        return Err(format!(
            "decoded cache retained {} bytes; limit is {}",
            report.decoded_cache_bytes,
            prefetch::DEFAULT_MAX_BYTES
        ));
    }
    if report.thumbnail_texture_entries > 9 {
        return Err(format!(
            "thumbnail cache retained {} entries; limit is 9",
            report.thumbnail_texture_entries
        ));
    }
    Ok(report)
}

#[allow(clippy::needless_pass_by_value)]
fn run_coherence_watch(
    path: PathBuf,
    source: Arc<crate::fs::ImageSource>,
    folder: Option<PathBuf>,
    mut folder_stamp: Option<crate::fs::DirectoryStamp>,
    cancel: Arc<AtomicBool>,
    latest: Arc<Mutex<Option<crate::file_coherence::CoherenceObservation>>>,
    event_proxy: EventLoopProxy<UserEvent>,
) {
    use crate::file_coherence::{
        CoherenceObservation, FolderObservation, merge_observation, source_observation,
    };
    let mut last_sent = None;
    let mut poll_tick: u32 = 0;
    while !cancel.load(Ordering::Acquire) {
        std::thread::sleep(std::time::Duration::from_millis(400));
        if cancel.load(Ordering::Acquire) {
            return;
        }
        poll_tick = poll_tick.wrapping_add(1);
        let source = source_observation(source.matches_path_native(&path));
        let folder = match folder.as_deref() {
            None => FolderObservation::Unchanged,
            Some(folder) => {
                match crate::fs::directory_stamp_for_watch(folder, folder_stamp, poll_tick) {
                    None => FolderObservation::Unavailable,
                    Some(stamp) => {
                        let changed = folder_stamp.is_some_and(|previous| previous != stamp);
                        folder_stamp = Some(stamp);
                        if changed {
                            FolderObservation::Changed
                        } else {
                            FolderObservation::Unchanged
                        }
                    }
                }
            }
        };
        let observation = CoherenceObservation { source, folder };
        if matches!(
            (observation.source, observation.folder),
            (
                crate::file_coherence::SourceObservation::Unchanged,
                crate::file_coherence::FolderObservation::Unchanged
            )
        ) {
            last_sent = Some(observation);
            continue;
        }
        if last_sent == Some(observation) {
            continue;
        }
        last_sent = Some(observation);
        if let Ok(mut pending) = latest.lock() {
            *pending = Some(match pending.take() {
                None => observation,
                Some(previous) => merge_observation(previous, observation),
            });
        } else {
            return;
        }
        let _ = event_proxy.send_event(UserEvent::Wake);
    }
}

impl App {
    /// Open one path delivered by the command line, a drop, or the desktop.
    fn open_path_request(&mut self, path: PathBuf) {
        self.is_clipboard_image = false;
        self.toast.dismiss_navigation_notice();
        match path_entry(&path, Path::is_dir) {
            PathEntry::Folder => {
                if self.block_open_source_while_busy(BlockedAction::OpenAnotherFolder) {
                    return;
                }
                self.cancel_open_with_check();
                let directory = crate::fs::canonical_file_path(&path).unwrap_or(path);
                self.start_folder_scan(directory, ScanPurpose::OpenFolder);
            }
            PathEntry::Image => self.load_and_scan(path),
        }
    }

    fn load_and_scan(&mut self, path: PathBuf) {
        if self.block_open_source_while_busy(BlockedAction::OpenAnotherImage) {
            return;
        }
        let path = crate::fs::canonical_file_path(&path).unwrap_or(path);
        let missing_recovery = self.session.selected_missing
            && self.session.selected_path.as_deref() == Some(path.as_path());
        self.reset_prefetch_for_playlist_change();
        self.replace_playlist(vec![path.clone()], 0);
        self.begin_image_load(path.clone(), missing_recovery);
        let directory = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_owned();
        self.start_folder_scan(
            directory,
            ScanPurpose::SelectedFile {
                path,
                missing_recovery,
            },
        );
    }

    fn begin_image_load(&mut self, path: PathBuf, preserve_missing_recovery: bool) {
        self.is_clipboard_image = false;
        self.dng_recovery_generation = None;
        self.cancel_open_with_check();
        self.stop_coherence_watch();
        self.pending_gone_notice = false;
        self.source_gone = false;
        self.cancel_save_overwrite_for_source_change();
        self.cancel_rating_disclosure_for_source_change();
        self.session.selected_path = Some(path.clone());
        self.transform = Transform::default();
        self.spawn_image_load_with_recovery(path, preserve_missing_recovery);
        if let Some(renderer) = self.renderer.as_ref() {
            renderer.window().request_redraw();
        }
    }

    fn open_image_dialog(&mut self) {
        if self.block_open_source_while_busy(BlockedAction::OpenAnotherImage) {
            return;
        }
        self.cancel_open_with_check();
        let extensions = crate::fs::supported_extensions().collect::<Vec<_>>();
        let mut dialog =
            rfd::FileDialog::new().add_filter(self.language.text(tr!("Images")), &extensions);
        if let Some(renderer) = &self.renderer {
            dialog = dialog.set_parent(renderer.window().as_ref());
        }
        if let Some(path) = dialog.pick_file() {
            self.load_and_scan(path);
        } else {
            self.show_picker_fallback();
        }
    }

    fn open_folder_dialog(&mut self) {
        if self.block_open_source_while_busy(BlockedAction::OpenAnotherFolder) {
            return;
        }
        self.cancel_open_with_check();
        let mut dialog = rfd::FileDialog::new();
        if let Some(renderer) = &self.renderer {
            dialog = dialog.set_parent(renderer.window().as_ref());
        }
        if let Some(directory) = dialog.pick_folder() {
            self.start_folder_scan(directory, ScanPurpose::OpenFolder);
        } else {
            self.show_picker_fallback();
        }
    }

    fn show_picker_fallback(&mut self) {
        // The native API uses None for both cancellation and portal failure.
        self.show_status_toast(self.language.localize(tr!(
            "No path selected. Use Open Path in the File menu, Paste Path, or drop an image or folder."
        )));
    }

    fn open_entered_path(&mut self) {
        if self.block_open_source_while_busy(BlockedAction::OpenAnotherImage) {
            return;
        }
        match crate::entry_state::parse_clipboard_path(&self.open_path_text) {
            crate::entry_state::ClipboardPathResult::Empty => {}
            crate::entry_state::ClipboardPathResult::Path(path) => {
                if path.exists() {
                    self.open_path_error = None;
                    self.open_path_text.clear();
                    self.open_path_request(path);
                    if let Some(renderer) = &self.renderer {
                        egui::Popup::close_all(&renderer.egui_ctx);
                    }
                } else {
                    self.open_path_error = Some(self.language.fill(
                        tr!("Could not find path: {path}"),
                        &[("path", &path.display().to_string())],
                    ));
                    self.request_redraw();
                }
            }
        }
    }

    fn open_clipboard_path(&mut self) {
        if self.block_open_source_while_busy(BlockedAction::OpenAnotherImage) {
            return;
        }
        self.cancel_open_with_check();
        let text_path = self
            .renderer
            .as_mut()
            .and_then(Renderer::clipboard_text)
            .and_then(
                |text| match crate::entry_state::parse_clipboard_path(&text) {
                    crate::entry_state::ClipboardPathResult::Path(path) => Some(path),
                    crate::entry_state::ClipboardPathResult::Empty => None,
                },
            );
        if let Some(ref path) = text_path
            && path.exists()
        {
            self.open_path_request(path.clone());
            return;
        }
        if let Some(Ok(Some((width, height, bytes)))) =
            self.renderer.as_mut().map(Renderer::clipboard_image)
        {
            match crate::edit::decode_clipboard_rgba(width, height, bytes) {
                Ok(decoded) => {
                    self.present_clipboard_image(decoded);
                    return;
                }
                Err(crate::edit::ClipboardPasteError::Empty) => {}
                Err(crate::edit::ClipboardPasteError::TooLarge) => {
                    self.show_toast(
                        self.language
                            .localize(tr!("This clipboard image is too large to paste.")),
                    );
                    return;
                }
                Err(crate::edit::ClipboardPasteError::InvalidPixels) => {
                    self.show_toast(
                        self.language
                            .localize(tr!("Could not read image data from clipboard.")),
                    );
                    return;
                }
            }
        }
        if let Some(path) = text_path {
            self.show_toast(self.language.fill(
                tr!("Could not find path: {path}"),
                &[("path", &path.display().to_string())],
            ));
        } else {
            self.show_toast(
                self.language
                    .localize(tr!("Clipboard does not contain a file path or image")),
            );
        }
    }

    fn present_clipboard_image(&mut self, image: DecodedImage) {
        if self.block_open_source_while_busy(BlockedAction::OpenAnotherImage) {
            return;
        }
        self.close_print_dialog();
        self.close_resize_dialog();
        self.show_about = false;
        self.show_keyboard_shortcuts = false;
        self.show_update = false;
        self.show_preferences = false;
        self.show_file_associations = false;
        self.folder_scan_job = None;
        self.is_clipboard_image = true;
        self.dng_recovery_generation = None;
        self.cancel_open_with_check();
        self.stop_coherence_watch();
        self.cancel_save_overwrite_for_source_change();
        self.cancel_rating_disclosure_for_source_change();
        self.prepare_for_image_load(false);
        if let Some(worker) = self.rating_scan_worker.take() {
            worker.cancel.store(true, Ordering::Release);
        }
        self.rating_generation = self.rating_generation.wrapping_add(1);
        self.reset_prefetch_for_playlist_change();
        self.navigation_velocity = prefetch::NavigationVelocity::default();
        self.thumbnail_schedule.reset();
        self.thumb_textures.clear();
        self.playlist_scope = None;
        self.playlist = None;
        self.session.generation.fetch_add(1, Ordering::AcqRel);
        self.session.receiver = None;
        self.session.presented_path = None;
        self.session.selected_missing = false;
        self.pending_gone_notice = false;
        self.source_gone = false;
        self.transform = Transform::default();
        let clipboard_name = PathBuf::from("clipboard.png");
        self.session.selected_path = Some(clipboard_name.clone());
        self.image_details = None;
        self.opened_decode_proof = None;
        self.present_image(
            &clipboard_name,
            Arc::new(image),
            None,
            PresentationKind::Loaded,
        );
        self.presented_rating = next_presented_rating(
            self.presented_rating,
            PresentedRatingTransition::Replace(RatingState::Unsupported),
        );
        if self.current_image.is_some() {
            self.show_toast(self.language.localize(tr!("Pasted image from clipboard")));
        }
    }

    fn start_folder_scan(&mut self, directory: PathBuf, purpose: ScanPurpose) {
        self.folder_scan_job = None;
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let event_proxy = self.event_proxy.clone();
        let folder_sort = self.folder_sort;
        let (completion, job) = OneShotJob::new(
            FolderScanContext {
                purpose: Some(purpose),
                cancel,
            },
            move || {
                let _ = event_proxy.send_event(UserEvent::Wake);
            },
        );
        let spawn_result = std::thread::Builder::new()
            .name("viewr-folder-scan".into())
            .spawn(move || {
                let files =
                    crate::fs::scan_image_entries_sorted_while(&directory, folder_sort, || {
                        !worker_cancel.load(Ordering::Acquire)
                    });
                let _ = completion.complete(files);
            });
        match spawn_result {
            Ok(_) => self.folder_scan_job = Some(job),
            Err(error) => {
                log::error!("failed to start folder scan");
                self.show_toast(self.language.fill(
                    tr!("Could not scan folder: {error}"),
                    &[("error", &error.to_string())],
                ));
            }
        }
    }

    fn reset_prefetch_for_playlist_change(&mut self) {
        self.clear_transient_pointer_state();
        self.compare.cancel_preview_jobs();
        self.mosaic = MosaicView::default();
        self.compare = CompareView::default();
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.clear_mosaic_images();
        }
        self.prefetch.clear();
        self.prefetch
            .set_limits(prefetch::DEFAULT_CAPACITY, prefetch::DEFAULT_MAX_BYTES);
        self.prefetch_sources.clear();
        self.prefetch_meta.clear();
        self.prefetch_schedule.reset();
    }

    fn set_folder_sort(&mut self, sort: crate::fs::FolderSort) {
        if self.folder_sort != sort {
            if self.block_action_while_busy(BlockedAction::ChangeFolderSort) {
                return;
            }
            if self.folder_scan_job.is_some() {
                self.refuse_blocked_action(
                    BlockedAction::ChangeFolderSort,
                    CurrentWork::FolderScan,
                );
                return;
            }
            self.folder_sort = sort;
            if self.playlist.is_some() {
                let was_overview = self.compare.is_active() || self.mosaic.is_active();
                let cached_selected = was_overview
                    .then(|| self.session.selected_path.clone())
                    .flatten()
                    .and_then(|path| {
                        self.take_prefetched_image(&path)
                            .map(|loaded| (path, loaded))
                    });
                if let Some(playlist) = self.playlist.as_mut() {
                    playlist.sort(sort);
                }
                self.reset_prefetch_for_playlist_change();
                self.thumbnail_schedule.reset();
                self.thumb_textures.clear();
                if was_overview {
                    self.ensure_selected_loaded_after_overview_exit(cached_selected);
                }
                self.kick_prefetch();
            }
        }
        match crate::folder_sort_preference::save(sort) {
            Ok(()) => self.show_toast(self.language.fill(
                tr!("Default folder sort: {sort}"),
                &[("sort", self.language.text(sort.label()))],
            )),
            Err(error) => {
                log::error!(
                    "failed to save folder sort preference: {}",
                    error.diagnostic_name()
                );
                self.show_toast(
                    self.language
                        .localize(crate::folder_sort_preference::save_failure_message()),
                );
            }
        }
        self.request_redraw();
    }

    fn set_language(&mut self, preference: crate::locale::Preference) {
        self.language_preference = preference;
        self.language = preference.resolve();
        match crate::locale::save(preference) {
            Ok(()) => {
                let label = self.language.text(crate::locale::tr!("Language"));
                let selected = if matches!(preference, crate::locale::Preference::System) {
                    self.language.text(crate::locale::tr!("System"))
                } else {
                    preference.native_name()
                };
                self.show_toast(self.language.fill(
                    tr!("{label}: {value}"),
                    &[("label", label), ("value", selected)],
                ));
            }
            Err(error) => {
                log::error!(
                    "failed to save language preference: {}",
                    error.diagnostic_name()
                );
                self.show_toast(
                    self.language
                        .localize(crate::locale::save_failure_message()),
                );
            }
        }
        self.request_redraw();
    }

    fn take_prefetched_image(&mut self, path: &Path) -> Option<LoadedImage> {
        let image = self.prefetch.take(path)?;
        let meta = self.prefetch_meta.remove(path);
        let Some(source) = self.prefetch_sources.remove(path) else {
            log::error!("prefetch source invariant failed");
            return None;
        };
        let (has_transparency, reduced_from) =
            meta.unwrap_or_else(|| (crate::image_info::rgba_has_transparency(&image.rgba), None));
        Some(LoadedImage {
            image,
            source,
            has_transparency,
            reduced_from,
        })
    }

    fn remove_prefetched_image(&mut self, path: &Path) {
        let _ = self.prefetch.take(path);
        self.prefetch_sources.remove(path);
        self.prefetch_meta.remove(path);
    }

    fn insert_prefetched_image(&mut self, path: PathBuf, loaded: LoadedImage) -> bool {
        let retained = self.prefetch.insert(path.clone(), loaded.image);
        if retained {
            self.prefetch_sources.insert(path.clone(), loaded.source);
            self.prefetch_meta
                .insert(path, (loaded.has_transparency, loaded.reduced_from));
        }
        let prefetch = &self.prefetch;
        self.prefetch_sources
            .retain(|cached_path, _| prefetch.contains(cached_path));
        self.prefetch_meta
            .retain(|cached_path, _| prefetch.contains(cached_path));
        retained
    }

    /// Cache a speculative neighbor decode by its rank in the current window,
    /// so a far decode never evicts a nearer one under byte pressure.
    fn insert_ranked_neighbor(&mut self, path: PathBuf, loaded: LoadedImage) -> bool {
        let window = self.playlist.as_ref().map_or_else(Vec::new, |playlist| {
            playlist.visible_neighbor_paths(
                self.navigation_velocity.heading(),
                self.navigation_velocity.neighbors_ahead(),
                self.navigation_velocity.neighbors_behind(),
            )
        });
        let retained = self
            .prefetch
            .insert_ranked(path.clone(), loaded.image, &window);
        if retained {
            self.prefetch_sources.insert(path.clone(), loaded.source);
            self.prefetch_meta
                .insert(path, (loaded.has_transparency, loaded.reduced_from));
        }
        let prefetch = &self.prefetch;
        self.prefetch_sources
            .retain(|cached_path, _| prefetch.contains(cached_path));
        self.prefetch_meta
            .retain(|cached_path, _| prefetch.contains(cached_path));
        retained
    }

    fn insert_mosaic_image_if_fits(&mut self, path: PathBuf, loaded: LoadedImage) -> bool {
        let retained = self.prefetch.insert_if_fits(path.clone(), loaded.image);
        if retained {
            self.prefetch_sources.insert(path.clone(), loaded.source);
            self.prefetch_meta
                .insert(path, (loaded.has_transparency, loaded.reduced_from));
        }
        retained
    }

    fn replace_playlist(&mut self, files: Vec<PathBuf>, index: usize) {
        self.install_playlist(Playlist::new(files, index));
    }

    fn replace_playlist_from_scan(&mut self, entries: Vec<crate::fs::ScannedImage>, index: usize) {
        self.install_playlist(Playlist::from_scan(entries, index));
    }

    fn install_playlist(&mut self, mut playlist: Playlist) {
        if self.pair_raw_jpeg
            && let FilterSelection::Select(index) = playlist.set_pair_raw_jpeg(true)
        {
            let _ = playlist.select(index);
        }
        if let Some(worker) = self.rating_scan_worker.take() {
            worker.cancel.store(true, Ordering::Release);
        }
        self.rating_generation = self.rating_generation.wrapping_add(1);
        self.reset_prefetch_for_playlist_change();
        self.navigation_velocity = prefetch::NavigationVelocity::default();
        self.thumbnail_schedule.reset();
        self.thumb_textures.clear();
        self.playlist_scope = Some(Arc::new(PlaylistScope));
        self.playlist = Some(playlist);
    }

    fn filter_committed_scan_entries(
        &self,
        entries: Vec<crate::fs::ScannedImage>,
    ) -> Vec<crate::fs::ScannedImage> {
        let in_flight = self.pending_source_removal_paths();
        let catalog = self
            .playlist
            .as_ref()
            .map_or_default(|playlist| playlist.files.iter().cloned().collect::<HashSet<_>>());
        let unrestored = self
            .last_trashed
            .iter()
            .map(|trashed| trashed.receipt.original_path().to_owned())
            .collect::<HashSet<_>>();
        entries
            .into_iter()
            .filter(|entry| {
                committed_scan_entry_is_admissible(entry.path(), &in_flight, &unrestored, &catalog)
            })
            .collect()
    }

    fn adopt_folder_scan_entries(
        &mut self,
        entries: Vec<crate::fs::ScannedImage>,
        selected: &Path,
        fallback_index: usize,
    ) -> AdoptedScanSelection {
        let entries = self.filter_committed_scan_entries(entries);
        if self.playlist.is_some() {
            let reconcile = self
                .playlist
                .as_mut()
                .expect("open folder already has a playlist")
                .reconcile_from_scan(entries, Some(selected), fallback_index);
            self.apply_playlist_membership_refresh(&reconcile);
            AdoptedScanSelection {
                selected_path: reconcile.selected_path,
                followed_rename: reconcile.followed_rename,
                paired_redirect: reconcile.paired_redirect,
            }
        } else {
            let raw_entry_path = entries
                .get(fallback_index.min(entries.len().saturating_sub(1)))
                .map(|entry| entry.path().to_owned());
            self.replace_playlist_from_scan(entries, fallback_index);
            let new_path = self
                .playlist
                .as_ref()
                .and_then(|playlist| playlist.files.get(playlist.index))
                .cloned();
            let paired_redirect = new_path != raw_entry_path;
            let followed_rename = !paired_redirect
                && new_path.as_deref().is_some_and(|path| {
                    match self.session.selected_path.as_deref() {
                        Some(selected) => {
                            catalog_spelling(selected, path) == CatalogSpelling::Different
                        }
                        None => true,
                    }
                });
            AdoptedScanSelection {
                selected_path: new_path,
                followed_rename,
                paired_redirect,
            }
        }
    }

    /// Store the catalog's spelling when Windows only changed the path's case,
    /// and reload when RAW+JPEG pairing redirects away from a hidden RAW twin.
    ///
    /// Returns `true` when this call already started a replacement image load.
    fn install_scanned_selection(&mut self, adopted: AdoptedScanSelection) -> bool {
        let Some(new_path) = adopted.selected_path else {
            return false;
        };
        if adopted.paired_redirect {
            self.cancel_rating_disclosure_for_source_change();
            self.session.selected_path = Some(new_path.clone());
            self.transform = Transform::default();
            if !(self.mosaic.is_active() || self.compare.is_active()) {
                self.spawn_image_load(new_path);
                return true;
            }
            return false;
        }
        if adopted.followed_rename {
            let presented_followed =
                self.session.presented_path.as_deref() == self.session.selected_path.as_deref();
            self.cancel_rating_disclosure_for_source_change();
            self.session.selected_path = Some(new_path.clone());
            if presented_followed && self.session.presented_path.is_some() {
                self.session.presented_path = Some(new_path.clone());
                if let Some(refreshed) = self
                    .current_source
                    .as_ref()
                    .and_then(|source| source.reopen_renamed_same_content(&new_path).ok())
                {
                    let refreshed = Arc::new(refreshed);
                    if let Some(playlist) = self.playlist.as_mut() {
                        bind_playlist_source_provenance(playlist, &new_path, &refreshed, true);
                    }
                    self.current_source = Some(refreshed);
                }
            }
            self.start_coherence_watch();
            return false;
        }
        if self
            .session
            .selected_path
            .as_deref()
            .is_some_and(|selected| catalog_spelling(selected, &new_path) == CatalogSpelling::Adopt)
        {
            self.session.selected_path = Some(new_path.clone());
            if self
                .session
                .presented_path
                .as_deref()
                .is_some_and(|presented| {
                    catalog_spelling(presented, &new_path) == CatalogSpelling::Adopt
                })
            {
                self.session.presented_path = Some(new_path.clone());
                if let Some(refreshed) = self
                    .current_source
                    .as_ref()
                    .and_then(|source| source.reopen_renamed_same_content(&new_path).ok())
                {
                    let refreshed = Arc::new(refreshed);
                    if let Some(playlist) = self.playlist.as_mut() {
                        bind_playlist_source_provenance(playlist, &new_path, &refreshed, true);
                    }
                    self.current_source = Some(refreshed);
                }
            }
            self.start_coherence_watch();
            return false;
        }
        if self.session.selected_path.is_none() {
            self.session.selected_path = Some(new_path.clone());
            self.spawn_image_load(new_path);
            return true;
        }
        false
    }

    fn apply_playlist_membership_refresh(&mut self, reconcile: &PlaylistReconcile) {
        for path in &reconcile.removed {
            self.remove_prefetched_image(path);
            self.thumb_textures.remove(path);
            self.prefetch_schedule.allow(path);
        }
        if !reconcile.removed.is_empty() {
            self.prefetch_schedule.clear_budget_deferrals();
        }
        if let Some(playlist) = self.playlist.as_ref() {
            let keep = playlist.files.iter().cloned().collect::<HashSet<_>>();
            self.prefetch.retain(|path| keep.contains(path));
            let prefetch = &self.prefetch;
            self.prefetch_sources
                .retain(|path, _| prefetch.contains(path));
            self.thumb_textures.retain(|path, _| keep.contains(path));
        }
        if let Some(page) = self.mosaic.page.as_ref()
            && !self.playlist.as_ref().is_some_and(|playlist| {
                page.indices.len() == self.mosaic.page_paths.len()
                    && playlist.overview_awaits_ratings(
                        page.indices
                            .iter()
                            .copied()
                            .zip(self.mosaic.page_paths.iter().map(|p| Some(p.as_path()))),
                    )
            })
        {
            self.refresh_mosaic_after_membership_change();
        }
        if let Some(pair) = self.compare.pair.as_ref() {
            if !self.playlist.as_ref().is_some_and(|playlist| {
                playlist.overview_awaits_ratings(
                    pair.indices()
                        .into_iter()
                        .zip(self.compare.pane_paths.iter().map(Option::as_deref)),
                )
            }) {
                self.sync_compare_after_catalog_change();
            }
            self.refresh_compare_pane_sources();
        }
        if self
            .playlist
            .as_ref()
            .is_some_and(Playlist::needs_rating_discovery)
        {
            self.restart_rating_discovery();
        }
    }

    fn restart_rating_discovery(&mut self) {
        if let Some(worker) = self.rating_scan_worker.take() {
            worker.cancel.store(true, Ordering::Release);
        }
        self.rating_generation = self.rating_generation.wrapping_add(1);
        self.start_rating_discovery();
    }

    fn refresh_mosaic_after_membership_change(&mut self) {
        let page_size = self
            .mosaic
            .page
            .as_ref()
            .map_or(crate::mosaic::ENTRY_PAGE_SIZE, |page| page.page_size);
        let anchor_index = self.playlist.as_ref().and_then(|playlist| {
            let visible = playlist.visible_projection();
            let old_focused = self.mosaic.page.as_ref().map(|page| page.focused);
            if let Some(focused) = old_focused {
                let candidate_order =
                    (focused..self.mosaic.page_paths.len()).chain((0..focused).rev());
                for slot in candidate_order {
                    if let Some(path) = self.mosaic.page_paths.get(slot)
                        && let Some(index) = playlist.catalog_index_of(path)
                        && visible.contains(&index)
                    {
                        return Some(index);
                    }
                }
            }
            playlist.catalog_index()
        });
        let page = self.playlist.as_ref().and_then(|playlist| {
            crate::mosaic::MosaicPage::around(
                playlist.visible_projection(),
                anchor_index?,
                page_size,
            )
        });
        let resolved_paths = page.as_ref().and_then(|page| {
            let playlist = self.playlist.as_ref()?;
            Some(
                page.indices
                    .iter()
                    .filter_map(|&index| playlist.files.get(index).cloned())
                    .collect::<Vec<_>>(),
            )
        });
        match (page, resolved_paths) {
            (Some(page), Some(paths))
                if self.mosaic.page.as_ref() == Some(&page) && self.mosaic.page_paths == paths => {}
            (Some(page), _) => self.install_mosaic_page(page),
            (None, _) => self.leave_full_image_mosaic(),
        }
    }

    fn refresh_compare_pane_sources(&mut self) {
        if !self.compare.is_active() || self.compare.coherence_job.is_some() {
            return;
        }
        let mut checks = Vec::new();
        for slot in 0..2 {
            let Some(path) = self.compare.pane_paths[slot].clone() else {
                continue;
            };
            if self.session.presented_path.as_deref() == Some(path.as_path()) {
                continue;
            }
            if let Some(source) = self.prefetch_sources.get(&path).cloned() {
                checks.push((path, source));
            }
        }
        if checks.is_empty() {
            return;
        }
        let event_proxy = self.event_proxy.clone();
        let (completion, job) = OneShotJob::new((), move || {
            let _ = event_proxy.send_event(UserEvent::Wake);
        });
        let spawned = std::thread::Builder::new()
            .name("viewr-compare-coherence".into())
            .spawn(move || {
                let stale: Vec<PathBuf> = checks
                    .into_iter()
                    .filter(|(_, source)| !source.version_is_current())
                    .map(|(path, _)| path)
                    .collect();
                completion.complete(stale);
            });
        if spawned.is_ok() {
            self.compare.coherence_job = Some(job);
        }
    }

    fn ensure_compare_pane_observation(&mut self, path: &Path) {
        if !self.compare.is_active()
            || self.session.presented_path.as_deref() == Some(path)
            || self.compare.cached_observation(path).is_some()
        {
            return;
        }
        let Some(slot) = self.compare.slot_for_path(path) else {
            return;
        };
        if self.compare.observe_jobs[slot]
            .as_ref()
            .is_some_and(|job| job.context().as_path() == path)
        {
            return;
        }
        let Some(source) = self
            .compare_focused_source(path)
            .or_else(|| self.prefetch_sources.get(path).cloned())
        else {
            return;
        };
        self.start_compare_pane_observation(slot, path, source);
    }

    fn start_compare_pane_observation(
        &mut self,
        slot: usize,
        path: &Path,
        source: Arc<crate::fs::ImageSource>,
    ) {
        let event_proxy = self.event_proxy.clone();
        let job_path = path.to_path_buf();
        let (completion, job) = OneShotJob::new(path.to_path_buf(), move || {
            let _ = event_proxy.send_event(UserEvent::Wake);
        });
        let spawned = std::thread::Builder::new()
            .name("viewr-compare-observe".into())
            .spawn(move || {
                let observation = crate::ratings::observe_source_while(&source, &job_path, || true);
                completion.complete(observation);
            });
        if spawned.is_ok() {
            self.compare.observe_jobs[slot] = Some(job);
        } else if self
            .compare
            .pending_rating
            .as_ref()
            .is_some_and(|(pending_path, _)| pending_path.as_path() == path)
        {
            self.compare.pending_rating = None;
            self.show_status_toast(self.language.localize(tr!(
                "The rating could not be read. Close and reopen viewr before changing this file."
            )));
        }
    }

    fn has_blocking_modal_for_rating(&self) -> bool {
        self.pending_save.is_some()
            || self.pending_rating_write.is_some()
            || self.print_dialog.is_some()
            || self.resize_dialog.is_some()
            || self.show_about
            || self.show_update
            || self.show_preferences
            || self.show_file_associations
            || self.show_keyboard_shortcuts
    }

    fn poll_compare_jobs(&mut self) {
        for slot in 0..2 {
            let Some(polled) = self.compare.observe_jobs[slot]
                .as_ref()
                .map(OneShotJob::poll)
            else {
                continue;
            };
            match polled {
                JobPoll::Pending => {}
                JobPoll::Ready(observation) => {
                    let path = self.compare.observe_jobs[slot]
                        .take()
                        .expect("compare observe job exists")
                        .into_context();
                    if self.compare.is_active()
                        && self.compare.pane_paths[slot].as_deref() == Some(path.as_path())
                    {
                        self.compare.set_cached_observation(&path, observation);
                        self.request_redraw();
                        if let Some(playlist) = self.playlist.as_mut()
                            && playlist.rating_for_path(&path) == RatingState::Loading
                        {
                            playlist.set_rating(&path, observation.state);
                        }
                        if self
                            .compare
                            .pending_rating
                            .as_ref()
                            .is_some_and(|(pending_path, _)| pending_path == &path)
                        {
                            let (pending_path, assignment) = self
                                .compare
                                .pending_rating
                                .take()
                                .expect("pending compare rating exists");
                            let still_valid = self.compare.focused_uploaded_path()
                                == Some(pending_path.as_path())
                                && self.session.selected_path.as_deref()
                                    == Some(pending_path.as_path())
                                && !self.has_blocking_modal_for_rating()
                                && rating_recovery_blocker(self.rating_recovery_unsettled)
                                    .is_none()
                                && !self.block_action_while_busy(BlockedAction::ChangeRating);
                            if still_valid {
                                self.apply_rating_assignment_with_observation(
                                    pending_path,
                                    assignment,
                                    observation.state,
                                    observation.capability,
                                );
                            }
                        }
                    }
                }
                JobPoll::Disconnected => {
                    let path = self.compare.observe_jobs[slot]
                        .take()
                        .expect("compare observe job exists")
                        .into_context();
                    if self
                        .compare
                        .pending_rating
                        .as_ref()
                        .is_some_and(|(pending_path, _)| pending_path == &path)
                    {
                        self.compare.pending_rating = None;
                        self.show_status_toast(self.language.localize(tr!(
                            "The rating could not be read. Close and reopen viewr before changing this file."
                        )));
                    }
                }
            }
        }
        self.poll_compare_previews();
        self.poll_compare_coherence_job();
    }

    fn poll_compare_previews(&mut self) {
        let mut completed_any = false;
        for slot in 0..2 {
            let Some(polled) = self.compare.preview_jobs[slot]
                .as_ref()
                .map(OneShotJob::poll)
            else {
                continue;
            };
            match polled {
                JobPoll::Pending => {}
                JobPoll::Ready(Ok(Some(preview))) => {
                    let (path, _) = self.compare.preview_jobs[slot]
                        .take()
                        .expect("compare preview job exists")
                        .into_context();
                    if self.compare.is_active()
                        && self.compare.pane_paths[slot].as_deref() == Some(path.as_path())
                    {
                        self.compare.prepared_previews[slot] = Some((path, preview));
                        completed_any = true;
                    }
                }
                JobPoll::Ready(Ok(None)) => {
                    let _ = self.compare.preview_jobs[slot].take();
                }
                JobPoll::Ready(Err(error)) => {
                    let (path, _) = self.compare.preview_jobs[slot]
                        .take()
                        .expect("compare preview job exists")
                        .into_context();
                    log::warn!(
                        "two-up compare preview omitted {}: {error}",
                        prefetch::privacy_safe_file_name(&path)
                    );
                    if self.compare.is_active()
                        && self.compare.pane_paths[slot].as_deref() == Some(path.as_path())
                    {
                        self.compare.display_limited = true;
                        self.compare.unavailable_paths.insert(path.clone());
                        self.remove_prefetched_image(&path);
                        self.request_redraw();
                    }
                }
                JobPoll::Disconnected => {
                    let (path, _) = self.compare.preview_jobs[slot]
                        .take()
                        .expect("compare preview job exists")
                        .into_context();
                    if self.compare.is_active()
                        && self.compare.pane_paths[slot].as_deref() == Some(path.as_path())
                    {
                        self.compare.display_limited = true;
                        self.compare.unavailable_paths.insert(path.clone());
                        self.remove_prefetched_image(&path);
                        self.request_redraw();
                    }
                }
            }
        }
        if completed_any {
            self.sync_compare_gpu();
            self.request_redraw();
        }
    }

    fn poll_compare_coherence_job(&mut self) {
        if let Some(job) = self.compare.coherence_job.as_ref() {
            match job.poll() {
                JobPoll::Pending => {}
                JobPoll::Ready(stale_paths) => {
                    self.compare.coherence_job = None;
                    if !self.compare.is_active() || stale_paths.is_empty() {
                        return;
                    }
                    let mut invalidated = false;
                    for stale_path in stale_paths {
                        for slot in 0..2 {
                            if self.compare.pane_paths[slot].as_deref()
                                == Some(stale_path.as_path())
                            {
                                self.remove_prefetched_image(&stale_path);
                                self.prefetch_schedule.allow(&stale_path);
                                self.compare.uploaded_paths[slot] = None;
                                self.compare.observe_jobs[slot] = None;
                                self.compare.clear_slot_preview(slot);
                                self.compare.clear_cached_observation(&stale_path);
                                if self
                                    .compare
                                    .pending_rating
                                    .as_ref()
                                    .is_some_and(|(pending_path, _)| pending_path == &stale_path)
                                {
                                    self.compare.pending_rating = None;
                                }
                                self.compare.unavailable_paths.remove(&stale_path);
                                invalidated = true;
                            }
                        }
                    }
                    if invalidated {
                        self.sync_compare_gpu();
                        self.kick_prefetch();
                        self.request_redraw();
                    }
                }
                JobPoll::Disconnected => {
                    self.compare.coherence_job = None;
                }
            }
        }
    }

    fn removal_context_for_path(&self, path: PathBuf) -> RemovalContext {
        if let Some(playlist) = self.playlist.as_ref()
            && let Some(index) = playlist.catalog_index_of(&path)
        {
            let stored = playlist.files[index].clone();
            return RemovalContext {
                path: stored.clone(),
                playlist_index: index,
                scope: self.playlist_scope.clone(),
                rating: playlist.rating_for_path(&stored),
                provenance: playlist.scan_provenance(&stored),
            };
        }
        let playlist_index = self.playlist.as_ref().map_or(0, |playlist| playlist.index);
        RemovalContext {
            path,
            playlist_index,
            scope: self.playlist_scope.clone(),
            rating: RatingState::Loading,
            provenance: None,
        }
    }

    fn commit_submitted_removal(&mut self, context: &RemovalContext) {
        self.after_paths_removed(std::slice::from_ref(&context.path), context.playlist_index);
    }

    fn revert_submitted_removal(&mut self, context: &RemovalContext) {
        if !restore_targets_active_playlist(
            self.playlist.as_ref(),
            self.playlist_scope.as_ref(),
            context.scope.as_ref(),
        ) {
            return;
        }
        let restore_selection = self.session.selected_path.is_none();
        let mut redirect_to_paired_jpeg: Option<PathBuf> = None;
        {
            let Some(playlist) = self.playlist.as_mut() else {
                return;
            };
            if playlist.catalog_index_of(&context.path).is_some() {
                return;
            }
            playlist.insert_path(
                context.playlist_index,
                context.path.clone(),
                context.rating,
                context.provenance,
            );
            if restore_selection {
                let raw_index = playlist
                    .catalog_index_of(&context.path)
                    .unwrap_or(context.playlist_index);
                let index = playlist.resolve_active_pair_index(raw_index);
                playlist.select(index);
                if index != raw_index
                    && let Some(paired) = playlist.files.get(index)
                {
                    redirect_to_paired_jpeg = Some(paired.clone());
                }
            } else if let Some(selected) = self.session.selected_path.as_deref()
                && let Some(selected_index) = playlist.catalog_index_of(selected)
                && playlist.is_hidden_raw_twin(selected_index)
            {
                let paired_index = playlist.resolve_active_pair_index(selected_index);
                playlist.select(paired_index);
                redirect_to_paired_jpeg = playlist.files.get(paired_index).cloned();
            }
        }
        if let Some(target_path) = redirect_to_paired_jpeg {
            self.cancel_rating_disclosure_for_source_change();
            self.session.selected_path = Some(target_path.clone());
            self.transform = Transform::default();
            if !(self.mosaic.is_active() || self.compare.is_active()) {
                self.spawn_image_load(target_path);
                self.kick_prefetch();
            }
        } else if restore_selection {
            self.session.selected_path = Some(context.path.clone());
            self.spawn_image_load(context.path.clone());
        }
        self.sync_collage_after_catalog_change();
    }

    fn pending_source_removal_paths(&self) -> HashSet<PathBuf> {
        let mut paths = self
            .pending_trash
            .iter()
            .map(|pending| pending.context.path.clone())
            .collect::<HashSet<_>>();
        if let Some(path) = self
            .curation_worker
            .as_ref()
            .and_then(|worker| worker.context.removal_path())
        {
            paths.insert(path.to_owned());
        }
        paths
    }

    fn preserve_presented_source_provenance(&mut self, selected: &Path) {
        if self.session.presented_path.as_deref() != Some(selected) {
            return;
        }
        let Some(source) = self.current_source.as_deref() else {
            return;
        };
        if let Some(playlist) = self.playlist.as_mut() {
            bind_playlist_source_provenance(playlist, selected, source, false);
        }
    }

    #[allow(clippy::too_many_lines)]
    fn finish_folder_scan(
        &mut self,
        purpose: ScanPurpose,
        files: Result<Vec<crate::fs::ScannedImage>, crate::fs::ScanImagesError>,
    ) -> bool {
        let files = files.map(|entries| self.filter_committed_scan_entries(entries));
        let open_folder = matches!(purpose, ScanPurpose::OpenFolder);
        let selected_is_current = match &purpose {
            ScanPurpose::SelectedFile {
                path,
                missing_recovery,
            } => {
                if *missing_recovery {
                    selected_scan_is_current(self.session.selected_path.as_deref(), path)
                } else {
                    sibling_scan_still_applies(
                        self.session.selected_path.is_some(),
                        self.playlist.is_some(),
                    )
                }
            }
            ScanPurpose::OpenFolder => true,
        };
        let selected_missing = match &purpose {
            ScanPurpose::SelectedFile {
                missing_recovery, ..
            } => {
                *missing_recovery
                    || self.session.selected_missing
                    || (self.playlist.is_none() && self.session.selected_path.is_none())
            }
            ScanPurpose::OpenFolder => false,
        };
        let success = files.as_ref().map(|entries| match &purpose {
            ScanPurpose::SelectedFile { path: selected, .. } => FolderScanSuccess::Selected {
                matched_index: selected_file_index_by(
                    entries,
                    self.session
                        .selected_path
                        .as_deref()
                        .unwrap_or(selected.as_path()),
                    crate::fs::ScannedImage::path,
                )
                .or_else(|| {
                    if selected_missing {
                        return None;
                    }
                    let current = self.current_source.as_ref()?.scan_provenance()?;
                    entries
                        .iter()
                        .position(|entry| current.same_object(entry.provenance()))
                }),
                count: entries.len(),
            },
            ScanPurpose::OpenFolder => FolderScanSuccess::OpenFolder {
                count: entries.len(),
            },
        });
        let result = match success {
            Ok(facts) => Ok(facts),
            Err(error) => Err(folder_scan_failure_class(
                matches!(error, crate::fs::ScanImagesError::Cancelled),
                matches!(
                    error,
                    crate::fs::ScanImagesError::LimitExceeded
                        | crate::fs::ScanImagesError::PathBudgetExceeded
                ),
            )),
        };
        let disposition =
            folder_scan_disposition(open_folder, selected_is_current, selected_missing, result);
        if matches!(disposition, FolderScanDisposition::Discard) {
            return false;
        }
        if let Some(message) = folder_scan_user_message(disposition) {
            if matches!(
                disposition,
                FolderScanDisposition::InstallSelectedOnlyScanFailed
                    | FolderScanDisposition::SelectedMissingScanFailed
                    | FolderScanDisposition::OpenFolderFailed
            ) && let Err(error) = &files
            {
                log::warn!("folder scan unavailable: {error}");
            }
            self.show_notice_until_navigation(self.language.localize(message));
        }
        match (disposition, purpose, files) {
            (
                FolderScanDisposition::InstallScanAt(index),
                ScanPurpose::SelectedFile { path: selected, .. },
                Ok(entries),
            ) => {
                let reload_restored_selection = self.session.selected_missing;
                let preferred = self
                    .session
                    .selected_path
                    .clone()
                    .unwrap_or_else(|| selected.clone());
                let adopted = self.adopt_folder_scan_entries(entries, &preferred, index);
                let followed_or_paired = adopted.followed_rename || adopted.paired_redirect;
                let spawned_load = self.install_scanned_selection(adopted);
                let found_same = self
                    .playlist
                    .as_ref()
                    .is_some_and(|playlist| playlist.contains_catalog_path(&preferred));
                self.settle_pending_gone_notice(found_same, followed_or_paired);
                let provenance_path = self
                    .session
                    .selected_path
                    .clone()
                    .unwrap_or_else(|| selected.clone());
                self.preserve_presented_source_provenance(&provenance_path);
                if reload_restored_selection
                    && !spawned_load
                    && !(self.mosaic.is_active() || self.compare.is_active())
                {
                    self.spawn_image_load(provenance_path);
                }
                self.kick_prefetch();
            }
            (
                FolderScanDisposition::InstallSelectedOnly,
                ScanPurpose::SelectedFile { path: selected, .. },
                Ok(entries),
            ) if unmatched_sibling_scan_adopts_catalog(self.playlist.is_some(), entries.len()) => {
                let fallback_index = self.playlist.as_ref().map_or(0, |playlist| playlist.index);
                let preferred = self
                    .session
                    .selected_path
                    .clone()
                    .unwrap_or_else(|| selected.clone());
                let adopted = self.adopt_folder_scan_entries(entries, &preferred, fallback_index);
                let followed_or_paired = adopted.followed_rename || adopted.paired_redirect;
                let _ = self.install_scanned_selection(adopted);
                let found_same = self
                    .playlist
                    .as_ref()
                    .is_some_and(|playlist| playlist.contains_catalog_path(&preferred));
                self.settle_pending_gone_notice(found_same, followed_or_paired);
                let provenance_path = self
                    .session
                    .selected_path
                    .clone()
                    .unwrap_or_else(|| selected.clone());
                self.preserve_presented_source_provenance(&provenance_path);
                self.kick_prefetch();
            }
            (
                FolderScanDisposition::InstallSelectedOnly
                | FolderScanDisposition::InstallSelectedOnlyLimitExceeded
                | FolderScanDisposition::InstallSelectedOnlyScanFailed,
                ScanPurpose::SelectedFile { path: selected, .. },
                _,
            ) => {
                let pending_removals = self.pending_source_removal_paths();
                if self.playlist.is_none()
                    && !catalog_path_set_contains(&pending_removals, &selected)
                {
                    self.replace_playlist(vec![selected.clone()], 0);
                    self.preserve_presented_source_provenance(&selected);
                    if matches!(disposition, FolderScanDisposition::InstallSelectedOnly) {
                        self.kick_prefetch();
                    }
                }
                self.settle_pending_gone_notice(false, false);
            }
            (FolderScanDisposition::OpenFolderFirst, ScanPurpose::OpenFolder, Ok(entries))
            | (
                FolderScanDisposition::InstallScanFirstAfterSelectedMissing,
                ScanPurpose::SelectedFile { .. },
                Ok(entries),
            ) => {
                let index = crate::playlist::initial_folder_index(
                    entries.iter().map(crate::fs::ScannedImage::path),
                );
                let selected = entries[index].path().to_owned();
                let notice = missing_selection_notice(&selected);
                if matches!(
                    disposition,
                    FolderScanDisposition::InstallScanFirstAfterSelectedMissing
                ) && let Some(text) = missing_selection_notice_text(notice)
                {
                    self.show_notice_until_navigation(self.language.localize(text));
                }
                self.replace_playlist_from_scan(entries, index);
                self.begin_image_load(selected, false);
                // Record the load that just started. A cached present leaves
                // no receiver. A later load clears this before it can fail.
                if matches!(
                    disposition,
                    FolderScanDisposition::InstallScanFirstAfterSelectedMissing
                ) && notice == MissingSelectionNotice::WaitForPreview
                    && self.session.receiver.is_some()
                {
                    self.dng_recovery_generation =
                        Some(self.session.generation.load(Ordering::Acquire));
                }
                self.kick_prefetch();
            }
            (
                FolderScanDisposition::OpenFolderEmpty
                | FolderScanDisposition::OpenFolderLimitExceeded
                | FolderScanDisposition::OpenFolderFailed
                | FolderScanDisposition::SelectedMissing
                | FolderScanDisposition::SelectedMissingLimitExceeded
                | FolderScanDisposition::SelectedMissingScanFailed,
                _,
                _,
            ) => {}
            (FolderScanDisposition::Discard, _, _) => unreachable!("discard returned early"),
            _ => {
                log::error!("folder scan disposition mismatched purpose or payload");
            }
        }
        true
    }

    fn poll_folder_scan(&mut self) -> bool {
        let Some(completed_scan) = self.folder_scan_job.as_ref().map(OneShotJob::poll) else {
            return false;
        };
        if matches!(completed_scan, JobPoll::Pending) {
            return false;
        }
        let mut context = self
            .folder_scan_job
            .take()
            .expect("folder scan job exists after polling it")
            .into_context();
        let purpose = context
            .purpose
            .take()
            .expect("active folder scan retains its purpose");
        let files = match completed_scan {
            JobPoll::Ready(files) => files,
            JobPoll::Disconnected => Err(crate::fs::ScanImagesError::WorkerStopped),
            JobPoll::Pending => unreachable!("pending folder scan returned early"),
        };
        let changed = self.finish_folder_scan(purpose, files);
        self.restart_dirty_folder_membership();
        changed
    }

    fn display_loaded_image(&mut self, path: &Path, loaded: LoadedImage) {
        if let Some(playlist) = self.playlist.as_mut() {
            bind_playlist_source_provenance(playlist, path, &loaded.source, true);
        }
        self.present_image_with_options(
            path,
            loaded.image,
            Some(loaded.source),
            PresentationKind::Loaded,
            None,
            Some(loaded.has_transparency),
            loaded.reduced_from,
        );
    }

    fn present_image(
        &mut self,
        path: &Path,
        image: Arc<DecodedImage>,
        source: Option<Arc<crate::fs::ImageSource>>,
        kind: PresentationKind,
    ) {
        self.present_image_with_options(path, image, source, kind, None, None, None);
    }

    fn present_cropped_image(
        &mut self,
        path: &Path,
        image: Arc<DecodedImage>,
        recovery: CropRecovery,
    ) {
        let source = self.current_source.clone();
        self.present_image_with_options(
            path,
            image,
            source,
            PresentationKind::Cropped,
            Some(recovery),
            None,
            None,
        );
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "internal presentation pipeline carries source, recovery, and precomputed opacity/preview flags"
    )]
    fn present_image_with_options(
        &mut self,
        path: &Path,
        image: Arc<DecodedImage>,
        source: Option<Arc<crate::fs::ImageSource>>,
        kind: PresentationKind,
        crop_recovery: Option<CropRecovery>,
        known_has_transparency: Option<bool>,
        reduced_from: Option<(u32, u32)>,
    ) {
        if crop_recovery
            .as_ref()
            .is_some_and(|recovery| !self.crop_recovery_is_current(recovery))
        {
            log::debug!("discarded stale crop before preview preparation");
            return;
        }
        let required = self
            .renderer
            .as_ref()
            .and_then(|renderer| renderer.required_preview(&image));
        let Some(spec) = required else {
            self.finish_image_presentation(
                path,
                image,
                source,
                None,
                kind,
                crop_recovery,
                known_has_transparency,
                reduced_from,
            );
            return;
        };
        if self.preview_recovery_unsettled {
            self.report_preview_executor_loss(kind, crop_recovery);
            return;
        }

        let generation = self.session.generation.load(Ordering::Acquire);
        let current_generation = Arc::clone(&self.session.generation);
        let worker_image = Arc::clone(&image);
        let context = PreviewJobContext {
            path: path.to_owned(),
            generation,
            kind,
            source,
            crop_recovery,
            known_has_transparency,
            reduced_from,
        };
        let notify_proxy = self.event_proxy.clone();
        let (completion, job) = OneShotJob::new(context, move || {
            let _ = notify_proxy.send_event(UserEvent::Wake);
        });
        let scheduled = crate::decode::schedule_image_preview(move || {
            let result = match crate::gpu::prepare_image_preview(&worker_image, spec, || {
                current_generation.load(Ordering::Acquire) != generation
            }) {
                Ok(Some(preview)) => PreviewJobResult::Prepared(worker_image, preview),
                Ok(None) => PreviewJobResult::Cancelled,
                Err(error) => PreviewJobResult::Failed(error.to_string()),
            };
            if !completion.complete(result) {
                log::debug!("discarded preview result after owner replacement");
            }
        });
        match scheduled {
            Ok(()) => {
                self.preview_job = Some(job);
                self.show_toast(
                    self.language
                        .localize(tr!("Preparing a display-sized preview in the background")),
                );
            }
            Err(error) => {
                let context = job.into_context();
                if context.kind == PresentationKind::Cropped {
                    log::error!("crop preview queue failed: {error}");
                } else {
                    log::error!("failed to queue image preview: {error}");
                }
                self.report_preview_executor_loss(context.kind, context.crop_recovery);
            }
        }
    }

    fn report_preview_executor_loss(
        &mut self,
        kind: PresentationKind,
        crop_recovery: Option<CropRecovery>,
    ) {
        self.preview_recovery_unsettled = true;
        if kind == PresentationKind::Cropped {
            let restored = crop_recovery.is_some_and(|recovery| self.restore_failed_crop(recovery));
            self.show_toast(Localized::from_translated_seam(
                crop_preview_disconnect_message(self.language, restored),
            ));
            return;
        }
        if kind == PresentationKind::Resized {
            self.show_toast(self.language.localize(crate::ui::PREVIEW_RECOVERY_STATUS));
            return;
        }
        self.preview_load_retry_blocked = true;
        self.session
            .note_status(self.language.text(crate::ui::PREVIEW_RECOVERY_STATUS));
        self.show_toast(self.language.localize(crate::ui::PREVIEW_RECOVERY_STATUS));
    }

    fn report_presentation_failure(
        &mut self,
        kind: PresentationKind,
        message: Localized,
        crop_recovery: Option<CropRecovery>,
    ) {
        if kind == PresentationKind::Cropped {
            let restored = crop_recovery.is_some_and(|recovery| self.restore_failed_crop(recovery));
            self.show_toast(Localized::from_translated_seam(crop_failure_message(
                self.language,
                restored,
            )));
            return;
        }
        if let Some(load_error) = durable_presentation_error(kind, message.as_str()) {
            self.session.note_status(load_error);
        }
        self.show_toast(message);
    }

    fn ensure_presented_histogram(&self) {
        if self.show_image_info
            && !self.is_fullscreen
            && !self.mosaic.is_active()
            && !self.compare.is_active()
            && let Some(image) = self.current_image.as_deref()
        {
            // A fully transparent frame has no histogram. Cache that outcome too.
            self.presented_histogram.get_or_init(|| {
                crate::inspect::ImageHistogram::from_rgba8(image.width, image.height, &image.rgba)
                    .map(Arc::new)
            });
        }
    }

    fn set_current_image(&mut self, image: Option<Arc<DecodedImage>>) {
        self.set_current_image_with_transparency(image, None, None);
    }

    fn set_current_image_with_transparency(
        &mut self,
        image: Option<Arc<DecodedImage>>,
        known_has_transparency: Option<bool>,
        reduced_from: Option<(u32, u32)>,
    ) {
        let _ = self.loupe.end();
        self.presented_has_transparency = match (&image, known_has_transparency) {
            (Some(_), Some(has_alpha)) => has_alpha,
            (Some(image), None) => crate::image_info::rgba_has_transparency(&image.rgba),
            (None, _) => false,
        };
        self.presented_reduced_from = if image.is_some() { reduced_from } else { None };
        self.presented_histogram = OnceCell::new();
        self.current_image = image;
    }

    fn refresh_presented_transparency(&mut self) {
        self.presented_has_transparency = self
            .current_image
            .as_ref()
            .is_some_and(|image| crate::image_info::rgba_has_transparency(&image.rgba));
        self.presented_histogram = OnceCell::new();
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "presentation finalizer binds precomputed opacity and reduced-preview metadata"
    )]
    fn finish_image_presentation(
        &mut self,
        path: &Path,
        image: Arc<DecodedImage>,
        source: Option<Arc<crate::fs::ImageSource>>,
        preview: Option<&ImagePreview>,
        kind: PresentationKind,
        crop_recovery: Option<CropRecovery>,
        known_has_transparency: Option<bool>,
        reduced_from: Option<(u32, u32)>,
    ) {
        if crop_recovery
            .as_ref()
            .is_some_and(|recovery| !self.crop_recovery_is_current(recovery))
        {
            log::debug!("discarded stale crop before renderer presentation");
            return;
        }
        let full_resolution = if let Some(renderer) = self.renderer.as_mut() {
            match renderer.set_image_with_transparency(&image, preview, known_has_transparency) {
                Ok(full_resolution) => full_resolution,
                Err(error) => {
                    if kind == PresentationKind::Cropped {
                        log::error!("crop renderer presentation failed: {error}");
                    } else {
                        log::error!("failed to upload prepared image: {error}");
                    }
                    self.report_presentation_failure(
                        kind,
                        self.language.fill(
                            tr!("Could not display image: {error}"),
                            &[("error", &error.to_string())],
                        ),
                        crop_recovery,
                    );
                    return;
                }
            }
        } else {
            true
        };
        if kind == PresentationKind::Loaded {
            self.opened_decode_proof = image.decode_proof;
        }
        self.set_current_image_with_transparency(Some(image), known_has_transparency, reduced_from);
        self.current_preview = preview.cloned();
        self.current_source = source;
        self.current_image_reuse = if reduced_from.is_some() {
            ImageReuseEligibility::Ineligible
        } else {
            kind.image_reuse()
        };
        let same_photo = self.session.presented_path.as_deref() == Some(path);
        if !same_photo || matches!(kind, PresentationKind::Loaded) {
            self.current_rating_capability = RatingWriteCapability::UnsafeSource;
        }
        let rating_transition = if same_photo {
            PresentedRatingTransition::Retain
        } else {
            PresentedRatingTransition::Replace(
                self.playlist
                    .as_ref()
                    .map_or(RatingState::Loading, |playlist| {
                        playlist.rating_for_path(path)
                    }),
            )
        };
        if !same_photo {
            self.toast.dismiss_image_outcome();
        }
        if reduced_from.is_some() {
            self.session.set_presented_preview(path.to_owned());
        } else if self.session.selected_path.as_deref() == Some(path) {
            self.session.set_presented(path.to_owned());
        } else {
            self.session.set_presented_background(path.to_owned());
        }
        self.presented_rating = next_presented_rating(self.presented_rating, rating_transition);
        let recovery_transition = rating_recovery_after_presentation(
            matches!(kind, PresentationKind::Loaded),
            self.current_source.is_some(),
        );
        self.rating_recovery_unsettled =
            next_rating_recovery_state(self.rating_recovery_unsettled, recovery_transition);
        self.external_edit_pending = external_edit_pending_after_frame_transition(
            self.external_edit_pending,
            PresentedFrameTransition::Present(kind),
        );
        self.finish_presentation_kind(path, kind, crop_recovery);
        self.start_coherence_watch();
        self.sync_active_overview_after_presentation(path);
        if !full_resolution {
            self.show_toast(self.language.localize(tr!(
                "Full image shown as a GPU-limited preview; export remains full resolution"
            )));
        }
    }

    fn finish_presentation_kind(
        &mut self,
        path: &Path,
        kind: PresentationKind,
        crop_recovery: Option<CropRecovery>,
    ) {
        match kind {
            PresentationKind::Loaded => {
                self.cancel_save_overwrite_for_source_change();
                self.dng_recovery_generation = None;
                self.unsaved_crop = false;
                self.source_gone = false;
                self.prefetch_schedule.allow(path);
                if !self.is_clipboard_image {
                    self.start_auxiliary_load(path);
                }
            }
            PresentationKind::Cropped => {
                self.unsaved_crop = true;
                self.heal.reset_for_image();
                if self.auxiliary_job.is_none()
                    && let Some(recovery) = crop_recovery
                {
                    self.auxiliary_job = recovery.into_restored_edit_state().auxiliary_job;
                    self.poll_auxiliary_load();
                }
                self.show_toast(self.language.localize(tr!("Crop applied")));
            }
            PresentationKind::Resized => {
                self.discard_animation_for_pixel_edit();
                self.transform.rotation_steps = 0;
                self.transform.flip_h = false;
                self.transform.flip_v = false;
                self.fit_to_view();
                self.unsaved_crop = true;
                self.heal.reset_for_image();
                self.show_toast(
                    self.language
                        .localize(tr!("Image resized in memory. Use Save As to keep a copy.")),
                );
            }
        }
    }

    fn sync_active_overview_after_presentation(&mut self, path: &Path) {
        if self.compare.is_active() {
            let current_bytes = self.current_image.as_ref().map_or(0, |img| img.rgba.len());
            self.remove_prefetched_image(path);
            let neighbor_budget = crate::compare::compare_neighbor_budget(current_bytes);
            self.prefetch.set_limits(2, neighbor_budget);
            let prefetch = &self.prefetch;
            self.prefetch_sources
                .retain(|candidate, _| prefetch.contains(candidate));
            self.prefetch_meta
                .retain(|candidate, _| prefetch.contains(candidate));
            for slot in 0..2 {
                if self.compare.prepared_previews[slot]
                    .as_ref()
                    .is_some_and(|(candidate, _)| !self.prefetch.contains(candidate))
                {
                    self.compare.prepared_previews[slot] = None;
                }
            }
            self.compare.memory_limited = current_bytes >= crate::mosaic::MAX_CACHE_BYTES;
            self.compare.uploaded_paths = [None, None];
            self.sync_compare_gpu();
            self.kick_prefetch();
        } else if let Some(page_size) = self.mosaic.page.as_ref().map(|page| page.page_size) {
            let current_bytes = self.current_image.as_ref().map_or(0, |img| img.rgba.len());
            self.remove_prefetched_image(path);
            let neighbor_budget = crate::mosaic::MAX_CACHE_BYTES.saturating_sub(current_bytes);
            self.prefetch.set_limits(page_size, neighbor_budget);
            let prefetch = &self.prefetch;
            self.prefetch_sources
                .retain(|candidate, _| prefetch.contains(candidate));
            self.prefetch_meta
                .retain(|candidate, _| prefetch.contains(candidate));
            self.mosaic.memory_limited = current_bytes >= crate::mosaic::MAX_CACHE_BYTES;
            self.mosaic.uploaded_paths.fill(None);
            self.sync_mosaic_gpu();
            self.kick_prefetch();
        }
    }

    fn poll_preview_result(&mut self) {
        let Some(job) = self.preview_job.as_ref() else {
            return;
        };
        let polled = job.poll();
        if matches!(&polled, JobPoll::Pending) {
            return;
        }
        let context = self
            .preview_job
            .take()
            .expect("preview job exists after polling it")
            .into_context();
        let PreviewJobContext {
            path,
            generation,
            kind,
            source,
            crop_recovery,
            known_has_transparency,
            reduced_from,
        } = context;
        if !preview_job_matches(
            generation,
            &path,
            self.session.generation.load(Ordering::Acquire),
            self.session.selected_path.as_deref(),
        ) {
            if kind == PresentationKind::Cropped {
                log::debug!("discarded stale crop preview result");
            }
            return;
        }
        match polled {
            JobPoll::Ready(PreviewJobResult::Prepared(image, preview)) => {
                self.finish_image_presentation(
                    &path,
                    image,
                    source,
                    Some(&preview),
                    kind,
                    crop_recovery,
                    known_has_transparency,
                    reduced_from,
                );
                self.request_redraw();
            }
            JobPoll::Ready(PreviewJobResult::Failed(error)) => {
                if kind == PresentationKind::Cropped {
                    log::error!("crop preview preparation failed: {error}");
                } else {
                    log::error!("image preview preparation failed: {error}");
                }
                self.report_presentation_failure(
                    kind,
                    self.language.fill(
                        tr!("Could not prepare image preview: {error}"),
                        &[("error", error.as_str())],
                    ),
                    crop_recovery,
                );
            }
            JobPoll::Ready(PreviewJobResult::Cancelled) => {
                log::error!("current preview job reported unexpected cancellation");
                self.report_preview_executor_loss(kind, crop_recovery);
            }
            JobPoll::Disconnected => {
                if kind == PresentationKind::Cropped {
                    log::error!("crop preview job disconnected before publishing a result");
                } else {
                    log::error!("image preview job disconnected before publishing a result");
                }
                self.report_preview_executor_loss(kind, crop_recovery);
            }
            JobPoll::Pending => unreachable!("pending preview result returned early"),
        }
    }

    fn exit_heal_mode_for_source_change(&mut self) {
        self.heal.reset_for_image();
        if self.heal.active {
            self.heal.active = false;
            if let Some((show_tools, tools_open)) = self.tools_before_heal.take() {
                self.show_tools_panel = show_tools;
                self.tools_panel_open = tools_open;
            }
        }
    }

    fn invalidate_displayed_image(&mut self) {
        self.cancel_rating_disclosure_for_source_change();
        self.external_edit_pending = external_edit_pending_after_frame_transition(
            self.external_edit_pending,
            PresentedFrameTransition::Invalidate,
        );
        self.exit_heal_mode_for_source_change();
        self.cancel_crop_work();
        self.preview_job = None;
        self.preview_load_retry_blocked = false;
        self.animation = None;
        self.pages = None;
        self.image_details = None;
        self.opened_decode_proof = None;
        self.auxiliary_job = None;
        self.session.clear_load_error();
        self.stop_coherence_watch();
        self.unsaved_crop = false;
        self.pending_gone_notice = false;
        self.source_gone = false;
        self.last_coherence_action = None;
        self.set_current_image(None);
        self.current_preview = None;
        self.current_source = None;
        self.current_rating_capability = RatingWriteCapability::UnsafeSource;
        self.presented_rating =
            next_presented_rating(self.presented_rating, PresentedRatingTransition::Clear);
        self.current_image_reuse = ImageReuseEligibility::Ineligible;
        self.session.presented_path = None;
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.clear_image();
        }
    }

    /// Stop work and edit state tied to the old image while leaving its last
    /// good pixels on screen until a replacement has decoded successfully.
    fn prepare_for_image_load(&mut self, preserve_missing_recovery: bool) {
        self.external_edit_pending = external_edit_pending_after_frame_transition(
            self.external_edit_pending,
            PresentedFrameTransition::RetainForReplacement,
        );
        self.exit_heal_mode_for_source_change();
        self.cancel_crop_work();
        self.preview_job = None;
        self.preview_load_retry_blocked = false;
        self.animation = None;
        self.pages = None;
        self.auxiliary_job = None;
        self.presented_rating =
            next_presented_rating(self.presented_rating, PresentedRatingTransition::Retain);
        self.rating_recovery_unsettled = next_rating_recovery_state(
            self.rating_recovery_unsettled,
            RatingRecoveryTransition::Retain,
        );
        self.session.prepare_for_load(preserve_missing_recovery);
    }

    fn load_auxiliary_sequence_within_bracket(
        job_path: &Path,
        source: &crate::fs::ImageSource,
        current_generation: &std::sync::atomic::AtomicU64,
        generation: u64,
    ) -> Result<AuxiliarySequence, String> {
        match crate::animated::DecodedAnimation::load_background_within_witness_bracket(
            job_path,
            source,
            current_generation,
            generation,
        ) {
            Ok(Some(animation)) => Ok(AuxiliarySequence::Animation(animation)),
            Ok(None) => match crate::pages::DecodedPages::load_background_within_witness_bracket(
                job_path,
                source,
                current_generation,
                generation,
            ) {
                Ok(Some(pages)) => Ok(AuxiliarySequence::Pages(pages)),
                Ok(None) => Ok(AuxiliarySequence::None),
                Err(error) => Err(error),
            },
            Err(error) => Err(error),
        }
        .map_err(|error| error.to_string())
    }

    fn start_auxiliary_load(&mut self, path: &Path) {
        self.animation = None;
        self.pages = None;
        self.image_details = None;
        self.auxiliary_job = None;
        let path = path.to_owned();
        let job_path = path.clone();
        let current_generation = Arc::clone(&self.session.generation);
        let generation = current_generation.load(Ordering::Acquire);
        let event_proxy = self.event_proxy.clone();
        let (completion, job) =
            OneShotJob::new(AuxiliaryLoadContext { path, generation }, move || {
                let _ = event_proxy.send_event(UserEvent::Wake);
            });
        let source = self.current_source.clone();
        let scheduled = crate::decode::schedule_current_image_details(move || {
            let is_current = || current_generation.load(Ordering::Acquire) == generation;
            if !is_current() {
                return;
            }
            let fail_closed = || {
                (
                    Ok(AuxiliarySequence::None),
                    crate::image_info::ImageDetails::default(),
                    RatingObservation {
                        state: RatingState::Unreadable,
                        capability: RatingWriteCapability::UnsafeSource,
                    },
                )
            };
            let result = if let Some(source) = source.as_ref() {
                crate::image_info::run_within_witness_bracket(
                    source,
                    is_current,
                    || {
                        let sequence = Self::load_auxiliary_sequence_within_bracket(
                            &job_path,
                            source,
                            &current_generation,
                            generation,
                        );
                        if !is_current() {
                            return fail_closed();
                        }
                        let details =
                            crate::image_info::ImageDetails::load_from_source_within_witness_bracket(
                                &job_path, source, is_current,
                            );
                        if !is_current() {
                            return fail_closed();
                        }
                        let rating = crate::ratings::observe_source_within_witness_bracket(
                            source, &job_path, is_current,
                        );
                        (sequence, details, rating)
                    },
                    fail_closed,
                )
            } else {
                let details = crate::image_info::ImageDetails::load(&job_path);
                if !is_current() {
                    return;
                }
                let rating = RatingObservation {
                    state: RatingState::Unreadable,
                    capability: RatingWriteCapability::UnsafeSource,
                };
                Some((Ok(AuxiliarySequence::None), details, rating))
            };
            if let Some(payload) = result
                && is_current()
            {
                let _ = completion.complete(payload);
            }
        });
        match scheduled {
            Ok(()) => self.auxiliary_job = Some(job),
            Err(error) => {
                log::error!("failed to queue current-image details");
                let failed_path = job.into_context().path;
                self.fail_auxiliary_rating(&failed_path);
                self.show_toast(self.language.fill(
                    tr!("Image details unavailable: {error}"),
                    &[("error", &error.to_string())],
                ));
            }
        }
    }

    fn fail_auxiliary_rating(&mut self, path: &Path) {
        let rating = rating_after_auxiliary_disconnect();
        self.current_rating_capability = rating.capability;
        self.presented_rating = next_presented_rating(
            self.presented_rating,
            PresentedRatingTransition::Replace(rating.state),
        );
        if let Some(playlist) = self.playlist.as_mut() {
            playlist.set_rating(path, rating.state);
        }
        if self
            .compare
            .pending_rating
            .as_ref()
            .is_some_and(|(pending_path, _)| pending_path == path)
        {
            self.compare.pending_rating = None;
        }
    }

    fn poll_auxiliary_load(&mut self) {
        let Some(job) = self.auxiliary_job.as_ref() else {
            return;
        };
        let polled = job.poll();
        if matches!(polled, JobPoll::Pending) {
            return;
        }
        let context = self
            .auxiliary_job
            .take()
            .expect("auxiliary job exists after polling it")
            .into_context();
        if !presented_work_is_current(
            context.generation,
            &context.path,
            self.session.generation.load(Ordering::Acquire),
            self.session.selected_path.as_deref(),
            self.session.presented_path.as_deref(),
        ) {
            return;
        }
        let (result, details, rating) = match polled {
            JobPoll::Ready(result) => result,
            JobPoll::Disconnected => {
                log::error!("current-image details worker disconnected");
                self.fail_auxiliary_rating(&context.path);
                self.show_toast(Localized::from_translated_seam(
                    auxiliary_disconnect_message(self.language),
                ));
                self.request_redraw();
                return;
            }
            JobPoll::Pending => unreachable!("pending auxiliary result returned early"),
        };
        let path = context.path;
        self.image_details = Some(details);
        self.current_rating_capability = rating.capability;
        self.presented_rating = next_presented_rating(
            self.presented_rating,
            PresentedRatingTransition::Replace(rating.state),
        );
        if let Some(playlist) = self.playlist.as_mut() {
            playlist.set_rating(&path, rating.state);
        }
        if self.compare.is_active()
            && self
                .compare
                .pending_rating
                .as_ref()
                .is_some_and(|(pending_path, _)| pending_path == &path)
        {
            let (pending_path, assignment) = self
                .compare
                .pending_rating
                .take()
                .expect("pending compare rating exists");
            let still_valid = self.compare.focused_uploaded_path() == Some(pending_path.as_path())
                && self.session.selected_path.as_deref() == Some(pending_path.as_path())
                && !self.has_blocking_modal_for_rating()
                && rating_recovery_blocker(self.rating_recovery_unsettled).is_none()
                && !self.block_action_while_busy(BlockedAction::ChangeRating);
            if still_valid {
                self.apply_rating_assignment_with_observation(
                    pending_path,
                    assignment,
                    rating.state,
                    rating.capability,
                );
            }
        }
        if self.has_pixel_edits_blocking_sequence() {
            self.request_redraw();
            return;
        }
        self.install_auxiliary_sequence(result);
        self.request_redraw();
    }

    fn install_auxiliary_sequence(&mut self, result: Result<AuxiliarySequence, String>) {
        match result {
            Ok(AuxiliarySequence::Animation(animation)) => {
                let mut playback =
                    crate::animated::AnimationPlayback::new(animation, Instant::now());
                if self.renderer.as_ref().is_some_and(|renderer| {
                    !playback.all_frames_fit(|frame| renderer.required_preview(frame).is_none())
                }) {
                    self.show_toast(self.language.fill(
                        tr!("Animation unavailable; showing first frame: {error}"),
                        &[("error", "frames exceed the GPU preview limit")],
                    ));
                    return;
                }
                if self.sequence_presentation_suspended() {
                    playback.pause();
                }
                let image = playback.current_image();
                if let Err(error) = self.present_sequence_image(&image, true) {
                    self.show_toast(self.language.fill(
                        tr!("Animation unavailable; showing first frame: {error}"),
                        &[("error", error.as_str())],
                    ));
                    return;
                }
                self.animation = Some(playback);
            }
            Ok(AuxiliarySequence::Pages(pages)) => {
                if self.renderer.as_ref().is_some_and(|renderer| {
                    !pages.all_frames_fit(|frame| renderer.required_preview(frame).is_none())
                }) {
                    self.show_toast(self.language.fill(
                        tr!("Pages unavailable; showing the first image: {error}"),
                        &[("error", "frames exceed the GPU preview limit")],
                    ));
                    return;
                }
                let mut cursor = crate::pages::PageCursor::new(pages);
                if let Some(image) = self.current_image.as_ref() {
                    cursor.select_matching(image.width, image.height);
                }
                let image = cursor.current_image();
                let replace = self.current_image.as_ref().is_none_or(|current| {
                    current.width != image.width || current.height != image.height
                });
                if let Err(error) = self.present_sequence_image(&image, replace) {
                    self.show_toast(self.language.fill(
                        tr!("Pages unavailable; showing the first image: {error}"),
                        &[("error", error.as_str())],
                    ));
                    return;
                }
                self.pages = Some(cursor);
            }
            Ok(AuxiliarySequence::None) => {}
            Err(error) => {
                log::debug!("container sequence unavailable");
                self.show_toast(self.language.fill(
                    tr!("Container pages unavailable; showing the first image: {error}"),
                    &[("error", &error.clone())],
                ));
            }
        }
    }

    fn sequence_presentation_suspended(&self) -> bool {
        self.sequence_edit_blocked() || self.mosaic.is_active() || self.compare.is_active()
    }

    fn advance_animation(&mut self, now: Instant) {
        if self.sequence_presentation_suspended() {
            return;
        }
        let image = self
            .animation
            .as_mut()
            .and_then(|playback| playback.advance(now).then(|| playback.current_image()));
        let Some(image) = image else {
            return;
        };
        if let Err(error) = self.upload_realtime_image(&image) {
            self.animation = None;
            self.show_toast(self.language.fill(
                tr!("Animation stopped: {error}"),
                &[("error", &error.clone())],
            ));
            return;
        }
        self.set_current_image(Some(image));
        self.current_image_reuse = ImageReuseEligibility::Ineligible;
    }

    fn present_sequence_image(
        &mut self,
        image: &Arc<DecodedImage>,
        replace_displayed: bool,
    ) -> Result<(), String> {
        if !replace_displayed || self.sequence_presentation_suspended() {
            return Ok(());
        }
        self.upload_realtime_image(image)?;
        self.set_current_image(Some(Arc::clone(image)));
        self.current_image_reuse = ImageReuseEligibility::Ineligible;
        Ok(())
    }

    fn has_pixel_edits_blocking_sequence(&self) -> bool {
        self.unsaved_crop
            || self.heal.painting
            || self.heal.is_busy()
            || self.heal.history.has_applied_edits()
            || self.heal.history.can_redo()
    }

    fn crop_in_progress(&self) -> bool {
        self.crop_job.is_some()
            || self
                .preview_job
                .as_ref()
                .is_some_and(|job| job.context().kind == PresentationKind::Cropped)
    }

    fn sequence_edit_blocked(&self) -> bool {
        self.transform.is_cropping || self.heal.active || self.has_pixel_edits_blocking_sequence()
    }

    fn sequence_controls_enabled(&self) -> bool {
        !self.sequence_edit_blocked()
            && !self.mosaic.is_active()
            && !self.compare.is_active()
            && self.copy_job.is_none()
            && self.busy_blocker(ActiveModeAllowance::None).is_none()
    }

    fn step_sequence(&mut self, delta: isize) {
        if self.mosaic.is_active() || self.compare.is_active() {
            return;
        }
        if self.sequence_edit_blocked() {
            if self.animation.is_some() || self.pages.is_some() {
                self.show_toast(
                    self.language
                        .localize(crate::pages::edit_blocks_page_step_copy()),
                );
            }
            return;
        }
        if self.copy_job.is_some() {
            if self.animation.is_some() || self.pages.is_some() {
                self.show_toast(self.language.localize(tr!("Wait for image copy to finish")));
            }
            return;
        }
        if self.animation.is_some() || self.pages.is_some() {
            if self.block_action_while_busy(BlockedAction::Browse) {
                return;
            }
        } else {
            return;
        }
        let previous_size = self
            .current_image
            .as_ref()
            .map(|image| (image.width, image.height));
        let (stepped_animation, image) = if let Some(playback) = self.animation.as_mut() {
            if !playback.step(delta) {
                return;
            }
            (true, playback.current_image())
        } else if let Some(cursor) = self.pages.as_mut() {
            if !cursor.step(delta) {
                return;
            }
            (false, cursor.current_image())
        } else {
            return;
        };
        if let Err(error) = self.upload_realtime_image(&image) {
            if stepped_animation {
                self.animation = None;
            } else if let Some(cursor) = self.pages.as_mut() {
                let _ = cursor.step(-delta);
            }
            self.show_toast(self.language.fill(
                tr!("Could not show that page: {error}"),
                &[("error", &error.clone())],
            ));
            return;
        }
        let size_changed = previous_size
            .is_some_and(|(width, height)| width != image.width || height != image.height);
        self.set_current_image(Some(image));
        self.current_image_reuse = ImageReuseEligibility::Ineligible;
        if size_changed {
            self.fit_to_view();
        }
        self.request_redraw();
    }

    fn toggle_animation_playback(&mut self) {
        if self.animation.is_none() || self.mosaic.is_active() || self.compare.is_active() {
            return;
        }
        if self.sequence_edit_blocked() {
            self.show_toast(
                self.language
                    .localize(crate::pages::edit_blocks_page_step_copy()),
            );
            return;
        }
        if self.copy_job.is_some() {
            self.show_toast(self.language.localize(tr!("Wait for image copy to finish")));
            return;
        }
        if self.block_action_while_busy(BlockedAction::Browse) {
            return;
        }
        let image = self.animation.as_mut().map(|playback| {
            playback.toggle(Instant::now());
            playback.current_image()
        });
        let Some(image) = image else {
            return;
        };
        if let Err(error) = self.upload_realtime_image(&image) {
            self.animation = None;
            self.show_toast(self.language.fill(
                tr!("Animation stopped: {error}"),
                &[("error", &error.clone())],
            ));
            return;
        }
        self.set_current_image(Some(image));
        self.current_image_reuse = ImageReuseEligibility::Ineligible;
    }

    fn upload_realtime_image(&mut self, image: &DecodedImage) -> Result<(), String> {
        let Some(renderer) = self.renderer.as_mut() else {
            return Ok(());
        };
        if renderer.required_preview(image).is_some() {
            return Err("frames exceed the GPU preview limit".into());
        }
        renderer
            .set_image(image, None)
            .map_err(|error| error.to_string())?;
        self.current_preview = None;
        renderer.window().request_redraw();
        Ok(())
    }

    fn pause_animation(&mut self) {
        if let Some(playback) = self.animation.as_mut() {
            playback.pause();
        }
    }

    fn request_rating_assignment(&mut self, assignment: RatingAssignment) {
        if self.block_action_while_busy(BlockedAction::ChangeRating) {
            return;
        }
        if let Some(message) = rating_recovery_blocker(self.rating_recovery_unsettled) {
            self.show_status_toast(self.language.localize(message));
            return;
        }
        let (path, current_rating, capability) = if self.compare.is_active() {
            let Some(path) = self
                .compare
                .pair
                .as_ref()
                .and_then(|pair| {
                    self.playlist.as_ref().and_then(|playlist| {
                        crate::compare::focused_catalog_path(pair, &playlist.files)
                    })
                })
                .map(Path::to_path_buf)
            else {
                self.show_status_toast(
                    self.language
                        .localize(tr!("Open an image before assigning a rating")),
                );
                return;
            };
            let Some(source) = self.compare_focused_source(&path) else {
                if self.compare.unavailable_paths.contains(&path) {
                    let name = crate::prefetch::privacy_safe_file_name(&path);
                    self.show_status_toast(rating_key_refusal_message(
                        self.language,
                        crate::rating_state::RatingKeyRefusal::SelectedFailed,
                        &name,
                    ));
                } else {
                    self.show_status_toast(
                        self.language
                            .localize(tr!("Wait for the selected image to finish loading")),
                    );
                }
                return;
            };
            if self.session.presented_path.as_ref() == Some(&path) {
                if self.auxiliary_job.is_some() {
                    let _ = source;
                    self.compare.pending_rating = Some((path.clone(), assignment));
                    return;
                }
                (path, self.presented_rating, self.current_rating_capability)
            } else if let Some(observation) = self.compare.cached_observation(&path) {
                (path, observation.state, observation.capability)
            } else {
                let _ = source;
                self.compare.pending_rating = Some((path.clone(), assignment));
                self.ensure_compare_pane_observation(&path);
                return;
            }
        } else {
            let Some(path) = self.session.presented_path.clone() else {
                self.show_status_toast(
                    self.language
                        .localize(tr!("Open an image before assigning a rating")),
                );
                return;
            };
            let observation_status = if self.auxiliary_job.is_some() {
                crate::rating_state::RatingObservationStatus::Pending
            } else {
                crate::rating_state::RatingObservationStatus::Ready
            };
            if let Some(refusal) = rating_key_refusal(
                self.session.selected_path.as_ref() == Some(&path),
                self.current_source.is_some(),
                self.session.load_error.is_some(),
                observation_status,
            ) {
                let name = self
                    .session
                    .selected_path
                    .as_deref()
                    .map_or_default(crate::prefetch::privacy_safe_file_name);
                self.show_status_toast(rating_key_refusal_message(self.language, refusal, &name));
                return;
            }
            (path, self.presented_rating, self.current_rating_capability)
        };
        self.apply_rating_assignment_with_observation(path, assignment, current_rating, capability);
    }

    fn apply_rating_assignment_with_observation(
        &mut self,
        path: PathBuf,
        assignment: RatingAssignment,
        current_rating: RatingState,
        capability: RatingWriteCapability,
    ) {
        if assignment.expected_state() == current_rating {
            return;
        }
        match capability {
            RatingWriteCapability::WritableJpeg => {}
            RatingWriteCapability::ReadOnlyFormat => {
                self.show_status_toast(self.language.localize(tr!(
                    "This image's rating is read-only in viewr. The file was not changed."
                )));
                return;
            }
            RatingWriteCapability::UnsupportedMetadata => {
                self.show_status_toast(self.language.localize(tr!(
                    "This image has unsupported rating metadata. The file was not changed."
                )));
                return;
            }
            RatingWriteCapability::UnsafeSource => {
                self.show_status_toast(self.language.localize(tr!(
                    "viewr could not verify this image's source safely. The file was not changed."
                )));
                return;
            }
            RatingWriteCapability::ObservationFailed => {
                self.show_status_toast(self.language.localize(tr!("The rating could not be read. Close and reopen viewr before changing this file.")));
                return;
            }
        }
        let pending = PendingRatingWrite { path, assignment };
        if self.rating_write_disclosed {
            let _ = self.start_rating_write(&pending);
        } else {
            self.pending_rating_write = Some(pending);
            self.request_redraw();
        }
    }

    fn confirm_rating_disclosure(&mut self) {
        let Some(pending) = self.pending_rating_write.take() else {
            return;
        };
        if self.start_rating_write(&pending) {
            self.rating_write_disclosed = true;
        }
    }

    fn cancel_rating_disclosure(&mut self) {
        self.pending_rating_write = None;
        self.request_redraw();
    }

    fn start_rating_write(&mut self, pending: &PendingRatingWrite) -> bool {
        if self.block_action_while_busy(BlockedAction::ChangeRating) {
            return false;
        }
        if let Some(message) = rating_recovery_blocker(self.rating_recovery_unsettled) {
            self.show_status_toast(self.language.localize(message));
            return false;
        }
        let target_presented = if self.compare.is_active() {
            self.compare.focused_uploaded_path() == Some(pending.path.as_path())
        } else {
            self.session.presented_path.as_ref() == Some(&pending.path)
        };
        if !rating_write_target_is_current(
            self.session.selected_path.as_ref() == Some(&pending.path),
            target_presented,
        ) {
            self.show_status_toast(self.language.localize(tr!(
                "The selected image changed before the rating could be saved"
            )));
            return false;
        }
        let source = if self.compare.is_active() {
            self.compare_focused_source(&pending.path)
        } else {
            self.current_source.clone()
        };
        let Some(source) = source else {
            self.show_status_toast(
                self.language
                    .localize(tr!("Wait for the selected image to finish loading")),
            );
            return false;
        };
        let path = pending.path.clone();
        let assignment = pending.assignment;
        let (sender, receiver) = mpsc::channel();
        let event_proxy = self.event_proxy.clone();
        let job_path = path.clone();
        let spawned = std::thread::Builder::new()
            .name("viewr-rating-write".into())
            .spawn(move || {
                // Drop order: `_wake` drops after `sender`, waking the event loop
                // even if the worker panics before completing.
                let _wake = WakeOnDrop(event_proxy);
                let sender = sender;
                let result = crate::ratings::write_rating(&job_path, &source, assignment);
                let _ = sender.send(result);
            });
        if let Ok(join) = spawned {
            self.rating_write_worker = Some(RatingWriteWorker {
                path,
                assignment,
                result_rx: receiver,
                join,
            });
            self.show_toast(self.language.localize(tr!("Saving rating...")));
            true
        } else {
            self.show_status_toast(self.language.localize(tr!(
                "Could not save the rating safely. The previous rating is unchanged."
            )));
            false
        }
    }

    /// Next catalog index after an accepted rating, when the session asks for it.
    fn next_rating_advance(&self, written: &std::path::Path) -> Option<usize> {
        let playlist = self.playlist.as_ref()?;
        next_index_after_accepted_rating(
            self.advance_after_rating,
            self.session.selected_path.as_deref() == Some(written),
            self.mosaic.is_active() || self.compare.is_active(),
            playlist.visible_projection(),
            playlist.catalog_index(),
        )
    }

    fn poll_rating_write(&mut self, event_loop: &ActiveEventLoop) {
        let Some(worker) = self.rating_write_worker.as_ref() else {
            return;
        };
        let terminal = match poll_worker(&worker.result_rx) {
            WorkerPoll::Pending => return,
            WorkerPoll::Ready(result) => RatingWriteTerminal::Completed(result),
            WorkerPoll::Disconnected => RatingWriteTerminal::Disconnected,
        };
        let worker = self
            .rating_write_worker
            .take()
            .expect("rating worker exists after reaching terminal channel state");
        let worker_panicked = worker.join.join().is_err();
        if worker_panicked {
            log::error!("rating write worker panicked after terminal channel state");
        }
        let result = reconcile_rating_write(terminal, worker_panicked);
        self.record_file_work_result(result.is_ok());
        let close_disposition = rating_close_disposition(
            std::mem::take(&mut self.close_after_rating_write),
            result.as_ref().err().copied(),
        );
        let presented_is_written = self.session.presented_path.as_ref() == Some(&worker.path);
        let view = settled_write_view(
            presented_is_written,
            self.session.selected_path.as_ref() == Some(&worker.path),
            self.session.is_loading() || self.preview_job.is_some(),
        );
        match result {
            Ok(verified) => {
                self.adopt_verified_rating_write(
                    &worker.path,
                    worker.assignment,
                    verified,
                    presented_is_written,
                    view,
                );
            }
            Err(error) => {
                log::warn!("rating write failed: {error}");
                if error == RatingWriteError::RecoveryFailed {
                    self.rating_recovery_unsettled = next_rating_recovery_state(
                        self.rating_recovery_unsettled,
                        RatingRecoveryTransition::MarkUnsettled,
                    );
                    // Browsing may have moved on and retained the old decode;
                    // the file's state is unknown wherever the view now is.
                    self.remove_prefetched_image(&worker.path);
                    if let Some(playlist) = self.playlist.as_mut() {
                        playlist.set_rating(&worker.path, RatingState::Unreadable);
                    }
                    if self.session.presented_path.as_ref() == Some(&worker.path) {
                        self.current_source = None;
                        self.current_rating_capability = RatingWriteCapability::UnsafeSource;
                        self.current_image_reuse = ImageReuseEligibility::Ineligible;
                        self.presented_rating = next_presented_rating(
                            self.presented_rating,
                            PresentedRatingTransition::Replace(RatingState::Unreadable),
                        );
                    }
                    if self.compare.is_active() {
                        for uploaded in &mut self.compare.uploaded_paths {
                            if uploaded.as_deref() == Some(worker.path.as_path()) {
                                *uploaded = None;
                            }
                        }
                        self.compare.clear_cached_observation(&worker.path);
                        self.compare.unavailable_paths.insert(worker.path.clone());
                        self.sync_compare_after_catalog_change();
                        self.sync_compare_gpu();
                    }
                }
                self.show_status_toast(Localized::from_translated_seam(
                    rating_write_failure_message(self.language, error),
                ));
            }
        }
        if view == SettledWriteView::ReloadSelected {
            // The pending load read the file or a cached decode before the
            // write settled, so it restarts from the settled file.
            self.remove_prefetched_image(&worker.path);
            self.spawn_refreshed_image_load(worker.path.clone());
        }
        self.kick_prefetch();
        self.request_redraw();
        if matches!(close_disposition, RatingCloseDisposition::Exit) {
            event_loop.exit();
        }
    }

    fn toggle_pair_raw_jpeg(&mut self) {
        if self.block_action_while_busy(BlockedAction::ChangeRatingFilter) {
            return;
        }
        self.pair_raw_jpeg = !self.pair_raw_jpeg;
        let selection = self
            .playlist
            .as_mut()
            .map(|playlist| playlist.set_pair_raw_jpeg(self.pair_raw_jpeg));
        let hidden = self
            .playlist
            .as_ref()
            .map_or(0, Playlist::hidden_raw_twin_count);
        if let Some(selection) = selection {
            self.apply_filter_selection(selection);
        }
        let message = if !self.pair_raw_jpeg {
            self.language
                .localize(tr!("Showing all RAW and JPEG files separately"))
        } else if hidden == 0 {
            self.language
                .localize(tr!("Showing RAW+JPEG pairs once for this session"))
        } else if hidden == 1 {
            self.language.localize(tr!(
                "Showing RAW+JPEG pairs once (1 RAW twin hidden; ratings apply to JPEG only)"
            ))
        } else {
            let count_text = hidden.to_string();
            self.language.fill(
                tr!("Showing RAW+JPEG pairs once ({count} RAW twins hidden; ratings apply to JPEG only)"),
                &[("count", count_text.as_str())],
            )
        };
        self.show_toast(message);
    }

    fn set_rating_filter(&mut self, filter: RatingFilter) {
        if self.block_action_while_busy(BlockedAction::ChangeRatingFilter) {
            return;
        }
        let worker_active = self.rating_scan_worker.is_some();
        let selection = if let Some(playlist) = self.playlist.as_mut() {
            if filter == RatingFilter::All {
                playlist.show_all()
            } else {
                playlist.set_filter(filter)
            }
        } else {
            return;
        };
        let has_loading_ratings = self
            .playlist
            .as_ref()
            .is_some_and(Playlist::has_loading_ratings);
        match rating_discovery_transition(filter, worker_active, has_loading_ratings) {
            RatingDiscoveryTransition::Apply => {}
            RatingDiscoveryTransition::Start => {
                let was_overview = self.compare.is_active() || self.mosaic.is_active();
                let cached_selected = was_overview
                    .then(|| self.session.selected_path.clone())
                    .flatten()
                    .and_then(|path| {
                        self.take_prefetched_image(&path)
                            .map(|loaded| (path, loaded))
                    });
                if self.compare.is_active() {
                    self.clear_two_up_compare();
                }
                if self.mosaic.is_active() {
                    self.clear_full_image_mosaic();
                }
                if was_overview {
                    self.ensure_selected_loaded_after_overview_exit(cached_selected);
                }
                self.start_rating_discovery();
                self.request_redraw();
                return;
            }
            RatingDiscoveryTransition::KeepRunning => {
                let was_overview = self.compare.is_active() || self.mosaic.is_active();
                let cached_selected = was_overview
                    .then(|| self.session.selected_path.clone())
                    .flatten()
                    .and_then(|path| {
                        self.take_prefetched_image(&path)
                            .map(|loaded| (path, loaded))
                    });
                if self.compare.is_active() {
                    self.clear_two_up_compare();
                }
                if self.mosaic.is_active() {
                    self.clear_full_image_mosaic();
                }
                if was_overview {
                    self.ensure_selected_loaded_after_overview_exit(cached_selected);
                }
                self.request_redraw();
                return;
            }
            RatingDiscoveryTransition::CancelAndApply => {
                if let Some(worker) = self.rating_scan_worker.take() {
                    worker.cancel.store(true, Ordering::Release);
                }
            }
        }
        self.apply_filter_selection(selection);
    }

    fn start_rating_discovery(&mut self) {
        let Some(playlist) = self.playlist.as_ref() else {
            return;
        };
        let started = Instant::now();
        let files = playlist
            .files_with_provenance()
            .map(|(path, provenance)| (path.to_owned(), provenance))
            .collect::<Vec<_>>();
        if let Some(probe) = self.performance_probe.as_mut() {
            probe.rating_scan_started = Some(started);
            probe.rating_scan_prepare = started.elapsed();
        }
        let generation = self.rating_generation;
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (sender, receiver) = mpsc::channel();
        let event_proxy = self.event_proxy.clone();
        let profile = self.performance_probe.is_some();
        let spawned = std::thread::Builder::new()
            .name("viewr-rating-scan".into())
            .spawn(move || {
                let _wake = WakeOnDrop(event_proxy);
                let sender = sender;
                let scan_started = Instant::now();
                let result = if profile {
                    crate::ratings::scan_folder_ratings_with_stages_while(
                        files,
                        || !worker_cancel.load(Ordering::Acquire),
                        crate::decode::max_concurrent_file_decodes(),
                    )
                    .map(|(ratings, stages)| (ratings, Some(stages)))
                } else {
                    crate::ratings::scan_folder_ratings_while(
                        files,
                        || !worker_cancel.load(Ordering::Acquire),
                        crate::decode::max_concurrent_file_decodes(),
                    )
                    .map(|ratings| (ratings, None))
                };
                if let Some((ratings, stages)) = result {
                    let _ = sender.send(RatingScanCompletion {
                        ratings,
                        worker_duration: scan_started.elapsed(),
                        stages,
                    });
                }
            });
        if spawned.is_ok() {
            self.rating_scan_worker = Some(RatingScanWorker {
                generation,
                cancel,
                result_rx: receiver,
            });
        } else {
            if let Some(selection) = self.playlist.as_mut().map(Playlist::show_all) {
                self.apply_filter_selection(selection);
            }
            self.show_status_toast(self.language.localize(tr!(
                "Could not finish reading folder ratings. Showing all images."
            )));
        }
    }

    fn poll_rating_discovery(&mut self) {
        // A completed scan re-applies the rating filter, which can move or
        // clear the selection. Keep the result queued while a rating write or
        // exclusive edit/save/curation workflow is active so in-progress work
        // is never torn down mid-action.
        if self.rating_write_worker.is_some()
            || self.transform.is_cropping
            || self.crop_in_progress()
            || self.heal.active
            || self.heal.is_busy()
            || self.heal.painting
            || self.save_transaction_active()
            || self.curation_worker.is_some()
        {
            return;
        }
        let Some(worker) = self.rating_scan_worker.as_ref() else {
            return;
        };
        let completed = match worker.result_rx.try_recv() {
            Ok(result) => Some(Ok(result)),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(())),
        };
        let Some(completed) = completed else {
            return;
        };
        let worker = self
            .rating_scan_worker
            .take()
            .expect("rating scan exists after polling it");
        if worker.generation != self.rating_generation {
            return;
        }
        let Ok(RatingScanCompletion {
            ratings,
            worker_duration,
            stages,
        }) = completed
        else {
            if let Some(probe) = self.performance_probe.as_mut() {
                probe.rating_scan_failed = true;
            }
            if let Some(selection) = self.playlist.as_mut().map(Playlist::show_all) {
                self.apply_filter_selection(selection);
            }
            self.show_status_toast(self.language.localize(tr!(
                "Could not finish reading folder ratings. Showing all images."
            )));
            return;
        };
        let apply_started = Instant::now();
        let selection = if let Some(playlist) = self.playlist.as_mut() {
            let filter = playlist.filter();
            playlist.set_discovered_ratings(&ratings);
            if let Some(path) = self.session.presented_path.as_deref()
                && let Some(rating) = playlist.rating_for_known_path(path)
            {
                self.presented_rating = next_presented_rating(
                    self.presented_rating,
                    PresentedRatingTransition::Replace(rating),
                );
            }
            playlist.set_filter(filter)
        } else {
            return;
        };
        self.apply_filter_selection(selection);
        if let Some(probe) = self.performance_probe.as_mut() {
            probe.rating_scan_worker = Some(worker_duration);
            probe.rating_scan_stages = stages;
            probe.rating_scan_apply = Some(apply_started.elapsed());
            probe.rating_scan_total = probe.rating_scan_started.map(|start| start.elapsed());
        }
    }

    fn ensure_selected_loaded_after_overview_exit(
        &mut self,
        cached_selected: Option<(PathBuf, LoadedImage)>,
    ) {
        if self.session.is_loading() {
            return;
        }
        let Some(path) = self.session.selected_path.clone() else {
            return;
        };
        if self.session.presented_path.as_deref() == Some(path.as_path()) {
            self.session.clear_load_error();
            return;
        }
        let cached = cached_selected
            .and_then(|(cached_path, loaded)| (cached_path == path).then_some(loaded));
        self.transform = Transform::default();
        self.spawn_image_load_with_cached(path, cached, false, false);
    }

    fn apply_filter_selection(&mut self, selection: FilterSelection) {
        if filter_selection_changes_source(selection, self.current_image.is_some()) {
            self.cancel_save_overwrite_for_source_change();
            self.cancel_rating_disclosure_for_source_change();
        }
        match selection {
            FilterSelection::Stay => {
                let in_overview = self.compare.is_active() || self.mosaic.is_active();
                let needs_selected_load = self.current_image.is_none()
                    || (!in_overview
                        && !self.session.is_loading()
                        && self.session.selected_path.is_some()
                        && self.session.presented_path.as_deref()
                            != self.session.selected_path.as_deref());
                if needs_selected_load
                    && let Some(path) = self
                        .playlist
                        .as_ref()
                        .and_then(|playlist| playlist.files.get(playlist.index))
                        .cloned()
                {
                    self.session.selected_path = Some(path.clone());
                    self.spawn_image_load(path);
                }
            }
            FilterSelection::Select(index) => self.go_to_index(index),
            FilterSelection::Empty => {
                self.reset_prefetch_for_playlist_change();
                self.cancel_pending_image_load();
                self.session.selected_path = None;
                self.invalidate_displayed_image();
            }
        }
        self.sync_collage_after_catalog_change();
        self.kick_prefetch();
        self.request_redraw();
    }

    fn discard_animation_for_pixel_edit(&mut self) {
        self.animation = None;
        self.pages = None;
    }

    fn cancel_pending_image_load(&mut self) {
        self.dng_recovery_generation = None;
        self.session.cancel_pending_load();
        self.preview_job = None;
        self.preview_load_retry_blocked = false;
    }

    fn retry_current_image_load(&mut self) {
        if let Some(message) = preview_retry_blocker(self.language, self.preview_load_retry_blocked)
        {
            self.show_toast(Localized::from_translated_seam(message));
            return;
        }
        if self.block_action_while_curating(BlockedAction::RetryImageLoad) {
            return;
        }
        let Some(path) = self.session.selected_path.clone() else {
            return;
        };
        match foreground_retry_plan(self.session.selected_missing) {
            ForegroundRetryPlan::LoadSelected => self.spawn_image_load(path),
            ForegroundRetryPlan::LoadAndScanFolder => self.load_and_scan(path),
        }
        self.request_redraw();
    }

    fn reload_current_image(&mut self) {
        use crate::file_coherence::ReloadStartBlocker;

        if self.is_clipboard_image {
            self.show_toast(
                self.language
                    .localize(tr!("Clipboard image is not saved on disk yet")),
            );
            return;
        }
        if self.block_action_while_curating(BlockedAction::ReloadFile) {
            return;
        }
        if let Some(blocker) = crate::file_coherence::reload_start_blocker([
            (self.heal.is_busy() || self.heal.painting).then_some(ReloadStartBlocker::SpotHeal),
            self.crop_job.is_some().then_some(ReloadStartBlocker::Crop),
            self.save_transaction_active()
                .then_some(ReloadStartBlocker::Save),
            self.rating_write_worker
                .is_some()
                .then_some(ReloadStartBlocker::RatingWrite),
            self.rating_scan_worker
                .is_some()
                .then_some(ReloadStartBlocker::RatingDiscovery),
            (self.session.is_loading() || self.preview_job.is_some())
                .then_some(ReloadStartBlocker::ImagePreparation),
        ]) {
            self.show_toast(Localized::from_translated_seam(
                crate::file_coherence::reload_start_blocker_message(self.language, blocker),
            ));
            return;
        }
        let Some(path) = self.current_loaded_path().map(Path::to_owned) else {
            if !self.compare.is_active()
                && !self.mosaic.is_active()
                && self.session.load_error.is_some()
                && let Some(selected) = self.session.selected_path.clone()
            {
                if self.session.selected_missing {
                    self.retry_current_image_load();
                } else {
                    if let Some(message) =
                        preview_retry_blocker(self.language, self.preview_load_retry_blocked)
                    {
                        self.show_toast(Localized::from_translated_seam(message));
                        return;
                    }
                    self.remove_prefetched_image(&selected);
                    self.spawn_refreshed_image_load(selected);
                    self.request_redraw();
                }
            }
            return;
        };
        self.cancel_open_with_check();
        self.cancel_save_overwrite_for_source_change();
        self.cancel_rating_disclosure_for_source_change();

        // A reload is an explicit disk refresh. Drop any speculative copy,
        // invalidate older speculative work, and remove the stale filmstrip
        // texture. Keep the last good pixels presented while the replacement
        // decodes in the foreground.
        self.remove_prefetched_image(&path);
        self.prefetch_schedule.reset();
        self.thumbnail_schedule.reset();
        self.thumb_textures.remove(&path);
        self.transform = Transform::default();
        self.current_image_reuse = ImageReuseEligibility::Ineligible;
        self.spawn_refreshed_image_load(path);
        self.show_toast(self.language.localize(tr!("Reloading file from disk")));
        self.request_redraw();
    }

    fn open_current_with(&mut self) {
        if self.is_clipboard_image {
            self.show_toast(
                self.language
                    .localize(tr!("Clipboard image is not saved on disk yet")),
            );
            return;
        }
        if self.block_action_while_busy(BlockedAction::OpenInAnotherApp) {
            return;
        }
        let Some(path) = self.current_loaded_path().map(Path::to_owned) else {
            self.show_toast(self.language.localize(tr!(
                "Open With requires the current image to finish loading"
            )));
            return;
        };
        let Some(source) = self.current_source.as_ref().map(Arc::clone) else {
            self.show_toast(
                self.language
                    .localize(tr!("Could not verify the current source for Open With")),
            );
            return;
        };
        let generation = self.session.generation.load(Ordering::Acquire);
        let current_generation = Arc::clone(&self.session.generation);
        let cancel = Arc::new(AtomicBool::new(false));
        let context = OpenWithContext {
            path: path.clone(),
            generation,
            cancel: Arc::clone(&cancel),
        };
        let event_proxy = self.event_proxy.clone();
        let (completion, job) = OneShotJob::new(context, move || {
            let _ = event_proxy.send_event(UserEvent::Wake);
        });
        let spawn = std::thread::Builder::new()
            .name("viewr-open-with-check".into())
            .spawn(move || {
                let keep_going = || {
                    !cancel.load(Ordering::Acquire)
                        && current_generation.load(Ordering::Acquire) == generation
                };
                #[cfg(target_os = "linux")]
                let output = source.open_verified_file_while(&path, keep_going);
                #[cfg(not(target_os = "linux"))]
                let output = source.matches_path_while(&path, keep_going);
                let _ = completion.complete(output);
            });
        if spawn.is_err() {
            self.show_toast(
                self.language
                    .localize(tr!("Could not start source verification for Open With")),
            );
            return;
        }
        self.open_with_job = Some(job);
        self.show_toast(
            self.language
                .localize(tr!("Verifying source for Open With")),
        );
    }

    fn cancel_open_with_check(&mut self) {
        if let Some(job) = self.open_with_job.take() {
            job.context().cancel.store(true, Ordering::Release);
        }
    }

    fn finish_open_with_check(&mut self) {
        let Some(job) = self.open_with_job.as_ref() else {
            return;
        };
        let polled = job.poll();
        if matches!(polled, JobPoll::Pending) {
            return;
        }
        let context = self
            .open_with_job
            .take()
            .expect("Open With job exists after terminal poll")
            .into_context();
        if !loaded_work_is_current(
            context.generation,
            &context.path,
            self.session.generation.load(Ordering::Acquire),
            self.current_loaded_path(),
        ) {
            return;
        }
        let output = match polled {
            JobPoll::Ready(output) => output,
            JobPoll::Disconnected => {
                self.show_toast(
                    self.language
                        .localize(tr!("Could not finish source verification for Open With")),
                );
                return;
            }
            JobPoll::Pending => unreachable!("pending Open With check returned early"),
        };
        #[cfg(target_os = "linux")]
        let (source_match, verified_file) = match output {
            Ok(file) => (crate::fs::ImageSourceMatch::Same, Some(file)),
            Err(status) => (status, None),
        };
        #[cfg(not(target_os = "linux"))]
        let source_match = output;
        match source_match {
            crate::fs::ImageSourceMatch::Same => {}
            crate::fs::ImageSourceMatch::Changed | crate::fs::ImageSourceMatch::Missing => {
                self.show_toast(
                    self.language
                        .localize(tr!("Source changed on disk. Press F5 before Open With")),
                );
                return;
            }
            crate::fs::ImageSourceMatch::Unsupported => {
                self.show_toast(self.language.localize(tr!(
                    "Open With is unavailable for this linked or unsupported source"
                )));
                return;
            }
            crate::fs::ImageSourceMatch::Unavailable => {
                self.show_toast(
                    self.language
                        .localize(tr!("Could not verify the current source for Open With")),
                );
                return;
            }
        }
        #[cfg(target_os = "linux")]
        if let Some(file) = verified_file {
            self.start_linux_open_with_dialog(context.path, file);
        }
        #[cfg(not(target_os = "linux"))]
        self.show_open_with_dialog(&context.path);
    }

    #[cfg(target_os = "linux")]
    fn start_linux_open_with_dialog(&mut self, path: PathBuf, file: std::fs::File) {
        self.context_menu_pos = None;
        let (wait, registration) = crate::open_with::PortalWait::new();
        let event_proxy = self.event_proxy.clone();
        let (completion, job) = OneShotJob::new((path, wait), move || {
            let _ = event_proxy.send_event(UserEvent::Wake);
        });
        let spawn = std::thread::Builder::new()
            .name("viewr-open-with-portal".into())
            .spawn(move || {
                let outcome = crate::open_with::show_open_with_dialog(&file, registration);
                let _ = completion.complete(outcome);
            });
        if spawn.is_err() {
            self.apply_open_with_outcome(crate::open_with::OpenWithOutcome::Failed, false);
            return;
        }
        // Replace-latest ensures a stalled portal thread cannot permanently
        // wedge subsequent Open With requests for the rest of the session.
        self.open_with_dialog_job = Some(job);
    }

    #[cfg(target_os = "linux")]
    fn finish_open_with_dialog(&mut self) {
        let Some(job) = self.open_with_dialog_job.as_ref() else {
            return;
        };
        let polled = job.poll();
        if matches!(polled, JobPoll::Pending) {
            return;
        }
        let (path, _) = self
            .open_with_dialog_job
            .take()
            .expect("Open With portal job exists after terminal poll")
            .into_context();
        let outcome = match polled {
            JobPoll::Ready(outcome) => outcome,
            JobPoll::Disconnected => crate::open_with::OpenWithOutcome::Failed,
            JobPoll::Pending => unreachable!("pending Open With portal job returned early"),
        };
        let same_current = self.current_loaded_path() == Some(path.as_path());
        self.apply_open_with_outcome(outcome, same_current);
    }

    #[cfg(not(target_os = "linux"))]
    fn show_open_with_dialog(&mut self, path: &Path) {
        self.context_menu_pos = None;
        let outcome = {
            #[cfg(target_os = "windows")]
            {
                use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
                let parent = self
                    .renderer
                    .as_ref()
                    .and_then(|renderer| renderer.window().window_handle().ok())
                    .and_then(|handle| match handle.as_raw() {
                        RawWindowHandle::Win32(handle) => {
                            Some(handle.hwnd.get() as windows_sys::Win32::Foundation::HWND)
                        }
                        _ => None,
                    })
                    .unwrap_or(std::ptr::null_mut());
                crate::open_with::show_open_with_dialog(path, parent)
            }
            #[cfg(not(target_os = "windows"))]
            {
                crate::open_with::show_open_with_dialog(path, self.language)
            }
        };
        self.apply_open_with_outcome(outcome, true);
    }

    fn apply_open_with_outcome(
        &mut self,
        outcome: crate::open_with::OpenWithOutcome,
        mark_external_edit: bool,
    ) {
        match outcome {
            crate::open_with::OpenWithOutcome::Launched => {
                if mark_external_edit {
                    self.external_edit_pending = true;
                }
                self.show_toast(self.language.localize(tr!(
                    "Source opened in another app. Changes reload when that is safe"
                )));
            }
            crate::open_with::OpenWithOutcome::Cancelled => {
                self.show_toast(self.language.localize(tr!("Open With canceled")));
            }
            crate::open_with::OpenWithOutcome::InvalidPath => {
                log::error!("Open With rejected an invalid path");
                self.show_toast(
                    self.language
                        .localize(tr!("Could not open the app chooser")),
                );
            }
            crate::open_with::OpenWithOutcome::Failed => {
                log::error!("Open With chooser failed");
                self.show_toast(
                    self.language
                        .localize(tr!("Could not open the app chooser")),
                );
            }
        }
    }

    fn start_coherence_watch(&mut self) {
        self.stop_coherence_watch();
        self.last_coherence_action = None;
        if self.is_clipboard_image {
            return;
        }
        if !crate::file_coherence::watch_can_start(
            self.current_image.is_some(),
            self.current_source.is_some(),
            self.session.presented_path.as_deref() == self.session.selected_path.as_deref()
                && self.session.selected_path.is_some(),
        ) {
            return;
        }
        let Some(path) = self.current_loaded_path().map(Path::to_owned) else {
            return;
        };
        let Some(source) = self.current_source.clone() else {
            return;
        };
        let folder = path.parent().map(Path::to_owned);
        // Avoid synchronous full directory enumeration on the UI thread. The background
        // coherence thread initializes its own baseline stamp on its first tick.
        let folder_stamp = None;
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let latest = Arc::new(Mutex::new(None));
        let worker_latest = Arc::clone(&latest);
        let event_proxy = self.event_proxy.clone();
        let watch_path = path.clone();
        let spawn = std::thread::Builder::new()
            .name("viewr-file-coherence".into())
            .spawn(move || {
                run_coherence_watch(
                    path,
                    source,
                    folder,
                    folder_stamp,
                    worker_cancel,
                    worker_latest,
                    event_proxy,
                );
            });
        if spawn.is_ok() {
            self.coherence_watch = Some(CoherenceWatch {
                path: watch_path,
                cancel,
                latest,
            });
        }
    }

    fn stop_coherence_watch(&mut self) {
        if let Some(watch) = self.coherence_watch.take() {
            watch.cancel.store(true, Ordering::Release);
        }
    }

    fn poll_coherence_watch(&mut self) {
        let Some(watch) = self.coherence_watch.as_ref() else {
            return;
        };
        let watch_path = watch.path.clone();
        let busy = crate::file_coherence::SessionBusy {
            loading: self.session.is_loading() || self.preview_job.is_some(),
            saving: self.save_transaction_active(),
            healing: self.heal.is_busy() || self.heal.painting,
            cropping: self.crop_job.is_some() || self.resize_job.is_some(),
            curating: self.curation_worker.is_some(),
            rating: self.rating_write_worker.is_some() || self.rating_scan_worker.is_some(),
        };
        if crate::file_coherence::session_is_busy(busy) {
            // Keep any pending observation queued until the busy operation ends
            // so external disk changes are never silently discarded.
            return;
        }
        let applies = crate::file_coherence::watch_applies(self.current_loaded_path(), &watch_path)
            || ((self.compare.is_active() || self.mosaic.is_active())
                && self.session.presented_path.as_deref() == Some(watch_path.as_path()));
        if !applies {
            return;
        }
        let observation = watch
            .latest
            .lock()
            .ok()
            .and_then(|mut latest| latest.take());
        let Some(observation) = observation else {
            return;
        };
        let facts = crate::file_coherence::CoherenceFacts::from_observation(
            observation,
            crate::file_coherence::UnsavedEdits {
                cropping: self.transform.is_cropping || self.crop_job.is_some(),
                applied_crop: self.unsaved_crop,
                heal_pending: self.heal.active
                    || self.heal.is_busy()
                    || self.heal.painting
                    || self.heal.history.has_applied_edits(),
                rotated_or_flipped: self.transform.rotation_steps.rem_euclid(4) != 0
                    || self.transform.flip_h
                    || self.transform.flip_v,
            },
            busy,
        );
        self.apply_coherence_action(crate::file_coherence::coalesce(
            crate::file_coherence::CoherenceAction::Ignore,
            crate::file_coherence::decide(facts),
        ));
    }

    fn apply_coherence_action(&mut self, action: crate::file_coherence::CoherenceAction) {
        use crate::file_coherence::CoherenceAction;
        let announce = crate::file_coherence::should_announce(self.last_coherence_action, action);
        if !matches!(action, CoherenceAction::Ignore) {
            self.last_coherence_action = Some(action);
        }
        match action {
            CoherenceAction::Ignore => {}
            CoherenceAction::RemindReload => {
                self.external_edit_pending = true;
                if announce {
                    self.show_toast(Localized::from_translated_seam(
                        crate::file_coherence::reload_reminder_copy(self.language),
                    ));
                }
            }
            CoherenceAction::ReloadCurrent => self.reload_current_from_disk_quietly(),
            CoherenceAction::ReloadAndRescan => {
                self.reload_current_from_disk_quietly();
                self.refresh_folder_membership();
            }
            CoherenceAction::CurrentGone => {
                self.cancel_rating_disclosure_for_source_change();
                self.external_edit_pending = false;
                self.source_gone = true;
                if announce {
                    self.show_toast(Localized::from_translated_seam(
                        crate::file_coherence::current_gone_copy(self.language),
                    ));
                }
            }
            CoherenceAction::RescanFolder => self.refresh_folder_membership(),
            CoherenceAction::RemindAndRescan => {
                self.cancel_rating_disclosure_for_source_change();
                self.external_edit_pending = true;
                if announce {
                    self.show_toast(Localized::from_translated_seam(
                        crate::file_coherence::reload_reminder_copy(self.language),
                    ));
                }
                self.refresh_folder_membership();
            }
            CoherenceAction::GoneAndRescan => {
                self.cancel_rating_disclosure_for_source_change();
                self.external_edit_pending = false;
                self.pending_gone_notice = true;
                self.refresh_folder_membership();
            }
        }
    }

    fn reload_current_from_disk_quietly(&mut self) {
        if let Some(path) = self.current_loaded_path().map(Path::to_owned) {
            self.remove_prefetched_image(&path);
            self.prefetch_schedule.reset();
            self.thumb_textures.remove(&path);
            self.current_image_reuse = ImageReuseEligibility::Ineligible;
            self.spawn_refreshed_image_load(path);
            return;
        }
        if (self.compare.is_active() || self.mosaic.is_active())
            && let Some(presented) = self.session.presented_path.clone()
        {
            // Keep any rating disclosure or pending Compare rating belonging to
            // a DIFFERENT focused photo when only the unfocused presented image
            // changed on disk.
            let preserved_pending_rating_write = self
                .pending_rating_write
                .take_if(|pending| pending.path != presented);
            let preserved_compare_pending_rating = self
                .compare
                .pending_rating
                .take_if(|(pending_path, _)| pending_path != &presented);
            self.invalidate_displayed_image();
            self.pending_rating_write = preserved_pending_rating_write;
            self.compare.pending_rating = preserved_compare_pending_rating;
            self.remove_prefetched_image(&presented);
            self.prefetch_schedule.allow(&presented);
            self.thumb_textures.remove(&presented);
            if self.compare.is_active() {
                self.prefetch
                    .set_limits(2, crate::compare::compare_neighbor_budget(0));
                self.compare.memory_limited = false;
                for slot in 0..2 {
                    if self.compare.pane_paths[slot].as_deref() == Some(presented.as_path()) {
                        self.compare.uploaded_paths[slot] = None;
                        self.compare.observe_jobs[slot] = None;
                        self.compare.clear_slot_preview(slot);
                        self.compare.clear_cached_observation(&presented);
                        self.compare.unavailable_paths.remove(&presented);
                        if let Some(renderer) = self.renderer.as_mut() {
                            renderer.clear_mosaic_image(slot);
                        }
                    }
                }
                self.sync_compare_gpu();
            } else if self.mosaic.is_active() {
                if let Some(page) = self.mosaic.page.as_ref() {
                    self.prefetch
                        .set_limits(page.page_size, crate::mosaic::MAX_CACHE_BYTES);
                }
                self.mosaic.memory_limited = false;
                for (slot, candidate) in self.mosaic.page_paths.iter().enumerate() {
                    if candidate == &presented {
                        if let Some(uploaded) = self.mosaic.uploaded_paths.get_mut(slot) {
                            *uploaded = None;
                        }
                        if let Some(renderer) = self.renderer.as_mut() {
                            renderer.clear_mosaic_image(slot);
                        }
                    }
                }
                self.mosaic.unavailable_paths.remove(&presented);
                self.sync_mosaic_gpu();
            }
            self.kick_prefetch();
            self.request_redraw();
        }
    }

    fn settle_pending_gone_notice(&mut self, found_same_path: bool, found_rename: bool) {
        if !self.pending_gone_notice {
            return;
        }
        self.pending_gone_notice = false;
        match crate::file_coherence::gone_rescan_result(found_same_path, found_rename) {
            crate::file_coherence::GoneRescanResult::Reappeared => {
                self.source_gone = false;
                if !self.session.is_loading() && self.preview_job.is_none() {
                    self.reload_current_from_disk_quietly();
                }
            }
            crate::file_coherence::GoneRescanResult::Renamed => {
                self.source_gone = false;
                self.show_toast(Localized::from_translated_seam(
                    crate::file_coherence::renamed_copy(self.language),
                ));
            }
            crate::file_coherence::GoneRescanResult::Missing => {
                self.source_gone = true;
                self.show_toast(Localized::from_translated_seam(
                    crate::file_coherence::current_gone_copy(self.language),
                ));
            }
        }
    }

    fn exclusive_folder_scan(&self) -> bool {
        self.folder_scan_job
            .as_ref()
            .is_some_and(|job| folder_scan_blocks_interaction(job.context().purpose.as_ref()))
    }

    fn refresh_folder_membership(&mut self) {
        if self.folder_scan_job.is_some() {
            self.folder_membership_dirty = true;
            return;
        }
        let Some(path) = self.session.selected_path.clone() else {
            return;
        };
        let Some(directory) = path.parent().map(Path::to_owned) else {
            return;
        };
        self.start_folder_scan(
            directory,
            ScanPurpose::SelectedFile {
                path,
                missing_recovery: false,
            },
        );
    }

    fn restart_dirty_folder_membership(&mut self) {
        if !self.folder_membership_dirty {
            return;
        }
        self.folder_membership_dirty = false;
        self.refresh_folder_membership();
    }

    fn current_loaded_path(&self) -> Option<&Path> {
        let path = self.session.selected_path.as_deref()?;
        (self.current_image.is_some() && self.session.presented_path.as_deref() == Some(path))
            .then_some(path)
    }

    fn removal_candidate(&self) -> Option<(PathBuf, Arc<crate::fs::ImageSource>)> {
        if self.compare.is_active() {
            let path = crate::compare::focused_catalog_path(
                self.compare.pair.as_ref()?,
                self.playlist.as_ref()?.files.as_slice(),
            )?
            .to_owned();
            let source = self.compare_focused_source(&path)?;
            Some((path, source))
        } else if self.mosaic.is_active() {
            let path = crate::mosaic::focused_catalog_path(
                self.mosaic.page.as_ref()?,
                self.playlist.as_ref()?.files.as_slice(),
            )?
            .to_owned();
            let source = crate::mosaic::collage_removal_source(
                Some(path.as_path()),
                self.session.presented_path.as_deref(),
                self.current_source.as_ref(),
                self.prefetch_sources.get(&path),
            )
            .map(Arc::clone)?;
            Some((path, source))
        } else {
            let path = self.session.single_removal_path(
                self.current_image.is_some() && self.presented_reduced_from.is_none(),
            )?;
            let source = self.current_source.as_ref().map(Arc::clone)?;
            Some((path.to_owned(), source))
        }
    }

    fn dock_input(&self) -> crate::chrome::DockInput {
        let has_filmstrip = self
            .playlist
            .as_ref()
            .is_some_and(|playlist| filmstrip_is_available(playlist.visible_len()));
        let has_image = self
            .renderer
            .as_ref()
            .and_then(Renderer::image_size)
            .is_some();
        crate::chrome::DockInput {
            has_image,
            has_multiple_images: has_filmstrip,
            show_tools: self.show_tools_panel,
            tools_expanded: self.tools_panel_open,
            tools_side: self.tools_panel_side,
            show_filmstrip: self.show_filmstrip_panel,
            filmstrip_expanded: self.filmstrip_panel_open,
            show_image_info: self.show_image_info,
            image_info_side: self.image_info_side,
            heal_active: self.heal.active,
            immersive: self.is_fullscreen || self.mosaic.is_active() || self.compare.is_active(),
        }
    }

    /// Re-read the operating system's high-contrast and text-size settings.
    /// Reads that can block run on a background thread, one at a time, so a
    /// slow or missing desktop portal never delays a frame.
    fn refresh_system_accessibility(&mut self) {
        if !crate::display_probe::SYSTEM_ACCESSIBILITY_READ_BLOCKS {
            self.apply_system_accessibility(read_system_accessibility());
            return;
        }
        if self.accessibility_query.is_some() {
            self.accessibility_refresh_pending = true;
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let event_proxy = self.event_proxy.clone();
        let spawned = std::thread::Builder::new()
            .name("viewr-accessibility-settings".into())
            .spawn(move || {
                let _ = sender.send(read_system_accessibility());
                let _ = event_proxy.send_event(UserEvent::Wake);
            });
        match spawned {
            Ok(_) => self.accessibility_query = Some(receiver),
            Err(error) => {
                log::warn!("accessibility settings read could not start: {error}");
            }
        }
    }

    fn poll_system_accessibility(&mut self) {
        let Some(receiver) = self.accessibility_query.as_ref() else {
            return;
        };
        match poll_worker(receiver) {
            WorkerPoll::Pending => return,
            WorkerPoll::Ready(settings) => {
                self.accessibility_query = None;
                if !self.accessibility_refresh_pending {
                    self.apply_system_accessibility(settings);
                }
            }
            WorkerPoll::Disconnected => self.accessibility_query = None,
        }
        if std::mem::take(&mut self.accessibility_refresh_pending) {
            self.refresh_system_accessibility();
        }
    }

    fn apply_system_accessibility(
        &mut self,
        settings: crate::system_accessibility::SystemAccessibility,
    ) {
        if settings == self.system_accessibility {
            return;
        }
        self.system_accessibility = settings;
        if let Some(renderer) = self.renderer.as_mut() {
            let mode = self
                .theme_preference
                .resolve(renderer.window().theme(), settings.high_contrast);
            renderer.set_mode(mode);
            renderer.window().request_redraw();
        }
        self.apply_interface_scale();
    }

    /// Apply the operating-system text size as far as the window has room.
    fn apply_interface_scale(&mut self) {
        let requested = self.system_accessibility.text_scale;
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        let window = renderer
            .window_size()
            .to_logical::<f64>(renderer.window().scale_factor());
        renderer.set_interface_scale(crate::system_accessibility::effective_interface_scale(
            requested,
            (window.width, window.height),
            crate::startup::MINIMUM_WINDOW_SIZE,
        ));
    }

    fn viewport_insets(&self) -> crate::view::ViewportInsets {
        let scale_factor = self
            .renderer
            .as_ref()
            .map_or(1.0, Renderer::ui_scale_factor);
        crate::chrome::viewport_insets(
            crate::chrome::DockViewModel::new(self.dock_input()).layout(scale_factor),
        )
    }

    fn screen_to_uv(&self, x: f64, y: f64) -> Option<(f32, f32)> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let renderer = self.renderer.as_ref()?;
        let win_size = renderer.window_size();
        if win_size.width == 0 || win_size.height == 0 {
            return None;
        }
        let image_size = renderer.image_size()?;

        let ndc_x = (x as f32 / win_size.width as f32) * 2.0 - 1.0;
        let ndc_y = 1.0 - (y as f32 / win_size.height as f32) * 2.0;

        let rotated90 = self.transform.rotation_steps.rem_euclid(2) != 0;
        let mut p = crate::view::fit_to_viewport_for_mode(
            (win_size.width, win_size.height),
            image_size,
            rotated90,
            self.viewport_insets(),
            crate::view::FitLimit::for_view(self.is_fullscreen, self.cap_fit_at_actual_size),
        );

        p.scale[0] *= self.transform.zoom;
        p.scale[1] *= self.transform.zoom;
        p.offset[0] += self.transform.offset_x;
        p.offset[1] += self.transform.offset_y;

        if !p.scale[0].is_finite()
            || p.scale[0] <= 0.0
            || !p.scale[1].is_finite()
            || p.scale[1] <= 0.0
            || !p.offset[0].is_finite()
            || !p.offset[1].is_finite()
        {
            return None;
        }

        let corner_x = (ndc_x - p.offset[0]) / p.scale[0];
        let corner_y = (ndc_y - p.offset[1]) / p.scale[1];

        let base_uv_x = f32::midpoint(corner_x, 1.0);
        let base_uv_y = (1.0 - corner_y) * 0.5;

        let cx = base_uv_x - 0.5;
        let cy = base_uv_y - 0.5;

        let uv_matrix = crate::view::uv_transform(
            self.transform.rotation_steps,
            self.transform.flip_h,
            self.transform.flip_v,
        );

        let uv_x = uv_matrix[0] * cx + uv_matrix[2] * cy + 0.5;
        let uv_y = uv_matrix[1] * cx + uv_matrix[3] * cy + 0.5;

        Some((uv_x, uv_y))
    }

    fn request_close(&mut self, event_loop: &ActiveEventLoop) {
        if self.rating_write_worker.is_some() {
            self.close_after_rating_write = true;
            self.show_toast(
                self.language
                    .localize(tr!("Finishing the rating update before closing...")),
            );
            return;
        }
        if self.print_export_job.is_some() {
            self.close_after_print_export = true;
            self.show_toast(self.language.localize(tr!("Exporting PDF...")));
            return;
        }
        match close_disposition(self.save_job.is_some(), self.curation_worker.is_some()) {
            CloseDisposition::Exit => event_loop.exit(),
            CloseDisposition::WaitForSave => {
                self.close_after_save = true;
                self.show_toast(
                    self.language
                        .localize(tr!("Finishing Save As before closing...")),
                );
            }
            CloseDisposition::WaitForCuration => {
                if !self.close_after_curation {
                    let worker = self
                        .curation_worker
                        .as_ref()
                        .expect("active close disposition retains curation worker");
                    log::info!(
                        "close deferred for curation: operation={:?}, submitted={}",
                        worker.context.kind(),
                        worker.context.submitted()
                    );
                }
                self.close_after_curation = true;
                self.request_redraw();
            }
            CloseDisposition::WaitForSaveAndCuration => {
                self.close_after_save = true;
                self.close_after_curation = true;
                self.show_toast(self.language.localize(tr!(
                    "Finishing Save As and the file operation before closing..."
                )));
            }
        }
    }

    fn record_file_work_result(&mut self, succeeded: bool) {
        self.window_loss_result = self
            .window_loss_result
            .observe(self.renderer.is_some(), succeeded);
    }

    fn toggle_fullscreen(&mut self) {
        if self.renderer.is_none() {
            return;
        }
        self.is_fullscreen = !self.is_fullscreen;
        if self.compare.is_active() {
            self.compare_fit();
        } else {
            self.fit_to_view();
        }
        let renderer = self.renderer.as_ref().expect("fullscreen has a renderer");
        if self.is_fullscreen {
            renderer
                .window()
                .set_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
        } else {
            renderer.window().set_fullscreen(None);
        }
        self.observe_current_display();
        self.request_redraw();
    }

    fn toggle_full_image_mosaic(&mut self) {
        if self.mosaic.is_active() {
            self.leave_full_image_mosaic();
            return;
        }
        // The collage may decode the file a rating write is replacing.
        if self.block_browse_while_busy(BrowseTarget::RatingWriteTarget) {
            return;
        }
        if self.compare.is_active() {
            self.clear_two_up_compare();
        }
        let Some(playlist) = self.playlist.as_ref() else {
            self.show_toast(
                self.language
                    .localize(tr!("Full-image collage needs an open folder")),
            );
            return;
        };
        if playlist.visible_len() < 2 {
            self.show_toast(
                self.language
                    .localize(tr!("Full-image collage needs more than one matching photo")),
            );
            return;
        }
        let Some(current_index) = playlist.catalog_index() else {
            self.show_toast(
                self.language
                    .localize(tr!("Full-image collage needs a selected photo")),
            );
            return;
        };
        let Some(page) = crate::mosaic::MosaicPage::around(
            playlist.visible_projection(),
            current_index,
            crate::mosaic::ENTRY_PAGE_SIZE,
        ) else {
            return;
        };
        self.pause_animation();
        self.install_mosaic_page(page);
    }

    fn clear_transient_pointer_state(&mut self) {
        let _ = self.loupe.end();
        self.last_click = None;
        self.mouse_left_down = false;
        self.mouse_right_down = false;
        self.right_click_start = None;
        self.transform.is_panning = false;
        self.transform.crop_start = None;
        self.compare.dragging_side = None;
    }

    fn install_mosaic_page(&mut self, page: crate::mosaic::MosaicPage) {
        self.clear_transient_pointer_state();
        let Some(page_paths) = self.playlist.as_ref().map(|playlist| {
            page.indices
                .iter()
                .filter_map(|&index| playlist.files.get(index).cloned())
                .collect::<Vec<_>>()
        }) else {
            return;
        };
        let current_bytes = self
            .current_image
            .as_ref()
            .map_or(0, |image| image.rgba.len());
        let neighbor_budget = crate::mosaic::MAX_CACHE_BYTES.saturating_sub(current_bytes);

        self.prefetch_schedule.reset();
        self.prefetch.clear();
        self.prefetch_sources.clear();
        self.prefetch_meta.clear();
        self.prefetch.set_limits(page.page_size, neighbor_budget);
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_mosaic_slot_count(page.indices.len());
        }
        self.mosaic = MosaicView {
            uploaded_paths: vec![None; page.indices.len()],
            page_paths,
            page: Some(page),
            memory_limited: current_bytes >= crate::mosaic::MAX_CACHE_BYTES,
            display_limited: false,
            unavailable_paths: HashSet::new(),
        };
        self.sync_mosaic_gpu();
        self.kick_prefetch();
        self.request_redraw();
    }

    fn leave_full_image_mosaic(&mut self) {
        if !self.mosaic.is_active() {
            return;
        }
        let selected = self.session.selected_path.clone();
        let needs_load = selected
            .as_deref()
            .is_some_and(|path| self.session.presented_path.as_deref() != Some(path));
        self.clear_full_image_mosaic();
        if needs_load && let Some(path) = selected {
            self.transform = Transform::default();
            self.spawn_image_load(path);
        } else if let Some(path) = selected {
            self.session.clear_load_error();
            if !self.unsaved_crop
                && !self.heal.history.has_applied_edits()
                && !self.heal.history.can_redo()
            {
                self.start_auxiliary_load(&path);
            }
        }
        self.kick_prefetch();
    }

    fn sync_collage_after_catalog_change(&mut self) {
        if self.compare.is_active() {
            self.sync_compare_after_catalog_change();
            self.refresh_compare_pane_sources();
        }
        if !self.mosaic.is_active() {
            return;
        }
        if self
            .playlist
            .as_ref()
            .is_some_and(|playlist| playlist.visible_len() > 0)
        {
            self.refresh_mosaic_after_membership_change();
        } else {
            self.leave_full_image_mosaic();
        }
    }

    fn compare_focused_source(&self, path: &Path) -> Option<Arc<crate::fs::ImageSource>> {
        crate::compare::compare_verified_source(
            Some(path),
            self.compare.focused_uploaded_path(),
            self.session.presented_path.as_deref(),
            self.current_source.as_ref(),
            self.prefetch_sources.get(path),
        )
        .map(Arc::clone)
    }

    fn toggle_two_up_compare(&mut self) {
        if self.compare.is_active() {
            self.leave_two_up_compare();
            return;
        }
        if self.block_browse_while_busy(BrowseTarget::RatingWriteTarget) {
            return;
        }
        if self.block_if_reduced_preview() {
            return;
        }
        let Some(playlist) = self.playlist.as_ref() else {
            self.show_toast(
                self.language
                    .localize(tr!("Two-up compare needs an open folder")),
            );
            return;
        };
        if playlist.visible_len() < 2 {
            self.show_toast(
                self.language
                    .localize(tr!("Two-up compare needs at least two matching photos")),
            );
            return;
        }
        let (anchor, return_to) = if let Some(page) = self.mosaic.page.clone() {
            let Some(anchor) = page.indices.get(page.focused).copied() else {
                self.show_toast(
                    self.language
                        .localize(tr!("Two-up compare needs a selected photo")),
                );
                return;
            };
            (anchor, crate::compare::CompareReturn::Collage(page))
        } else {
            let Some(current_index) = playlist.catalog_index() else {
                self.show_toast(
                    self.language
                        .localize(tr!("Two-up compare needs a selected photo")),
                );
                return;
            };
            (current_index, crate::compare::CompareReturn::SinglePhoto)
        };
        let Some(pair) = crate::compare::ComparePair::enter_from(
            playlist.visible_projection(),
            anchor,
            return_to,
        ) else {
            return;
        };
        if self.mosaic.is_active() {
            self.clear_full_image_mosaic();
        }
        self.pause_animation();
        self.install_compare_pair(pair, true);
    }

    fn install_compare_pair(&mut self, pair: crate::compare::ComparePair, reset_camera: bool) {
        let Some((left_path, right_path)) = self.playlist.as_ref().and_then(|playlist| {
            Some((
                playlist.files.get(pair.left)?.clone(),
                playlist.files.get(pair.right)?.clone(),
            ))
        }) else {
            return;
        };
        let focused_path = match pair.focused {
            crate::compare::CompareSide::Left => left_path.clone(),
            crate::compare::CompareSide::Right => right_path.clone(),
        };
        if let Some(playlist) = self.playlist.as_mut() {
            playlist.select(pair.focused_index());
        }
        self.clear_transient_pointer_state();
        self.context_menu_pos = None;
        self.cancel_rating_disclosure_for_source_change();
        if self.session.is_loading()
            && self.session.selected_path.as_deref() != Some(focused_path.as_path())
        {
            self.cancel_pending_image_load();
        }
        self.session.selected_path = Some(focused_path);

        let current_bytes = self
            .current_image
            .as_ref()
            .map_or(0, |image| image.rgba.len());
        let neighbor_budget = crate::compare::compare_neighbor_budget(current_bytes);
        let keep_paths = HashSet::from([left_path.clone(), right_path.clone()]);
        self.prefetch_schedule.reset();
        let prefetch_meta = &self.prefetch_meta;
        self.prefetch.retain(|path| {
            keep_paths.contains(path)
                && prefetch_meta
                    .get(path)
                    .is_none_or(|(_, reduced)| reduced.is_none())
        });
        self.prefetch.set_limits(2, neighbor_budget);
        let prefetch = &self.prefetch;
        self.prefetch_sources
            .retain(|path, _| prefetch.contains(path));
        self.prefetch_meta.retain(|path, _| prefetch.contains(path));
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_mosaic_slot_count(2);
        }
        let camera = if reset_camera {
            crate::compare::CompareCamera::default()
        } else {
            self.compare.camera
        };
        self.compare.cancel_preview_jobs();
        let mut preserved_observations: [Option<(PathBuf, crate::ratings::RatingObservation)>; 2] =
            [None, None];
        let mut preserved_previews: [Option<(PathBuf, crate::gpu_image::ImagePreview)>; 2] =
            [None, None];
        for (slot, target_path) in [&left_path, &right_path].into_iter().enumerate() {
            if let Some(obs) = self.compare.cached_observation(target_path) {
                preserved_observations[slot] = Some((target_path.clone(), obs));
            }
            if self.prefetch.contains(target_path)
                && let Some(preview) = self.compare.take_prepared_preview(target_path)
            {
                preserved_previews[slot] = Some((target_path.clone(), preview));
            }
        }
        self.compare = CompareView {
            pair: Some(pair),
            pane_paths: [Some(left_path), Some(right_path)],
            camera,
            uploaded_paths: [None, None],
            pane_observations: preserved_observations,
            observe_jobs: [None, None],
            preview_jobs: [None, None],
            prepared_previews: preserved_previews,
            pending_rating: None,
            coherence_job: None,
            unavailable_paths: HashSet::new(),
            memory_limited: current_bytes >= crate::mosaic::MAX_CACHE_BYTES,
            display_limited: false,
            dragging_side: None,
        };
        self.sync_compare_gpu();
        self.kick_prefetch();
        self.request_redraw();
    }

    fn leave_two_up_compare(&mut self) {
        let Some(pair) = self.compare.pair.clone() else {
            return;
        };
        if self.block_browse_while_busy(BrowseTarget::RatingWriteTarget) {
            return;
        }
        let focused_index = pair.focused_index();
        let selected = self.session.selected_path.clone();
        let cached_selected = selected
            .as_deref()
            .and_then(|path| self.take_prefetched_image(path));
        let cached_observation = selected
            .as_deref()
            .and_then(|path| self.compare.cached_observation(path));
        self.clear_two_up_compare();
        match pair.return_to {
            crate::compare::CompareReturn::Collage(previous_page) => {
                if let Some(playlist) = self.playlist.as_ref()
                    && let Some(page) = crate::mosaic::MosaicPage::around(
                        playlist.visible_projection(),
                        focused_index,
                        previous_page.page_size,
                    )
                {
                    self.install_mosaic_page(page);
                    return;
                }
            }
            crate::compare::CompareReturn::SinglePhoto => {}
        }
        let needs_load = selected
            .as_deref()
            .is_some_and(|path| self.session.presented_path.as_deref() != Some(path));
        if needs_load && let Some(path) = selected {
            self.transform = Transform::default();
            self.spawn_image_load_with_cached(path.clone(), cached_selected, false, false);
            if let Some(observation) = cached_observation
                && self.session.presented_path.as_deref() == Some(path.as_path())
            {
                self.current_rating_capability = observation.capability;
            }
        } else if let Some(path) = selected {
            // Returning to the already-presented photo must clear any stale load
            // error from a different failed file and refresh auxiliary state.
            self.session.clear_load_error();
            if !self.unsaved_crop
                && !self.heal.history.has_applied_edits()
                && !self.heal.history.can_redo()
            {
                self.start_auxiliary_load(&path);
            }
        }
        self.kick_prefetch();
    }

    fn clear_two_up_compare(&mut self) {
        self.clear_transient_pointer_state();
        self.compare.cancel_preview_jobs();
        self.prefetch_schedule.reset();
        self.prefetch.clear();
        self.prefetch_sources.clear();
        self.prefetch_meta.clear();
        self.prefetch
            .set_limits(prefetch::DEFAULT_CAPACITY, prefetch::DEFAULT_MAX_BYTES);
        self.compare = CompareView::default();
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.clear_mosaic_images();
        }
        self.request_redraw();
    }

    fn sync_compare_after_catalog_change(&mut self) {
        let _ = self.sync_compare_after_catalog_change_with_rating(None);
    }

    /// Reconcile compare panes after a catalog or rating-filter change.
    /// Returns `true` when compare mode exited because fewer than two matching
    /// photos remain.
    fn sync_compare_after_catalog_change_with_rating(
        &mut self,
        settled_rating: Option<(&Path, RatingAssignment)>,
    ) -> bool {
        let Some(mut pair) = self.compare.pair.clone() else {
            return false;
        };
        let previous = self.compare.pane_paths.clone();
        let previous_refs = [previous[0].as_deref(), previous[1].as_deref()];
        let reconciled = self.playlist.as_ref().is_some_and(|playlist| {
            pair.reconcile_paths(
                previous_refs,
                &playlist.files,
                playlist.visible_projection(),
            )
        });
        if !reconciled {
            self.exit_compare_on_shortfall(&pair, previous_refs, settled_rating);
            return true;
        }
        let resolved_paths = self.playlist.as_ref().map(|playlist| {
            [
                playlist.files.get(pair.left).cloned(),
                playlist.files.get(pair.right).cloned(),
            ]
        });
        let focused_path = resolved_paths
            .as_ref()
            .and_then(|paths| paths[pair.focused.slot()].as_deref());
        let needs_reinstall = self.compare.pair.as_ref() != Some(&pair)
            || resolved_paths.as_ref() != Some(&self.compare.pane_paths)
            || self.session.selected_path.as_deref() != focused_path;
        if needs_reinstall {
            self.install_compare_pair(pair, false);
        }
        false
    }

    fn exit_compare_on_shortfall(
        &mut self,
        pair: &crate::compare::ComparePair,
        previous: [Option<&Path>; 2],
        settled_rating: Option<(&Path, RatingAssignment)>,
    ) {
        let exit_target = self.playlist.as_ref().and_then(|playlist| {
            crate::compare::exit_target_after_shortfall(
                previous,
                &playlist.files,
                playlist.visible_projection(),
                pair.focused,
            )
        });
        let target_path = exit_target.and_then(|index| {
            self.playlist
                .as_ref()
                .and_then(|playlist| playlist.files.get(index).cloned())
        });
        let cached_target = target_path
            .as_deref()
            .and_then(|path| self.take_prefetched_image(path));
        let cached_observation = target_path
            .as_deref()
            .and_then(|path| self.compare.cached_observation(path));
        self.clear_two_up_compare();

        let returned_to_collage = self.try_restore_collage_after_compare_shortfall(
            &pair.return_to,
            exit_target,
            target_path.as_ref(),
        );
        if !returned_to_collage {
            self.present_single_photo_after_compare_shortfall(
                exit_target,
                target_path,
                cached_target,
                cached_observation,
            );
            self.kick_prefetch();
        }
        let announcement = self.compare_shortfall_announcement(
            settled_rating,
            returned_to_collage,
            exit_target.is_some(),
        );
        self.show_image_status_toast(announcement);
    }

    fn try_restore_collage_after_compare_shortfall(
        &mut self,
        return_to: &crate::compare::CompareReturn,
        exit_target: Option<usize>,
        target_path: Option<&PathBuf>,
    ) -> bool {
        let (crate::compare::CompareReturn::Collage(previous_page), Some(target_index)) =
            (return_to, exit_target)
        else {
            return false;
        };
        let Some(page) = self.playlist.as_ref().and_then(|playlist| {
            crate::mosaic::MosaicPage::around(
                playlist.visible_projection(),
                target_index,
                previous_page.page_size,
            )
        }) else {
            return false;
        };
        if let Some(playlist) = self.playlist.as_mut() {
            playlist.select(target_index);
        }
        if let Some(path) = target_path {
            self.session.selected_path = Some(path.clone());
        }
        self.install_mosaic_page(page);
        true
    }

    fn present_single_photo_after_compare_shortfall(
        &mut self,
        exit_target: Option<usize>,
        target_path: Option<PathBuf>,
        cached_target: Option<LoadedImage>,
        cached_observation: Option<crate::ratings::RatingObservation>,
    ) {
        if let (Some(target_index), Some(path)) = (exit_target, target_path) {
            if let Some(playlist) = self.playlist.as_mut() {
                playlist.select(target_index);
            }
            self.session.selected_path = Some(path.clone());
            if self.session.presented_path.as_deref() == Some(path.as_path()) {
                self.session.clear_load_error();
                if !self.unsaved_crop
                    && !self.heal.history.has_applied_edits()
                    && !self.heal.history.can_redo()
                {
                    self.start_auxiliary_load(&path);
                }
            } else {
                self.transform = Transform::default();
                self.spawn_image_load_with_cached(path.clone(), cached_target, false, false);
                if let Some(observation) = cached_observation
                    && self.session.presented_path.as_deref() == Some(path.as_path())
                {
                    self.current_rating_capability = observation.capability;
                }
            }
        } else if let Some(path) = self.session.selected_path.clone()
            && self.session.presented_path.as_deref() != Some(path.as_path())
        {
            self.transform = Transform::default();
            self.spawn_image_load(path);
        }
    }

    fn compare_shortfall_announcement(
        &self,
        settled_rating: Option<(&Path, RatingAssignment)>,
        returned_to_collage: bool,
        has_single_target: bool,
    ) -> Localized {
        if let Some((rated_path, assignment)) = settled_rating {
            let name = prefetch::privacy_safe_file_name(rated_path);
            if returned_to_collage || !has_single_target || name.is_empty() {
                self.settled_rating_message(assignment, &name)
            } else {
                match assignment {
                    RatingAssignment::Clear => self.language.fill(
                        tr!("Rating cleared for {name}. Returned to single-photo view."),
                        &[("name", &name)],
                    ),
                    RatingAssignment::Set(rating) => self.language.fill(
                        tr!(
                            "Rating {rating} of 5 saved for {name}. Returned to single-photo view."
                        ),
                        &[("rating", &rating.get().to_string()), ("name", &name)],
                    ),
                }
            }
        } else {
            self.language.localize(tr!(
                "Two-up compare closed because fewer than two matching photos remain."
            ))
        }
    }

    fn focus_compare_side(&mut self, side: crate::compare::CompareSide) {
        let Some(pair) = self.compare.pair.as_mut() else {
            return;
        };
        if !pair.set_focus(side) {
            return;
        }
        let focused_index = pair.focused_index();
        let focused_path = if let Some(playlist) = self.playlist.as_mut() {
            playlist.select(focused_index);
            if let Some(path) = playlist.files.get(focused_index).cloned() {
                self.cancel_rating_disclosure_for_source_change();
                self.compare.pending_rating = None;
                self.session.selected_path = Some(path.clone());
                Some(path)
            } else {
                None
            }
        } else {
            None
        };
        if let Some(path) = focused_path {
            self.ensure_compare_pane_observation(&path);
        }
        self.request_redraw();
    }

    fn toggle_compare_focus(&mut self) {
        let Some(next) = self.compare.pair.as_ref().map(|pair| pair.focused.other()) else {
            return;
        };
        self.focus_compare_side(next);
    }

    fn step_compare_focused(&mut self, delta: isize) {
        if self.block_browse_while_busy(BrowseTarget::RatingWriteTarget) {
            return;
        }
        let Some(mut pair) = self.compare.pair.clone() else {
            return;
        };
        let moved = self
            .playlist
            .as_ref()
            .is_some_and(|playlist| pair.step_focused(playlist.visible_projection(), delta));
        if moved {
            self.install_compare_pair(pair, false);
        }
    }

    fn jump_compare_focused(&mut self, to_end: bool) {
        if self.block_browse_while_busy(BrowseTarget::RatingWriteTarget) {
            return;
        }
        let Some(mut pair) = self.compare.pair.clone() else {
            return;
        };
        let moved = self
            .playlist
            .as_ref()
            .is_some_and(|playlist| pair.jump_focused(playlist.visible_projection(), to_end));
        if moved {
            self.install_compare_pair(pair, false);
        }
    }

    fn open_focused_compare_photo(&mut self) {
        let Some(pair) = self.compare.pair.as_ref() else {
            return;
        };
        let Some(focused_path) = self.compare.focused_uploaded_path().map(Path::to_path_buf) else {
            return;
        };
        let index = pair.focused_index();
        if self.block_browse_while_busy(self.browse_target(index)) {
            return;
        }
        let cached = self.take_prefetched_image(&focused_path);
        let cached_observation = self.compare.cached_observation(&focused_path);
        self.clear_two_up_compare();
        if let Some(loaded) = cached {
            let _ = self.insert_prefetched_image(focused_path.clone(), loaded);
        }
        self.go_to_index(index);
        if let Some(observation) = cached_observation
            && self.session.presented_path.as_deref() == Some(focused_path.as_path())
        {
            self.current_rating_capability = observation.capability;
        }
    }

    fn spawn_compare_preview_job(
        compare: &mut CompareView,
        event_proxy: &EventLoopProxy<UserEvent>,
        slot: usize,
        path: &Path,
        image: &Arc<DecodedImage>,
        spec: crate::gpu_image::PreviewSpec,
    ) -> bool {
        let already_preparing = compare.preview_jobs[slot]
            .as_ref()
            .is_some_and(|job| job.context().0 == path);
        if already_preparing {
            return true;
        }
        if let Some(old) = compare.preview_jobs[slot].take() {
            old.context().1.store(true, Ordering::Release);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let worker_image = Arc::clone(image);
        let wake_proxy = event_proxy.clone();
        let (completion, job) = OneShotJob::new((path.to_path_buf(), cancel), move || {
            let _ = wake_proxy.send_event(UserEvent::Wake);
        });
        let spawned = std::thread::Builder::new()
            .name("viewr-compare-preview".into())
            .spawn(move || {
                let result = crate::gpu_image::prepare_image_preview(&worker_image, spec, || {
                    worker_cancel.load(Ordering::Acquire)
                })
                .map_err(|error| error.to_string());
                let _ = completion.complete(result);
            });
        if spawned.is_ok() {
            compare.preview_jobs[slot] = Some(job);
            true
        } else {
            false
        }
    }

    fn sync_compare_gpu(&mut self) {
        let Some(pair) = self.compare.pair.as_ref() else {
            return;
        };
        let Some(playlist) = self.playlist.as_ref() else {
            return;
        };
        let indices = pair.indices();
        let candidates: Vec<(usize, PathBuf, Option<Arc<DecodedImage>>, bool)> = indices
            .into_iter()
            .enumerate()
            .filter_map(|(slot, index)| {
                let path = playlist.files.get(index)?.clone();
                let is_current = self.session.presented_path.as_deref() == Some(path.as_path());
                let image = if self.compare.unavailable_paths.contains(&path) {
                    None
                } else if is_current {
                    self.current_image.clone()
                } else {
                    self.prefetch.get_shared(&path)
                };
                Some((slot, path, image, is_current))
            })
            .collect();
        let mut failed = Vec::new();
        let mut newly_uploaded = Vec::new();
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        for (slot, path, image, is_current) in candidates {
            if self.compare.uploaded_paths[slot].as_deref() == Some(path.as_path()) {
                continue;
            }
            let Some(image) = image else {
                renderer.clear_mosaic_image(slot);
                self.compare.uploaded_paths[slot] = None;
                continue;
            };
            if is_current {
                self.compare.clear_slot_preview(slot);
                match renderer.use_current_image_in_mosaic(slot) {
                    Ok(()) => self.compare.uploaded_paths[slot] = Some(path),
                    Err(error) => {
                        log::warn!("two-up compare could not reuse current image: {error}");
                        failed.push(path);
                    }
                }
                continue;
            }
            let prepared = if let Some(spec) = renderer.required_preview(&image) {
                if self.compare.prepared_previews[slot].as_ref().is_some_and(
                    |(candidate, preview)| {
                        candidate == &path && preview.matches_image(&image, spec)
                    },
                ) {
                    self.compare.prepared_previews[slot]
                        .as_ref()
                        .map(|(_, preview)| preview)
                } else {
                    self.compare.prepared_previews[slot] = None;
                    if !Self::spawn_compare_preview_job(
                        &mut self.compare,
                        &self.event_proxy,
                        slot,
                        &path,
                        &image,
                        spec,
                    ) {
                        failed.push(path);
                    }
                    renderer.clear_mosaic_image(slot);
                    self.compare.uploaded_paths[slot] = None;
                    continue;
                }
            } else {
                None
            };
            match renderer.set_mosaic_image(slot, &image, prepared) {
                Ok(_) => {
                    self.compare.uploaded_paths[slot] = Some(path.clone());
                    newly_uploaded.push(path);
                }
                Err(error) => {
                    log::warn!(
                        "two-up compare omitted {}: {error}",
                        prefetch::privacy_safe_file_name(&path)
                    );
                    renderer.clear_mosaic_image(slot);
                    self.compare.uploaded_paths[slot] = None;
                    failed.push(path);
                }
            }
        }
        for path in failed {
            self.compare.display_limited = true;
            self.compare.unavailable_paths.insert(path.clone());
            self.remove_prefetched_image(&path);
        }
        for path in newly_uploaded {
            self.ensure_compare_pane_observation(&path);
        }
    }

    fn compare_panes(&self) -> Option<[crate::view::PhysicalViewport; 2]> {
        let renderer = self.renderer.as_ref()?;
        let size = renderer.window_size();
        let scale = renderer.ui_scale_factor();
        let viewport = crate::view::safe_viewport_rect(
            (size.width, size.height),
            crate::view::ViewportInsets::default(),
        )?;
        let gap = LogicalSize::new(3_u32, 3_u32)
            .to_physical::<u32>(scale)
            .width
            .clamp(2, 12);
        crate::compare::split_panes(viewport, gap)
    }

    fn compare_fit_limit(&self) -> crate::view::FitLimit {
        crate::view::FitLimit::for_view(self.is_fullscreen, self.cap_fit_at_actual_size)
    }

    fn compare_slot_is_presented(&self, slot: usize) -> bool {
        self.session.presented_path.is_some()
            && self.compare.uploaded_paths[slot].as_deref()
                == self.session.presented_path.as_deref()
    }

    fn compare_slot_display_size(&self, slot: usize, raw_size: (u32, u32)) -> (u32, u32) {
        if self.compare_slot_is_presented(slot) && self.transform.rotation_steps.rem_euclid(2) != 0
        {
            (raw_size.1, raw_size.0)
        } else {
            raw_size
        }
    }

    fn compare_reference_fit_scale(&self) -> f32 {
        let Some(pair) = self.compare.pair.as_ref() else {
            return 1.0;
        };
        let Some(panes) = self.compare_panes() else {
            return 1.0;
        };
        let Some(renderer) = self.renderer.as_ref() else {
            return 1.0;
        };
        let focused_slot = pair.focused.slot();
        let other_slot = pair.focused.other().slot();
        let (slot, raw_size) = match renderer.mosaic_image_size(focused_slot) {
            Some(size) => (focused_slot, size),
            None => match renderer.mosaic_image_size(other_slot) {
                Some(size) => (other_slot, size),
                None => return 1.0,
            },
        };
        let image_size = self.compare_slot_display_size(slot, raw_size);
        let fit = crate::compare::pane_fit_scale(panes[slot], image_size, self.compare_fit_limit());
        if fit > 0.0 { fit } else { 1.0 }
    }

    fn compare_fit(&mut self) {
        self.compare.camera.reset_fit();
        self.request_redraw();
    }

    fn compare_actual_size(&mut self) {
        let fit = self.compare_reference_fit_scale();
        self.compare.camera.set_actual_size(fit);
        self.request_redraw();
    }

    fn compare_toggle_fit_actual(&mut self) {
        let fit = self.compare_reference_fit_scale();
        self.compare.camera.toggle_fit_or_actual(fit);
        self.request_redraw();
    }

    fn compare_step_zoom(&mut self, factor: f32) {
        let fit = self.compare_reference_fit_scale();
        self.compare.camera.step_zoom(factor, fit);
        self.request_redraw();
    }

    fn compare_zoom_at_cursor(&mut self, factor: f32) {
        let Some(panes) = self.compare_panes() else {
            return;
        };
        let pointer = (self.cursor_pos.0 as f32, self.cursor_pos.1 as f32);
        let Some(hovered) = crate::compare::hit_test_pane(panes, pointer) else {
            self.compare_step_zoom(factor);
            return;
        };
        let source_size = self.renderer.as_ref().and_then(|renderer| {
            renderer
                .mosaic_image_size(hovered.slot())
                .map(|size| (hovered.slot(), size))
                .or_else(|| {
                    renderer
                        .mosaic_image_size(hovered.other().slot())
                        .map(|size| (hovered.other().slot(), size))
                })
        });
        let Some((source_slot, raw_size)) = source_size else {
            self.compare_step_zoom(factor);
            return;
        };
        let image_size = self.compare_slot_display_size(source_slot, raw_size);
        self.compare.camera.zoom_at_pane_point(
            factor,
            panes[hovered.slot()],
            image_size,
            self.compare_fit_limit(),
            pointer,
        );
        self.request_redraw();
    }

    fn compare_frame_geometry(
        &mut self,
        scale_factor: f64,
    ) -> (
        Vec<crate::gpu::MosaicDraw>,
        Option<crate::ui::CompareUiState>,
    ) {
        let Some(pair) = self.compare.pair.clone() else {
            return (Vec::new(), None);
        };
        let Some(renderer) = self.renderer.as_ref() else {
            return (Vec::new(), None);
        };
        let size = renderer.window_size();
        let Some(panes) = self.compare_panes() else {
            return (Vec::new(), None);
        };
        let fit_limit = self.compare_fit_limit();
        let left_size = self.compare.uploaded_paths[0]
            .as_ref()
            .and_then(|_| renderer.mosaic_image_size(0));
        let right_size = self.compare.uploaded_paths[1]
            .as_ref()
            .and_then(|_| renderer.mosaic_image_size(1));
        let sizes = [left_size, right_size];
        let mut draws = Vec::with_capacity(2);
        let mut ui_panes = Vec::with_capacity(2);
        let projection = self
            .playlist
            .as_ref()
            .map_or_default(Playlist::visible_projection);
        let projection_total = projection.len();

        for side in crate::compare::CompareSide::BOTH {
            let slot = side.slot();
            let catalog_index = pair.index_for(side);
            let pane_vp = panes[slot];
            if let Some(raw_size) = sizes[slot] {
                let image_size = self.compare_slot_display_size(slot, raw_size);
                let mut placement = crate::compare::pane_placement(
                    (size.width, size.height),
                    pane_vp,
                    image_size,
                    self.compare.camera,
                    fit_limit,
                );
                if self.compare_slot_is_presented(slot) {
                    placement.uv_matrix = crate::view::uv_transform(
                        self.transform.rotation_steps,
                        self.transform.flip_h,
                        self.transform.flip_v,
                    );
                }
                placement.inspect_params = self.inspect.shader_params();
                if self.compare_slot_is_presented(slot) && self.presented_reduced_from.is_some() {
                    placement.inspect_params[0] = 0.0;
                    placement.inspect_params[1] = 0.0;
                }
                draws.push(crate::gpu::MosaicDraw {
                    slot,
                    placement,
                    viewport: pane_vp,
                });
            }
            if let Some(rect) = pane_vp.logical_bounds(scale_factor) {
                ui_panes.push(self.build_compare_pane_ui(
                    side,
                    catalog_index,
                    projection,
                    projection_total,
                    rect,
                    pair.focused == side,
                ));
            }
        }
        let ready = draws.len();
        let upload_ready = self.playlist.as_ref().is_some_and(|playlist| {
            pair.indices().into_iter().enumerate().any(|(slot, index)| {
                self.compare.uploaded_paths[slot].is_none()
                    && playlist.files.get(index).is_some_and(|path| {
                        self.session.presented_path.as_deref() == Some(path.as_path())
                            || self.prefetch.contains(path)
                    })
            })
        });
        let loading = self.prefetch_schedule.in_flight_len() > 0
            || upload_ready
            || self.compare.preview_jobs.iter().any(Option::is_some);
        let state = self.compare_load_state(ready, loading);
        let zoom_percent = self
            .compare
            .camera
            .zoom_percent(self.compare_reference_fit_scale());
        let left_display_size = left_size.map(|raw| self.compare_slot_display_size(0, raw));
        let right_display_size = right_size.map(|raw| self.compare_slot_display_size(1, raw));
        let alignment = crate::compare::alignment_mode(left_display_size, right_display_size);
        (
            draws,
            Some(crate::ui::CompareUiState {
                panes: ui_panes,
                ready,
                zoom_percent,
                alignment,
                state,
                is_panning: self.compare.dragging_side.is_some(),
            }),
        )
    }

    fn build_compare_pane_ui(
        &self,
        side: crate::compare::CompareSide,
        catalog_index: usize,
        projection: &[usize],
        projection_total: usize,
        rect: [f32; 4],
        selected: bool,
    ) -> crate::ui::ComparePaneUi {
        let projection_position = projection
            .binary_search(&catalog_index)
            .map_or(1, |pos| pos.saturating_add(1));
        let path = self
            .playlist
            .as_ref()
            .and_then(|playlist| playlist.files.get(catalog_index));
        let file_name = path.map_or_default(|p| prefetch::privacy_safe_file_name(p));
        let rating = self
            .playlist
            .as_ref()
            .map_or(RatingState::Loading, |playlist| {
                playlist.rating_at(catalog_index)
            });
        let rating_applicable = path.is_some_and(|p| {
            if self.session.presented_path.as_deref() == Some(p.as_path()) {
                self.current_rating_capability == RatingWriteCapability::WritableJpeg
                    || (self.current_rating_capability != RatingWriteCapability::ReadOnlyFormat
                        && crate::ratings::is_jpeg_extension(p))
            } else {
                crate::ratings::is_jpeg_extension(p)
            }
        });
        crate::ui::ComparePaneUi {
            side,
            photo_key: path.map_or_default(|p| prefetch::ui_path_key(p)),
            file_name,
            projection_position,
            projection_total,
            rect,
            selected,
            rating,
            rating_applicable,
        }
    }

    fn compare_load_state(&self, ready: usize, loading: bool) -> crate::compare::CompareLoadState {
        if loading {
            crate::compare::CompareLoadState::Loading
        } else if ready == 2 {
            crate::compare::CompareLoadState::Ready
        } else if self.compare.memory_limited {
            crate::compare::CompareLoadState::MemoryLimited
        } else if self.compare.display_limited {
            crate::compare::CompareLoadState::DisplayLimited
        } else {
            crate::compare::CompareLoadState::Incomplete
        }
    }

    fn adopt_verified_rating_write(
        &mut self,
        path: &Path,
        assignment: RatingAssignment,
        verified: crate::ratings::VerifiedRatingWrite,
        presented_is_written: bool,
        view: SettledWriteView,
    ) {
        let keep_compare_pixels =
            self.compare.is_active() && !presented_is_written && self.prefetch.contains(path);
        if !keep_compare_pixels {
            self.remove_prefetched_image(path);
        }
        if let Some(playlist) = self.playlist.as_mut() {
            playlist.set_rating(path, verified.state);
            if let Some(provenance) = verified.source.scan_provenance() {
                playlist.set_scan_provenance(path, Some(provenance));
            }
        }
        if presented_is_written {
            self.presented_rating = next_presented_rating(
                self.presented_rating,
                PresentedRatingTransition::Replace(verified.state),
            );
            self.current_source = Some(Arc::new(verified.source));
            self.current_rating_capability = RatingWriteCapability::WritableJpeg;
        } else if keep_compare_pixels {
            self.prefetch_sources
                .insert(path.to_path_buf(), Arc::new(verified.source));
            self.compare.set_cached_observation(
                path,
                crate::ratings::RatingObservation {
                    state: verified.state,
                    capability: RatingWriteCapability::WritableJpeg,
                },
            );
        }
        match view {
            SettledWriteView::AdoptPresented => {
                self.start_coherence_watch();
                self.start_auxiliary_load(path);
            }
            SettledWriteView::AdoptBehindIncoming => self.stop_coherence_watch(),
            SettledWriteView::ReloadSelected | SettledWriteView::FolderOnly => {}
        }
        let advance_to = self.next_rating_advance(path);
        let announce_view = if self.compare.is_active()
            && !presented_is_written
            && self.session.selected_path.as_deref() == Some(path)
        {
            SettledWriteView::AdoptPresented
        } else {
            view
        };
        if self.compare.is_active() {
            let exited_compare =
                self.sync_compare_after_catalog_change_with_rating(Some((path, assignment)));
            if !exited_compare {
                self.announce_settled_rating(announce_view, path, assignment);
                self.refresh_compare_pane_sources();
            }
        } else {
            self.announce_settled_rating(announce_view, path, assignment);
        }
        if let Some(next) = advance_to {
            self.go_to_index(next);
        }
    }

    fn clear_full_image_mosaic(&mut self) {
        self.clear_transient_pointer_state();
        self.prefetch_schedule.reset();
        self.prefetch.clear();
        self.prefetch_sources.clear();
        self.prefetch_meta.clear();
        self.prefetch
            .set_limits(prefetch::DEFAULT_CAPACITY, prefetch::DEFAULT_MAX_BYTES);
        self.mosaic = MosaicView::default();
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.clear_mosaic_images();
        }
        self.request_redraw();
    }

    fn sync_mosaic_gpu(&mut self) {
        let Some(page) = self.mosaic.page.as_ref() else {
            return;
        };
        let Some(playlist) = self.playlist.as_ref() else {
            return;
        };
        let candidates: Vec<(PathBuf, Option<Arc<DecodedImage>>, bool)> = page
            .indices
            .iter()
            .filter_map(|index| {
                let path = playlist.files.get(*index)?.clone();
                let is_current = self.session.presented_path.as_deref() == Some(path.as_path());
                let image = if self.mosaic.unavailable_paths.contains(&path) {
                    None
                } else if is_current {
                    self.current_image.clone()
                } else {
                    self.prefetch.get_shared(&path)
                };
                Some((path, image, is_current))
            })
            .collect();
        let focused_path = page
            .indices
            .get(page.focused)
            .and_then(|index| playlist.files.get(*index))
            .cloned();
        let mut failed = Vec::new();
        let mut upload_count = 0_usize;
        let mut upload_pending = false;
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        for (slot, (path, image, is_current)) in candidates.into_iter().enumerate() {
            let already_uploaded = self
                .mosaic
                .uploaded_paths
                .get(slot)
                .and_then(Option::as_ref)
                == Some(&path);
            if already_uploaded {
                continue;
            }
            let Some(image) = image else {
                renderer.clear_mosaic_image(slot);
                if let Some(uploaded) = self.mosaic.uploaded_paths.get_mut(slot) {
                    *uploaded = None;
                }
                continue;
            };
            if is_current {
                match renderer.use_current_image_in_mosaic(slot) {
                    Ok(()) => {
                        if let Some(uploaded) = self.mosaic.uploaded_paths.get_mut(slot) {
                            *uploaded = Some(path);
                        }
                    }
                    Err(error) => {
                        log::warn!("full-image mosaic could not reuse current image: {error}");
                        failed.push(path);
                    }
                }
                continue;
            }
            if upload_count >= 1 {
                upload_pending = true;
                continue;
            }
            match renderer.set_mosaic_image(slot, &image, None) {
                Ok(_) => {
                    upload_count += 1;
                    if let Some(uploaded) = self.mosaic.uploaded_paths.get_mut(slot) {
                        *uploaded = Some(path);
                    }
                }
                Err(error) => {
                    log::warn!(
                        "full-image mosaic omitted {}: {error}",
                        prefetch::privacy_safe_file_name(&path)
                    );
                    renderer.clear_mosaic_image(slot);
                    if let Some(uploaded) = self.mosaic.uploaded_paths.get_mut(slot) {
                        *uploaded = None;
                    }
                    failed.push(path);
                }
            }
        }
        for path in failed {
            self.mosaic.display_limited = true;
            self.mosaic.unavailable_paths.insert(path.clone());
            self.remove_prefetched_image(&path);
        }
        self.recover_unavailable_mosaic_focus(focused_path.as_deref());
        if upload_pending {
            self.request_redraw();
        }
    }

    fn recover_unavailable_mosaic_focus(&mut self, focused_path: Option<&Path>) {
        let Some(page) = self.mosaic.page.as_mut() else {
            return;
        };
        if focused_path.is_some_and(|path| self.mosaic.unavailable_paths.contains(path))
            && let Some(first_loaded) = self.mosaic.uploaded_paths.iter().position(Option::is_some)
        {
            page.focused = first_loaded;
        }
    }

    fn move_mosaic_focus(&mut self, direction: crate::mosaic::FocusDirection) {
        let Some(page) = self.mosaic.page.as_mut() else {
            return;
        };
        let loaded_slots: Vec<usize> = self
            .mosaic
            .uploaded_paths
            .iter()
            .enumerate()
            .filter_map(|(slot, path)| path.as_ref().map(|_| slot))
            .collect();
        if loaded_slots.is_empty() {
            return;
        }
        let focused = loaded_slots
            .iter()
            .position(|slot| *slot == page.focused)
            .unwrap_or(0);
        let mut navigation = crate::mosaic::MosaicPage {
            start: 0,
            indices: loaded_slots.clone(),
            focused,
            page_size: loaded_slots.len().max(1),
        };
        navigation.move_focus(direction);
        page.focused = loaded_slots[navigation.focused];
        self.request_redraw();
    }

    fn move_mosaic_page(&mut self, delta: isize) {
        if self.block_browse_while_busy(BrowseTarget::RatingWriteTarget) {
            return;
        }
        let Some(current) = self.mosaic.page.as_ref() else {
            return;
        };
        let Some(playlist) = self.playlist.as_ref() else {
            return;
        };
        let Some(next) = current.adjacent(playlist.visible_projection(), delta) else {
            return;
        };
        self.install_mosaic_page(next);
    }

    fn step_mosaic_density(&mut self, denser: bool) {
        if self.block_browse_while_busy(BrowseTarget::RatingWriteTarget) {
            return;
        }
        let Some(page) = self.mosaic.page.clone() else {
            return;
        };
        let Some(playlist) = self.playlist.as_ref() else {
            return;
        };
        match crate::mosaic::step_density(playlist.visible_projection(), &page, denser) {
            crate::mosaic::CollageStep::Show(next) => self.install_mosaic_page(next),
            crate::mosaic::CollageStep::OpenFocused => self.open_focused_mosaic_photo(),
            crate::mosaic::CollageStep::Stay => {}
        }
    }

    fn open_focused_mosaic_photo(&mut self) {
        let Some(page) = self.mosaic.page.as_ref() else {
            return;
        };
        if self
            .mosaic
            .uploaded_paths
            .get(page.focused)
            .and_then(Option::as_ref)
            .is_none()
        {
            return;
        }
        let Some(index) = page.indices.get(page.focused).copied() else {
            return;
        };
        self.open_mosaic_photo(index);
    }

    fn open_mosaic_photo(&mut self, index: usize) {
        let ready = self.mosaic.page.as_ref().and_then(|page| {
            page.indices
                .iter()
                .position(|candidate| *candidate == index)
                .filter(|slot| {
                    self.mosaic
                        .uploaded_paths
                        .get(*slot)
                        .and_then(Option::as_ref)
                        .is_some()
                })
                .and_then(|_| self.playlist.as_ref()?.files.get(index))
        });
        if ready.is_none() {
            return;
        }
        if self.block_browse_while_busy(self.browse_target(index)) {
            return;
        }
        self.clear_full_image_mosaic();
        self.go_to_index(index);
    }

    fn install_renderer(&mut self, renderer: Renderer) {
        self.renderer = Some(renderer);
        // A replacement renderer starts with identity, even on the same screen.
        self.display_monitor = None;
        self.display_profile_usable = false;
        self.refresh_system_accessibility();
        self.refresh_display(true);
    }

    fn observe_current_display(&mut self) {
        self.refresh_display(false);
    }

    fn refresh_display(&mut self, recheck_profile: bool) {
        let Some(renderer) = self.renderer.as_ref() else {
            return;
        };
        let current = renderer.window().current_monitor().and_then(|monitor| {
            crate::display_state::monitor_identity(
                monitor.name().as_deref(),
                (monitor.position().x, monitor.position().y),
                (monitor.size().width, monitor.size().height),
                monitor.scale_factor(),
            )
        });
        let observation =
            crate::display_state::observe_display(self.display_monitor.as_ref(), current.as_ref());
        let moved = crate::display_state::should_refresh_profile(observation);
        if !moved && !recheck_profile {
            return;
        }
        let hints =
            crate::display_probe::refresh_display_hints(self.display_hints, current.as_ref());
        let bytes = if crate::display_state::should_fetch_profile(hints, current.as_ref()) {
            crate::display_probe::fetch_display_profile_bytes(
                current
                    .as_ref()
                    .and_then(crate::display_state::MonitorIdentity::name),
                Some(renderer.window().as_ref()),
            )
        } else {
            None
        };
        let replacement = renderer.display_output().replacement(bytes.as_deref());
        log::debug!(
            "display observation: event={observation:?}, session={:?}, advanced_color={:?}, encoding_changed={}",
            hints.session,
            hints.advanced_color,
            replacement.is_some(),
        );
        let Some(output) = replacement else {
            let status_changed = moved || hints != self.display_hints;
            self.display_monitor = current;
            self.display_hints = hints;
            if status_changed {
                self.request_redraw();
            }
            return;
        };
        let previous = renderer.display_output().clone();
        let had_image = renderer.image_size().is_some();
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        renderer.set_display_output(output);
        // set_image keeps the prior texture on failure. Keep its matching
        // transform too, including for later Spot Heal patch uploads.
        if had_image && let Some(image) = self.current_image.as_ref() {
            let preview = self.current_preview.as_ref();
            if renderer.required_preview(image).is_some() && preview.is_none() {
                renderer.set_display_output(previous);
                return;
            }
            if let Err(error) = renderer.set_image(image, preview) {
                renderer.set_display_output(previous);
                log::error!("failed to refresh display color: {error}");
                self.show_toast(self.language.fill(
                    tr!("Could not update display color: {error}"),
                    &[("error", &error.to_string())],
                ));
                return;
            }
        }
        self.display_profile_usable = renderer.display_output().is_applied();
        // In-flight thumbnails are still working sRGB. Only the uploaded
        // textures contain a display conversion and need replacement.
        self.thumb_textures.clear();
        self.display_monitor = current;
        self.display_hints = hints;
        if self.mosaic.is_active() {
            renderer.set_mosaic_slot_count(self.mosaic.uploaded_paths.len());
            self.mosaic.uploaded_paths.fill(None);
        } else if self.compare.is_active() {
            renderer.set_mosaic_slot_count(2);
            self.compare.uploaded_paths = [None, None];
        }
        self.refresh_print_slot_textures();
        if self.mosaic.is_active() {
            self.sync_mosaic_gpu();
        } else if self.compare.is_active() {
            self.sync_compare_gpu();
        }
        self.request_redraw();
    }

    fn request_redraw(&self) {
        if let Some(renderer) = self.renderer.as_ref() {
            renderer.window().request_redraw();
        }
    }

    fn mosaic_frame_geometry(
        &mut self,
        scale_factor: f64,
    ) -> (
        Vec<crate::gpu::MosaicDraw>,
        Option<crate::ui::MosaicUiState>,
    ) {
        let Some(page) = self.mosaic.page.clone() else {
            return (Vec::new(), None);
        };
        let Some(renderer) = self.renderer.as_ref() else {
            return (Vec::new(), None);
        };
        let size = renderer.window_size();
        let Some(viewport) = crate::view::safe_viewport_rect(
            (size.width, size.height),
            crate::view::ViewportInsets::default(),
        ) else {
            return (Vec::new(), None);
        };
        let loaded: Vec<(usize, (u32, u32))> = self
            .mosaic
            .uploaded_paths
            .iter()
            .enumerate()
            .filter_map(|(slot, path)| {
                path.as_ref()?;
                Some((slot, renderer.mosaic_image_size(slot)?))
            })
            .collect();
        let upload_ready = self.playlist.as_ref().is_some_and(|playlist| {
            page.indices.iter().enumerate().any(|(slot, index)| {
                self.mosaic
                    .uploaded_paths
                    .get(slot)
                    .and_then(Option::as_ref)
                    .is_none()
                    && playlist.files.get(*index).is_some_and(|path| {
                        self.session.presented_path.as_deref() == Some(path.as_path())
                            || self.prefetch.contains(path)
                    })
            })
        });
        let loading = self.prefetch_schedule.in_flight_len() > 0 || upload_ready;
        let gap = LogicalSize::new(3_u32, 3_u32)
            .to_physical::<u32>(scale_factor)
            .width
            .clamp(1, 12);
        let display_sizes = loaded
            .iter()
            .map(|(slot, image_size)| {
                page.indices
                    .get(*slot)
                    .map_or(*image_size, |catalog_index| {
                        self.mosaic_photo_display_size(*image_size, *catalog_index)
                    })
            })
            .collect::<Vec<_>>();
        let grid = crate::mosaic::dense_collage(viewport, &display_sizes, gap);
        let projection_total = self.playlist.as_ref().map_or(0, Playlist::visible_len);
        let mut draws = Vec::with_capacity(loaded.len());
        let mut cells = Vec::with_capacity(loaded.len());
        for ((slot, image_size), cell) in loaded.into_iter().zip(grid.cells) {
            let Some(catalog_index) = page.indices.get(slot).copied() else {
                continue;
            };
            let placement = self.mosaic_photo_placement(
                (size.width, size.height),
                image_size,
                cell,
                catalog_index,
            );
            draws.push(crate::gpu::MosaicDraw {
                slot,
                placement,
                viewport: cell,
            });
            if let Some(rect) = cell.logical_bounds(scale_factor) {
                cells.push(crate::ui::MosaicCell {
                    catalog_index,
                    projection_position: page.start.saturating_add(slot).saturating_add(1),
                    projection_total,
                    rect,
                    selected: page.focused == slot,
                });
            }
        }
        let ready = draws.len();
        let target = page.indices.len();
        let state = self.mosaic_load_state(ready, target, loading);
        (
            draws,
            Some(crate::ui::MosaicUiState {
                cells,
                ready,
                target,
                state,
            }),
        )
    }

    fn mosaic_photo_display_size(
        &self,
        image_size: (u32, u32),
        catalog_index: usize,
    ) -> (u32, u32) {
        let is_current = self.playlist.as_ref().is_some_and(|playlist| {
            self.session.presented_path.as_deref()
                == playlist.files.get(catalog_index).map(PathBuf::as_path)
        });
        if is_current && self.transform.rotation_steps.rem_euclid(2) != 0 {
            (image_size.1, image_size.0)
        } else {
            image_size
        }
    }

    fn mosaic_load_state(
        &self,
        ready: usize,
        target: usize,
        loading: bool,
    ) -> crate::ui::MosaicLoadState {
        if loading {
            crate::ui::MosaicLoadState::Loading
        } else if ready == target {
            crate::ui::MosaicLoadState::Ready
        } else if self.mosaic.memory_limited {
            crate::ui::MosaicLoadState::MemoryLimited
        } else if self.mosaic.display_limited {
            crate::ui::MosaicLoadState::DisplayLimited
        } else {
            crate::ui::MosaicLoadState::Incomplete
        }
    }

    fn mosaic_photo_placement(
        &self,
        target: (u32, u32),
        image_size: (u32, u32),
        cell: crate::view::PhysicalViewport,
        catalog_index: usize,
    ) -> crate::view::Placement {
        let is_current = self.playlist.as_ref().is_some_and(|playlist| {
            self.session.presented_path.as_deref()
                == playlist.files.get(catalog_index).map(PathBuf::as_path)
        });
        let rotated90 = is_current && self.transform.rotation_steps.rem_euclid(2) != 0;
        let mut placement =
            crate::view::fit_to_physical_viewport(target, image_size, cell, rotated90);
        if is_current {
            placement.uv_matrix = crate::view::uv_transform(
                self.transform.rotation_steps,
                self.transform.flip_h,
                self.transform.flip_v,
            );
        }
        placement
    }

    fn rotate_current(&mut self, quarter_turns: i32) {
        if self
            .block_action_with_mode_allowance(BlockedAction::RotateImage, ActiveModeAllowance::Crop)
        {
            return;
        }
        if self.current_loaded_path().is_some() {
            self.transform.rotation_steps += quarter_turns;
            if self.transform.is_cropping
                && let Some(image_size) = self.renderer.as_ref().and_then(Renderer::image_size)
            {
                let ratio =
                    crop_ratio_for_source(self.transform.crop_ratio, self.transform.rotation_steps);
                let current = self
                    .transform
                    .crop_rect
                    .unwrap_or_else(|| default_crop_rect(image_size, ratio));
                let fitted = fit_crop_rect_to_ratio(current, image_size, ratio);
                let angle = self.effective_straighten_degrees();
                self.transform.crop_rect = Some(crate::crop::constrain_crop_rect_for_straighten(
                    fitted, image_size, angle, ratio,
                ));
            }
            self.request_redraw();
        }
    }

    fn flip_current_horizontally(&mut self) {
        if self
            .block_action_with_mode_allowance(BlockedAction::FlipImage, ActiveModeAllowance::Crop)
        {
            return;
        }
        if self.current_loaded_path().is_some() {
            self.transform.flip_h = !self.transform.flip_h;
            self.constrain_crop_for_active_straighten();
            self.request_redraw();
        }
    }

    fn flip_current_vertically(&mut self) {
        if self
            .block_action_with_mode_allowance(BlockedAction::FlipImage, ActiveModeAllowance::Crop)
        {
            return;
        }
        if self.current_loaded_path().is_some() {
            self.transform.flip_v = !self.transform.flip_v;
            self.constrain_crop_for_active_straighten();
            self.request_redraw();
        }
    }

    /// Open the shortcut list. This only changes chrome. It does not cancel a
    /// decode, a neighbor prefetch, or any other background job.
    fn show_keyboard_shortcuts_panel(&mut self) {
        self.show_keyboard_shortcuts = true;
        self.show_about = false;
        self.show_update = false;
        self.show_preferences = false;
        self.show_file_associations = false;
        self.print_dialog = None;
        self.request_redraw();
    }

    fn handle_single_key_shortcut(&mut self, key: &str) {
        if let Some(assignment) = rating_assignment_for_key(key, false) {
            if rating_keys_apply(self.transform.is_cropping, self.heal.active) {
                self.request_rating_assignment(assignment);
            }
            return;
        }
        match key {
            "o" | "O" => self.open_image_dialog(),
            "e" | "E" => self.toggle_clipping_zebras(),
            "p" | "P" => self.toggle_focus_peaking(),
            "k" | "K" if self.modifiers.shift_key() => self.flip_composition_guide(),
            "k" | "K" => self.cycle_composition_guide(),
            "t" | "T" => {
                self.show_tools_panel = !self.show_tools_panel;
                self.request_redraw();
            }
            "g" | "G" if self.modifiers.shift_key() => self.toggle_full_image_mosaic(),
            "g" | "G" => {
                if self
                    .playlist
                    .as_ref()
                    .is_some_and(|playlist| filmstrip_is_available(playlist.visible_len()))
                {
                    self.show_filmstrip_panel = !self.show_filmstrip_panel;
                    self.request_redraw();
                } else {
                    self.show_toast(
                        self.language
                            .localize(tr!("Folder previews need more than one image")),
                    );
                }
            }
            "i" | "I" => {
                self.show_image_info = !self.show_image_info;
                self.request_redraw();
            }
            "r" | "R" => {
                self.rotate_current(1);
            }
            "l" | "L" => {
                self.rotate_current(-1);
            }
            "h" | "H" => {
                self.flip_current_horizontally();
            }
            "v" | "V" => {
                self.flip_current_vertically();
            }
            "c" | "C" if self.modifiers.shift_key() => self.toggle_two_up_compare(),
            "c" | "C" => self.toggle_crop_mode(),
            "j" | "J" => self.toggle_heal_mode(),
            "/" if self.heal.active => self.refresh_heal_source(),
            "u" | "U" if !self.heal.active => self.undo_trash(),
            "x" | "X" if self.transform.is_cropping => self.swap_crop_ratio(),
            "+" | "=" => self.zoom_at_viewport_center(1.15),
            "-" | "_" => self.zoom_at_viewport_center(1.0 / 1.15),
            "[" => self.step_sequence(-1),
            "]" => self.step_sequence(1),
            _ => {}
        }
    }

    fn navigate(&mut self, delta: isize) {
        if let Some(playlist) = &self.playlist
            && let Some(new_index) = playlist.navigation_target(delta)
            && new_index != playlist.index
        {
            self.go_to_index(new_index);
            return;
        }
        if self.rating_filter_is_empty() {
            self.set_rating_filter(RatingFilter::All);
            return;
        }
        let empty_outside_filter = self
            .playlist
            .as_ref()
            .is_some_and(|playlist| playlist.outside_filter() && playlist.visible_len() == 0);
        if empty_outside_filter {
            if let Some(playlist) = self.playlist.as_mut() {
                playlist.dismiss_outside_filter();
            }
            self.apply_filter_selection(FilterSelection::Empty);
        }
    }

    fn rating_filter_is_empty(&self) -> bool {
        self.rating_scan_worker.is_none()
            && self
                .playlist
                .as_ref()
                .is_some_and(Playlist::empty_filter_can_show_all)
    }

    fn escape_context(&self) -> EscapeContext {
        EscapeContext {
            context_menu_open: self.context_menu_pos.is_some(),
            is_cropping: self.transform.is_cropping,
            is_healing: self.heal.active,
            is_compare: self.compare.is_active(),
            is_mosaic: self.mosaic.is_active(),
            empty_rating_filter: self.rating_filter_is_empty(),
            is_fullscreen: self.is_fullscreen,
        }
    }

    fn go_to_index(&mut self, new_index: usize) {
        self.cancel_open_with_check();
        if self.block_browse_while_busy(self.browse_target(new_index)) {
            return;
        }
        self.toast.dismiss_navigation_notice();
        self.go_to_index_ready(new_index);
    }

    fn browse_target(&self, index: usize) -> BrowseTarget {
        BrowseTarget::for_image(
            self.playlist
                .as_ref()
                .and_then(|playlist| playlist.files.get(index))
                .map(PathBuf::as_path),
            self.rating_write_worker
                .as_ref()
                .map(|worker| worker.path.as_path()),
        )
    }

    /// Navigate after a caller has completed its own mutation preflight.
    ///
    /// A submitted source-removal worker intentionally remains active while the
    /// surviving neighbor begins presentation, so this path must not repeat the
    /// ordinary busy check.
    fn go_to_index_ready(&mut self, new_index: usize) {
        let Some(playlist) = &self.playlist else {
            return;
        };
        if playlist.files.is_empty() || new_index >= playlist.files.len() {
            return;
        }
        self.navigation_velocity
            .record_step(playlist.index, new_index);
        let next_path = playlist.files[new_index].clone();
        let Some(current_path) = playlist.files.get(playlist.index) else {
            return;
        };
        let plan = navigation_image_plan(
            playlist.index,
            new_index,
            current_path,
            &next_path,
            self.session.presented_path.as_deref(),
            self.current_image.is_some(),
            self.current_image_reuse,
        );
        let retained_image = if plan == NavigationImagePlan::RetainPresented {
            self.current_image.as_ref().and_then(|image| {
                self.current_source
                    .as_ref()
                    .map(|source| (current_path.clone(), Arc::clone(image), Arc::clone(source)))
            })
        } else {
            None
        };

        self.cancel_rating_disclosure_for_source_change();

        let Some(playlist) = self.playlist.as_mut() else {
            return;
        };
        playlist.select(new_index);
        self.session.selected_path = Some(next_path.clone());
        self.transform = Transform::default();

        if plan == NavigationImagePlan::ReusePresented {
            self.cancel_pending_image_load();
            // A retained alias must leave the cache before pixel editing can
            // regain unique ownership of the displayed decode.
            self.remove_prefetched_image(&next_path);
            self.prefetch_schedule.allow(&next_path);
            self.session.set_presented(next_path.clone());
            self.start_auxiliary_load(&next_path);
            self.kick_prefetch();
            self.request_redraw();
            return;
        }

        // Reserve the requested cache entry before retaining the outgoing
        // image, so cache pressure cannot evict the image the user selected.
        let cached_target = self.take_prefetched_image(&next_path);
        if let Some((path, image, source)) = retained_image
            && self.insert_ranked_neighbor(
                path.clone(),
                LoadedImage {
                    image,
                    source,
                    has_transparency: self.presented_has_transparency,
                    reduced_from: self.presented_reduced_from,
                },
            )
        {
            // Cancel any speculative decode that could replace the exact
            // trusted pixels retained above.
            self.prefetch_schedule.allow(&path);
        }
        self.spawn_image_load_with_cached(next_path, cached_target, false, false);
        self.kick_prefetch();
    }

    fn collage_prefetch_limits(&self, slots: usize) -> (u32, u64) {
        let (adapter_max_dim, adapter_max_pixels) = self
            .renderer
            .as_ref()
            .map_or((u32::MAX, u64::MAX), Renderer::upload_limits);
        let pixels = crate::mosaic::display_pixel_budget(
            self.current_image
                .as_ref()
                .map_or(0, |image| image.rgba.len()),
            slots,
        )
        .min(adapter_max_pixels);
        (adapter_max_dim, pixels)
    }

    /// Decode nearby playlist entries into the in-memory cache (no disk writes).
    fn kick_prefetch(&mut self) {
        if !neighbor_decode_may_start(
            self.session.is_loading() && self.presented_reduced_from.is_none(),
            self.mosaic.is_active() || self.compare.is_active(),
        ) {
            return;
        }
        let mut blocked = self.pending_source_removal_paths();
        // A neighbor decode must not race a rating write's atomic replacement.
        if let Some(worker) = self.rating_write_worker.as_ref() {
            blocked.insert(worker.path.clone());
        }
        let Some(playlist) = &self.playlist else {
            return;
        };
        self.prefetch_schedule
            .sync_selection(self.session.selected_path.as_deref());
        let candidate_paths: Vec<PathBuf> = if let Some(pair) = self.compare.pair.as_ref() {
            pair.indices()
                .into_iter()
                .filter_map(|index| playlist.files.get(index).cloned())
                .filter(|path| {
                    let preview_in_flight = self
                        .preview_job
                        .as_ref()
                        .is_some_and(|job| job.context().path == *path);
                    !preview_in_flight
                        && (self.session.presented_path.as_deref() != Some(path.as_path())
                            || (self.presented_reduced_from.is_some()
                                && !(self.session.is_loading()
                                    && self.session.selected_path.as_deref()
                                        == Some(path.as_path()))))
                })
                .collect()
        } else if let Some(page) = self.mosaic.page.as_ref() {
            page.indices
                .iter()
                .filter_map(|index| playlist.files.get(*index).cloned())
                .filter(|path| self.session.presented_path.as_deref() != Some(path.as_path()))
                .collect()
        } else {
            playlist.visible_neighbor_paths(
                self.navigation_velocity.heading(),
                self.navigation_velocity.neighbors_ahead(),
                self.navigation_velocity.neighbors_behind(),
            )
        };
        let collage_slots = self.mosaic.is_active().then_some(candidate_paths.len());
        let candidate_paths = exclude_blocked_neighbors(candidate_paths, &blocked);
        let collage_limits = collage_slots.map(|slots| self.collage_prefetch_limits(slots));
        let mut keep_paths: HashSet<&Path> = candidate_paths.iter().map(PathBuf::as_path).collect();
        if let Some(selected) = self.session.selected_path.as_deref() {
            keep_paths.insert(selected);
        }
        self.prefetch_schedule.cancel_superseded_except(&keep_paths);

        let targets: Vec<(PathBuf, Option<crate::fs::ScanProvenance>)> = candidate_paths
            .into_iter()
            .filter(|p| !self.prefetch.contains(p) && self.prefetch_schedule.is_eligible(p))
            .filter(|p| {
                !self.mosaic.unavailable_paths.contains(p)
                    && !self.compare.unavailable_paths.contains(p)
            })
            .map(|path| {
                let provenance = playlist.scan_provenance(&path);
                (path, provenance)
            })
            .collect();
        if targets.is_empty() {
            return;
        }

        let neighbor_viewport_edge = if self.compare.is_active() {
            0
        } else {
            self.renderer.as_ref().map_or(0, |renderer| {
                let size = renderer.window_size();
                size.width.max(size.height)
            })
        };
        for (path, provenance) in targets {
            self.submit_prefetch_target(path, provenance, collage_limits, neighbor_viewport_edge);
        }
    }

    fn submit_prefetch_target(
        &mut self,
        path: PathBuf,
        provenance: Option<crate::fs::ScanProvenance>,
        collage_limits: Option<(u32, u64)>,
        neighbor_viewport_edge: u32,
    ) {
        let event_proxy = self.event_proxy.clone();
        let notify = move || {
            let _ = event_proxy.send_event(UserEvent::Wake);
        };
        let _ = match (provenance, collage_limits) {
            (Some(provenance), Some((max_edge, pixels))) => {
                self.prefetch_schedule.request_collage_scanned_with_limits(
                    path,
                    provenance,
                    max_edge,
                    pixels,
                    notify,
                    crate::decode::schedule_background_decode,
                )
            }
            (None, Some((max_edge, pixels))) => self.prefetch_schedule.request_collage_with_limits(
                path,
                max_edge,
                pixels,
                notify,
                crate::decode::schedule_background_decode,
            ),
            (Some(provenance), None) => self
                .prefetch_schedule
                .request_scanned_neighbor_for_viewport(
                    path,
                    provenance,
                    neighbor_viewport_edge,
                    notify,
                    crate::decode::schedule_background_decode,
                ),
            (None, None) => self.prefetch_schedule.request_neighbor_for_viewport(
                path,
                neighbor_viewport_edge,
                notify,
                crate::decode::schedule_background_decode,
            ),
        };
    }

    fn record_non_retained_prefetch(
        &mut self,
        path: &Path,
        image_bytes: usize,
        overview_active: bool,
    ) -> (bool, Option<String>) {
        let disposition = crate::prefetch::prefetch_non_retained_disposition(
            overview_active,
            image_bytes,
            self.prefetch.max_bytes(),
        );
        if self.mosaic.is_active() {
            self.mosaic.memory_limited = true;
            self.mosaic.unavailable_paths.insert(path.to_path_buf());
        } else if self.compare.is_active() {
            self.compare.memory_limited = true;
            self.compare.unavailable_paths.insert(path.to_path_buf());
        } else if disposition == crate::prefetch::PrefetchNonRetainedDisposition::DeferForSelection
        {
            self.prefetch_schedule.defer_for_current_selection(path);
        }
        let terminal = disposition == crate::prefetch::PrefetchNonRetainedDisposition::Terminal;
        let diagnostic = terminal.then(|| {
            format!(
                "neighbor prefetch skipped for {} because it exceeds the cache budget",
                prefetch::privacy_safe_file_name(path)
            )
        });
        (terminal, diagnostic)
    }

    fn cache_prefetch_neighbor(
        &mut self,
        path: &Path,
        image: LoadedImage,
    ) -> (bool, bool, Option<String>) {
        let upgrade_compare_presented = self.compare.is_active()
            && image.reduced_from.is_none()
            && self.session.presented_path.as_deref() == Some(path)
            && self.presented_reduced_from.is_some()
            && self
                .renderer
                .as_ref()
                .is_none_or(|renderer| renderer.required_preview(&image.image).is_none());
        if upgrade_compare_presented {
            self.display_loaded_image(path, image);
            return if self.presented_reduced_from.is_some() {
                self.compare.unavailable_paths.insert(path.to_path_buf());
                (false, true, None)
            } else {
                (true, false, None)
            };
        }
        let image_bytes = image.image.rgba.len();
        let overview_active = self.mosaic.is_active() || self.compare.is_active();
        let retained = if overview_active {
            self.insert_mosaic_image_if_fits(path.to_path_buf(), image)
        } else {
            self.insert_ranked_neighbor(path.to_path_buf(), image)
        };
        let (is_terminal, message) = if retained {
            (false, None)
        } else {
            self.record_non_retained_prefetch(path, image_bytes, overview_active)
        };
        (false, is_terminal, message)
    }

    fn poll_prefetch(&mut self) {
        let poll = self.prefetch_schedule.poll();
        let completed = poll.made_progress();
        let mut presented = false;
        for completion in poll.into_completions() {
            let (path, result, superseded) = completion.into_parts();
            let selected_with_foreground = self.session.selected_path.as_deref()
                == Some(path.as_path())
                && self.session.is_loading();
            let path_in_playlist = self
                .playlist
                .as_ref()
                .is_some_and(|playlist| playlist.files.iter().any(|item| item == &path));
            let destination = prefetch_destination(
                self.session.selected_path.as_deref(),
                self.session.is_loading() || self.session.load_error.is_some(),
                self.mosaic.is_active() || self.compare.is_active(),
                path_in_playlist,
                &path,
            );
            let mut diagnostic = None;
            let terminal = match result {
                Ok(Some(_)) if superseded => false,
                Ok(Some(image)) => match destination {
                    PrefetchDestination::PresentSelected => {
                        if image.reduced_from.is_none() {
                            if let Some(timing) = self.trash_frame.as_mut() {
                                timing.selected_prefetch_won(
                                    self.session.generation.load(Ordering::Acquire),
                                );
                            }
                            self.session.cancel_pending_load();
                            self.display_loaded_image(&path, image);
                            presented = true;
                        } else if self.session.presented_path.as_deref() != Some(path.as_path()) {
                            if self.session.is_loading() {
                                self.display_loaded_image(&path, image);
                            } else {
                                self.spawn_image_load_with_cached(
                                    path.clone(),
                                    Some(image),
                                    false,
                                    false,
                                );
                            }
                            presented = true;
                        }
                        false
                    }
                    PrefetchDestination::CacheNeighbor => {
                        let (upgraded, is_terminal, message) =
                            self.cache_prefetch_neighbor(&path, image);
                        if upgraded {
                            presented = true;
                        }
                        diagnostic = message;
                        is_terminal
                    }
                    PrefetchDestination::Ignore => false,
                },
                Ok(None) => false,
                Err(_) if selected_with_foreground => false,
                Err(failure) => {
                    if self.mosaic.is_active() {
                        self.mosaic.unavailable_paths.insert(path.clone());
                    } else if self.compare.is_active() {
                        self.compare.unavailable_paths.insert(path.clone());
                    }
                    diagnostic = Some(format!(
                        "neighbor prefetch failed for {}: {}",
                        prefetch::privacy_safe_file_name(&path),
                        failure.diagnostic_name()
                    ));
                    true
                }
            };
            let effective_terminal = self
                .prefetch_schedule
                .record_outcome(&path, terminal, superseded);
            if effective_terminal && let Some(diagnostic) = diagnostic {
                log::warn!("{diagnostic}");
            }
        }
        if completed {
            self.kick_prefetch();
            if self.show_filmstrip_panel && self.filmstrip_panel_open {
                self.request_thumbs_for_filmstrip();
            }
        }
        if self.mosaic.is_active() {
            self.sync_mosaic_gpu();
        } else if self.compare.is_active() {
            self.sync_compare_gpu();
            self.request_redraw();
        }
        if presented && let Some(renderer) = self.renderer.as_ref() {
            renderer.window().request_redraw();
        }
    }

    fn trash_current(&mut self) {
        let frame_start = (log::log_enabled!(log::Level::Info)
            && !self.mosaic.is_active()
            && !self.compare.is_active())
        .then(|| {
            (
                Instant::now(),
                self.prefetch
                    .bytes_with_displayed(self.current_image.as_deref()),
            )
        });
        if self.is_clipboard_image {
            self.show_toast(
                self.language
                    .localize(tr!("Clipboard image is not saved on disk yet")),
            );
            return;
        }
        let Some((path, source)) = self.removal_candidate() else {
            if let Some(message) = removal_unready_message(
                self.language,
                GuardedSourceAction::Trash,
                self.mosaic.is_active() || self.compare.is_active(),
                self.session.selected_path.is_some(),
                self.session.load_error.is_some(),
            ) {
                self.show_toast(Localized::from_translated_seam(message));
            }
            return;
        };
        if let Some(blocker) =
            trash_submission_work_blocker(self.active_work(ActiveModeAllowance::None))
        {
            self.refuse_blocked_action(BlockedAction::Trash, blocker);
            return;
        }
        if let Some(message) = self
            .curation_recovery
            .source_removal_preflight(self.language)
        {
            self.show_toast(Localized::from_translated_seam(message));
            return;
        }
        let mut pending = PendingTrash {
            queued_at: None,
            context: self.removal_context_for_path(path),
            source,
        };
        let active = self
            .curation_worker
            .as_ref()
            .map(|worker| worker.context.kind());
        match trash_admission(active, self.pending_trash.len()) {
            TrashAdmission::Queue => {
                if let Some(timing) = &mut self.trash_timing {
                    pending.queued_at = Some(Instant::now());
                    timing.queued(self.pending_trash.len() + 1);
                }
                self.commit_submitted_removal(&pending.context);
                self.pending_trash.push_back(pending);
                self.request_redraw();
            }
            TrashAdmission::Full => {
                self.show_status_toast(self.language.localize(tr!("The Trash queue is full. Wait for the current moves to finish before continuing.")));
                return;
            }
            TrashAdmission::Busy(kind) => {
                self.refuse_blocked_action(BlockedAction::Trash, curation_work(kind));
                return;
            }
            TrashAdmission::Start => {
                self.trash_timing =
                    log::log_enabled!(log::Level::Info).then(|| TrashTiming::start(Instant::now()));
                // Drop speculative handles and advance the catalog before the
                // platform move starts, matching the queued-Trash order.
                self.commit_submitted_removal(&pending.context);
                if !self.start_trash_worker(&pending) {
                    self.revert_submitted_removal(&pending.context);
                    self.finish_trash_timing(TrashDrain::SpawnFailed);
                    self.show_status_toast(
                        self.language
                            .localize(tr!("Could not start the move to Trash. Nothing was moved.")),
                    );
                    self.trash_frame = None;
                    return;
                }
            }
        }
        self.trash_frame = frame_start.and_then(|(now, bytes)| {
            self.session.selected_path.as_ref()?;
            Some(TrashFrameTiming::start(
                now,
                self.session.generation.load(Ordering::Acquire),
                bytes,
            ))
        });
    }

    fn finish_trash_timing(&mut self, end: TrashDrain) {
        if let Some(timing) = self.trash_timing.take() {
            log::info!("{}", timing.report(end, Instant::now()));
        }
    }

    fn start_trash_worker(&mut self, pending: &PendingTrash) -> bool {
        let mut context = pending.context.clone();
        if restore_targets_active_playlist(
            self.playlist.as_ref(),
            self.playlist_scope.as_ref(),
            context.scope.as_ref(),
        ) && let Some(index) = self.playlist.as_ref().and_then(|playlist| {
            playlist
                .files
                .iter()
                .position(|entry| entry == &context.path)
        }) {
            context.playlist_index = index;
        }
        let path = context.path.clone();
        let source = Arc::clone(&pending.source);
        self.start_curation_worker(
            "viewr-trash-move",
            CurationContext::Trash(context),
            move || CurationCompletion::Trash {
                result: crate::curate::move_source_to_trash(&path, &source),
            },
        )
    }

    fn start_next_pending_trash(&mut self) -> TrashQueueProgress {
        let mut queue = std::mem::take(&mut self.pending_trash);
        let progress = submit_next_trash(&mut queue, |pending| {
            if let (Some(timing), Some(since)) = (&mut self.trash_timing, pending.queued_at) {
                timing.waited(since, Instant::now());
            }
            self.start_trash_worker(pending)
        });
        self.pending_trash = queue;
        if progress == TrashQueueProgress::Failed {
            let not_moved = self.revert_abandoned_trash_queue();
            log::error!("queued Trash worker spawn failed: not_moved={not_moved}");
            self.show_status_toast(queued_trash_spawn_failure(self.language, not_moved));
        }
        progress
    }

    fn observe_abandoned_trash_wait(&mut self) {
        // FIFO means the front has waited longest among discarded requests.
        if let (Some(timing), Some(since)) = (
            &mut self.trash_timing,
            self.pending_trash.front().and_then(|entry| entry.queued_at),
        ) {
            timing.waited(since, Instant::now());
        }
    }

    fn revert_abandoned_trash_queue(&mut self) -> usize {
        self.observe_abandoned_trash_wait();
        rollback_trash_queue(std::mem::take(&mut self.pending_trash), |queued| {
            self.revert_submitted_removal(&queued.context);
        })
    }

    fn reconcile_pending_trash_after_terminal(
        &mut self,
        kind: CurationKind,
        terminal: CurationTerminalState,
    ) -> Option<CurationTerminalState> {
        // finish_trash_move already rolled back the queue and classified
        // the drain on error. Only a confirmed move can start another one.
        if !matches!(
            (kind, terminal),
            (CurationKind::Trash, CurationTerminalState::Succeeded)
        ) {
            return Some(terminal);
        }
        if let Some(timing) = &mut self.trash_timing {
            timing.moved();
        }
        let progress = self.start_next_pending_trash();
        match progress {
            TrashQueueProgress::Running => {}
            TrashQueueProgress::Finished => self.finish_trash_timing(TrashDrain::Complete),
            TrashQueueProgress::Failed => self.finish_trash_timing(TrashDrain::SpawnFailed),
        }
        progress.terminal_after(terminal)
    }

    fn reconcile_uncertain_entry(&mut self, path: &Path) {
        if self.session.selected_path.is_some() {
            self.refresh_folder_membership();
        } else if !self.exclusive_folder_scan()
            && let Some(parent) = path.parent()
        {
            // A one-file catalog can have no selection after Trash. Replace
            // any older sibling scan so it cannot omit a late restore.
            self.start_folder_scan(
                parent.to_owned(),
                ScanPurpose::SelectedFile {
                    path: path.to_owned(),
                    missing_recovery: false,
                },
            );
        }
    }

    fn refresh_after_uncertain_removal(&mut self, context: &RemovalContext) {
        if restore_targets_active_playlist(
            self.playlist.as_ref(),
            self.playlist_scope.as_ref(),
            context.scope.as_ref(),
        ) {
            self.reconcile_uncertain_entry(&context.path);
        }
    }

    fn finish_disconnected_curation(&mut self, context: &CurationContext, submitted: usize) {
        self.close_after_curation = false;
        self.close_after_save = false;
        let kind = context.kind();
        let abandoned = self.revert_abandoned_trash_queue();
        if let Some(removal) = context.removal_context() {
            self.revert_submitted_removal(removal);
            self.refresh_after_uncertain_removal(removal);
        }
        log::error!(
            "curation worker disconnected before a result: operation={kind:?}, submitted={submitted}, abandoned={abandoned}"
        );
        let message = curation_recovery_message(self.language, kind);
        self.curation_recovery.record(kind, abandoned);
        let message = Localized::from_translated_seam(message);
        self.show_status_toast(queued_trash_abandoned_message(
            self.language,
            message,
            abandoned,
        ));
    }

    fn start_curation_worker(
        &mut self,
        name: &'static str,
        context: CurationContext,
        work: impl FnOnce() -> CurationCompletion + Send + 'static,
    ) -> bool {
        let kind = context.kind();
        let submitted = context.submitted();
        let event_proxy = self.event_proxy.clone();
        let spawn = spawn_curation_thread(name, work, move || {
            let _ = event_proxy.send_event(UserEvent::Wake);
        });
        let Ok((result_rx, join)) = spawn else {
            log::error!("curation worker spawn failed: operation={kind:?}, submitted={submitted}");
            return false;
        };
        log::info!("curation worker started: operation={kind:?}, submitted={submitted}");
        self.curation_worker = Some(CurationWorker {
            context,
            result_rx,
            join: Some(join),
        });
        self.request_redraw();
        true
    }

    fn active_work(&self, allowance: ActiveModeAllowance) -> [Option<CurrentWork>; 10] {
        let source_verification = self
            .open_with_job
            .is_some()
            .then_some(CurrentWork::SourceVerification);
        let spot_heal = spot_heal_work(
            self.heal.active,
            self.heal.is_busy(),
            self.heal.painting,
            allowance,
        );
        [
            self.curation_worker
                .as_ref()
                .map(|worker| curation_work(worker.context.kind())),
            source_verification,
            self.exclusive_folder_scan()
                .then_some(CurrentWork::FolderScan),
            image_preparation_work(self.session.is_loading(), self.preview_job.is_some()),
            crop_work(
                self.transform.is_cropping,
                self.transform.crop_start.is_some(),
                self.crop_in_progress(),
                allowance,
            ),
            self.resize_job.is_some().then_some(CurrentWork::Resize),
            self.save_transaction_active().then_some(CurrentWork::Save),
            (self.print_export_job.is_some() || self.print_slot_job.is_some())
                .then_some(CurrentWork::Print),
            self.rating_write_worker
                .is_some()
                .then_some(CurrentWork::RatingWrite),
            spot_heal,
        ]
    }

    fn busy_blocker(&self, allowance: ActiveModeAllowance) -> Option<CurrentWork> {
        current_work_blocker(self.active_work(allowance))
    }

    fn block_action_with_mode_allowance(
        &mut self,
        action: BlockedAction,
        allowance: ActiveModeAllowance,
    ) -> bool {
        if let Some(blocker) = self.busy_blocker(allowance) {
            self.refuse_blocked_action(action, blocker);
            true
        } else {
            false
        }
    }

    fn block_action_while_busy(&mut self, action: BlockedAction) -> bool {
        self.block_action_with_mode_allowance(action, ActiveModeAllowance::None)
    }

    fn block_edit_history_while_busy(&mut self, action: BlockedAction) -> bool {
        self.block_action_with_mode_allowance(action, ActiveModeAllowance::SpotHeal)
    }

    fn block_browse_while_busy(&mut self, target: BrowseTarget) -> bool {
        if let Some(blocker) =
            browse_work_blocker(self.active_work(ActiveModeAllowance::None), target)
        {
            self.refuse_blocked_action(BlockedAction::Browse, blocker);
            true
        } else {
            false
        }
    }

    fn block_action_while_curating(&mut self, action: BlockedAction) -> bool {
        let Some(worker) = self.curation_worker.as_ref() else {
            return false;
        };
        let blocker = curation_work(worker.context.kind());
        self.refuse_blocked_action(action, blocker);
        true
    }

    fn block_open_source_while_busy(&mut self, action: BlockedAction) -> bool {
        if let Some(blocker) = open_source_work_blocker(self.active_work(ActiveModeAllowance::None))
        {
            self.refuse_blocked_action(action, blocker);
            true
        } else {
            false
        }
    }

    /// Explain why a requested action was refused. The refusal is the only
    /// response to that request, so it is always announced politely. Every
    /// `blocked_action_message` reaches the user through this method.
    fn refuse_blocked_action(&mut self, action: BlockedAction, blocker: CurrentWork) {
        self.show_status_toast(Localized::from_translated_seam(blocked_action_message(
            self.language,
            action,
            blocker,
        )));
    }

    fn show_toast(&mut self, msg: Localized) {
        self.present_toast(msg, ToastAnnouncement::Visual);
    }

    /// Show an outcome that assistive technology announces politely. Use it
    /// for results of an action the user just requested whose only feedback is
    /// this message, such as a rating write, so the announcement follows the
    /// message kind rather than its wording in any one language.
    fn show_status_toast(&mut self, msg: Localized) {
        self.present_toast(msg, ToastAnnouncement::PoliteStatus);
    }

    fn settled_rating_message(&self, assignment: RatingAssignment, name: &str) -> Localized {
        if name.is_empty() {
            match assignment {
                RatingAssignment::Clear => self.language.localize(tr!("Rating cleared.")),
                RatingAssignment::Set(rating) => self.language.fill(
                    tr!("Rating {rating} of 5 saved."),
                    &[("rating", &rating.get().to_string())],
                ),
            }
        } else {
            match assignment {
                RatingAssignment::Clear => self
                    .language
                    .fill(tr!("Rating cleared for {name}."), &[("name", name)]),
                RatingAssignment::Set(rating) => self.language.fill(
                    tr!("Rating {rating} of 5 saved for {name}."),
                    &[("rating", &rating.get().to_string()), ("name", name)],
                ),
            }
        }
    }

    /// Announce a successful rating only while its photo is still the one on
    /// screen or the one being reloaded. A later photo does not inherit it.
    fn announce_settled_rating(
        &mut self,
        view: SettledWriteView,
        path: &Path,
        assignment: RatingAssignment,
    ) {
        if !show_settled_rating_outcome(view) {
            return;
        }
        let name = prefetch::privacy_safe_file_name(path);
        let message = self.settled_rating_message(assignment, &name);
        self.show_image_status_toast(message);
    }

    /// Announce a rating outcome for the photo on screen. Moving to another
    /// photo clears it, and it still expires after three seconds.
    fn show_image_status_toast(&mut self, msg: Localized) {
        self.toast.show_image_outcome(
            msg.into_string(),
            ToastAnnouncement::PoliteStatus,
            Instant::now(),
        );
        if let Some(renderer) = self.renderer.as_ref() {
            renderer.window().request_redraw();
        }
    }

    fn present_toast(&mut self, msg: Localized, announcement: ToastAnnouncement) {
        self.toast
            .show(msg.into_string(), announcement, Instant::now());
        if let Some(r) = self.renderer.as_ref() {
            r.window().request_redraw();
        }
    }

    /// Show a notice that explains which image is on screen and why. It stays
    /// until the user navigates or opens another source, or another message
    /// replaces it, so a slow reader never sees only the substituted image.
    fn show_notice_until_navigation(&mut self, msg: Localized) {
        self.toast.show_until_navigation(msg.into_string());
        if let Some(r) = self.renderer.as_ref() {
            r.window().request_redraw();
        }
    }

    fn cancel_crop(&mut self) {
        self.transform.is_cropping = false;
        self.transform.crop_rect = None;
        self.transform.crop_straighten_degrees = 0.0;
        self.transform.crop_start = None;
        if let Some(r) = self.renderer.as_mut() {
            r.window().request_redraw();
        }
    }

    fn effective_straighten_degrees(&self) -> f32 {
        if !self.transform.is_cropping {
            return 0.0;
        }
        let clamped = crate::crop::clamp_straighten_degrees(self.transform.crop_straighten_degrees);
        if self.transform.flip_h ^ self.transform.flip_v {
            -clamped
        } else {
            clamped
        }
    }

    fn constrain_crop_for_active_straighten(&mut self) {
        if !self.transform.is_cropping {
            return;
        }
        let Some(image_size) = self.renderer.as_ref().and_then(Renderer::image_size) else {
            return;
        };
        let ratio = crop_ratio_for_source(self.transform.crop_ratio, self.transform.rotation_steps);
        let current = self
            .transform
            .crop_rect
            .unwrap_or_else(|| default_crop_rect(image_size, ratio));
        let angle = self.effective_straighten_degrees();
        self.transform.crop_rect = Some(crate::crop::constrain_crop_rect_for_straighten(
            current, image_size, angle, ratio,
        ));
    }

    fn set_crop_straighten(&mut self, degrees: f32) {
        if !self.transform.is_cropping {
            return;
        }
        self.transform.crop_straighten_degrees = crate::crop::clamp_straighten_degrees(degrees);
        self.constrain_crop_for_active_straighten();
        self.request_redraw();
    }

    fn cancel_crop_work(&mut self) {
        if let Some(job) = self.crop_job.take() {
            job.context().cancel.store(true, Ordering::Release);
            log::debug!("crop work cancelled after source change");
        }
    }

    fn crop_recovery_is_current(&self, recovery: &CropRecovery) -> bool {
        crop_recovery_matches(
            CropRecoveryIdentity {
                path: recovery.source_path.as_path(),
                generation: recovery.source_generation,
                image: &recovery.source_image,
            },
            self.session.generation.load(Ordering::Acquire),
            self.session.selected_path.as_deref(),
            self.session.presented_path.as_deref(),
            self.current_image.as_ref(),
        )
    }

    fn restore_failed_crop(&mut self, recovery: CropRecovery) -> bool {
        if !self.crop_recovery_is_current(&recovery) {
            log::debug!("discarded stale crop recovery state");
            return false;
        }
        let restored = recovery.into_restored_edit_state();
        self.transform = restored.transform;
        self.animation = restored.animation;
        self.pages = restored.pages;
        self.auxiliary_job = restored.auxiliary_job;
        self.poll_auxiliary_load();
        self.request_redraw();
        true
    }

    fn capture_crop_recovery(
        &mut self,
        source_path: PathBuf,
        source_image: Arc<DecodedImage>,
    ) -> CropRecovery {
        CropRecovery {
            source_path,
            source_generation: self.session.generation.load(Ordering::Acquire),
            source_image,
            transform: self.transform,
            animation: self.animation.take(),
            pages: self.pages.take(),
            auxiliary_job: self.auxiliary_job.take(),
        }
    }

    fn toggle_crop_mode(&mut self) {
        if self.compare.is_active() || self.mosaic.is_active() {
            return;
        }
        if self.transform.is_cropping {
            self.cancel_crop();
            return;
        }
        if let Some(message) = crop_recovery_blocker(
            self.language,
            self.crop_recovery_unsettled,
            self.preview_recovery_unsettled,
        ) {
            self.show_toast(Localized::from_translated_seam(message));
            return;
        }
        if self.block_if_reduced_preview() {
            return;
        }
        if let Some(message) = crop_source_blocker(
            self.language,
            self.session.is_loading(),
            self.session.load_error.is_some(),
        ) {
            self.show_toast(Localized::from_translated_seam(message));
            return;
        }
        if self.current_loaded_path().is_none() {
            return;
        }
        if self.block_action_with_mode_allowance(
            BlockedAction::ChangeCrop,
            ActiveModeAllowance::SpotHeal,
        ) {
            return;
        }

        self.release_loupe();
        self.heal.active = false;
        self.heal.stroke.clear();
        self.heal.painting = false;
        self.heal.cancel_worker();
        if let Some((show, expanded)) = self.tools_before_heal.take() {
            self.show_tools_panel = show;
            self.tools_panel_open = expanded;
        }
        self.pause_animation();
        self.transform.is_cropping = true;
        self.transform.crop_straighten_degrees = 0.0;
        self.transform.crop_start = None;
        let ratio = crop_ratio_for_source(self.transform.crop_ratio, self.transform.rotation_steps);
        self.transform.crop_rect = self
            .renderer
            .as_ref()
            .and_then(Renderer::image_size)
            .map(|image_size| default_crop_rect(image_size, ratio));
        if let Some(renderer) = self.renderer.as_ref() {
            renderer.window().request_redraw();
        }
    }

    fn set_crop_ratio(&mut self, ratio: CropRatio) {
        self.transform.crop_ratio = ratio;
        if self.transform.is_cropping
            && let Some(image_size) = self.renderer.as_ref().and_then(Renderer::image_size)
        {
            let source_ratio = crop_ratio_for_source(ratio, self.transform.rotation_steps);
            let current = self
                .transform
                .crop_rect
                .unwrap_or_else(|| default_crop_rect(image_size, CropRatio::Free));
            let fitted = fit_crop_rect_to_ratio(current, image_size, source_ratio);
            let angle = self.effective_straighten_degrees();
            self.transform.crop_rect = Some(crate::crop::constrain_crop_rect_for_straighten(
                fitted,
                image_size,
                angle,
                source_ratio,
            ));
        }
        if let Some(renderer) = self.renderer.as_ref() {
            renderer.window().request_redraw();
        }
    }

    fn swap_crop_ratio(&mut self) {
        let swapped = match self.transform.crop_ratio {
            CropRatio::Original => {
                let quarter_turned = self.transform.rotation_steps.rem_euclid(2) != 0;
                let Some((width, height)) = self
                    .renderer
                    .as_ref()
                    .and_then(Renderer::image_size)
                    .and_then(|(width, height)| {
                        if quarter_turned {
                            reduced_crop_ratio(width, height)
                        } else {
                            reduced_crop_ratio(height, width)
                        }
                    })
                else {
                    return;
                };
                CropRatio::fixed(width, height)
            }
            CropRatio::Fixed { width, height } if width != 0 && height != 0 => {
                CropRatio::fixed(height, width)
            }
            CropRatio::Free | CropRatio::Fixed { .. } => return,
        };
        self.set_crop_ratio(swapped);
    }

    fn move_crop_from_logical_pointer(&mut self, pointer: [f32; 2], delta: [f32; 2]) {
        let Some(renderer) = self.renderer.as_ref() else {
            return;
        };
        let scale = renderer.ui_scale_factor() as f32;
        if !scale.is_finite() || scale <= 0.0 {
            return;
        }
        let previous = [pointer[0] - delta[0], pointer[1] - delta[1]];
        let Some((previous_u, previous_v)) = self.screen_to_uv(
            f64::from(previous[0] * scale),
            f64::from(previous[1] * scale),
        ) else {
            return;
        };
        let Some((pointer_u, pointer_v)) =
            self.screen_to_uv(f64::from(pointer[0] * scale), f64::from(pointer[1] * scale))
        else {
            return;
        };
        let Some(image_size) = self.renderer.as_ref().and_then(Renderer::image_size) else {
            return;
        };
        let ratio = crop_ratio_for_source(self.transform.crop_ratio, self.transform.rotation_steps);
        let current = self
            .transform
            .crop_rect
            .unwrap_or_else(|| default_crop_rect(image_size, ratio));
        let candidate = adjust_crop_rect(
            current,
            image_size,
            ratio,
            pointer_u - previous_u,
            pointer_v - previous_v,
            false,
        );
        let angle = self.effective_straighten_degrees();
        self.transform.crop_rect = Some(crate::crop::clamp_crop_change_to_straighten(
            current, candidate, image_size, angle, ratio,
        ));
        self.request_redraw();
    }

    fn resize_crop_from_logical_pointer(&mut self, handle_center: [f32; 2], pointer: [f32; 2]) {
        let Some(renderer) = self.renderer.as_ref() else {
            return;
        };
        let scale = renderer.ui_scale_factor() as f32;
        let Some(image_size) = renderer.image_size() else {
            return;
        };
        if !scale.is_finite() || scale <= 0.0 {
            return;
        }
        let Some(handle_uv) = self.screen_to_uv(
            f64::from(handle_center[0] * scale),
            f64::from(handle_center[1] * scale),
        ) else {
            return;
        };
        let Some(pointer_uv) =
            self.screen_to_uv(f64::from(pointer[0] * scale), f64::from(pointer[1] * scale))
        else {
            return;
        };
        let ratio = crop_ratio_for_source(self.transform.crop_ratio, self.transform.rotation_steps);
        let current = self
            .transform
            .crop_rect
            .unwrap_or_else(|| default_crop_rect(image_size, ratio));
        let handle = crop_handle_from_uv(current, handle_uv);
        let candidate =
            resize_crop_rect_from_pointer(current, image_size, ratio, handle, pointer_uv);
        let angle = self.effective_straighten_degrees();
        self.transform.crop_rect = Some(crate::crop::clamp_crop_change_to_straighten(
            current, candidate, image_size, angle, ratio,
        ));
        self.request_redraw();
    }

    fn toggle_heal_mode(&mut self) {
        if self.compare.is_active() || self.mosaic.is_active() {
            return;
        }
        if self.heal.active {
            if self.heal.painting {
                self.finish_heal_stroke();
            }
            self.heal.active = false;
            self.heal.stroke.clear();
            self.heal.painting = false;
            if let Some((show, expanded)) = self.tools_before_heal.take() {
                self.show_tools_panel = show;
                self.tools_panel_open = expanded;
            }
            if self.heal.is_busy() {
                self.show_toast(self.language.localize(tr!("Finishing spot heal in memory")));
            }
            self.request_redraw();
            return;
        }
        if self.block_if_reduced_preview() {
            return;
        }
        if let Some(message) = spot_heal_source_blocker(
            self.language,
            self.session.is_loading(),
            self.session.load_error.is_some(),
        ) {
            self.show_toast(Localized::from_translated_seam(message));
            return;
        }
        if self.current_loaded_path().is_none() {
            return;
        }
        if self.block_action_with_mode_allowance(
            BlockedAction::ChangeSpotHeal,
            ActiveModeAllowance::Crop,
        ) {
            return;
        }
        self.release_loupe();
        if !self.can_heal_current_image() {
            self.show_toast(self.language.localize(tr!(
                "Spot Heal is unavailable for images larger than the GPU texture limit"
            )));
            return;
        }
        self.pause_animation();
        self.heal.active = true;
        self.heal.stroke.clear();
        self.heal.painting = false;
        self.cancel_crop();
        self.tools_before_heal = Some((self.show_tools_panel, self.tools_panel_open));
        self.show_tools_panel = true;
        self.tools_panel_open = true;
        self.request_redraw();
    }

    fn can_heal_current_image(&self) -> bool {
        image_is_fully_displayed(
            self.current_image
                .as_ref()
                .map(|image| (image.width, image.height)),
            self.renderer
                .as_ref()
                .and_then(Renderer::image_texture_size),
        )
    }

    fn set_heal_brush_radius(&mut self, radius: u32) {
        self.heal.brush_radius =
            radius.clamp(crate::heal::MIN_BRUSH_RADIUS, crate::heal::MAX_BRUSH_RADIUS);
        self.request_redraw();
    }

    fn set_heal_feather(&mut self, percent: u8) {
        self.heal.feather_percent = percent.min(crate::heal::MAX_FEATHER_PERCENT);
        self.request_redraw();
    }

    fn refresh_heal_source(&mut self) {
        if self.block_edit_history_while_busy(BlockedAction::RefreshHealSource) {
            return;
        }
        if self.copy_job.is_some() {
            self.show_toast(self.language.localize(tr!("Wait for image copy to finish")));
            return;
        }
        let Some(refresh) = self.heal.refresh.as_ref() else {
            self.show_toast(
                self.language
                    .localize(tr!("Apply a spot heal before refreshing its source")),
            );
            return;
        };
        if refresh.candidate_count < 2 {
            self.show_toast(
                self.language
                    .localize(tr!("No alternate spot-heal source is available")),
            );
            return;
        }
        let candidate_index = (refresh.candidate_index + 1) % refresh.candidate_count;
        let job = refresh.job.clone();
        let (sender, receiver) = mpsc::channel();
        let event_proxy = self.event_proxy.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let spawn = std::thread::Builder::new()
            .name("viewr-spot-heal-refresh".into())
            .spawn(move || {
                let _wake = WakeOnDrop(event_proxy);
                let sender = sender;
                let result = job
                    .run_ranked_cancellable(candidate_index, &worker_cancel)
                    .map_err(|error| error.to_string());
                let _ = sender.send(HealWorkerOutput {
                    result,
                    job: Some(job),
                });
            });
        match spawn {
            Ok(_) => {
                self.heal.worker = Some(HealWorker {
                    result_rx: receiver,
                    cancel,
                    apply_result: true,
                    replacing_latest: true,
                });
                self.request_redraw();
            }
            Err(error) => self.show_toast(self.language.fill(
                tr!("Could not refresh heal source: {error}"),
                &[("error", &error.to_string())],
            )),
        }
    }

    fn heal_point_at(&self, screen: (f64, f64)) -> Option<crate::heal::StrokePoint> {
        let renderer = self.renderer.as_ref()?;
        let image = self.current_image.as_ref()?;
        if renderer.image_texture_size() != Some((image.width, image.height)) {
            return None;
        }
        let size = renderer.window_size();
        let viewport =
            crate::view::safe_viewport_rect((size.width, size.height), self.viewport_insets())?;
        let left = f64::from(viewport.x);
        let top = f64::from(viewport.y);
        let right = left + f64::from(viewport.width);
        let bottom = top + f64::from(viewport.height);
        if !screen.0.is_finite()
            || !screen.1.is_finite()
            || screen.0 < left
            || screen.0 >= right
            || screen.1 < top
            || screen.1 >= bottom
        {
            return None;
        }
        let (u, v) = self.screen_to_uv(screen.0, screen.1)?;
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return None;
        }
        Some(crate::heal::StrokePoint {
            x: (u * image.width as f32).clamp(0.0, image.width.saturating_sub(1) as f32),
            y: (v * image.height as f32).clamp(0.0, image.height.saturating_sub(1) as f32),
        })
    }

    fn begin_heal_stroke(&mut self) {
        if !self.heal.active {
            return;
        }
        if self.block_edit_history_while_busy(BlockedAction::StartHealStroke) {
            return;
        }
        if self.copy_job.is_some() {
            self.show_toast(self.language.localize(tr!("Wait for image copy to finish")));
            return;
        }
        self.heal.stroke.clear();
        let Some(point) = self.heal_point_at(self.cursor_pos) else {
            self.heal.painting = false;
            return;
        };
        self.discard_animation_for_pixel_edit();
        self.heal.stroke.push(point);
        self.heal.painting = true;
        self.request_redraw();
    }

    fn continue_heal_stroke(&mut self) {
        if !self.heal.painting || self.heal.is_busy() {
            return;
        }
        let point = self.heal_point_at(self.cursor_pos);
        match append_heal_stroke_point(&mut self.heal.stroke, point, self.heal.brush_radius) {
            HealStrokeUpdate::Added => self.request_redraw(),
            HealStrokeUpdate::Unchanged => {}
            HealStrokeUpdate::LeftImage => self.finish_heal_stroke(),
            HealStrokeUpdate::TooManyPoints => {
                self.heal.painting = false;
                self.heal.stroke.clear();
                self.show_toast(
                    self.language
                        .localize(tr!("Spot-heal stroke is too long; use shorter strokes")),
                );
                self.request_redraw();
            }
        }
    }

    fn finish_heal_stroke(&mut self) {
        if !self.heal.painting {
            return;
        }
        self.heal.painting = false;
        let Some(image) = self.current_image.as_ref().map(Arc::clone) else {
            self.heal.stroke.clear();
            return;
        };
        let points = std::mem::take(&mut self.heal.stroke);
        let brush_radius = self.heal.brush_radius;
        let feather_percent = self.heal.feather_percent;
        let (sender, receiver) = mpsc::channel();
        let event_proxy = self.event_proxy.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let spawn = std::thread::Builder::new()
            .name("viewr-spot-heal".into())
            .spawn(move || {
                let _wake = WakeOnDrop(event_proxy);
                let sender = sender;
                let output = if worker_cancel.load(Ordering::Relaxed) {
                    HealWorkerOutput {
                        result: Err(crate::heal::HealError::Cancelled.to_string()),
                        job: None,
                    }
                } else {
                    let prepared = crate::heal::SpotHealJob::prepare_with_feather(
                        image.as_ref(),
                        &points,
                        brush_radius,
                        feather_percent,
                    );
                    drop(image);
                    match prepared {
                        Ok(Some(job)) => HealWorkerOutput {
                            result: job
                                .run_ranked_cancellable(0, &worker_cancel)
                                .map_err(|error| error.to_string()),
                            job: Some(job),
                        },
                        Ok(None) => HealWorkerOutput {
                            result: Err(crate::heal::HealError::InvalidStroke.to_string()),
                            job: None,
                        },
                        Err(error) => HealWorkerOutput {
                            result: Err(error.to_string()),
                            job: None,
                        },
                    }
                };
                let _ = sender.send(output);
            });
        match spawn {
            Ok(_) => {
                self.heal.worker = Some(HealWorker {
                    result_rx: receiver,
                    cancel,
                    apply_result: true,
                    replacing_latest: false,
                });
                self.request_redraw();
            }
            Err(error) => {
                self.heal.stroke.clear();
                self.show_toast(self.language.fill(
                    tr!("Could not start spot heal: {error}"),
                    &[("error", &error.to_string())],
                ));
            }
        }
    }

    fn poll_heal_result(&mut self) {
        use std::sync::mpsc::TryRecvError;

        if self.copy_job.is_some() {
            return;
        }

        let polled = self.heal.worker.as_ref().map(|worker| {
            (
                worker.result_rx.try_recv(),
                worker.apply_result,
                worker.replacing_latest,
            )
        });
        let (output, apply_result, replacing_latest) = match polled {
            Some((Ok(output), apply_result, replacing_latest)) => {
                (Some(output), apply_result, replacing_latest)
            }
            Some((Err(TryRecvError::Disconnected), apply_result, _)) => {
                self.heal.worker = None;
                self.heal.stroke.clear();
                if apply_result {
                    self.show_toast(
                        self.language
                            .localize(tr!("Spot heal stopped unexpectedly")),
                    );
                }
                self.request_redraw();
                return;
            }
            Some((Err(TryRecvError::Empty), _, _)) | None => (None, false, false),
        };
        let Some(output) = output else {
            return;
        };
        self.heal.worker = None;
        self.heal.stroke.clear();
        if !apply_result {
            self.request_redraw();
            return;
        }
        match output.result {
            Ok(result) => {
                let apply_result = {
                    let (current_image, renderer, history, refresh) = (
                        &mut self.current_image,
                        &mut self.renderer,
                        &mut self.heal.history,
                        &mut self.heal.refresh,
                    );
                    current_image
                        .as_mut()
                        .and_then(Arc::get_mut)
                        .ok_or(crate::heal::PatchPresentationError::Edit(
                            crate::heal::HealError::InvalidImageBuffer,
                        ))
                        .and_then(|image| {
                            commit_presented_heal(
                                image,
                                history,
                                refresh,
                                &result,
                                output.job,
                                replacing_latest,
                                |image, patch| present_image_patch(renderer.as_mut(), image, patch),
                            )
                        })
                };
                match apply_result {
                    Ok(()) => {
                        self.current_image_reuse = ImageReuseEligibility::Ineligible;
                        self.refresh_presented_transparency();
                        self.show_toast(heal_success_message(
                            self.language,
                            replacing_latest,
                            result.candidate_index,
                            result.candidate_count,
                        ));
                    }
                    Err(error) => {
                        self.report_edit_transaction_failure(EditAction::SpotHeal, &error);
                    }
                }
            }
            Err(error) => {
                self.show_toast(self.language.fill(
                    tr!("Spot heal failed: {error}"),
                    &[("error", &error.clone())],
                ));
            }
        }
        self.request_redraw();
    }

    fn undo_edit(&mut self) {
        if !self.heal.history.can_undo() {
            return;
        }
        if self.block_edit_history_while_busy(BlockedAction::UndoEdit) {
            return;
        }
        if self.copy_job.is_some() {
            self.show_toast(self.language.localize(tr!("Wait for image copy to finish")));
            return;
        }
        let result = {
            let (current_image, renderer, history) = (
                &mut self.current_image,
                &mut self.renderer,
                &mut self.heal.history,
            );
            current_image
                .as_mut()
                .and_then(Arc::get_mut)
                .ok_or(crate::heal::PatchPresentationError::Edit(
                    crate::heal::HealError::InvalidImageBuffer,
                ))
                .and_then(|image| {
                    history.undo_presented(image, |image, patch| {
                        present_image_patch(renderer.as_mut(), image, patch)
                    })
                })
        };
        match result {
            Ok(true) => {
                self.current_image_reuse = ImageReuseEligibility::Ineligible;
                self.refresh_presented_transparency();
                self.heal.refresh = None;
                self.show_toast(self.language.localize(tr!("Undid spot heal")));
            }
            Err(error) => self.report_edit_transaction_failure(EditAction::Undo, &error),
            Ok(false) => {}
        }
    }

    fn redo_edit(&mut self) {
        if !self.heal.history.can_redo() {
            return;
        }
        if self.block_edit_history_while_busy(BlockedAction::RedoEdit) {
            return;
        }
        if self.copy_job.is_some() {
            self.show_toast(self.language.localize(tr!("Wait for image copy to finish")));
            return;
        }
        let result = {
            let (current_image, renderer, history) = (
                &mut self.current_image,
                &mut self.renderer,
                &mut self.heal.history,
            );
            current_image
                .as_mut()
                .and_then(Arc::get_mut)
                .ok_or(crate::heal::PatchPresentationError::Edit(
                    crate::heal::HealError::InvalidImageBuffer,
                ))
                .and_then(|image| {
                    history.redo_presented(image, |image, patch| {
                        present_image_patch(renderer.as_mut(), image, patch)
                    })
                })
        };
        match result {
            Ok(true) => {
                self.current_image_reuse = ImageReuseEligibility::Ineligible;
                self.refresh_presented_transparency();
                self.heal.refresh = None;
                self.show_toast(self.language.localize(tr!("Redid spot heal")));
            }
            Err(error) => self.report_edit_transaction_failure(EditAction::Redo, &error),
            Ok(false) => {}
        }
    }

    fn report_edit_transaction_failure(
        &mut self,
        action: EditAction,
        error: &crate::heal::PatchPresentationError<String>,
    ) {
        log::error!("edit presentation transaction failed during {action:?}: {error}");
        if error.rollback_failed() {
            if let Some(path) = self.session.selected_path.clone() {
                self.spawn_image_load(path);
                self.show_toast(Localized::from_translated_seam(
                    edit_transaction_failure_message(self.language, action, error, true),
                ));
            } else {
                self.invalidate_displayed_image();
                self.show_toast(Localized::from_translated_seam(
                    edit_transaction_failure_message(self.language, action, error, false),
                ));
            }
        } else {
            self.show_toast(Localized::from_translated_seam(
                edit_transaction_failure_message(self.language, action, error, false),
            ));
        }
    }

    fn adjust_crop_from_keyboard(&mut self, horizontal: f32, vertical: f32) {
        let Some(image_size) = self.renderer.as_ref().and_then(Renderer::image_size) else {
            return;
        };
        let precision = if crop_fine_tune_pressed(self.modifiers) {
            0.0025
        } else {
            0.01
        };
        let ratio = crop_ratio_for_source(self.transform.crop_ratio, self.transform.rotation_steps);
        let current = self
            .transform
            .crop_rect
            .unwrap_or_else(|| default_crop_rect(image_size, ratio));
        let resize = self.modifiers.shift_key();
        let matrix = crate::view::uv_transform(
            self.transform.rotation_steps,
            self.transform.flip_h,
            self.transform.flip_v,
        );
        let (horizontal, vertical) = crop_keyboard_delta(horizontal, vertical, matrix, resize);
        let candidate = adjust_crop_rect(
            current,
            image_size,
            ratio,
            horizontal * precision,
            vertical * precision,
            resize,
        );
        let angle = self.effective_straighten_degrees();
        self.transform.crop_rect = Some(crate::crop::clamp_crop_change_to_straighten(
            current, candidate, image_size, angle, ratio,
        ));
        if let Some(renderer) = self.renderer.as_ref() {
            renderer.window().request_redraw();
        }
    }

    /// Project image UV to screen pixels (inverse of [`Self::screen_to_uv`]).
    fn uv_to_screen(&self, uv_x: f32, uv_y: f32) -> Option<(f32, f32)> {
        let renderer = self.renderer.as_ref()?;
        let win_size = renderer.window_size();
        if win_size.width == 0 || win_size.height == 0 {
            return None;
        }
        let image_size = renderer.image_size()?;
        let rotated90 = self.transform.rotation_steps.rem_euclid(2) != 0;
        let mut place = crate::view::fit_to_viewport_for_mode(
            (win_size.width, win_size.height),
            image_size,
            rotated90,
            self.viewport_insets(),
            crate::view::FitLimit::for_view(self.is_fullscreen, self.cap_fit_at_actual_size),
        );
        place.scale[0] *= self.transform.zoom;
        place.scale[1] *= self.transform.zoom;
        place.offset[0] += self.transform.offset_x;
        place.offset[1] += self.transform.offset_y;

        let matrix = crate::view::uv_transform(
            self.transform.rotation_steps,
            self.transform.flip_h,
            self.transform.flip_v,
        );
        // uv = M * centered + 0.5; invert M.
        let det = matrix[0] * matrix[3] - matrix[1] * matrix[2];
        if det.abs() < 1e-8 {
            return None;
        }
        let du = uv_x - 0.5;
        let dv = uv_y - 0.5;
        let centered_x = (matrix[3] * du - matrix[2] * dv) / det;
        let centered_y = (-matrix[1] * du + matrix[0] * dv) / det;
        let base_u = centered_x + 0.5;
        let base_v = centered_y + 0.5;
        let corner_x = base_u * 2.0 - 1.0;
        let corner_y = 1.0 - base_v * 2.0;
        let ndc_x = corner_x * place.scale[0] + place.offset[0];
        let ndc_y = corner_y * place.scale[1] + place.offset[1];
        let screen_x = f32::midpoint(ndc_x, 1.0) * win_size.width as f32;
        let screen_y = (1.0 - ndc_y) * 0.5 * win_size.height as f32;
        Some((screen_x, screen_y))
    }

    fn crop_screen_rect(&self) -> Option<[f32; 4]> {
        let rect = self.transform.crop_rect?;
        let (x0, y0) = self.uv_to_screen(rect[0], rect[1])?;
        let (x1, y1) = self.uv_to_screen(rect[2], rect[3])?;
        Some([x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)])
    }

    fn image_screen_rect(&self) -> Option<[f32; 4]> {
        let _ = self.current_image.as_ref()?;
        let (x0, y0) = self.uv_to_screen(0.0, 0.0)?;
        let (x1, y1) = self.uv_to_screen(1.0, 1.0)?;
        Some([x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)])
    }

    fn heal_overlay_geometry(&self, scale_factor: f64) -> (Vec<[f32; 2]>, Option<[f32; 2]>, f32) {
        if !self.heal.active || !scale_factor.is_finite() || scale_factor <= 0.0 {
            return (Vec::new(), None, 0.0);
        }
        let Some(image) = self.current_image.as_ref() else {
            return (Vec::new(), None, 0.0);
        };
        let scale = scale_factor as f32;
        let project = |point: crate::heal::StrokePoint| {
            let u = point.x / image.width as f32;
            let v = point.y / image.height as f32;
            self.uv_to_screen(u, v).map(|(x, y)| [x / scale, y / scale])
        };
        let stroke: Vec<[f32; 2]> = self
            .heal
            .stroke
            .iter()
            .filter_map(|point| project(*point))
            .collect();
        let cursor_point = self.heal_point_at(self.cursor_pos);
        let cursor = cursor_point.and_then(project);
        let anchor = cursor_point
            .or_else(|| self.heal.stroke.last().copied())
            .unwrap_or(crate::heal::StrokePoint {
                x: image.width as f32 * 0.5,
                y: image.height as f32 * 0.5,
            });
        let center = project(anchor);
        let edge = project(crate::heal::StrokePoint {
            x: anchor.x + self.heal.brush_radius as f32,
            y: anchor.y,
        });
        let radius = center.zip(edge).map_or(0.0, |(center, edge)| {
            (edge[0] - center[0]).hypot(edge[1] - center[1])
        });
        (stroke, cursor, radius)
    }

    fn update_cursor_icon(&self) {
        if let Some(renderer) = self.renderer.as_ref() {
            // The frame's final cursor request includes crop and chrome overrides.
            // Windows native Grab and Grabbing are the same four-way arrow.
            if cfg!(target_os = "windows") {
                renderer.window().request_redraw();
                return;
            }
            if renderer.egui_ctx.is_pointer_over_egui() {
                return;
            }
            let cursor = if renderer.image_size().is_none() {
                winit::window::CursorIcon::Default
            } else if canvas_tool(
                self.transform.is_cropping,
                self.heal.active,
                self.space_held,
            ) == CanvasTool::Pan
            {
                if self.transform.is_panning {
                    winit::window::CursorIcon::Grabbing
                } else {
                    winit::window::CursorIcon::Grab
                }
            } else {
                winit::window::CursorIcon::Crosshair
            };
            renderer.window().set_cursor(cursor);
        }
    }

    fn zoom_at_cursor(&mut self, factor: f32) {
        self.zoom_at_screen_position(factor, self.cursor_pos);
    }

    fn constrain_pan(&mut self) {
        let Some(renderer) = self.renderer.as_ref() else {
            return;
        };
        let Some(image) = renderer.image_size() else {
            return;
        };
        let size = renderer.window_size();
        let viewport = (size.width, size.height);
        let insets = self.viewport_insets();
        let base = crate::view::fit_to_viewport_for_mode(
            viewport,
            image,
            self.transform.rotation_steps.rem_euclid(2) != 0,
            insets,
            crate::view::FitLimit::for_view(self.is_fullscreen, self.cap_fit_at_actual_size),
        );
        let mut placement = base;
        placement.scale = base.scale.map(|value| value * self.transform.zoom);
        placement.offset = [
            base.offset[0] + self.transform.offset_x,
            base.offset[1] + self.transform.offset_y,
        ];
        if let Some(offset) = crate::view::reachable_pan_offset(
            viewport,
            insets,
            placement,
            32.0 * renderer.ui_scale_factor() as f32,
        ) {
            self.transform.offset_x = offset[0] - base.offset[0];
            self.transform.offset_y = offset[1] - base.offset[1];
        }
    }

    fn zoom_at_screen_position(&mut self, factor: f32, screen_position: (f64, f64)) {
        let Some(renderer) = self.renderer.as_ref() else {
            return;
        };
        let win = renderer.window_size();
        let Some(image_size) = renderer.image_size() else {
            return;
        };
        let Some(ndc) = crate::view::cursor_to_ndc(screen_position, (win.width, win.height)) else {
            return;
        };
        let old = self.transform.zoom;
        let rotated90 = self.transform.rotation_steps.rem_euclid(2) != 0;
        let base = crate::view::fit_to_viewport_for_mode(
            (win.width, win.height),
            image_size,
            rotated90,
            self.viewport_insets(),
            crate::view::FitLimit::for_view(self.is_fullscreen, self.cap_fit_at_actual_size),
        );
        let fit_scale = crate::view::fit_pixel_scale_for_mode(
            (win.width, win.height),
            image_size,
            rotated90,
            self.viewport_insets(),
            crate::view::FitLimit::for_view(self.is_fullscreen, self.cap_fit_at_actual_size),
        );
        let new_zoom = crate::view::zoom_after_step(old, factor, fit_scale);
        let applied = new_zoom / old;
        if (applied - 1.0).abs() < 1e-6 {
            return;
        }
        let total_offset = [
            base.offset[0] + self.transform.offset_x,
            base.offset[1] + self.transform.offset_y,
        ];
        let next_total = crate::view::pan_after_zoom_at_cursor(total_offset, ndc, applied);
        self.transform.zoom = new_zoom;
        self.transform.offset_x = next_total[0] - base.offset[0];
        self.transform.offset_y = next_total[1] - base.offset[1];
        self.constrain_pan();
        if let Some(r) = self.renderer.as_mut() {
            r.window().request_redraw();
        }
    }

    fn zoom_at_viewport_center(&mut self, factor: f32) {
        let Some(renderer) = self.renderer.as_ref() else {
            return;
        };
        let size = renderer.window_size();
        let Some(viewport) =
            crate::view::safe_viewport_rect((size.width, size.height), self.viewport_insets())
        else {
            return;
        };
        let center = (
            f64::from(viewport.x) + f64::from(viewport.width) * 0.5,
            f64::from(viewport.y) + f64::from(viewport.height) * 0.5,
        );
        self.zoom_at_screen_position(factor, center);
    }

    fn navigate_to(&mut self, index: usize) {
        let Some(playlist) = &self.playlist else {
            return;
        };
        if playlist.files.is_empty() || index >= playlist.files.len() {
            return;
        }
        if index == playlist.index {
            return;
        }
        self.go_to_index(index);
    }

    /// Window of playlist entries around the current index for the filmstrip.
    fn filmstrip_entries(&self) -> Vec<FilmstripItem> {
        let Some(playlist) = &self.playlist else {
            return Vec::new();
        };
        if playlist.files.is_empty() {
            return Vec::new();
        }
        playlist
            .visible_catalog_range()
            .into_iter()
            .filter_map(|i| {
                let position = playlist.visible_position_for_catalog_index(i)?;
                let path = &playlist.files[i];
                let name = prefetch::privacy_safe_file_name(path);
                let texture = self.thumb_textures.get(path).cloned();
                Some(FilmstripItem {
                    index: i,
                    position: position.saturating_add(1),
                    name,
                    texture,
                })
            })
            .collect()
    }

    fn filmstrip_is_visible_now(&self) -> bool {
        self.show_filmstrip_panel
            && self.filmstrip_panel_open
            && !self.is_fullscreen
            && !self.mosaic.is_active()
            && !self.compare.is_active()
    }

    fn request_thumbs_for_filmstrip(&mut self) {
        if self.session.is_loading() {
            return;
        }
        if !self.filmstrip_is_visible_now() {
            self.thumbnail_schedule.cancel_off_window(&HashSet::new());
            return;
        }
        let entries = self.eligible_filmstrip_entries();
        let visible = entries
            .iter()
            .map(|(path, _)| path.clone())
            .collect::<HashSet<_>>();
        self.thumb_textures.retain(|path, _| visible.contains(path));
        self.thumbnail_schedule.retain_visible_failures(&visible);
        self.thumbnail_schedule.cancel_off_window(&visible);
        for (path, provenance) in entries {
            if self.thumb_textures.contains_key(&path) {
                continue;
            }
            let event_proxy = self.event_proxy.clone();
            let notify = move || {
                let _ = event_proxy.send_event(UserEvent::Wake);
            };
            if let Some(provenance) = provenance {
                self.thumbnail_schedule.request_scanned(
                    path,
                    provenance,
                    notify,
                    crate::decode::schedule_background_decode,
                );
            } else {
                self.thumbnail_schedule.request(
                    path,
                    notify,
                    crate::decode::schedule_background_decode,
                );
            }
        }
    }

    fn eligible_filmstrip_entries(&self) -> Vec<(PathBuf, Option<crate::fs::ScanProvenance>)> {
        let mut blocked = self.pending_source_removal_paths();
        // A thumbnail decode must not race a rating write's atomic replacement.
        if let Some(worker) = self.rating_write_worker.as_ref() {
            blocked.insert(worker.path.clone());
        }
        self.playlist
            .as_ref()
            .map_or_default(|playlist| playlist.filmstrip_entries(&blocked))
    }

    fn visible_filmstrip_paths(&self) -> Vec<PathBuf> {
        let Some(playlist) = &self.playlist else {
            return Vec::new();
        };
        playlist
            .visible_catalog_range()
            .into_iter()
            .map(|index| playlist.files[index].clone())
            .collect()
    }

    fn poll_thumbnails(&mut self) {
        let visible = if self.filmstrip_is_visible_now() {
            self.eligible_filmstrip_entries()
                .into_iter()
                .map(|(path, _)| path)
                .collect::<HashSet<_>>()
        } else {
            HashSet::new()
        };
        self.thumbnail_schedule.retain_visible_failures(&visible);
        self.thumbnail_schedule.cancel_off_window(&visible);
        let poll = self.thumbnail_schedule.poll(&visible);
        let has_visible_completion = !poll.completions.is_empty();
        for completion in poll.completions {
            match completion {
                ThumbnailCompletion::Ready { path, thumbnail } => {
                    if let Some(renderer) = &self.renderer {
                        let pixels = renderer
                            .display_output()
                            .apply(thumbnail.rgba())
                            .unwrap_or_else(|_| std::borrow::Cow::Borrowed(thumbnail.rgba()));
                        let image = egui::ColorImage::from_rgba_unmultiplied(
                            thumbnail.dimensions(),
                            pixels.as_ref(),
                        );
                        // Texture names stay path-free so debug dumps and inspector
                        // surfaces cannot retain full filesystem paths.
                        let id = path_free_texture_id("thumb", &path);
                        let handle =
                            renderer
                                .egui_ctx
                                .load_texture(id, image, egui::TextureOptions::LINEAR);
                        self.thumb_textures.insert(path, handle);
                        if let Some(probe) = self.busy_latency_probe.as_mut() {
                            probe.background_thumbnails_completed =
                                probe.background_thumbnails_completed.saturating_add(1);
                        }
                    }
                }
                ThumbnailCompletion::Failed { failure } => {
                    log::debug!(
                        "thumbnail preparation failed: {}",
                        failure.diagnostic_name()
                    );
                }
            }
        }
        if has_visible_completion && let Some(r) = self.renderer.as_ref() {
            r.window().request_redraw();
        }
        if poll.made_progress {
            self.kick_prefetch();
            if self.filmstrip_is_visible_now() {
                self.request_thumbs_for_filmstrip();
            }
        }
    }

    fn fit_to_view(&mut self) {
        let _ = self.loupe.end();
        self.transform.zoom = 1.0;
        self.transform.offset_x = 0.0;
        self.transform.offset_y = 0.0;
        if let Some(renderer) = self.renderer.as_ref() {
            renderer.window().request_redraw();
        }
    }

    fn block_if_reduced_preview(&mut self) -> bool {
        if self.presented_reduced_from.is_some() {
            let message = if !self.session.is_loading()
                && let Some(error) = self.session.load_error.clone()
            {
                Localized::from_translated_seam(error)
            } else {
                self.language
                    .localize(tr!("Wait for full resolution to finish loading"))
            };
            self.show_toast(message);
            self.request_redraw();
            return true;
        }
        false
    }

    fn set_actual_size(&mut self) {
        if self.block_if_reduced_preview() {
            return;
        }
        let _ = self.loupe.end();
        let Some(renderer) = self.renderer.as_ref() else {
            return;
        };
        let win = renderer.window_size();
        let Some(image) = renderer.image_size() else {
            return;
        };
        let rotated90 = self.transform.rotation_steps.rem_euclid(2) != 0;
        let fit_scale = crate::view::fit_pixel_scale_for_mode(
            (win.width, win.height),
            image,
            rotated90,
            self.viewport_insets(),
            crate::view::FitLimit::for_view(self.is_fullscreen, self.cap_fit_at_actual_size),
        );
        let actual_zoom = crate::view::actual_size_zoom(fit_scale);
        self.transform.zoom = actual_zoom;
        self.transform.offset_x = 0.0;
        self.transform.offset_y = 0.0;
        renderer.window().request_redraw();
    }

    fn toggle_fit_actual(&mut self) {
        if (self.transform.zoom - 1.0).abs() < 0.05 {
            self.set_actual_size();
        } else {
            self.fit_to_view();
        }
    }

    fn permanent_delete_current(&mut self) {
        if self.is_clipboard_image {
            self.show_toast(
                self.language
                    .localize(tr!("Clipboard image is not saved on disk yet")),
            );
            return;
        }
        let Some((path, source)) = self.removal_candidate() else {
            if let Some(message) = removal_unready_message(
                self.language,
                GuardedSourceAction::PermanentDelete,
                self.mosaic.is_active() || self.compare.is_active(),
                self.session.selected_path.is_some(),
                self.session.load_error.is_some(),
            ) {
                self.show_toast(Localized::from_translated_seam(message));
            }
            return;
        };
        if self.block_action_while_busy(BlockedAction::PermanentlyDelete) {
            return;
        }
        if let Some(message) = self
            .curation_recovery
            .source_removal_preflight(self.language)
        {
            self.show_toast(Localized::from_translated_seam(message));
            return;
        }
        if let Err(error) = crate::curate::verify_accepted_source_native(&path, &source) {
            log_guarded_action_failure(GuardedSourceAction::PermanentDelete, &error);
            self.show_toast(Localized::from_translated_seam(
                guarded_source_action_failure_message(
                    self.language,
                    GuardedSourceAction::PermanentDelete,
                    &error,
                ),
            ));
            return;
        }
        let safe_name = prefetch::privacy_safe_file_name(&path).replace('"', "?");
        let mut dialog = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Warning)
            .set_title(self.language.text(tr!("Permanently delete?")))
            .set_description(permanent_delete_description(self.language, &safe_name))
            .set_buttons(rfd::MessageButtons::OkCancelCustom(
                permanent_delete_action(self.language).to_owned(),
                self.language.text(tr!("Cancel")).to_owned(),
            ));
        if let Some(renderer) = &self.renderer {
            dialog = dialog.set_parent(renderer.window().as_ref());
        }
        let confirmed = dialog.show();
        let confirmed_label = match &confirmed {
            rfd::MessageDialogResult::Custom(label) => Some(label.as_str()),
            _ => None,
        };
        if !permanent_delete_confirmed(self.language, confirmed_label) {
            return;
        }
        let removal = self.removal_context_for_path(path.clone());
        let context = CurationContext::PermanentDelete(removal.clone());
        let started = self.start_curation_worker("viewr-permanent-delete", context, move || {
            CurationCompletion::PermanentDelete {
                result: crate::curate::permanent_delete_source(&path, &source),
            }
        });
        if started {
            self.commit_submitted_removal(&removal);
            self.show_toast(
                self.language
                    .localize(tr!("Permanently deleting file in the background")),
            );
        } else {
            self.show_toast(self.language.localize(tr!(
                "Could not start permanent delete. Nothing was deleted."
            )));
        }
    }

    fn finish_trash_move(
        &mut self,
        context: &RemovalContext,
        result: Result<crate::curate::TrashReceipt, GuardedActionError>,
    ) -> CurationTerminalState {
        let receipt = match result {
            Ok(receipt) => receipt,
            Err(error) => {
                let abandoned = self.revert_abandoned_trash_queue();
                self.revert_submitted_removal(context);
                let drain = self
                    .curation_recovery
                    .record_trash_failure(&error, abandoned);
                self.finish_trash_timing(drain);
                if matches!(drain, TrashDrain::Unknown) {
                    self.refresh_after_uncertain_removal(context);
                }
                log_guarded_action_failure(GuardedSourceAction::Trash, &error);
                let failure =
                    Localized::from_translated_seam(guarded_source_action_failure_message(
                        self.language,
                        GuardedSourceAction::Trash,
                        &error,
                    ));
                if abandoned > 0 {
                    log::warn!(
                        "queued Trash submissions stopped after failed move: abandoned={abandoned}"
                    );
                }
                self.show_status_toast(queued_trash_abandoned_message(
                    self.language,
                    failure,
                    abandoned,
                ));
                return CurationTerminalState::NeedsAttention;
            }
        };
        let has_receipt = receipt.can_restore_in_app();
        if !has_receipt {
            log::warn!(
                "trash receipt unavailable: category={}",
                receipt.capture_status().category()
            );
        }
        let previous_undo_preserved = !has_receipt && !self.last_trashed.is_empty();
        if has_receipt {
            self.last_trashed = vec![TrashedFile {
                receipt,
                playlist_index: context.playlist_index,
            }];
            self.last_trashed_scope.clone_from(&context.scope);
        } else if previous_undo_preserved {
            rebase_preserved_trash_action(
                &mut self.last_trashed,
                context.scope.as_ref(),
                self.last_trashed_scope.as_ref(),
                &[context.playlist_index],
            );
        }
        if restore_targets_active_playlist(
            self.playlist.as_ref(),
            self.playlist_scope.as_ref(),
            context.scope.as_ref(),
        ) && self
            .playlist
            .as_ref()
            .is_some_and(|playlist| playlist.files.iter().any(|entry| entry == &context.path))
        {
            self.after_paths_removed(std::slice::from_ref(&context.path), context.playlist_index);
        }
        self.show_toast(Localized::from_translated_seam(
            single_trash_result_message(self.language, has_receipt, previous_undo_preserved),
        ));
        CurationTerminalState::Succeeded
    }

    fn finish_permanent_delete(
        &mut self,
        context: &RemovalContext,
        result: Result<(), GuardedActionError>,
    ) -> CurationTerminalState {
        if let Err(error) = result {
            self.revert_submitted_removal(context);
            log_guarded_action_failure(GuardedSourceAction::PermanentDelete, &error);
            self.show_toast(Localized::from_translated_seam(
                guarded_source_action_failure_message(
                    self.language,
                    GuardedSourceAction::PermanentDelete,
                    &error,
                ),
            ));
            return CurationTerminalState::NeedsAttention;
        }
        let previous_trash_undo = !self.last_trashed.is_empty();
        if previous_trash_undo {
            rebase_preserved_trash_action(
                &mut self.last_trashed,
                context.scope.as_ref(),
                self.last_trashed_scope.as_ref(),
                &[context.playlist_index],
            );
        }
        if restore_targets_active_playlist(
            self.playlist.as_ref(),
            self.playlist_scope.as_ref(),
            context.scope.as_ref(),
        ) && self
            .playlist
            .as_ref()
            .is_some_and(|playlist| playlist.files.iter().any(|entry| entry == &context.path))
        {
            self.after_paths_removed(std::slice::from_ref(&context.path), context.playlist_index);
        }
        let safe_name = prefetch::privacy_safe_file_name(&context.path).replace('"', "?");
        self.show_toast(Localized::from_translated_seam(
            permanent_delete_success_message(self.language, &safe_name, previous_trash_undo),
        ));
        CurationTerminalState::Succeeded
    }

    fn forget_image_cache(&mut self, path: &std::path::Path) {
        self.remove_prefetched_image(path);
        self.thumb_textures.remove(path);
        self.prefetch_schedule.allow(path);
    }

    fn after_paths_removed(&mut self, removed: &[PathBuf], old_index: usize) {
        // Keep neighbor prefetch for surviving images. Full cache reset made Delete
        // feel like a cold navigation even when the next image was already decoded.
        // Prefer the image the user is already looking at. Trash may finish after
        // they navigated away; never yank them back to the deleted item's slot.
        let selected_before = self
            .session
            .selected_path
            .clone()
            .or_else(|| self.session.presented_path.clone());
        let selected_was_removed = selected_before
            .as_ref()
            .is_some_and(|path| removal_names_path(removed, path));
        let presented_was_removed = self
            .session
            .presented_path
            .as_deref()
            .is_some_and(|path| removal_names_path(removed, path));
        for path in removed {
            self.forget_image_cache(path);
        }
        if !removed.is_empty() {
            self.prefetch_schedule.clear_budget_deferrals();
        }
        if let Some(path) = selected_before.as_deref()
            && selected_was_removed
            && removed.iter().all(|gone| gone.as_path() != path)
        {
            self.forget_image_cache(path);
        }
        let Some(playlist) = self.playlist.as_mut() else {
            self.cancel_pending_image_load();
            self.session.selected_path = None;
            self.invalidate_displayed_image();
            self.sync_collage_after_catalog_change();
            return;
        };

        playlist.remove_paths(removed, old_index);
        if playlist.files.is_empty() {
            self.cancel_pending_image_load();
            self.session.selected_path = None;
            self.invalidate_displayed_image();
            self.sync_collage_after_catalog_change();
            return;
        }
        if playlist.visible_len() == 0 {
            self.cancel_pending_image_load();
            self.session.selected_path = None;
            self.invalidate_displayed_image();
            self.sync_collage_after_catalog_change();
            return;
        }

        let kept = if !selected_was_removed
            && let Some(path) = selected_before
            && let Some(raw_index) = playlist.catalog_index_of(&path)
        {
            let index = playlist.resolve_active_pair_index(raw_index);
            playlist
                .select(index)
                .then(|| (playlist.files[index].clone(), index != raw_index))
        } else {
            None
        };
        if let Some((stored, paired_redirect)) = kept {
            if paired_redirect {
                self.cancel_rating_disclosure_for_source_change();
                self.session.selected_path = Some(stored.clone());
                self.transform = Transform::default();
                if !(self.mosaic.is_active() || self.compare.is_active()) {
                    self.spawn_image_load(stored);
                } else if presented_was_removed {
                    self.invalidate_displayed_image();
                }
            } else {
                // Keep the image the user already moved to; only refresh playlist
                // bookkeeping and neighbor work. Store the listing's spelling.
                self.session.selected_path = Some(stored);
                if presented_was_removed && (self.mosaic.is_active() || self.compare.is_active()) {
                    self.invalidate_displayed_image();
                }
            }
            self.sync_collage_after_catalog_change();
            self.kick_prefetch();
            self.request_redraw();
            return;
        }

        let next_path = playlist.files[playlist.index].clone();
        self.cancel_rating_disclosure_for_source_change();
        self.session.selected_path = Some(next_path.clone());
        self.transform = Transform::default();
        if crate::mosaic::removal_presents_successor(
            self.mosaic.is_active() || self.compare.is_active(),
        ) {
            self.spawn_image_load(next_path);
        } else if presented_was_removed {
            self.invalidate_displayed_image();
        }
        self.sync_collage_after_catalog_change();
        self.kick_prefetch();
    }

    fn handle_missing_selected_path(&mut self, path: PathBuf) {
        self.session
            .set_selected_missing(self.language.text(crate::session::MISSING_IMAGE_STATUS));
        self.show_toast(self.language.localize(crate::session::MISSING_IMAGE_STATUS));

        let located = self.playlist.as_ref().and_then(|playlist| {
            playlist
                .catalog_index_of(&path)
                .map(|index| (index, playlist.files[index].clone()))
        });
        let Some((old_index, stored)) = located else {
            self.start_missing_selection_scan(path);
            self.sync_collage_after_catalog_change();
            self.request_redraw();
            return;
        };

        self.forget_image_cache(&stored);
        if stored != path {
            self.forget_image_cache(&path);
        }
        let removal = {
            let playlist = self
                .playlist
                .as_mut()
                .expect("located missing selection belongs to the active playlist");
            playlist.remove_paths(std::slice::from_ref(&stored), old_index);
            if playlist.files.is_empty() {
                MissingSelectionRemoval::ScanFolder
            } else if playlist.visible_len() == 0 {
                MissingSelectionRemoval::FilterEmpty
            } else {
                MissingSelectionRemoval::Advance(playlist.files[playlist.index].clone())
            }
        };

        match removal {
            MissingSelectionRemoval::Advance(next_path) => {
                self.cancel_rating_disclosure_for_source_change();
                self.session.selected_path = Some(next_path.clone());
                self.transform = Transform::default();
                if crate::mosaic::removal_presents_successor(
                    self.mosaic.is_active() || self.compare.is_active(),
                ) {
                    self.spawn_image_load(next_path);
                }
                self.kick_prefetch();
            }
            MissingSelectionRemoval::ScanFolder => {
                // The stale selection may have been the only installed entry.
                // Keep the prior frame while a fresh parent scan looks for a
                // surviving sibling.
                self.start_missing_selection_scan(path);
            }
            MissingSelectionRemoval::FilterEmpty => {
                self.cancel_pending_image_load();
                self.session.selected_path = None;
                self.invalidate_displayed_image();
                self.show_status_toast(self.language.localize(tr!("The selected image is no longer available, and no remaining image matches the rating filter.")));
            }
        }
        self.sync_collage_after_catalog_change();
        self.request_redraw();
    }

    fn start_missing_selection_scan(&mut self, path: PathBuf) {
        let directory = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_owned();
        self.start_folder_scan(
            directory,
            ScanPurpose::SelectedFile {
                path,
                missing_recovery: true,
            },
        );
    }

    fn undo_trash(&mut self) {
        let active = self
            .curation_worker
            .as_ref()
            .map(|worker| worker.context.kind());
        if let Some(message) = curation_action_preflight(
            self.language,
            active,
            !self.last_trashed.is_empty(),
            BlockedAction::RestoreFromTrash,
            crate::current_work::NOTHING_TO_RESTORE,
        ) {
            self.show_toast(Localized::from_translated_seam(message));
            return;
        }
        if self.block_action_while_busy(BlockedAction::RestoreFromTrash) {
            return;
        }

        let records = self.last_trashed.clone();
        let restore_submitted = records.len();
        let context = CurationContext::Restore(RestoreContext {
            submitted: restore_submitted,
            scope: self.last_trashed_scope.clone(),
        });
        let event_proxy = self.event_proxy.clone();
        let spawn = spawn_curation_thread(
            "viewr-trash-restore",
            move || {
                let restore_started = Instant::now();
                let mut outcome = crate::curate::restore_trash_batch(records);
                let evidence = inspect_restored_entries(&mut outcome);
                CurationCompletion::Restore {
                    outcome,
                    evidence,
                    elapsed: restore_started.elapsed(),
                }
            },
            move || {
                let _ = event_proxy.send_event(UserEvent::Wake);
            },
        );
        let Ok((result_rx, join)) = spawn else {
            log::error!("trash restore worker spawn failed: submitted={restore_submitted}");
            self.show_status_toast(self.language.localize(tr!(
                "Could not start Trash restore. Undo receipts are unchanged; retry with U."
            )));
            return;
        };
        log::info!("trash restore worker started: submitted={restore_submitted}");
        self.curation_worker = Some(CurationWorker {
            context,
            result_rx,
            join: Some(join),
        });
        self.request_redraw();
    }

    fn finish_trash_restore(
        &mut self,
        context: RestoreContext,
        mut outcome: crate::curate::TrashRestoreOutcome,
        evidence: Vec<RestoredEntryEvidence>,
        restore_elapsed: Duration,
    ) -> CurationTerminalState {
        let restores_active_playlist = restore_targets_active_playlist(
            self.playlist.as_ref(),
            self.playlist_scope.as_ref(),
            context.scope.as_ref(),
        );
        let restored_count = outcome.restored.len();
        if restored_count > 0 && restores_active_playlist {
            if self.compare.is_active() || self.mosaic.is_active() {
                // Keep active overview state intact so `apply_restored_selection`
                // updates Compare or Collage in place without kicking back to Single Photo.
                self.prefetch_schedule.reset();
            } else {
                self.reset_prefetch_for_playlist_change();
            }
        }
        let mut restored_selection = None;
        if restores_active_playlist && let Some(playlist) = &mut self.playlist {
            let previously_selected = playlist.index;
            let previously_selected_path = playlist.files.get(playlist.index).cloned();
            let mut focused_index = None;
            let mut evidence = evidence.into_iter();
            for record in &outcome.restored {
                let index = outcome
                    .restored_playlist_index(record.playlist_index)
                    .min(playlist.files.len());
                focused_index.get_or_insert(index);
                let path = record.receipt.original_path().to_owned();
                let evidence = evidence.next();
                let (rating, provenance) = if let Some(evidence) = evidence
                    && evidence.path == path
                {
                    (evidence.rating, evidence.provenance)
                } else {
                    (RatingState::Unreadable, None)
                };
                playlist.insert_path(index, path, rating, provenance);
            }
            if let Some(index) = focused_index {
                playlist.index = index.min(playlist.files.len().saturating_sub(1));
                let filter = playlist.filter();
                restored_selection = Some(match playlist.set_filter(filter) {
                    FilterSelection::Stay => FilterSelection::Select(playlist.index),
                    selection => selection,
                });
                playlist.index = previously_selected_path
                    .as_deref()
                    .and_then(|path| playlist.catalog_index_of(path))
                    .unwrap_or_else(|| {
                        previously_selected.min(playlist.files.len().saturating_sub(1))
                    });
            }
        }
        let retry_now = outcome.failure_count(TrashRestoreDisposition::RetryNow);
        let resolve_then_retry = outcome.failure_count(TrashRestoreDisposition::ResolveThenRetry);
        let manual_review = outcome.failure_count(TrashRestoreDisposition::ManualReview);
        let terminal = outcome.failure_count(TrashRestoreDisposition::Terminal);
        let first_failure = outcome.first_failure();
        let failure_total = retry_now + resolve_then_retry + manual_review + terminal;
        log::info!(
            "trash restore timing: submitted={}, restored={restored_count}, failures={failure_total}, total_ms={}",
            context.submitted,
            restore_elapsed.as_millis()
        );
        if failure_total > 0 {
            let first_failure_category = first_failure.map_or("none", |error| error.category());
            log::warn!(
                "trash restore guarded result: restored={restored_count}, retry_now={retry_now}, resolve_then_retry={resolve_then_retry}, manual_review={manual_review}, terminal={terminal}, first_failure_category={first_failure_category}"
            );
        }
        if restores_active_playlist && let Some(path) = outcome.reconciliation_path() {
            self.reconcile_uncertain_entry(path);
        }
        self.last_trashed = outcome.take_retryable_records();
        if self.last_trashed.is_empty() {
            self.last_trashed_scope = None;
        } else {
            self.last_trashed_scope = context.scope;
        }

        if let Some(selection) = restored_selection {
            self.apply_restored_selection(selection);
        }

        self.show_status_toast(Localized::from_translated_seam(restore_result_message(
            self.language,
            RestoreOutcomeCounts {
                restored: restored_count,
                retry_now,
                resolve_then_retry,
                manual_review,
                terminal,
                first_failure,
                active_playlist: restores_active_playlist,
            },
        )));
        if failure_total == 0 {
            CurationTerminalState::Succeeded
        } else {
            CurationTerminalState::NeedsAttention
        }
    }

    fn apply_restored_selection(&mut self, selection: FilterSelection) {
        if self.compare.is_active() {
            match selection {
                FilterSelection::Select(index) => {
                    let return_to = self
                        .compare
                        .pair
                        .as_ref()
                        .map_or(crate::compare::CompareReturn::SinglePhoto, |pair| {
                            pair.return_to.clone()
                        });
                    let updated_pair = self.playlist.as_ref().and_then(|playlist| {
                        crate::compare::ComparePair::enter_from(
                            playlist.visible_projection(),
                            index,
                            return_to,
                        )
                    });
                    if let Some(pair) = updated_pair {
                        self.install_compare_pair(pair, true);
                    } else {
                        self.sync_compare_after_catalog_change();
                    }
                }
                FilterSelection::Stay => self.sync_compare_after_catalog_change(),
                FilterSelection::Empty => self.apply_filter_selection(selection),
            }
        } else if self.mosaic.is_active() {
            match selection {
                FilterSelection::Select(index) => {
                    let page_size = self
                        .mosaic
                        .page
                        .as_ref()
                        .map_or(crate::mosaic::ENTRY_PAGE_SIZE, |page| page.page_size);
                    let updated = self.playlist.as_mut().and_then(|playlist| {
                        let page = crate::mosaic::MosaicPage::around(
                            playlist.visible_projection(),
                            index,
                            page_size,
                        )?;
                        let focused_index = page.indices.get(page.focused).copied()?;
                        playlist.select(focused_index);
                        let selected_path = playlist.files.get(focused_index).cloned();
                        Some((page, selected_path))
                    });
                    if let Some((page, selected_path)) = updated {
                        if let Some(path) = selected_path {
                            if self.session.is_loading()
                                && self.session.selected_path.as_deref() != Some(path.as_path())
                            {
                                self.cancel_pending_image_load();
                            }
                            self.session.selected_path = Some(path);
                        }
                        self.install_mosaic_page(page);
                    } else {
                        self.sync_collage_after_catalog_change();
                    }
                }
                FilterSelection::Stay => self.sync_collage_after_catalog_change(),
                FilterSelection::Empty => self.apply_filter_selection(selection),
            }
        } else {
            self.apply_filter_selection(selection);
        }
    }

    fn spawn_image_load(&mut self, path: PathBuf) {
        self.spawn_image_load_with_recovery(path, false);
    }

    fn spawn_image_load_with_recovery(&mut self, path: PathBuf, preserve_missing_recovery: bool) {
        let cached_image = self.take_prefetched_image(&path);
        self.spawn_image_load_with_cached(path, cached_image, false, preserve_missing_recovery);
    }

    fn spawn_refreshed_image_load(&mut self, path: PathBuf) {
        self.cancel_rating_disclosure_for_source_change();
        self.spawn_image_load_with_cached(path, None, true, false);
    }

    fn spawn_image_load_with_cached(
        &mut self,
        path: PathBuf,
        cached_image: Option<LoadedImage>,
        refresh_scanned: bool,
        preserve_missing_recovery: bool,
    ) {
        // This load is not the missing-selection wait. The scan handler
        // records the generation only after the recovery load is queued.
        self.dng_recovery_generation = None;
        let generation = self
            .session
            .generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        self.prepare_for_image_load(preserve_missing_recovery);

        // Prefer RAM cache even for non-navigate loads (undo, filmstrip jump).
        if let Some(image) = cached_image {
            let needs_full_res_upgrade = image.reduced_from.is_some();
            self.display_loaded_image(&path, image);
            if !needs_full_res_upgrade {
                self.session.receiver = None;
                self.kick_prefetch();
                if let Some(r) = self.renderer.as_ref() {
                    r.window().request_redraw();
                }
                return;
            }
            if let Some(r) = self.renderer.as_ref() {
                r.window().request_redraw();
            }
        }
        self.prefetch_schedule
            .prepare_for_foreground_load(&path, refresh_scanned);
        let (tx, rx) = std::sync::mpsc::channel();
        self.session.receiver = Some(rx);
        let event_proxy = self.event_proxy.clone();
        let current_generation = Arc::clone(&self.session.generation);
        let provenance = self
            .playlist
            .as_ref()
            .and_then(|playlist| playlist.scan_provenance(&path));
        let scheduled = crate::decode::schedule_foreground_decode(move || {
            let loaded = match (refresh_scanned, provenance) {
                (true, Some(_)) => DecodedImage::load_refreshed_regular_if_current(
                    &path,
                    &current_generation,
                    generation,
                ),
                (_, Some(provenance)) => DecodedImage::load_scanned_if_current(
                    &path,
                    provenance,
                    &current_generation,
                    generation,
                ),
                (_, None) => DecodedImage::load_if_current(&path, &current_generation, generation),
            };
            let res = match loaded {
                Ok(Some(image)) => Ok(image),
                Ok(None) => {
                    let Some(failure) = classify_foreground_none_outcome(
                        current_generation.load(Ordering::Acquire),
                        generation,
                        crate::fs::path_is_definitely_missing(&path),
                    ) else {
                        return;
                    };
                    Err(failure)
                }
                Err(error) => {
                    let error = error.to_string();
                    if crate::fs::path_is_definitely_missing(&path) {
                        Err(ForegroundLoadFailure::MissingCandidate(error))
                    } else {
                        Err(ForegroundLoadFailure::Other(error))
                    }
                }
            };
            let _ = tx.send((path, res));
            let _ = event_proxy.send_event(UserEvent::Wake);
        });
        if let Err(error) = scheduled {
            self.session.receiver = None;
            log::error!("failed to queue foreground decode");
            let message = self.language.fill(
                tr!("Could not start image decode: {error}"),
                &[("error", &error.to_string())],
            );
            self.session.note_status(message.as_str());
            self.show_toast(message);
        }
    }

    fn poll_foreground_image_load(&mut self) {
        let Some(polled) = self.session.receiver.as_ref().map(poll_worker) else {
            return;
        };
        let (path, result) = match polled {
            WorkerPoll::Pending => return,
            WorkerPoll::Ready(completion) => completion,
            WorkerPoll::Disconnected => {
                self.session.receiver = None;
                self.dng_recovery_generation = None;
                let message = self
                    .language
                    .text(crate::session::FOREGROUND_EXECUTOR_LOSS_STATUS);
                self.session.note_status(message);
                log::error!("foreground image result channel disconnected");
                if self.current_image.is_some() {
                    self.show_toast(failure_notice(self.language, message, true, true));
                }
                self.request_redraw();
                return;
            }
        };

        self.session.receiver = None;
        let upgrade_compare_presented = self.compare.is_active()
            && self.session.presented_path.as_deref() == Some(path.as_path())
            && self.presented_reduced_from.is_some();
        if self.session.selected_path.as_ref() != Some(&path) {
            self.dng_recovery_generation = None;
            if upgrade_compare_presented
                && let Ok(image) = result
                && image.reduced_from.is_none()
                && self
                    .renderer
                    .as_ref()
                    .is_none_or(|renderer| renderer.required_preview(&image.image).is_none())
            {
                self.display_loaded_image(&path, image);
                self.kick_prefetch();
                self.request_redraw();
            }
            return;
        }
        match result {
            Ok(image) => {
                self.display_loaded_image(&path, image);
                self.kick_prefetch();
                self.request_redraw();
            }
            Err(failure) => {
                let disposition = resolve_foreground_load_failure(
                    failure,
                    crate::fs::path_is_definitely_missing(&path),
                    self.session.presented_path.as_ref() == Some(&path),
                );
                match disposition {
                    ForegroundLoadFailureDisposition::MissingSelection => {
                        self.dng_recovery_generation = None;
                        log::info!("selected image disappeared before presentation");
                        self.handle_missing_selected_path(path);
                    }
                    ForegroundLoadFailureDisposition::Other(error) => {
                        self.session.selected_missing = false;
                        log::error!("decode failed");
                        let failure = explain_open_failure(self.language, &error);
                        self.session.note_decode_failure(
                            failure.sentence.clone(),
                            failure.detail.clone(),
                            failure.allows_retry(),
                        );
                        let armed = self.dng_recovery_generation.take();
                        let current = self.session.generation.load(Ordering::Acquire);
                        if deferred_preview_failure_needs_unshowable_notice(
                            armed,
                            current,
                            failure.cause,
                        ) && let Some(text) =
                            missing_selection_notice_text(MissingSelectionNotice::Unshowable)
                        {
                            self.show_notice_until_navigation(self.language.localize(text));
                        }
                        let folder_notice =
                            self.toast.message().is_some() && self.toast.deadline().is_none();
                        if self.current_image.is_some()
                            && !keep_folder_notice_over_open_failure(failure.cause, folder_notice)
                        {
                            self.show_toast(decode_failure_toast(self.language, &error, true));
                        }
                        self.request_redraw();
                    }
                }
            }
        }
    }

    fn save_transaction_active(&self) -> bool {
        self.pending_save.is_some() || self.save_job.is_some()
    }

    fn cancel_save_overwrite_for_source_change(&mut self) {
        if cancel_pending_save_for_source_change(&mut self.pending_save) {
            self.show_toast(self.language.localize(tr!(
                "Pending Save As overwrite canceled because the active image selection changed."
            )));
        }
    }

    fn cancel_rating_disclosure_for_source_change(&mut self) {
        self.compare.pending_rating = None;
        if cancel_pending_rating_for_source_change(&mut self.pending_rating_write) {
            self.show_status_toast(self.language.localize(tr!(
                "Pending rating change canceled because the active image was reopened or changed."
            )));
        }
    }

    fn save_as(&mut self) {
        let Some(request) = self.begin_save_request() else {
            return;
        };
        let Some(save_path) = suggested_save_path(&request.source_path) else {
            return;
        };
        let Some(file_name) = save_path.file_name() else {
            return;
        };
        let mut dialog = rfd::FileDialog::new()
            .set_file_name(file_name.to_string_lossy())
            .add_filter("JPEG", &["jpg", "jpeg"])
            .add_filter("PNG", &["png"])
            .add_filter("WebP", &["webp"])
            .add_filter("BMP", &["bmp"])
            .add_filter("TIFF", &["tif", "tiff"])
            .add_filter("QOI", &["qoi"]);
        if let Some(parent) = save_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            dialog = dialog.set_directory(parent);
        }
        if let Some(renderer) = &self.renderer {
            dialog = dialog.set_parent(renderer.window().as_ref());
        }
        let Some(save_path) = dialog.save_file() else {
            self.show_save_picker_fallback();
            return;
        };
        self.commit_save_request(request, &save_path, false);
    }

    fn save_entered_path(&mut self) {
        let Some(request) = self.begin_save_request() else {
            return;
        };
        let (text, _) = self.save_path_entry();
        let crate::entry_state::ClipboardPathResult::Path(path) =
            crate::entry_state::parse_clipboard_path(&text)
        else {
            return;
        };
        self.commit_save_request(request, &path, true);
    }

    fn show_save_picker_fallback(&mut self) {
        // The native API uses None for both cancellation and a chooser that
        // could not start. The note points at the typed destination either way.
        self.show_status_toast(self.language.localize(tr!(
            "No path selected. Use Save Path in the File menu to type a destination."
        )));
    }

    fn save_path_entry(&self) -> (String, Option<String>) {
        let current = self.current_loaded_path();
        if self.save_path_edited_for.as_deref() == current {
            (
                self.save_path_text.clone(),
                self.save_path_error.clone().map(Localized::into_string),
            )
        } else {
            let text = current
                .and_then(suggested_save_path)
                .map_or_default(|path| path.display().to_string());
            (text, None)
        }
    }

    fn remember_save_path(
        &mut self,
        source: PathBuf,
        destination: &Path,
        error: Option<Localized>,
    ) {
        self.save_path_text = destination.display().to_string();
        self.save_path_edited_for = Some(source);
        self.save_path_error = error;
    }

    fn begin_save_request(&mut self) -> Option<SaveRequest> {
        if self.block_action_while_curating(BlockedAction::SaveCopy) {
            return None;
        }
        if self.open_with_job.is_some() {
            self.refuse_blocked_action(BlockedAction::SaveCopy, CurrentWork::SourceVerification);
            return None;
        }
        if let Some(error) = self.session.load_error.clone() {
            self.show_toast(Localized::from_translated_seam(error));
            self.request_redraw();
            return None;
        }
        if self.block_if_reduced_preview() {
            return None;
        }
        if let Some(blocker) = save_start_blocker([
            self.save_recovery_unsettled
                .then_some(SaveStartBlocker::Recovery),
            folder_scan_blocks_save(
                self.folder_scan_job
                    .as_ref()
                    .and_then(|job| job.context().purpose.as_ref()),
            )
            .then_some(SaveStartBlocker::FolderOpen),
            self.rating_write_worker
                .is_some()
                .then_some(SaveStartBlocker::RatingWrite),
            self.session
                .is_loading()
                .then_some(SaveStartBlocker::ImageLoad),
            self.preview_job
                .is_some()
                .then_some(SaveStartBlocker::Preview),
            (self.heal.is_busy() || self.heal.painting).then_some(SaveStartBlocker::SpotHeal),
            self.crop_job.is_some().then_some(SaveStartBlocker::Crop),
            self.resize_job
                .is_some()
                .then_some(SaveStartBlocker::Resize),
            self.transform
                .is_cropping
                .then_some(SaveStartBlocker::CropSelection),
            self.save_transaction_active()
                .then_some(SaveStartBlocker::Save),
        ]) {
            self.show_toast(Localized::from_translated_seam(save_start_blocker_message(
                self.language,
                blocker,
            )));
            return None;
        }
        let path = self.current_loaded_path().map(Path::to_owned)?;
        let image = self.current_image.as_ref().map(Arc::clone)?;
        Some(SaveRequest {
            source_path: path,
            source_image: image,
            source: self.current_source.as_ref().map(Arc::clone),
            pixel_transform: crate::edit::PixelTransform::new(
                self.transform.rotation_steps,
                self.transform.flip_h,
                self.transform.flip_v,
            ),
        })
    }

    fn commit_save_request(&mut self, request: SaveRequest, save_path: &Path, typed: bool) {
        let destination = match crate::edit::prepare_save_destination(save_path) {
            Ok(destination) => destination,
            Err(error) => {
                let message = self.language.fill(
                    tr!("Save failed: {error}"),
                    &[("error", &error.to_string())],
                );
                if typed {
                    self.remember_save_path(request.source_path, save_path, Some(message.clone()));
                }
                self.show_toast(message);
                return;
            }
        };
        if typed {
            self.remember_save_path(request.source_path.clone(), save_path, None);
        }
        let retain_exif = self.retain_exif && !self.is_clipboard_image;
        let can_lossless_strip = !retain_exif
            && request.pixel_transform.is_identity()
            && !self.unsaved_crop
            && !self.heal.history.has_applied_edits()
            && !self.is_clipboard_image;
        let options = if retain_exif {
            crate::edit::SaveOptions::retain_exif()
        } else if can_lossless_strip {
            crate::edit::SaveOptions::strip_lossless()
        } else {
            crate::edit::SaveOptions::strip()
        };
        let pending = PendingSave {
            source_path: (!self.is_clipboard_image).then_some(request.source_path),
            source_image: request.source_image,
            source: request.source,
            destination,
            pixel_transform: request.pixel_transform,
            options,
        };
        if pending.destination.requires_overwrite_confirmation() {
            self.pending_save = Some(pending);
            self.request_redraw();
        } else {
            self.start_save(pending);
        }
        if typed && let Some(renderer) = &self.renderer {
            egui::Popup::close_all(&renderer.egui_ctx);
        }
    }

    fn copy_current_image(&mut self) {
        if self.copy_job.is_some() {
            return;
        }
        if self.block_if_reduced_preview() {
            return;
        }
        let Some(image) = self.current_image.clone() else {
            self.show_status_toast(self.language.localize(tr!("Open an image before copying.")));
            return;
        };
        if self.heal.painting
            || self.heal.is_busy()
            || self.crop_in_progress()
            || self.crop_recovery_unsettled
        {
            self.show_status_toast(
                self.language
                    .localize(tr!("Wait for the edit to finish before copying.")),
            );
            return;
        }
        let transform = crate::edit::PixelTransform::new(
            self.transform.rotation_steps,
            self.transform.flip_h,
            self.transform.flip_v,
        );
        self.start_clipboard_copy(image, transform);
    }

    fn copy_compare_focused_image(&mut self) {
        if self.copy_job.is_some() {
            return;
        }
        if self.crop_recovery_unsettled {
            self.show_status_toast(
                self.language
                    .localize(tr!("Wait for the edit to finish before copying.")),
            );
            return;
        }
        let Some(path) = self.compare.focused_uploaded_path().map(Path::to_owned) else {
            self.show_status_toast(self.language.localize(tr!("Could not copy this image.")));
            return;
        };
        let is_presented = self.session.presented_path.as_deref() == Some(path.as_path());
        if is_presented && self.block_if_reduced_preview() {
            return;
        }
        let image = if is_presented {
            self.current_image.clone()
        } else {
            if self
                .prefetch_meta
                .get(&path)
                .is_some_and(|(_, reduced)| reduced.is_some())
            {
                self.show_status_toast(
                    self.language
                        .localize(tr!("Wait for full resolution to finish loading")),
                );
                return;
            }
            self.prefetch.get_shared(&path)
        };
        let Some(image) = image else {
            self.show_status_toast(self.language.localize(tr!("Could not copy this image.")));
            return;
        };
        let transform = if is_presented {
            crate::edit::PixelTransform::new(
                self.transform.rotation_steps,
                self.transform.flip_h,
                self.transform.flip_v,
            )
        } else {
            crate::edit::PixelTransform::new(0, false, false)
        };
        self.start_clipboard_copy(image, transform);
    }

    fn start_clipboard_copy(
        &mut self,
        image: Arc<DecodedImage>,
        transform: crate::edit::PixelTransform,
    ) {
        if image.width == 0 || image.height == 0 {
            self.show_status_toast(self.language.localize(tr!("Could not copy this image.")));
            return;
        }
        let pixels = u64::from(image.width).saturating_mul(u64::from(image.height));
        if pixels > crate::edit::MAX_CLIPBOARD_PIXELS {
            self.show_status_toast(
                self.language
                    .localize(tr!("This image is too large to copy.")),
            );
            return;
        }
        let event_proxy = self.event_proxy.clone();
        let (completion, job) = OneShotJob::new((), move || {
            let _ = event_proxy.send_event(UserEvent::Wake);
        });
        let spawn = std::thread::Builder::new()
            .name("viewr-copy".into())
            .spawn(move || {
                let result =
                    crate::edit::clipboard_image(image.as_ref(), transform).map(|copied| {
                        egui::ColorImage::from_rgba_unmultiplied(
                            [copied.width as usize, copied.height as usize],
                            &copied.rgba,
                        )
                    });
                drop(image);
                let _ = completion.complete(result);
            });
        if let Ok(_handle) = spawn {
            self.copy_job = Some(job);
        } else {
            log::error!("failed to start clipboard copy");
            self.show_status_toast(self.language.localize(tr!("Could not copy this image.")));
        }
    }

    fn poll_copy_result(&mut self) {
        let Some(job) = self.copy_job.as_ref() else {
            return;
        };
        let polled = job.poll();
        if matches!(polled, JobPoll::Pending) {
            return;
        }
        self.copy_job
            .take()
            .expect("copy job exists after polling it");
        let outcome = match polled {
            JobPoll::Ready(Ok(image)) => match self.renderer.as_ref() {
                Some(renderer) => {
                    renderer.egui_ctx.copy_image(image);
                    CopyPublish::Copied
                }
                None => CopyPublish::Failed,
            },
            JobPoll::Ready(Err(crate::edit::ClipboardCopyError::TooLarge)) => CopyPublish::TooLarge,
            JobPoll::Ready(Err(crate::edit::ClipboardCopyError::Pixels)) => CopyPublish::Failed,
            JobPoll::Disconnected => {
                log::error!("clipboard copy disconnected before publishing a result");
                CopyPublish::Failed
            }
            JobPoll::Pending => unreachable!("pending clipboard copy returned early"),
        };
        let message = match outcome {
            CopyPublish::Copied => tr!("Copied image."),
            CopyPublish::TooLarge => tr!("This image is too large to copy."),
            CopyPublish::Failed => tr!("Could not copy this image."),
        };
        self.show_status_toast(self.language.localize(message));
    }

    fn confirm_save_overwrite(&mut self) {
        let Some(pending) = self.pending_save.take() else {
            return;
        };
        if let Err(error) = pending.destination.confirm_overwrite() {
            self.show_toast(self.language.fill(
                tr!("Save failed: {error}"),
                &[("error", &error.to_string())],
            ));
            return;
        }
        self.start_save(pending);
    }

    fn cancel_save_overwrite(&mut self) {
        if self.pending_save.take().is_some() {
            self.show_toast(
                self.language
                    .localize(tr!("Save canceled. No file was changed.")),
            );
        }
    }

    fn open_print_preview(&mut self) {
        if self.block_action_while_busy(BlockedAction::PrintImage) {
            return;
        }
        if self.block_if_reduced_preview() {
            return;
        }
        if self.session.is_loading() || self.session.load_error.is_some() {
            return;
        }
        let Some(image) = self.current_image.as_ref().map(Arc::clone) else {
            return;
        };
        let source_path = self.current_loaded_path().map(Path::to_owned);
        let name = source_path
            .as_deref()
            .map_or_else(String::new, prefetch::privacy_safe_file_name);
        let transform = crate::edit::PixelTransform::new(
            self.transform.rotation_steps,
            self.transform.flip_h,
            self.transform.flip_v,
        );
        let oriented = if transform.is_identity() {
            image
        } else {
            match transform.apply(image.as_ref()) {
                Ok(transformed) => Arc::new(transformed),
                Err(error) => {
                    self.show_toast(self.language.fill(
                        tr!("Print failed: {error}"),
                        &[("error", &error.to_string())],
                    ));
                    return;
                }
            }
        };
        let Ok((texture, _)) = self.make_print_slot_texture(&oriented, "print_slot_0", None, None)
        else {
            self.show_status_toast(
                self.language
                    .localize(tr!("Could not prepare the print preview. Try again.")),
            );
            return;
        };
        self.show_about = false;
        self.show_keyboard_shortcuts = false;
        self.show_update = false;
        self.show_preferences = false;
        self.show_file_associations = false;
        self.context_menu_pos = None;
        let dialog_id = self.allocate_dialog_id();
        let dialog_source_path = if self.is_clipboard_image {
            None
        } else {
            source_path
        };
        self.print_dialog = Some(PrintDialogState::new(
            dialog_id,
            dialog_source_path,
            name,
            oriented,
            texture,
        ));
        self.request_redraw();
    }

    fn allocate_dialog_id(&mut self) -> u64 {
        self.next_dialog_id = self.next_dialog_id.saturating_add(1);
        self.next_dialog_id
    }

    fn close_print_dialog(&mut self) {
        self.print_dialog = None;
        self.print_slot_generation.fetch_add(1, Ordering::AcqRel);
    }

    fn close_resize_dialog(&mut self) {
        if let Some(dialog) = self.resize_dialog.take() {
            dialog.cancel.store(true, Ordering::Release);
        }
    }

    fn make_print_slot_texture(
        &self,
        image: &DecodedImage,
        texture_name: &str,
        soft_proof: Option<&crate::color::SoftProofProfile>,
        soft_proof_options: Option<crate::color::SoftProofOptions>,
    ) -> Result<(Option<egui::TextureHandle>, Option<f32>), &'static str> {
        let Some(renderer) = self.renderer.as_ref() else {
            return Ok((None, None));
        };
        let preview_pixels = crate::gpu_image::prepare_print_preview(image)
            .map_err(|_| "could not prepare a bounded print preview")?;
        let src = preview_pixels.as_ref().unwrap_or(image);
        let (rgba_slice, out_of_gamut_percent) = renderer
            .display_output()
            .print_preview(&src.rgba, soft_proof.zip(soft_proof_options))?;
        let color_image = egui::ColorImage::from_rgba_unmultiplied(
            [src.width as usize, src.height as usize],
            rgba_slice.as_ref(),
        );
        Ok((
            Some(renderer.egui_ctx.load_texture(
                texture_name,
                color_image,
                egui::TextureOptions::LINEAR,
            )),
            out_of_gamut_percent,
        ))
    }

    fn try_refresh_print_slot_textures(&mut self) -> Result<(), &'static str> {
        let Some(dialog) = self.print_dialog.as_ref() else {
            return Ok(());
        };
        let profile = dialog.soft_proof_profile.clone();
        let options = profile.as_ref().map(|_| crate::color::SoftProofOptions {
            intent: dialog.soft_proof_intent,
            gamut_warning: dialog.soft_proof_gamut_warning,
        });
        let images: Vec<Arc<DecodedImage>> = dialog
            .slots
            .iter()
            .map(|slot| Arc::clone(&slot.image))
            .collect();
        let mut rebuilt = Vec::with_capacity(images.len());
        for (idx, image) in images.iter().enumerate() {
            let entry = self.make_print_slot_texture(
                image,
                &format!("print_slot_{idx}"),
                profile.as_ref(),
                options,
            )?;
            rebuilt.push(entry);
        }
        if let Some(dialog) = self.print_dialog.as_mut() {
            for (slot, (tex, oog)) in dialog.slots.iter_mut().zip(rebuilt) {
                slot.texture = tex;
                slot.out_of_gamut_percent = oog;
            }
            dialog.sync_soft_proof_out_of_gamut();
        }
        Ok(())
    }

    fn refresh_print_slot_textures(&mut self) {
        if let Err(reason) = self.try_refresh_print_slot_textures() {
            let images: Vec<Arc<DecodedImage>> =
                self.print_dialog.as_ref().map_or_else(Vec::new, |dialog| {
                    dialog
                        .slots
                        .iter()
                        .map(|slot| Arc::clone(&slot.image))
                        .collect()
                });
            let rebuilt: Vec<_> = images
                .iter()
                .enumerate()
                .map(|(idx, image)| {
                    self.make_print_slot_texture(image, &format!("print_slot_{idx}"), None, None)
                        .unwrap_or((None, None))
                })
                .collect();
            if let Some(dialog) = self.print_dialog.as_mut() {
                dialog.soft_proof_profile = None;
                dialog.soft_proof_grayscale = false;
                dialog.soft_proof_out_of_gamut_percent = None;
                for (slot, (tex, oog)) in dialog.slots.iter_mut().zip(rebuilt) {
                    slot.texture = tex;
                    slot.out_of_gamut_percent = oog;
                }
            }
            self.show_toast(self.language.fill(
                tr!("Could not load ICC profile: {reason}"),
                &[("reason", reason)],
            ));
        }
    }

    fn install_print_slot(
        &mut self,
        dialog_id: Option<u64>,
        name: String,
        image: Arc<DecodedImage>,
    ) {
        let Some((slot_idx, profile, options)) = self.print_dialog.as_ref().and_then(|d| {
            if dialog_id.is_some_and(|id| d.dialog_id != id)
                || d.slots.len() >= crate::print_layout::MAX_MULTI_PHOTO_TILES
            {
                return None;
            }
            let opts = d
                .soft_proof_profile
                .as_ref()
                .map(|_| crate::color::SoftProofOptions {
                    intent: d.soft_proof_intent,
                    gamut_warning: d.soft_proof_gamut_warning,
                });
            Some((d.slots.len(), d.soft_proof_profile.clone(), opts))
        }) else {
            return;
        };
        let texture_result = self.make_print_slot_texture(
            &image,
            &format!("print_slot_{slot_idx}"),
            profile.as_ref(),
            options,
        );
        match texture_result {
            Ok((texture, out_of_gamut_percent)) => {
                if let Some(dialog) = self.print_dialog.as_mut()
                    && dialog_id.is_none_or(|id| dialog.dialog_id == id)
                {
                    dialog.slots.push(PrintSlotData {
                        name,
                        image,
                        offset_x: 0.0,
                        offset_y: 0.0,
                        texture,
                        out_of_gamut_percent,
                    });
                    dialog.selected_slot = dialog.slots.len().saturating_sub(1);
                    dialog.sync_soft_proof_out_of_gamut();
                }
            }
            Err(_) if profile.is_none() => {
                self.show_status_toast(
                    self.language
                        .localize(tr!("Could not prepare the print preview. Try again.")),
                );
            }
            Err(reason) => {
                let mut matched_dialog = false;
                if let Some(dialog) = self.print_dialog.as_mut()
                    && dialog_id.is_none_or(|id| dialog.dialog_id == id)
                {
                    matched_dialog = true;
                    dialog.slots.push(PrintSlotData {
                        name,
                        image,
                        offset_x: 0.0,
                        offset_y: 0.0,
                        texture: None,
                        out_of_gamut_percent: None,
                    });
                    dialog.selected_slot = dialog.slots.len().saturating_sub(1);
                    dialog.soft_proof_profile = None;
                    dialog.soft_proof_grayscale = false;
                    dialog.soft_proof_out_of_gamut_percent = None;
                }
                if matched_dialog {
                    self.refresh_print_slot_textures();
                    self.show_toast(self.language.fill(
                        tr!("Could not load ICC profile: {reason}"),
                        &[("reason", reason)],
                    ));
                }
            }
        }
        self.request_redraw();
    }

    fn pick_print_soft_proof_icc(&mut self) {
        let mut fd = rfd::FileDialog::new()
            .add_filter(self.language.text(tr!("ICC Profiles")), &["icc", "icm"]);
        if let Some(renderer) = &self.renderer {
            fd = fd.set_parent(renderer.window().as_ref());
        }
        let Some(path) = fd.pick_file() else {
            return;
        };
        match crate::color::SoftProofProfile::load_from_path(&path) {
            Ok(profile) => {
                let previous = self.print_dialog.as_mut().map(|dialog| {
                    let prev = (
                        dialog.soft_proof_profile.clone(),
                        dialog.soft_proof_grayscale,
                    );
                    dialog.soft_proof_profile = Some(profile);
                    dialog.soft_proof_grayscale = false;
                    prev
                });
                if let Err(reason) = self.try_refresh_print_slot_textures() {
                    if let (Some(dialog), Some((prev_profile, prev_gray))) =
                        (self.print_dialog.as_mut(), previous)
                    {
                        dialog.soft_proof_profile = prev_profile;
                        dialog.soft_proof_grayscale = prev_gray;
                        dialog.sync_soft_proof_out_of_gamut();
                    }
                    self.show_toast(self.language.fill(
                        tr!("Could not load ICC profile: {reason}"),
                        &[("reason", reason)],
                    ));
                }
            }
            Err(reason) => {
                self.show_toast(self.language.fill(
                    tr!("Could not load ICC profile: {reason}"),
                    &[("reason", reason)],
                ));
            }
        }
    }

    fn add_next_folder_print_slot(&mut self) {
        if self.print_slot_job.is_some() {
            return;
        }
        let Some(dialog) = self.print_dialog.as_mut() else {
            return;
        };
        if dialog.slots.len() >= crate::print_layout::MAX_MULTI_PHOTO_TILES {
            return;
        }
        let dialog_id = dialog.dialog_id;
        let Some(playlist) = self.playlist.as_ref() else {
            return;
        };
        let Some(path) = next_printable_folder_path(playlist, &mut dialog.next_folder_offset)
        else {
            self.show_status_toast(
                self.language
                    .localize(tr!("Only one printable photo is available in this folder.")),
            );
            return;
        };
        let name = prefetch::privacy_safe_file_name(&path);
        let cache_is_full_res = self
            .prefetch_meta
            .get(&path)
            .is_none_or(|(_, reduced)| reduced.is_none());
        if cache_is_full_res && let Some(cached) = self.prefetch.get_shared(&path) {
            self.install_print_slot(Some(dialog_id), name, cached);
            return;
        }
        let provenance = playlist.scan_provenance(&path);
        let slot_generation = Arc::clone(&self.print_slot_generation);
        let expected_gen = slot_generation.load(Ordering::Acquire);
        let event_proxy = self.event_proxy.clone();
        let (completion, job) = OneShotJob::new(
            PrintSlotJobContext {
                path: path.clone(),
                dialog_id,
            },
            move || {
                let _ = event_proxy.send_event(UserEvent::Wake);
            },
        );
        let spawn = std::thread::Builder::new()
            .name("viewr-print-slot".into())
            .spawn(move || {
                let res = match provenance {
                    Some(prov) => DecodedImage::load_scanned_if_current(
                        &path,
                        prov,
                        &slot_generation,
                        expected_gen,
                    ),
                    None => DecodedImage::load_if_current(&path, &slot_generation, expected_gen),
                };
                let mapped = match res {
                    Ok(Some(loaded)) => Ok(loaded),
                    Ok(None) => Err(String::from("cancelled")),
                    Err(error) => Err(error.to_string()),
                };
                let _ = completion.complete(mapped);
            });
        if spawn.is_ok() {
            self.print_slot_job = Some(job);
        }
    }

    fn poll_print_slot_result(&mut self) {
        let Some(job) = self.print_slot_job.as_ref() else {
            return;
        };
        let polled = job.poll();
        if matches!(polled, JobPoll::Pending) {
            return;
        }
        let context = self
            .print_slot_job
            .take()
            .expect("print slot job exists")
            .into_context();
        if self
            .print_dialog
            .as_ref()
            .is_none_or(|dialog| dialog.dialog_id != context.dialog_id)
        {
            return;
        }
        match polled {
            JobPoll::Ready(Ok(loaded)) => {
                let name = prefetch::privacy_safe_file_name(&context.path);
                self.install_print_slot(Some(context.dialog_id), name, loaded.image);
            }
            JobPoll::Ready(Err(error)) if error != "cancelled" => {
                self.show_status_toast(self.language.fill(
                    tr!("Could not add folder photo: {error}"),
                    &[("error", &error)],
                ));
            }
            JobPoll::Disconnected => {
                self.show_status_toast(self.language.fill(
                    tr!("Could not add folder photo: {error}"),
                    &[("error", "worker stopped unexpectedly")],
                ));
            }
            JobPoll::Ready(Err(_)) | JobPoll::Pending => {}
        }
    }

    fn handle_print_ui_action(&mut self, action: crate::ui::UiAction) {
        match action {
            crate::ui::UiAction::ClosePrint => {
                self.close_print_dialog();
            }
            crate::ui::UiAction::PrintAddNextFolderSlot => {
                self.add_next_folder_print_slot();
                return;
            }
            crate::ui::UiAction::PrintSubmit => {
                self.submit_native_print();
                self.request_redraw();
                return;
            }
            crate::ui::UiAction::PrintExportPdf => {
                self.export_print_pdf();
                self.request_redraw();
                return;
            }
            crate::ui::UiAction::PrintSoftProofOff => {
                if let Some(dialog) = self.print_dialog.as_mut() {
                    dialog.soft_proof_profile = None;
                    dialog.soft_proof_grayscale = false;
                    dialog.soft_proof_out_of_gamut_percent = None;
                }
                self.refresh_print_slot_textures();
            }
            crate::ui::UiAction::PrintSoftProofGrayscale => {
                let previous = self.print_dialog.as_mut().map(|dialog| {
                    let prev = (
                        dialog.soft_proof_profile.clone(),
                        dialog.soft_proof_grayscale,
                    );
                    dialog.soft_proof_profile =
                        Some(crate::color::SoftProofProfile::grayscale_gamma_2_2());
                    dialog.soft_proof_grayscale = true;
                    prev
                });
                if let Err(reason) = self.try_refresh_print_slot_textures() {
                    if let (Some(dialog), Some((prev_profile, prev_gray))) =
                        (self.print_dialog.as_mut(), previous)
                    {
                        dialog.soft_proof_profile = prev_profile;
                        dialog.soft_proof_grayscale = prev_gray;
                        dialog.sync_soft_proof_out_of_gamut();
                    }
                    self.show_toast(self.language.fill(
                        tr!("Could not load ICC profile: {reason}"),
                        &[("reason", reason)],
                    ));
                }
            }
            crate::ui::UiAction::PrintSoftProofLoadIcc => {
                self.pick_print_soft_proof_icc();
            }
            crate::ui::UiAction::PrintSoftProofSetIntent(intent) => {
                let previous = self.print_dialog.as_mut().map(|dialog| {
                    let prev = dialog.soft_proof_intent;
                    dialog.soft_proof_intent = intent;
                    prev
                });
                if let Err(reason) = self.try_refresh_print_slot_textures() {
                    if let (Some(dialog), Some(prev_intent)) =
                        (self.print_dialog.as_mut(), previous)
                    {
                        dialog.soft_proof_intent = prev_intent;
                        dialog.sync_soft_proof_out_of_gamut();
                    }
                    self.show_toast(self.language.fill(
                        tr!("Could not load ICC profile: {reason}"),
                        &[("reason", reason)],
                    ));
                }
            }
            crate::ui::UiAction::PrintSoftProofSetGamutWarning(enabled) => {
                if let Some(dialog) = self.print_dialog.as_mut() {
                    dialog.soft_proof_gamut_warning = enabled;
                }
                self.refresh_print_slot_textures();
            }
            other => {
                if let Some(dialog) = self.print_dialog.as_mut() {
                    apply_print_dialog_mutation(dialog, other);
                }
            }
        }
        self.request_redraw();
    }

    fn export_print_pdf(&mut self) {
        if self.print_export_job.is_some() {
            return;
        }
        let Some(dialog) = self.print_dialog.as_ref() else {
            return;
        };
        let (plan_result, numeric_invalid) = dialog.compute_plan();
        let Ok(plan) = plan_result else {
            return;
        };
        if numeric_invalid {
            return;
        }
        let source_path = dialog.source_path.clone();
        let slots: Vec<Arc<DecodedImage>> = dialog
            .slots
            .iter()
            .map(|slot| Arc::clone(&slot.image))
            .collect();
        let mut fd = rfd::FileDialog::new()
            .set_file_name("viewr-print.pdf")
            .add_filter("PDF", &["pdf"]);
        if let Some(parent) = source_path
            .as_deref()
            .and_then(Path::parent)
            .filter(|dir| !dir.as_os_str().is_empty())
        {
            fd = fd.set_directory(parent);
        }
        if let Some(renderer) = &self.renderer {
            fd = fd.set_parent(renderer.window().as_ref());
        }
        let Some(dest) = fd.save_file() else {
            return;
        };
        let event_proxy = self.event_proxy.clone();
        let (completion, job) = OneShotJob::new((), move || {
            let _ = event_proxy.send_event(UserEvent::Wake);
        });
        let spawn = std::thread::Builder::new()
            .name("viewr-print-pdf".into())
            .spawn(move || {
                let result = crate::print_pdf::write_print_pdf_from_slots(
                    &dest,
                    source_path.as_deref(),
                    &plan,
                    &slots,
                )
                .map_err(|error| error.to_string());
                let _ = completion.complete(result);
            });
        match spawn {
            Ok(_) => {
                self.print_export_job = Some(job);
                self.show_toast(self.language.localize(tr!("Exporting PDF...")));
            }
            Err(error) => {
                if let Some(dialog) = self.print_dialog.as_mut() {
                    dialog.notice = Some(crate::ui::PrintNotice::Error(error.to_string()));
                }
            }
        }
    }

    fn poll_print_export_result(&mut self, event_loop: &ActiveEventLoop) {
        let Some(job) = self.print_export_job.as_ref() else {
            return;
        };
        let polled = job.poll();
        if matches!(polled, JobPoll::Pending) {
            return;
        }
        self.print_export_job
            .take()
            .expect("print export job exists");
        let close_requested = std::mem::take(&mut self.close_after_print_export);
        match polled {
            JobPoll::Ready(Ok(())) => {
                self.print_dialog = None;
                self.show_status_toast(self.language.localize(tr!("Exported exact-point PDF.")));
                if close_requested
                    && self.rating_write_worker.is_none()
                    && self.curation_worker.is_none()
                    && self.save_job.is_none()
                {
                    event_loop.exit();
                }
            }
            JobPoll::Ready(Err(error)) => {
                if let Some(dialog) = self.print_dialog.as_mut() {
                    dialog.notice = Some(crate::ui::PrintNotice::Error(error.clone()));
                }
                self.show_status_toast(
                    self.language
                        .fill(tr!("PDF export failed: {error}"), &[("error", &error)]),
                );
            }
            JobPoll::Disconnected => {
                let err = "PDF export worker stopped unexpectedly".to_owned();
                if let Some(dialog) = self.print_dialog.as_mut() {
                    dialog.notice = Some(crate::ui::PrintNotice::Error(err.clone()));
                }
                self.show_status_toast(
                    self.language
                        .fill(tr!("PDF export failed: {error}"), &[("error", &err)]),
                );
            }
            JobPoll::Pending => unreachable!(),
        }
        self.request_redraw();
    }

    fn poll_background_jobs(&mut self, event_loop: &ActiveEventLoop) {
        self.finish_open_with_check();
        #[cfg(target_os = "linux")]
        self.finish_open_with_dialog();
        self.poll_coherence_watch();
        self.poll_system_accessibility();
        self.poll_rating_write(event_loop);
        self.poll_rating_discovery();
        self.poll_curation_result(event_loop);
        self.poll_thumbnails();
        self.poll_prefetch();
        self.poll_compare_jobs();
        self.poll_heal_result();
        self.poll_crop_result();
        self.poll_resize_result();
        self.poll_preview_result();
        self.poll_auxiliary_load();
        self.poll_save_result(event_loop);
        self.poll_print_export_result(event_loop);
        self.poll_print_slot_result();
        self.poll_copy_result();
        self.poll_foreground_image_load();
    }

    fn submit_native_print(&mut self) {
        #[cfg(not(target_os = "windows"))]
        {
            if let Some(dialog) = self.print_dialog.as_mut() {
                dialog.notice = Some(crate::ui::PrintNotice::PlatformNativeUnavailable);
            }
        }
        #[cfg(target_os = "windows")]
        {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let parent = self
                .renderer
                .as_ref()
                .and_then(|renderer| renderer.window().window_handle().ok())
                .and_then(|handle| match handle.as_raw() {
                    RawWindowHandle::Win32(handle) => {
                        Some(handle.hwnd.get() as windows_sys::Win32::Foundation::HWND)
                    }
                    _ => None,
                })
                .unwrap_or(std::ptr::null_mut());
            let Some(dialog) = self.print_dialog.as_mut() else {
                return;
            };
            let (plan_result, numeric_invalid) = dialog.compute_plan();
            let Ok(plan) = plan_result else {
                return;
            };
            if numeric_invalid {
                return;
            }
            let slots: Vec<Arc<DecodedImage>> = dialog
                .slots
                .iter()
                .map(|slot| Arc::clone(&slot.image))
                .collect();
            let stock = dialog.stock;
            let orientation = dialog.orientation;
            let saved_devmode = dialog.printer_devmode_bytes.clone();
            let saved_devnames = dialog.printer_devnames_bytes.clone();
            let patch_saved_devmode = dialog.printer_devmode_plan_dirty;
            let outcome = windows_print::run_windows_print_dialog_and_submit(
                parent,
                &plan,
                &slots,
                windows_print::Win32PrintSeed {
                    stock,
                    orientation,
                    devmode: saved_devmode.as_deref(),
                    devnames: saved_devnames.as_deref(),
                    patch_saved_devmode,
                },
                |snapshot| {
                    let mut preview_copy = PrintDialogState {
                        dialog_id: dialog.dialog_id,
                        source_path: None,
                        multi_photo: dialog.multi_photo,
                        stock: dialog.stock,
                        custom_width_text: dialog.custom_width_text.clone(),
                        custom_height_text: dialog.custom_height_text.clone(),
                        orientation: snapshot.orientation,
                        sizing: dialog.sizing,
                        unit: dialog.unit,
                        width_text: dialog.width_text.clone(),
                        height_text: dialog.height_text.clone(),
                        lock_aspect: dialog.lock_aspect,
                        gap_text: dialog.gap_text.clone(),
                        trim_marks: dialog.trim_marks,
                        slots: slots
                            .iter()
                            .enumerate()
                            .map(|(idx, img)| PrintSlotData {
                                name: String::new(),
                                image: Arc::clone(img),
                                offset_x: dialog.slots.get(idx).map_or(0.0, |s| s.offset_x),
                                offset_y: dialog.slots.get(idx).map_or(0.0, |s| s.offset_y),
                                texture: None,
                                out_of_gamut_percent: None,
                            })
                            .collect(),
                        selected_slot: dialog.selected_slot,
                        next_folder_offset: 0,
                        printer_page_size_pt: Some(snapshot.page_size_pt),
                        printer_printable_rect_pt: Some(snapshot.printable_rect_pt),
                        printer_devmode_bytes: None,
                        printer_devnames_bytes: None,
                        printer_devmode_plan_dirty: false,
                        notice: None,
                        soft_proof_profile: None,
                        soft_proof_grayscale: false,
                        soft_proof_intent: crate::color::SoftProofIntent::default(),
                        soft_proof_gamut_warning: false,
                        soft_proof_out_of_gamut_percent: None,
                    };
                    let _ = &mut preview_copy;
                    preview_copy.compute_plan().0
                },
            );
            self.apply_win32_print_outcome(outcome);
        }
    }

    #[cfg(target_os = "windows")]
    fn apply_win32_print_outcome(&mut self, outcome: windows_print::Win32PrintOutcome) {
        match outcome {
            windows_print::Win32PrintOutcome::Submitted => {
                self.close_print_dialog();
                self.show_status_toast(
                    self.language
                        .localize(tr!("Print job sent to system spooler.")),
                );
            }
            windows_print::Win32PrintOutcome::Cancelled => {
                self.show_status_toast(
                    self.language
                        .localize(tr!("Printing canceled. No job was sent.")),
                );
            }
            windows_print::Win32PrintOutcome::Applied(snap, handles) => {
                if let Some(dialog) = self.print_dialog.as_mut() {
                    dialog.printer_page_size_pt = Some(snap.page_size_pt);
                    dialog.printer_printable_rect_pt = Some(snap.printable_rect_pt);
                    dialog.orientation = snap.orientation;
                    dialog.printer_devmode_bytes = handles.devmode;
                    dialog.printer_devnames_bytes = handles.devnames;
                    dialog.printer_devmode_plan_dirty = false;
                    dialog.notice = Some(crate::ui::PrintNotice::Applied);
                }
            }
            windows_print::Win32PrintOutcome::NeedsReconfirmation(snap, handles) => {
                if let Some(dialog) = self.print_dialog.as_mut() {
                    dialog.printer_page_size_pt = Some(snap.page_size_pt);
                    dialog.printer_printable_rect_pt = Some(snap.printable_rect_pt);
                    dialog.orientation = snap.orientation;
                    dialog.printer_devmode_bytes = handles.devmode;
                    dialog.printer_devnames_bytes = handles.devnames;
                    dialog.printer_devmode_plan_dirty = false;
                    dialog.notice = Some(crate::ui::PrintNotice::NeedsReconfirmation {
                        width_pt: snap.page_size_pt.width_pt,
                        height_pt: snap.page_size_pt.height_pt,
                    });
                }
            }
            windows_print::Win32PrintOutcome::BlockedMarginsClip(snap, err, handles) => {
                if let Some(dialog) = self.print_dialog.as_mut() {
                    dialog.printer_page_size_pt = Some(snap.page_size_pt);
                    dialog.printer_printable_rect_pt = Some(snap.printable_rect_pt);
                    dialog.orientation = snap.orientation;
                    dialog.printer_devmode_bytes = handles.devmode;
                    dialog.printer_devnames_bytes = handles.devnames;
                    dialog.printer_devmode_plan_dirty = false;
                    let (req_width_pt, req_height_pt, max_width_pt, max_height_pt) = match err {
                        crate::print_layout::PrintValidationError::ExceedsPrintableArea {
                            needed_width_pt,
                            needed_height_pt,
                            available_width_pt,
                            available_height_pt,
                        } => (
                            needed_width_pt,
                            needed_height_pt,
                            available_width_pt,
                            available_height_pt,
                        ),
                        _ => (
                            snap.page_size_pt.width_pt,
                            snap.page_size_pt.height_pt,
                            snap.printable_rect_pt.width_pt,
                            snap.printable_rect_pt.height_pt,
                        ),
                    };
                    dialog.notice = Some(crate::ui::PrintNotice::BlockedMarginsClip {
                        needed_w_pt: req_width_pt,
                        needed_h_pt: req_height_pt,
                        available_w_pt: max_width_pt,
                        available_h_pt: max_height_pt,
                    });
                }
            }
            windows_print::Win32PrintOutcome::BlockedIncompatibleScaling(scaling, handles) => {
                if let Some(dialog) = self.print_dialog.as_mut() {
                    dialog.printer_devmode_bytes = handles.devmode;
                    dialog.printer_devnames_bytes = handles.devnames;
                    dialog.printer_devmode_plan_dirty = false;
                    dialog.notice =
                        Some(crate::ui::PrintNotice::BlockedIncompatibleScaling(scaling));
                }
            }
            windows_print::Win32PrintOutcome::Failed(error) => {
                if let Some(dialog) = self.print_dialog.as_mut() {
                    dialog.notice = Some(crate::ui::PrintNotice::Error(error.clone()));
                }
                self.show_status_toast(
                    self.language
                        .fill(tr!("Print failed: {error}"), &[("error", &error)]),
                );
            }
        }
    }

    fn start_save(&mut self, pending: PendingSave) {
        let PendingSave {
            source_path,
            source_image,
            source,
            destination,
            pixel_transform,
            options,
        } = pending;
        let event_proxy = self.event_proxy.clone();
        let (completion, job) = OneShotJob::new((), move || {
            let _ = event_proxy.send_event(UserEvent::Wake);
        });
        let spawn = std::thread::Builder::new()
            .name("viewr-save".into())
            .spawn(move || {
                let result = (|| {
                    let transformed = (!pixel_transform.is_identity())
                        .then(|| pixel_transform.apply(source_image.as_ref()))
                        .transpose()
                        .map_err(|error| error.to_string())?;
                    let export_image = transformed.as_ref().unwrap_or(source_image.as_ref());
                    crate::edit::save_with_accepted_source(
                        export_image,
                        &destination,
                        source_path.as_deref(),
                        source.as_deref(),
                        options,
                    )
                    .map_err(|error| error.to_string())
                })();
                drop(source_image);
                drop(source);
                let _ = completion.complete(result);
            });
        match spawn {
            Ok(_) => {
                self.save_job = Some(job);
                self.show_toast(self.language.localize(tr!("Saving copy in the background")));
            }
            Err(error) => {
                log::error!("failed to start save worker");
                self.show_toast(self.language.fill(
                    tr!("Could not start save: {error}"),
                    &[("error", &error.to_string())],
                ));
            }
        }
    }

    fn poll_save_result(&mut self, event_loop: &ActiveEventLoop) {
        let Some(job) = self.save_job.as_ref() else {
            return;
        };
        let polled = job.poll();
        if matches!(polled, JobPoll::Pending) {
            return;
        }
        self.save_job
            .take()
            .expect("save job exists after polling it")
            .into_context();
        let close_requested = std::mem::take(&mut self.close_after_save);
        let includes_pixel_edits = self.unsaved_crop || self.heal.history.has_applied_edits();
        let terminal = match polled {
            JobPoll::Ready(Ok(metadata)) => {
                self.show_toast(crate::save_state::save_success_message(
                    self.language,
                    metadata,
                    includes_pixel_edits,
                ));
                SaveTerminalState::Succeeded
            }
            JobPoll::Ready(Err(error)) => {
                log::error!("failed to save image");
                self.show_toast(
                    self.language
                        .fill(tr!("Save failed: {error}"), &[("error", &error.clone())]),
                );
                SaveTerminalState::Failed
            }
            JobPoll::Disconnected => {
                log::error!("save job disconnected before publishing a result");
                self.save_recovery_unsettled = true;
                self.show_toast(self.language.localize(crate::ui::SAVE_RECOVERY_STATUS));
                SaveTerminalState::Disconnected
            }
            JobPoll::Pending => unreachable!("pending save result returned early"),
        };
        if matches!(terminal, SaveTerminalState::Succeeded) {
            self.refresh_folder_membership();
        }
        self.record_file_work_result(matches!(terminal, SaveTerminalState::Succeeded));
        match save_close_disposition(close_requested, terminal, self.curation_worker.is_some()) {
            SaveCloseDisposition::StayOpen => {}
            SaveCloseDisposition::Exit => event_loop.exit(),
            SaveCloseDisposition::WaitForCuration => {
                self.close_after_curation = true;
            }
            SaveCloseDisposition::CancelDeferredClose => self.close_after_curation = false,
        }
    }

    fn poll_curation_result(&mut self, event_loop: &ActiveEventLoop) {
        let poll = self
            .curation_worker
            .as_ref()
            .map(|worker| poll_worker(&worker.result_rx));
        let Some(poll) = poll else {
            return;
        };
        if matches!(poll, WorkerPoll::Pending) {
            return;
        }

        let mut worker = self
            .curation_worker
            .take()
            .expect("a completed curation poll retains its worker");
        let kind = worker.context.kind();
        let submitted = worker.context.submitted();
        if let Some(join) = worker.join.take()
            && join.join().is_err()
        {
            self.record_file_work_result(false);
            log::error!(
                "curation worker panicked after terminal channel state: operation={kind:?}, submitted={submitted}"
            );
        }

        match poll {
            WorkerPoll::Ready(completion) => {
                let queued_removal = worker.context.removal_context().cloned();
                let terminal = match (worker.context, completion) {
                    (CurationContext::Trash(context), CurationCompletion::Trash { result }) => {
                        self.curation_recovery.clear(CurationKind::Trash);
                        self.finish_trash_move(&context, result)
                    }
                    (
                        CurationContext::PermanentDelete(context),
                        CurationCompletion::PermanentDelete { result },
                    ) => {
                        self.curation_recovery.clear(CurationKind::PermanentDelete);
                        self.finish_permanent_delete(&context, result)
                    }
                    (
                        CurationContext::Restore(context),
                        CurationCompletion::Restore {
                            outcome,
                            evidence,
                            elapsed,
                        },
                    ) => {
                        self.curation_recovery.clear(CurationKind::Restore);
                        self.finish_trash_restore(context, outcome, evidence, elapsed)
                    }
                    _ => {
                        self.close_after_curation = false;
                        self.close_after_save = false;
                        let abandoned = self.revert_abandoned_trash_queue();
                        if let Some(removal) = queued_removal {
                            self.revert_submitted_removal(&removal);
                            self.refresh_after_uncertain_removal(&removal);
                        }
                        log::error!(
                            "curation worker returned a mismatched completion: operation={kind:?}, submitted={submitted}, abandoned={abandoned}"
                        );
                        let message = curation_recovery_message(self.language, kind);
                        self.curation_recovery.record(kind, abandoned);
                        self.finish_trash_timing(TrashDrain::Unknown);
                        self.show_toast(Localized::from_translated_seam(message));
                        self.record_file_work_result(false);
                        return;
                    }
                };
                log::info!("curation worker reconciled: operation={kind:?}, submitted={submitted}");
                self.request_redraw();
                let Some(terminal) = self.reconcile_pending_trash_after_terminal(kind, terminal)
                else {
                    return;
                };
                self.record_file_work_result(matches!(terminal, CurationTerminalState::Succeeded));
                match curation_close_disposition(
                    std::mem::take(&mut self.close_after_curation),
                    terminal,
                    self.save_job.is_some(),
                ) {
                    CurationCloseDisposition::StayOpen => {}
                    CurationCloseDisposition::Exit => event_loop.exit(),
                    CurationCloseDisposition::WaitForSave => self.close_after_save = true,
                    CurationCloseDisposition::CancelDeferredClose => {
                        self.close_after_save = false;
                    }
                }
            }
            WorkerPoll::Disconnected => {
                self.record_file_work_result(false);
                self.finish_disconnected_curation(&worker.context, submitted);
                self.finish_trash_timing(TrashDrain::Unknown);
            }
            WorkerPoll::Pending => unreachable!("pending workers return before being taken"),
        }
    }

    /// Convert a UV crop rect into one bounded pixel rectangle. Locked ratios
    /// are quantized as whole multiples of their reduced integer components,
    /// so the exported pixel dimensions keep the ratio exactly.
    fn apply_crop_rect(&mut self) {
        if !self.transform.is_cropping || self.transform.crop_rect.is_none() {
            return;
        }
        if let Some(message) = crop_recovery_blocker(
            self.language,
            self.crop_recovery_unsettled,
            self.preview_recovery_unsettled,
        ) {
            self.show_toast(Localized::from_translated_seam(message));
            return;
        }
        if self.block_if_reduced_preview() {
            return;
        }
        if let Some(message) = crop_source_blocker(
            self.language,
            self.session.is_loading(),
            self.session.load_error.is_some(),
        ) {
            self.show_toast(Localized::from_translated_seam(message));
            return;
        }
        let Some(source_path) = self.current_loaded_path().map(Path::to_owned) else {
            return;
        };
        if self
            .block_action_with_mode_allowance(BlockedAction::ApplyCrop, ActiveModeAllowance::Crop)
        {
            return;
        }
        let Some(rect) = self.transform.crop_rect else {
            return;
        };
        let Some(image) = self.current_image.as_ref().map(Arc::clone) else {
            return;
        };
        let ratio = crop_ratio_for_source(self.transform.crop_ratio, self.transform.rotation_steps);
        let straighten = self.effective_straighten_degrees();
        let rect = crate::crop::constrain_crop_rect_for_straighten(
            rect,
            (image.width, image.height),
            straighten,
            ratio,
        );
        let Some(pixel_rect) = crate::crop::crop_pixel_rect_for_straighten(
            rect,
            image.width,
            image.height,
            ratio,
            straighten,
        ) else {
            self.show_toast(
                self.language
                    .localize(tr!("The selected ratio is too large for this image")),
            );
            return;
        };

        self.spawn_crop_worker(source_path, image, pixel_rect, straighten);
    }

    fn spawn_crop_worker(
        &mut self,
        source_path: PathBuf,
        image: Arc<DecodedImage>,
        pixel_rect: crate::edit::Rect,
        straighten: f32,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let recovery = self.capture_crop_recovery(source_path, Arc::clone(&image));
        let notify_proxy = self.event_proxy.clone();
        let (completion, job) = OneShotJob::new(CropJobContext { recovery, cancel }, move || {
            let _ = notify_proxy.send_event(UserEvent::Wake);
        });
        let spawn = std::thread::Builder::new()
            .name("viewr-crop".into())
            .spawn(move || {
                let result = match crate::edit::straighten_and_crop_cancellable(
                    image.as_ref(),
                    pixel_rect,
                    straighten,
                    &worker_cancel,
                ) {
                    Ok(Some(cropped)) => CropJobResult::Completed(cropped),
                    Ok(None) => {
                        log::debug!("crop worker stopped after cancellation");
                        CropJobResult::Cancelled
                    }
                    Err(error) => CropJobResult::Failed(error.to_string()),
                };
                if !completion.complete(result) {
                    log::debug!("discarded crop result after owner cancellation");
                }
            });
        if let Err(error) = spawn {
            log::error!("crop worker spawn failed: {error}");
            let context = job.into_context();
            self.animation = context.recovery.animation;
            self.pages = context.recovery.pages;
            self.auxiliary_job = context.recovery.auxiliary_job;
            self.show_toast(self.language.localize(tr!(
                "Could not start crop. Selection kept; press Enter to try again."
            )));
            return;
        }

        self.transform.zoom = 1.0;
        self.transform.offset_x = 0.0;
        self.transform.offset_y = 0.0;
        self.transform.is_panning = false;
        self.transform.last_cursor = None;
        self.transform.crop_rect = None;
        self.transform.crop_straighten_degrees = 0.0;
        self.transform.is_cropping = false;
        self.transform.crop_start = None;
        self.crop_job = Some(job);
        self.show_toast(
            self.language
                .localize(tr!("Applying crop in the background")),
        );
        self.request_redraw();
    }

    fn poll_crop_result(&mut self) {
        let Some(job) = self.crop_job.as_ref() else {
            return;
        };
        let polled = job.poll();
        if matches!(&polled, JobPoll::Pending) {
            return;
        }
        let context = self
            .crop_job
            .take()
            .expect("crop job exists after polling it")
            .into_context();
        let recovery = context.recovery;
        let cropped = match polled {
            JobPoll::Ready(CropJobResult::Completed(cropped)) => cropped,
            JobPoll::Ready(CropJobResult::Failed(error)) => {
                log::error!("crop computation failed: {error}");
                let restored = self.restore_failed_crop(recovery);
                self.show_toast(Localized::from_translated_seam(crop_failure_message(
                    self.language,
                    restored,
                )));
                return;
            }
            JobPoll::Ready(CropJobResult::Cancelled) => {
                log::debug!("crop computation reached the event loop after cancellation");
                self.restore_failed_crop(recovery);
                return;
            }
            JobPoll::Disconnected => {
                log::error!("crop job disconnected before publishing a result");
                let restored = self.restore_failed_crop(recovery);
                self.crop_recovery_unsettled = true;
                self.show_toast(Localized::from_translated_seam(crop_disconnect_message(
                    self.language,
                    restored,
                )));
                return;
            }
            JobPoll::Pending => unreachable!("pending crop result returned early"),
        };

        if !self.crop_recovery_is_current(&recovery) {
            log::debug!("discarded stale crop computation result");
            return;
        }
        let source_path = recovery.source_path.clone();
        self.present_cropped_image(&source_path, Arc::new(cropped), recovery);
        self.request_redraw();
    }

    fn cycle_composition_guide(&mut self) {
        if self.current_image.is_none() || self.compare.is_active() || self.mosaic.is_active() {
            return;
        }
        if self.transform.is_cropping {
            self.crop_guide = self.crop_guide.next();
        } else {
            self.view_guide = self.view_guide.next();
        }
        self.request_redraw();
    }

    fn flip_composition_guide(&mut self) {
        let active = if self.transform.is_cropping {
            self.crop_guide
        } else {
            self.view_guide
        };
        if active.supports_orientation() {
            self.guide_orientation = self.guide_orientation.next();
            self.request_redraw();
        }
    }

    fn toggle_clipping_zebras(&mut self) {
        if self.current_image.is_none() || self.mosaic.is_active() {
            return;
        }
        if !self.inspect.clipping_zebras && self.block_if_reduced_preview() {
            return;
        }
        let enabled = self.inspect.toggle_clipping_zebras();
        let message = if enabled {
            tr!("Exposure clipping overlay on")
        } else {
            tr!("Exposure clipping overlay off")
        };
        self.show_toast(self.language.localize(message));
        self.request_redraw();
    }

    fn toggle_focus_peaking(&mut self) {
        if self.current_image.is_none() || self.mosaic.is_active() {
            return;
        }
        if !self.inspect.focus_peaking && self.block_if_reduced_preview() {
            return;
        }
        let enabled = self.inspect.toggle_focus_peaking();
        let message = if enabled {
            tr!("Focus peaking on")
        } else {
            tr!("Focus peaking off")
        };
        self.show_toast(self.language.localize(message));
        self.request_redraw();
    }

    fn start_loupe(&mut self) {
        if self.loupe.is_active()
            || self.compare.is_active()
            || self.mosaic.is_active()
            || self.transform.is_cropping
            || self.heal.active
        {
            return;
        }
        if self.block_if_reduced_preview() {
            return;
        }
        let Some(renderer) = self.renderer.as_ref() else {
            return;
        };
        let Some(image_size) = renderer.image_size() else {
            return;
        };
        let win_size = renderer.window_size();
        let insets = self.viewport_insets();
        let min_visible = 32.0 * renderer.ui_scale_factor() as f32;
        let anchor = crate::view::safe_viewport_rect((win_size.width, win_size.height), insets)
            .map_or(self.cursor_pos, |vp| {
                let (cx, cy) = self.cursor_pos;
                let inside = cx >= f64::from(vp.x)
                    && cx <= f64::from(vp.x.saturating_add(vp.width))
                    && cy >= f64::from(vp.y)
                    && cy <= f64::from(vp.y.saturating_add(vp.height));
                if inside {
                    (cx, cy)
                } else {
                    (
                        f64::from(vp.x) + f64::from(vp.width) * 0.5,
                        f64::from(vp.y) + f64::from(vp.height) * 0.5,
                    )
                }
            });
        let saved = crate::inspect::SavedViewTransform {
            zoom: self.transform.zoom,
            offset_x: self.transform.offset_x,
            offset_y: self.transform.offset_y,
        };
        let Some(target) = crate::inspect::compute_loupe_transform(
            saved,
            (win_size.width, win_size.height),
            image_size,
            self.transform.rotation_steps.rem_euclid(2) != 0,
            insets,
            crate::view::FitLimit::for_view(self.is_fullscreen, self.cap_fit_at_actual_size),
            anchor,
            min_visible,
        ) else {
            return;
        };
        if self.loupe.begin(saved) {
            self.transform.zoom = target.zoom;
            self.transform.offset_x = target.offset_x;
            self.transform.offset_y = target.offset_y;
            self.request_redraw();
        }
    }

    fn release_loupe(&mut self) {
        if let Some(saved) = self.loupe.end() {
            self.transform.zoom = saved.zoom;
            self.transform.offset_x = saved.offset_x;
            self.transform.offset_y = saved.offset_y;
            self.constrain_pan();
            self.request_redraw();
        }
    }

    fn open_resize_dialog(&mut self) {
        if self.block_action_while_busy(BlockedAction::ResizeImage) {
            return;
        }
        if self.block_if_reduced_preview() {
            return;
        }
        if self.session.is_loading() || self.session.load_error.is_some() {
            return;
        }
        let Some(image) = self.current_image.as_ref() else {
            return;
        };
        let transform = crate::edit::PixelTransform::new(
            self.transform.rotation_steps,
            self.transform.flip_h,
            self.transform.flip_v,
        );
        let size = transform.output_size((image.width, image.height));
        self.context_menu_pos = None;
        let dialog_id = self.allocate_dialog_id();
        self.resize_dialog = Some(ResizeDialogState::new(dialog_id, size));
        self.request_redraw();
    }

    fn handle_resize_ui_action(&mut self, action: crate::ui::UiAction) {
        match action {
            crate::ui::UiAction::CloseResize => {
                self.close_resize_dialog();
                self.request_redraw();
            }
            crate::ui::UiAction::ApplyResize => self.start_resize_job(),
            other => {
                if let Some(dialog) = self.resize_dialog.as_mut() {
                    mutate_resize_dialog(dialog, other);
                }
                self.request_redraw();
            }
        }
    }

    fn start_resize_job(&mut self) {
        if self.resize_job.is_some() {
            return;
        }
        let Some(dialog) = self.resize_dialog.as_ref() else {
            return;
        };
        let Ok((target_width, target_height)) = dialog.parsed_target(self.language) else {
            return;
        };
        let dialog_id = dialog.dialog_id;
        let cancel = Arc::clone(&dialog.cancel);
        let filter = dialog.filter;
        let Some(path) = self.current_loaded_path().map(Path::to_owned) else {
            return;
        };
        let Some(image) = self.current_image.as_ref().map(Arc::clone) else {
            return;
        };
        let generation = self.session.generation.load(Ordering::Acquire);
        let transform = crate::edit::PixelTransform::new(
            self.transform.rotation_steps,
            self.transform.flip_h,
            self.transform.flip_v,
        );
        let event_proxy = self.event_proxy.clone();
        let (completion, job) = OneShotJob::new(
            ResizeJobContext {
                path,
                generation,
                dialog_id,
            },
            move || {
                let _ = event_proxy.send_event(UserEvent::Wake);
            },
        );
        let spawn = std::thread::Builder::new()
            .name("viewr-resize".into())
            .spawn(move || {
                if cancel.load(Ordering::Acquire) {
                    let _ = completion.complete(Err(String::from("cancelled")));
                    return;
                }
                let prepared = if transform.is_identity() {
                    Ok(None)
                } else {
                    transform.apply(image.as_ref()).map(Some)
                };
                if cancel.load(Ordering::Acquire) {
                    let _ = completion.complete(Err(String::from("cancelled")));
                    return;
                }
                let result = match prepared {
                    Ok(Some(transformed)) => crate::edit::resize_image_while(
                        &transformed,
                        target_width,
                        target_height,
                        filter,
                        || cancel.load(Ordering::Acquire),
                    )
                    .and_then(|opt| {
                        opt.ok_or_else(|| crate::error::Error::Encode(String::from("cancelled")))
                    }),
                    Ok(None) => crate::edit::resize_image_while(
                        image.as_ref(),
                        target_width,
                        target_height,
                        filter,
                        || cancel.load(Ordering::Acquire),
                    )
                    .and_then(|opt| {
                        opt.ok_or_else(|| crate::error::Error::Encode(String::from("cancelled")))
                    }),
                    Err(error) => Err(error),
                }
                .map_err(|error| match error {
                    crate::error::Error::Encode(msg) if msg == "cancelled" => msg,
                    other => other.to_string(),
                });
                let _ = completion.complete(result);
            });
        match spawn {
            Ok(_) => self.resize_job = Some(job),
            Err(error) => {
                self.show_toast(self.language.fill(
                    tr!("Resize failed: {error}"),
                    &[("error", &error.to_string())],
                ));
            }
        }
        self.request_redraw();
    }

    fn poll_resize_result(&mut self) {
        let Some(job) = self.resize_job.as_ref() else {
            return;
        };
        let polled = job.poll();
        if matches!(&polled, JobPoll::Pending) {
            return;
        }
        let context = self
            .resize_job
            .take()
            .expect("resize job exists")
            .into_context();
        let current_gen = self.session.generation.load(Ordering::Acquire);
        if context.generation != current_gen
            || self.current_loaded_path() != Some(context.path.as_path())
            || self
                .resize_dialog
                .as_ref()
                .is_none_or(|dialog| dialog.dialog_id != context.dialog_id)
        {
            return;
        }
        match polled {
            JobPoll::Ready(Ok(resized)) => {
                self.resize_dialog = None;
                let source = self.current_source.clone();
                self.present_image_with_options(
                    &context.path,
                    Arc::new(resized),
                    source,
                    PresentationKind::Resized,
                    None,
                    None,
                    None,
                );
            }
            JobPoll::Ready(Err(error)) if error != "cancelled" => {
                self.show_toast(
                    self.language
                        .fill(tr!("Resize failed: {error}"), &[("error", &error)]),
                );
            }
            JobPoll::Disconnected => {
                self.show_toast(self.language.fill(
                    tr!("Resize failed: {error}"),
                    &[("error", "resize worker stopped unexpectedly")],
                ));
            }
            JobPoll::Ready(Err(_)) | JobPoll::Pending => {}
        }
        self.request_redraw();
    }

    fn performance_probe_has_presented_current(&self) -> bool {
        let Some(probe) = self.performance_probe.as_ref() else {
            return false;
        };
        let Some(current_path) = self.current_loaded_path() else {
            return false;
        };
        !(probe.last_presented_path.as_deref() != Some(current_path)
            || probe.navigation_target.is_some()
            || self.session.receiver.is_some()
            || self.preview_job.is_some()
            || self.auxiliary_job.is_some()
            || self.crop_job.is_some()
            || self.folder_scan_job.is_some())
    }

    fn performance_probe_is_settled(&self) -> bool {
        if !self.performance_probe_has_presented_current()
            || !self.prefetch_schedule.is_idle()
            || !self.thumbnail_schedule.is_idle()
            || self.auxiliary_job.is_some()
            || !performance_ui_is_settled(self.egui_repaint_at)
        {
            return false;
        }
        // The filmstrip is the final asynchronous presentation surface. The
        // idle observation begins only after its visible textures are ready and
        // egui has no delayed hover or activation repaint outstanding.
        self.visible_filmstrip_paths().iter().all(|path| {
            self.thumb_textures.contains_key(path)
                || self.thumbnail_schedule.has_terminal_failure(path)
        })
    }

    fn fail_performance_probe(&mut self, event_loop: &ActiveEventLoop, message: String) {
        if let Some(probe) = self.performance_probe.as_mut() {
            probe.outcome = Some(Err(message));
        }
        event_loop.exit();
    }

    fn performance_probe_adapter(
        &mut self,
        event_loop: &ActiveEventLoop,
    ) -> Option<crate::performance::GpuAdapterReport> {
        if let Some(renderer) = self.renderer.as_ref() {
            return Some(renderer.performance_adapter().clone());
        }
        self.fail_performance_probe(event_loop, "probe never initialized a GPU adapter".into());
        None
    }

    fn complete_performance_probe(&mut self, event_loop: &ActiveEventLoop, playlist_len: usize) {
        let Some(adapter) = self.performance_probe_adapter(event_loop) else {
            return;
        };
        let probe = self.performance_probe.as_ref().unwrap();
        let stages = probe
            .rating_scan_stages
            .expect("probe measured rating stages");
        let Some(window_ready) = probe.window_ready else {
            self.fail_performance_probe(event_loop, "probe never observed a visible window".into());
            return;
        };
        let Some(first_pixel) = probe.first_pixel else {
            self.fail_performance_probe(event_loop, "probe never presented an image frame".into());
            return;
        };
        let (idle_window_focused, idle_pointer_inside) = idle_window_state(self.renderer.as_ref());
        let report = crate::performance::PerformanceReport {
            adapter_backend: adapter.backend,
            adapter_name: adapter.name,
            adapter_device_type: adapter.device_type,
            adapter_driver: adapter.driver,
            window_ready_us: crate::performance::duration_us(window_ready),
            first_pixel_us: crate::performance::duration_us(first_pixel),
            max_navigation_us: crate::performance::duration_us(probe.max_navigation),
            rating_scan_prepare_us: crate::performance::duration_us(probe.rating_scan_prepare),
            rating_scan_worker_us: crate::performance::duration_us(
                probe
                    .rating_scan_worker
                    .expect("probe completed rating scan"),
            ),
            rating_scan_apply_us: crate::performance::duration_us(
                probe.rating_scan_apply.expect("probe applied rating scan"),
            ),
            rating_scan_total_us: crate::performance::duration_us(
                probe.rating_scan_total.expect("probe timed rating scan"),
            ),
            rating_scan_paths: stages.paths,
            rating_scan_open_work_us: crate::performance::duration_us(stages.open),
            rating_scan_first_snapshot_work_us: crate::performance::duration_us(
                stages.first_snapshot,
            ),
            rating_scan_second_snapshot_work_us: crate::performance::duration_us(
                stages.second_snapshot,
            ),
            rating_scan_verify_work_us: crate::performance::duration_us(stages.verify),
            idle_redraws: probe.idle_redraws,
            idle_non_redraw_events: probe.idle_non_redraw_events,
            idle_event_repaint_requests: probe.idle_event_repaint_requests,
            idle_scheduled_egui_repaints: probe.idle_scheduled_egui_repaints,
            idle_window_focused,
            idle_pointer_inside,
            peak_resident_bytes: probe.peak_resident_bytes,
            playlist_entries: playlist_len,
            decoded_cache_entries: self.prefetch.len(),
            decoded_cache_bytes: u64::try_from(self.prefetch.bytes()).unwrap_or(u64::MAX),
            thumbnail_texture_entries: self.thumb_textures.len(),
        };
        let outcome = validate_performance_report(report);
        self.performance_probe.as_mut().unwrap().outcome = Some(outcome);
        event_loop.exit();
    }

    fn performance_probe_timeout_message(&self) -> String {
        let visible = self.visible_filmstrip_paths();
        let ready_thumbnails = visible
            .iter()
            .filter(|path| self.thumb_textures.contains_key(*path))
            .count();
        let remaining_navigation = self
            .performance_probe
            .as_ref()
            .and_then(|probe| probe.navigation_targets.as_ref())
            .map_or(0, VecDeque::len);
        let presented_current = self.current_loaded_path().is_some_and(|path| {
            self.performance_probe
                .as_ref()
                .and_then(|probe| probe.last_presented_path.as_deref())
                == Some(path)
        });
        format!(
            concat!(
                "probe exceeded its {} second deadline ",
                "(scan={}, image={}, auxiliary={}, navigation={}, remaining_navigation={}, ",
                "presented_current={}, idle_started={}, idle_remaining_ms={}, ",
                "idle_overdue_ms={}, idle_resets={}, ",
                "rating_scan={}, rating_scan_elapsed_ms={}, rating_scan_prepared_ms={}, ",
                "rating_scan_worker_ms={}, rating_scan_applied_ms={}, ",
                "rating_scan_total_ms={}, egui_repaint={}, ",
                "prefetch={}, thumbnails={}, ",
                "ready_thumbnails={}/{})"
            ),
            PERFORMANCE_PROBE_TIMEOUT.as_secs(),
            self.folder_scan_job.is_some(),
            self.session.receiver.is_some() || self.preview_job.is_some(),
            self.auxiliary_job.is_some(),
            self.performance_probe
                .as_ref()
                .is_some_and(|probe| probe.navigation_target.is_some()),
            remaining_navigation,
            presented_current,
            self.performance_probe
                .as_ref()
                .is_some_and(|probe| probe.idle_until.is_some()),
            self.performance_probe
                .as_ref()
                .and_then(|probe| probe.idle_until)
                .map_or(0, |until| until
                    .saturating_duration_since(Instant::now())
                    .as_millis()),
            self.performance_probe
                .as_ref()
                .and_then(|probe| probe.idle_until)
                .map_or(0, |until| Instant::now()
                    .saturating_duration_since(until)
                    .as_millis()),
            self.performance_probe
                .as_ref()
                .map_or(0, |probe| probe.idle_reset_count),
            self.rating_scan_worker.is_some(),
            self.performance_probe
                .as_ref()
                .and_then(|probe| probe.rating_scan_started)
                .map_or(0, |started| started.elapsed().as_millis()),
            self.performance_probe
                .as_ref()
                .map_or(0, |probe| probe.rating_scan_prepare.as_millis()),
            self.performance_probe
                .as_ref()
                .and_then(|probe| probe.rating_scan_worker)
                .map_or(0, |elapsed| elapsed.as_millis()),
            self.performance_probe
                .as_ref()
                .and_then(|probe| probe.rating_scan_apply)
                .map_or(0, |elapsed| elapsed.as_millis()),
            self.performance_probe
                .as_ref()
                .and_then(|probe| probe.rating_scan_total)
                .map_or(0, |elapsed| elapsed.as_millis()),
            self.egui_repaint_at.is_some(),
            self.prefetch_schedule.in_flight_len(),
            self.thumbnail_schedule.in_flight_len(),
            ready_thumbnails,
            visible.len(),
        )
    }

    fn begin_performance_probe_idle(&mut self, event_loop: &ActiveEventLoop, now: Instant) {
        let idle_until = now + PERFORMANCE_IDLE_OBSERVATION;
        self.performance_probe.as_mut().unwrap().idle_until = Some(idle_until);
        if let Err(error) = schedule_performance_wake(
            self.event_proxy.clone(),
            "viewr-performance-idle",
            idle_until,
        ) {
            self.fail_performance_probe(event_loop, error);
        }
    }

    fn advance_performance_probe(&mut self, event_loop: &ActiveEventLoop) {
        let Some(deadline) = self.performance_probe.as_ref().map(|probe| probe.deadline) else {
            return;
        };
        if self
            .performance_probe
            .as_ref()
            .is_some_and(|probe| probe.rating_scan_failed)
        {
            self.fail_performance_probe(event_loop, "rating discovery worker disconnected".into());
            return;
        }
        let now = Instant::now();
        if now >= deadline {
            let idle_completed = self
                .performance_probe
                .as_ref()
                .is_some_and(|probe| probe.idle_completed_within_deadline(now))
                && self.performance_probe_is_settled();
            if !idle_completed {
                let message = self.performance_probe_timeout_message();
                self.fail_performance_probe(event_loop, message);
                return;
            }
        }
        if !self.performance_probe_has_presented_current() {
            return;
        }
        let (current_index, playlist_len) = self
            .playlist
            .as_ref()
            .map_or((0, 0), |playlist| (playlist.index, playlist.files.len()));
        let probe = self.performance_probe.as_mut().unwrap();
        if probe.navigation_targets.is_none() {
            probe.navigation_targets =
                Some(performance_navigation_targets(current_index, playlist_len));
        }
        let next_index = probe
            .navigation_targets
            .as_mut()
            .and_then(VecDeque::pop_front);
        if let Some(next_index) = next_index {
            let next_path = self.playlist.as_ref().unwrap().files[next_index].clone();
            let probe = self.performance_probe.as_mut().unwrap();
            probe.navigation_started = Some(Instant::now());
            probe.navigation_target = Some(next_path);
            self.go_to_index(next_index);
            if let Some(renderer) = self.renderer.as_ref() {
                renderer.window().request_redraw();
            }
            return;
        }
        if self
            .performance_probe
            .as_ref()
            .is_some_and(|probe| probe.rating_scan_started.is_none())
        {
            self.start_rating_discovery();
            if self.rating_scan_worker.is_none() {
                self.fail_performance_probe(event_loop, "could not start rating discovery".into());
            }
            return;
        }
        if self
            .performance_probe
            .as_ref()
            .is_some_and(|probe| probe.rating_scan_total.is_none())
        {
            return;
        }
        if !self.performance_probe_is_settled() {
            if let Some(probe) = self.performance_probe.as_mut()
                && probe.idle_until.is_some()
            {
                probe.reset_idle_observation();
            }
            return;
        }

        let resident_bytes = match crate::performance::peak_resident_bytes() {
            Ok(bytes) => bytes,
            Err(error) => {
                self.fail_performance_probe(
                    event_loop,
                    format!("could not measure resident memory: {error}"),
                );
                return;
            }
        };
        let probe = self.performance_probe.as_mut().unwrap();
        probe.peak_resident_bytes = probe.peak_resident_bytes.max(resident_bytes);

        let now = Instant::now();
        let probe = self.performance_probe.as_mut().unwrap();
        if let Some(idle_until) = probe.idle_until {
            if now < idle_until {
                return;
            }
        } else {
            self.begin_performance_probe_idle(event_loop, now);
            return;
        }

        self.complete_performance_probe(event_loop, playlist_len);
    }

    fn fail_busy_latency_probe(&mut self, event_loop: &ActiveEventLoop, message: String) {
        if let Some(probe) = self.busy_latency_probe.as_mut() {
            probe.rendezvous.release();
            probe.phase = crate::busy_latency::BusyProbePhase::Done;
            probe.outcome = Some(Err(message));
        }
        event_loop.exit();
    }

    fn complete_busy_latency_probe(&mut self, event_loop: &ActiveEventLoop) {
        let Some(adapter) = self
            .renderer
            .as_ref()
            .map(|renderer| renderer.performance_adapter().clone())
        else {
            self.fail_busy_latency_probe(
                event_loop,
                "busy latency probe never initialized a GPU adapter".into(),
            );
            return;
        };
        if let Ok(resident_bytes) = crate::performance::peak_resident_bytes()
            && let Some(probe) = self.busy_latency_probe.as_mut()
        {
            probe.peak_resident_bytes = probe.peak_resident_bytes.max(resident_bytes);
        }
        let active_thumbs = self.thumbnail_schedule.in_flight_len();
        let peak_decodes = crate::decode::peak_active_file_decodes();
        let concurrency_limit = crate::decode::max_concurrent_file_decodes();
        let background_limit = crate::decode::max_background_file_decodes();
        if let Some(probe) = self.busy_latency_probe.as_mut() {
            probe.rendezvous.release();
            probe.sample_activity(active_thumbs, peak_decodes);
            probe.phase = crate::busy_latency::BusyProbePhase::Done;
            let report = probe.build_report(adapter, concurrency_limit, background_limit);
            probe.outcome = Some(Ok(report));
        }
        event_loop.exit();
    }

    #[allow(
        clippy::too_many_lines,
        reason = "explicit qualification probe coordinates arm, step, post-release check, and drain states"
    )]
    fn advance_busy_latency_probe(&mut self, event_loop: &ActiveEventLoop) {
        use crate::busy_latency::{BusyLatencyMode, BusyProbePhase};

        let Some(deadline) = self
            .busy_latency_probe
            .as_ref()
            .filter(|p| p.outcome.is_none())
            .map(|p| p.deadline)
        else {
            return;
        };
        let now = Instant::now();
        if now >= deadline {
            self.fail_busy_latency_probe(
                event_loop,
                format!(
                    "busy latency probe timed out in phase {:?} (loading={}, thumbs={}, prefetch={})",
                    self.busy_latency_probe.as_ref().map(|p| &p.phase),
                    self.session.is_loading(),
                    self.thumbnail_schedule.in_flight_len(),
                    self.prefetch_schedule.in_flight_len(),
                ),
            );
            return;
        }
        let active_thumbs = self.thumbnail_schedule.in_flight_len();
        let peak_decodes = crate::decode::peak_active_file_decodes();
        if let Some(probe) = self.busy_latency_probe.as_mut() {
            probe.sample_activity(active_thumbs, peak_decodes);
        }
        if let Ok(resident_bytes) = crate::performance::peak_resident_bytes()
            && let Some(probe) = self.busy_latency_probe.as_mut()
        {
            probe.peak_resident_bytes = probe.peak_resident_bytes.max(resident_bytes);
        }

        let phase = self.busy_latency_probe.as_ref().unwrap().phase.clone();
        let mode = self.busy_latency_probe.as_ref().unwrap().config.mode;
        match phase {
            BusyProbePhase::Done
            | BusyProbePhase::WaitingStep {
                awaiting_c_index: None,
                ..
            }
            | BusyProbePhase::WaitingStep {
                b_sent_at: None, ..
            } => {}
            BusyProbePhase::WaitingInitial => {
                let initial_path = self
                    .busy_latency_probe
                    .as_ref()
                    .unwrap()
                    .config
                    .initial_path
                    .clone();
                let initial_id = self.busy_latency_probe.as_ref().unwrap().config.initial_id;
                let initial_ready = self.folder_scan_job.is_none()
                    && self.playlist.is_some()
                    && !self.session.is_loading()
                    && self.preview_job.is_none()
                    && self.presented_reduced_from.is_none()
                    && self.session.presented_path.as_deref() == Some(initial_path.as_path())
                    && self.current_image.as_deref().is_some_and(|image| {
                        crate::busy_latency::verify_decoded_marker(image, initial_id)
                    });
                if !initial_ready {
                    return;
                }
                if mode == BusyLatencyMode::Idle
                    && (!self.prefetch_schedule.is_idle() || !self.thumbnail_schedule.is_idle())
                {
                    return;
                }
                self.busy_latency_probe.as_mut().unwrap().phase = BusyProbePhase::ReadyForNextStep;
                self.prepare_next_busy_probe_step(event_loop);
            }
            BusyProbePhase::ReadyForNextStep => {
                self.prepare_next_busy_probe_step(event_loop);
            }
            BusyProbePhase::ArmingHold {
                started,
                min_held,
                epoch,
            } => {
                let held_now = self
                    .busy_latency_probe
                    .as_ref()
                    .unwrap()
                    .rendezvous
                    .held_now();
                let arm_timeout = now.saturating_duration_since(started) >= Duration::from_secs(3);
                if mode.uses_rendezvous() && held_now < min_held && !arm_timeout {
                    return;
                }
                if mode == BusyLatencyMode::BusyNatural
                    && self.thumbnail_schedule.is_idle()
                    && now.saturating_duration_since(started) < Duration::from_millis(50)
                {
                    self.request_thumbs_for_filmstrip();
                    self.request_redraw();
                    return;
                }
                if let Some(probe) = self.busy_latency_probe.as_mut() {
                    probe.held_workers_observed = probe.held_workers_observed.max(held_now);
                }
                if mode.uses_rendezvous() {
                    let rv = Arc::clone(&self.busy_latency_probe.as_ref().unwrap().rendezvous);
                    let hold = self
                        .busy_latency_probe
                        .as_ref()
                        .unwrap()
                        .config
                        .hold_duration;
                    let proxy = self.event_proxy.clone();
                    let _ = std::thread::Builder::new()
                        .name("viewr-busy-hold-release".into())
                        .spawn(move || {
                            std::thread::park_timeout(hold);
                            rv.release_epoch(epoch);
                            let _ = proxy.send_event(UserEvent::Wake);
                        });
                }
                self.dispatch_next_busy_probe_step(event_loop);
            }
            BusyProbePhase::WaitingStep {
                awaiting_c_index: Some(c_index),
                b_sent_at: Some(b_sent_at),
                ..
            } => {
                if now.saturating_duration_since(b_sent_at) < Duration::from_millis(4) {
                    return;
                }
                let presented_now = self.session.presented_path.clone();
                if let Some(probe) = self.busy_latency_probe.as_mut()
                    && let BusyProbePhase::WaitingStep {
                        started,
                        presented_at_step_start,
                        awaiting_c_index,
                        b_sent_at,
                        ..
                    } = &mut probe.phase
                {
                    *started = Instant::now();
                    *presented_at_step_start = presented_now;
                    *awaiting_c_index = None;
                    *b_sent_at = None;
                }
                self.go_to_index(c_index);
                self.request_redraw();
            }
            BusyProbePhase::VerifyingPostRelease {
                wait_until,
                post_release_frame_seen,
                ..
            } => {
                let held = self
                    .busy_latency_probe
                    .as_ref()
                    .unwrap()
                    .rendezvous
                    .held_now();
                if now < wait_until || held > 0 || !self.thumbnail_schedule.is_idle() {
                    return;
                }
                if !post_release_frame_seen {
                    self.request_redraw();
                    return;
                }
                self.busy_latency_probe.as_mut().unwrap().phase = BusyProbePhase::ReadyForNextStep;
                self.prepare_next_busy_probe_step(event_loop);
            }
            BusyProbePhase::WaitingBackgroundDrain {
                deadline: drain_deadline,
            } => {
                if !self.thumbnail_schedule.is_idle() && now < drain_deadline {
                    return;
                }
                self.complete_busy_latency_probe(event_loop);
            }
        }
    }

    fn has_more_busy_probe_steps(&self) -> bool {
        let Some(probe) = self.busy_latency_probe.as_ref() else {
            return false;
        };
        match probe.config.mode {
            crate::busy_latency::BusyLatencyMode::Idle
            | crate::busy_latency::BusyLatencyMode::BusyNatural
            | crate::busy_latency::BusyLatencyMode::BusyHeld => !probe.pending_indices.is_empty(),
            crate::busy_latency::BusyLatencyMode::FastAbc => !probe.pending_abc.is_empty(),
            crate::busy_latency::BusyLatencyMode::FolderSwitch => {
                probe.pending_folder_switch.is_some()
            }
        }
    }

    fn prepare_next_busy_probe_step(&mut self, event_loop: &ActiveEventLoop) {
        use crate::busy_latency::{BusyLatencyMode, BusyProbePhase};

        if !self.has_more_busy_probe_steps() {
            let mode = self.busy_latency_probe.as_ref().unwrap().config.mode;
            if mode.filmstrip_open() {
                self.busy_latency_probe
                    .as_ref()
                    .unwrap()
                    .rendezvous
                    .release();
                self.request_thumbs_for_filmstrip();
                if !self.thumbnail_schedule.is_idle() {
                    self.busy_latency_probe.as_mut().unwrap().phase =
                        BusyProbePhase::WaitingBackgroundDrain {
                            deadline: Instant::now() + Duration::from_secs(5),
                        };
                    return;
                }
            }
            self.complete_busy_latency_probe(event_loop);
            return;
        }

        let mode = self.busy_latency_probe.as_ref().unwrap().config.mode;
        match mode {
            BusyLatencyMode::Idle => {
                if !self.prefetch_schedule.is_idle() || !self.thumbnail_schedule.is_idle() {
                    return;
                }
                self.dispatch_next_busy_probe_step(event_loop);
            }
            BusyLatencyMode::BusyNatural => {
                self.thumb_textures.clear();
                self.request_thumbs_for_filmstrip();
                self.busy_latency_probe.as_mut().unwrap().phase = BusyProbePhase::ArmingHold {
                    started: Instant::now(),
                    min_held: 0,
                    epoch: 0,
                };
                self.request_redraw();
            }
            BusyLatencyMode::BusyHeld
            | BusyLatencyMode::FastAbc
            | BusyLatencyMode::FolderSwitch => {
                if !self.thumbnail_schedule.is_idle() {
                    self.busy_latency_probe
                        .as_ref()
                        .unwrap()
                        .rendezvous
                        .release();
                    return;
                }
                let visible_count = self.visible_filmstrip_paths().len();
                let min_held = crate::decode::max_background_file_decodes()
                    .min(visible_count)
                    .max(1);
                let rv = Arc::clone(&self.busy_latency_probe.as_ref().unwrap().rendezvous);
                self.thumb_textures.clear();
                let epoch = rv.arm();
                self.request_thumbs_for_filmstrip();
                let proxy = self.event_proxy.clone();
                let _ = std::thread::Builder::new()
                    .name("viewr-busy-hold-waiter".into())
                    .spawn(move || {
                        let _ = rv.wait_until_held(min_held, Duration::from_secs(3));
                        let _ = proxy.send_event(UserEvent::Wake);
                    });
                self.busy_latency_probe.as_mut().unwrap().phase = BusyProbePhase::ArmingHold {
                    started: Instant::now(),
                    min_held,
                    epoch,
                };
                self.request_redraw();
            }
        }
    }

    fn dispatch_next_busy_probe_step(&mut self, event_loop: &ActiveEventLoop) {
        use crate::busy_latency::BusyLatencyMode;

        match self.busy_latency_probe.as_ref().unwrap().config.mode {
            BusyLatencyMode::Idle | BusyLatencyMode::BusyNatural | BusyLatencyMode::BusyHeld => {
                self.dispatch_busy_navigation_step(event_loop);
            }
            BusyLatencyMode::FastAbc => self.dispatch_busy_fast_abc_step(event_loop),
            BusyLatencyMode::FolderSwitch => self.dispatch_busy_folder_switch_step(event_loop),
        }
    }

    fn dispatch_busy_navigation_step(&mut self, event_loop: &ActiveEventLoop) {
        let Some(next_index) = self
            .busy_latency_probe
            .as_mut()
            .unwrap()
            .pending_indices
            .pop_front()
        else {
            self.complete_busy_latency_probe(event_loop);
            return;
        };
        let Some(target_path) = self
            .playlist
            .as_ref()
            .and_then(|p| p.files.get(next_index))
            .cloned()
        else {
            self.fail_busy_latency_probe(
                event_loop,
                format!("navigation index {next_index} out of bounds"),
            );
            return;
        };
        let Some(&expected_id) = self
            .busy_latency_probe
            .as_ref()
            .unwrap()
            .config
            .path_ids
            .get(&target_path)
        else {
            self.fail_busy_latency_probe(
                event_loop,
                "missing stable marker ID for target path".into(),
            );
            return;
        };
        let presented_now = self.session.presented_path.clone();
        self.busy_latency_probe.as_mut().unwrap().phase =
            crate::busy_latency::BusyProbePhase::WaitingStep {
                started: Instant::now(),
                target_path,
                expected_id,
                superseded_path: None,
                presented_at_step_start: presented_now,
                forbidden_ids: HashSet::new(),
                input_ack_recorded: false,
                awaiting_c_index: None,
                b_sent_at: None,
            };
        self.go_to_index(next_index);
        self.request_redraw();
    }

    fn dispatch_busy_fast_abc_step(&mut self, event_loop: &ActiveEventLoop) {
        let Some((b_index, c_index)) = self
            .busy_latency_probe
            .as_mut()
            .unwrap()
            .pending_abc
            .pop_front()
        else {
            self.complete_busy_latency_probe(event_loop);
            return;
        };
        let (Some(b_path), Some(c_path)) = (
            self.playlist
                .as_ref()
                .and_then(|p| p.files.get(b_index))
                .cloned(),
            self.playlist
                .as_ref()
                .and_then(|p| p.files.get(c_index))
                .cloned(),
        ) else {
            self.fail_busy_latency_probe(event_loop, "fast ABC indices out of bounds".into());
            return;
        };
        let Some(&expected_id) = self
            .busy_latency_probe
            .as_ref()
            .unwrap()
            .config
            .path_ids
            .get(&c_path)
        else {
            self.fail_busy_latency_probe(
                event_loop,
                "missing stable marker ID for fast ABC target".into(),
            );
            return;
        };
        let now = Instant::now();
        let presented_now = self.session.presented_path.clone();
        self.busy_latency_probe.as_mut().unwrap().phase =
            crate::busy_latency::BusyProbePhase::WaitingStep {
                started: now,
                target_path: c_path,
                expected_id,
                superseded_path: Some(b_path),
                presented_at_step_start: presented_now,
                forbidden_ids: HashSet::new(),
                input_ack_recorded: false,
                awaiting_c_index: Some(c_index),
                b_sent_at: Some(now),
            };
        let _ = schedule_performance_wake(
            self.event_proxy.clone(),
            "viewr-busy-fast-abc-c",
            now + Duration::from_millis(4),
        );
        self.go_to_index(b_index);
        self.request_redraw();
    }

    fn dispatch_busy_folder_switch_step(&mut self, event_loop: &ActiveEventLoop) {
        let Some((target_path, expected_id)) = self
            .busy_latency_probe
            .as_mut()
            .unwrap()
            .pending_folder_switch
            .take()
        else {
            self.complete_busy_latency_probe(event_loop);
            return;
        };
        let forbidden_ids: HashSet<u32> = self
            .playlist
            .as_ref()
            .into_iter()
            .flat_map(|playlist| playlist.files.iter())
            .filter_map(|path| {
                self.busy_latency_probe
                    .as_ref()
                    .unwrap()
                    .config
                    .path_ids
                    .get(path)
                    .copied()
            })
            .collect();
        let presented_now = self.session.presented_path.clone();
        self.busy_latency_probe.as_mut().unwrap().phase =
            crate::busy_latency::BusyProbePhase::WaitingStep {
                started: Instant::now(),
                target_path: target_path.clone(),
                expected_id,
                superseded_path: None,
                presented_at_step_start: presented_now,
                forbidden_ids,
                input_ack_recorded: false,
                awaiting_c_index: None,
                b_sent_at: None,
            };
        self.open_path_request(target_path);
        self.request_redraw();
    }
}

/// The monitor the first window will most likely open on.
fn first_monitor(event_loop: &ActiveEventLoop) -> Option<winit::monitor::MonitorHandle> {
    event_loop
        .primary_monitor()
        .or_else(|| event_loop.available_monitors().next())
}

/// Logical size of `monitor`, or `None` when it reports unusable geometry.
///
/// winit reports monitor extents but not the work area a taskbar, dock, or panel
/// leaves behind, so the size policy in `startup` treats this as an upper bound
/// rather than as space viewr may fill.
fn monitor_logical_size(monitor: &winit::monitor::MonitorHandle) -> Option<(f64, f64)> {
    let scale = monitor.scale_factor();
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let size = monitor.size();
    Some((
        f64::from(size.width) / scale,
        f64::from(size.height) / scale,
    ))
}

/// Place the first window inside its monitor instead of where the platform
/// would cascade it.
///
/// A cascaded origin plus a tall window puts the lower edge behind a dock or
/// taskbar even after the size is bounded. Wayland ignores client positioning,
/// which is why the size bound rather than this placement is the contract.
fn placed_window_attributes(
    attributes: WindowAttributes,
    monitor: &winit::monitor::MonitorHandle,
    monitor_size: (f64, f64),
    window_size: (f64, f64),
) -> WindowAttributes {
    let (left, top) = crate::startup::window_position(monitor_size, window_size);
    let scale = monitor.scale_factor();
    let origin = monitor.position();
    attributes.with_position(PhysicalPosition::new(
        origin.x + (left * scale) as i32,
        origin.y + (top * scale) as i32,
    ))
}

fn load_icon() -> Option<winit::window::Icon> {
    let bytes = include_bytes!("../../../assets/icon.ico");
    if let Ok(image) = image::load_from_memory(bytes) {
        let rgba = image.into_rgba8();
        let (width, height) = rgba.dimensions();
        winit::window::Icon::from_rgba(rgba.into_raw(), width, height).ok()
    } else {
        None
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.renderer.is_some() {
            return;
        }
        let monitor = first_monitor(event_loop);
        let monitor_size = monitor.as_ref().and_then(monitor_logical_size);
        let window_size = crate::startup::default_window_size(monitor_size);
        let mut attrs = Window::default_attributes()
            .with_title("viewr")
            .with_inner_size(LogicalSize::new(window_size.0, window_size.1))
            .with_min_inner_size(LogicalSize::new(
                crate::startup::MINIMUM_WINDOW_SIZE.0,
                crate::startup::MINIMUM_WINDOW_SIZE.1,
            ))
            .with_theme(self.theme_preference.window_theme())
            .with_visible(false);

        #[cfg(target_os = "linux")]
        {
            use winit::platform::wayland::WindowAttributesExtWayland;

            // winit shares this name between Wayland app_id and X11 WM_CLASS.
            attrs = attrs.with_name("io.github.blisspixel.viewr", "viewr");
        }

        if let (Some(monitor), Some(monitor_size)) = (monitor.as_ref(), monitor_size) {
            attrs = placed_window_attributes(attrs, monitor, monitor_size, window_size);
        }

        if let Some(icon) = load_icon() {
            attrs = attrs.with_window_icon(Some(icon));
        }

        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                log::error!("failed to create window: {e}");
                self.startup_failure = Some(Error::Launch(format!(
                    "cannot open a window on this display: {e}"
                )));
                event_loop.exit();
                return;
            }
        };

        let mode = self
            .theme_preference
            .resolve(window.theme(), self.system_accessibility.high_contrast);
        #[cfg(target_os = "linux")]
        crate::display_probe::install_x11_drawable_hook(window.as_ref(), self.event_proxy.clone());
        let max_base_pixels = if self.performance_probe.is_some() {
            crate::gpu::PERFORMANCE_PROBE_GPU_BASE_PIXELS
        } else {
            crate::gpu::MAX_GPU_BASE_PIXELS
        };
        match pollster::block_on(Renderer::new(
            window,
            event_loop.owned_display_handle(),
            mode,
            max_base_pixels,
        )) {
            Ok(renderer) => {
                #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
                let mut renderer = renderer;
                #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
                renderer.init_accessibility(event_loop, self.event_proxy.clone());
                self.install_renderer(renderer);
                if let Some(image) = self.current_image.as_ref() {
                    let image = Arc::clone(image);
                    let source = self.current_source.clone();
                    let path = self.session.presented_path.clone();
                    if let Some(path) = path
                        && self
                            .renderer
                            .as_ref()
                            .is_some_and(|renderer| renderer.required_preview(&image).is_some())
                    {
                        self.present_image(&path, image, source, PresentationKind::Loaded);
                    } else if let Some(renderer) = self.renderer.as_mut()
                        && let Err(error) = renderer.set_image(&image, None)
                    {
                        log::error!("failed to upload initial image: {error}");
                    }
                }
                if let Some(notice) = self.preference_recovery_notice.take() {
                    self.show_toast(self.language.localize(notice));
                }
                let _ = self
                    .renderer
                    .as_mut()
                    .unwrap()
                    .render(event_loop, None, None, &[], |_| {});
                {
                    let window = self.renderer.as_ref().unwrap().window();
                    window.set_visible(true);
                    window.request_redraw();
                }
            }
            Err(e) => {
                log::error!("failed to initialize gpu: {e}");
                self.startup_failure = Some(Error::Launch(
                    crate::startup::host_gpu_failure_message(&e.to_string()),
                ));
                event_loop.exit();
            }
        }
    }

    #[allow(clippy::too_many_lines)] // single key/mouse dispatch table; splitting scatters bindings
    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if self.renderer.is_none() {
            return;
        }

        let is_redraw_event = matches!(&event, WindowEvent::RedrawRequested);
        let is_own_window = self
            .renderer
            .as_ref()
            .is_some_and(|renderer| renderer.window().id() == window_id);

        if !is_own_window {
            return;
        }
        if matches!(&event, WindowEvent::Destroyed) {
            // X11 can destroy the drawable without first requesting a close.
            // Retire every window consumer before egui can schedule a redraw
            // that would query its now-invalid geometry. Accepted file work
            // still finishes through the normal close policy.
            self.renderer = None;
            self.request_close(event_loop);
            return;
        }
        if matches!(&event, WindowEvent::CloseRequested) {
            self.request_close(event_loop);
            return;
        }

        let mut egui_consumed = false;
        let mut egui_popup_open = false;
        let mut text_input_owns_event = false;
        let mut egui_requested_repaint = false;
        if let Some(renderer) = &mut self.renderer
            && renderer.window().id() == window_id
        {
            let window = renderer.window.clone();
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            renderer.process_accessibility_window_event(window.as_ref(), &event);
            let popup_was_open = egui::Popup::is_any_open(&renderer.egui_ctx);
            let response = renderer.egui_state.on_window_event(window.as_ref(), &event);
            // egui reports that RedrawRequested itself wants repainting. The
            // current event already satisfies that request, so scheduling it
            // again here would create a permanent redraw loop.
            if response.repaint && !is_redraw_event {
                egui_requested_repaint = true;
                window.request_redraw();
            }
            egui_consumed = response.consumed;
            text_input_owns_event = crate::ui::path_input_has_focus(&renderer.egui_ctx);
            let slider_owns_event = crate::ui::slider_has_focus(&renderer.egui_ctx);
            egui_popup_open = widget_popup_owns_event(
                popup_was_open,
                egui::Popup::is_any_open(&renderer.egui_ctx),
            );
            if slider_owns_event
                && let WindowEvent::KeyboardInput { event, .. } = &event
                && matches!(
                    &event.logical_key,
                    winit::keyboard::Key::Named(
                        winit::keyboard::NamedKey::ArrowLeft
                            | winit::keyboard::NamedKey::ArrowRight
                            | winit::keyboard::NamedKey::ArrowUp
                            | winit::keyboard::NamedKey::ArrowDown
                            | winit::keyboard::NamedKey::Home
                            | winit::keyboard::NamedKey::End
                            | winit::keyboard::NamedKey::PageUp
                            | winit::keyboard::NamedKey::PageDown
                    )
                )
            {
                text_input_owns_event = true;
            }
        }
        record_idle_event_attribution(
            self.performance_probe.as_mut(),
            is_own_window,
            is_redraw_event,
            egui_requested_repaint,
        );

        if egui_consumed {
            let application_must_handle = match &event {
                WindowEvent::CloseRequested
                | WindowEvent::DroppedFile(_)
                | WindowEvent::ModifiersChanged(_)
                | WindowEvent::Resized(_)
                | WindowEvent::Moved(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::ThemeChanged(_)
                | WindowEvent::Focused(_)
                | WindowEvent::CursorLeft { .. }
                | WindowEvent::MouseInput {
                    state: winit::event::ElementState::Released,
                    button: winit::event::MouseButton::Left,
                    ..
                } => true,
                WindowEvent::MouseInput {
                    state: winit::event::ElementState::Released,
                    button: winit::event::MouseButton::Right,
                    ..
                } if self.mouse_right_down => true,
                WindowEvent::CursorMoved { .. }
                    if self.heal.painting || self.transform.is_panning =>
                {
                    true
                }
                WindowEvent::KeyboardInput { event, .. } => {
                    use winit::keyboard::{Key, NamedKey};
                    crate::keyboard_route::is_exit_shortcut(&event.logical_key, self.modifiers)
                        || space_release_must_unwind(
                            &event.logical_key,
                            event.state,
                            self.space_held,
                        )
                        || loupe_release_must_unwind(
                            &event.logical_key,
                            event.state,
                            self.loupe.is_active(),
                        )
                        || (event.state == winit::event::ElementState::Pressed
                            && !text_input_owns_event
                            && escape_press_reaches_app(event.repeat, egui_popup_open)
                            && matches!(&event.logical_key, Key::Named(NamedKey::Escape))
                            && escape_action(self.escape_context()) != EscapeAction::None)
                        || (self.mosaic.is_active()
                            && !text_input_owns_event
                            && event.state == winit::event::ElementState::Pressed
                            && mosaic_key_reaches_app(&event.logical_key))
                        || (self.compare.is_active()
                            && !text_input_owns_event
                            && event.state == winit::event::ElementState::Pressed
                            && (!matches!(&event.logical_key, Key::Named(NamedKey::Tab))
                                || compare_tab_switches_pane(self.modifiers))
                            && compare_key_reaches_app(&event.logical_key))
                        || crate::keyboard_route::shortcuts_panel_takes_key(
                            self.show_keyboard_shortcuts,
                            crate::keyboard_route::shortcut_key_is_a_new_press(
                                event.state == winit::event::ElementState::Pressed,
                                event.repeat,
                            ),
                            text_input_owns_event,
                            &event.logical_key,
                        )
                        || (!application_shortcuts_blocked([
                            self.show_about,
                            self.show_keyboard_shortcuts,
                            self.show_update,
                            self.show_preferences,
                            self.show_file_associations,
                            self.print_dialog.is_some(),
                            self.resize_dialog.is_some(),
                            self.pending_save.is_some(),
                            self.pending_rating_write.is_some(),
                            egui_popup_open,
                            self.context_menu_pos.is_some(),
                            text_input_owns_event,
                        ]) && (!matches!(&event.logical_key, Key::Named(NamedKey::Tab))
                            || !self.compare.is_active()
                            || compare_tab_switches_pane(self.modifiers))
                            && route_consumed_keyboard_key_with_modifiers(
                                &event.logical_key,
                                self.escape_context(),
                                primary_modifier_pressed(self.modifiers),
                            ))
                }
                WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::PinchGesture { .. }
                | WindowEvent::CursorMoved { .. }
                    if self.compare.is_active()
                        && !application_shortcuts_blocked([
                            self.show_about,
                            self.show_keyboard_shortcuts,
                            self.show_update,
                            self.show_preferences,
                            self.show_file_associations,
                            self.print_dialog.is_some(),
                            self.resize_dialog.is_some(),
                            self.pending_save.is_some(),
                            self.pending_rating_write.is_some(),
                            egui_popup_open,
                            self.context_menu_pos.is_some(),
                            text_input_owns_event,
                        ]) =>
                {
                    true
                }
                WindowEvent::PinchGesture { .. }
                    if !self.mosaic.is_active()
                        && !application_shortcuts_blocked([
                            self.show_about,
                            self.show_keyboard_shortcuts,
                            self.show_update,
                            self.show_preferences,
                            self.show_file_associations,
                            self.print_dialog.is_some(),
                            self.resize_dialog.is_some(),
                            self.pending_save.is_some(),
                            self.pending_rating_write.is_some(),
                            egui_popup_open,
                            self.context_menu_pos.is_some(),
                            text_input_owns_event,
                        ]) =>
                {
                    true
                }
                _ => false,
            };
            if !application_must_handle {
                if let WindowEvent::CursorMoved { position, .. } = &event {
                    self.cursor_pos = (position.x, position.y);
                    self.transform.last_cursor = Some(self.cursor_pos);
                }
                return;
            }
        }

        if self.mosaic.is_active()
            && matches!(
                &event,
                WindowEvent::CursorMoved { .. }
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
                    | WindowEvent::PinchGesture { .. }
            )
        {
            return;
        }

        match event {
            WindowEvent::ModifiersChanged(mods) => {
                self.modifiers = mods.state();
            }
            WindowEvent::Focused(true) => {
                self.refresh_system_accessibility();
                // The OS can change ICC or Advanced Color without a move.
                self.refresh_display(true);
            }
            WindowEvent::Focused(false) => {
                self.last_click = None;
                self.mouse_left_down = false;
                self.mouse_right_down = false;
                self.right_click_start = None;
                self.space_held = false;
                self.space_dragged = false;
                self.release_loupe();
                self.transform.is_panning = false;
                self.transform.crop_start = None;
                self.compare.dragging_side = None;
                self.heal.painting = false;
                self.heal.stroke.clear();
                self.request_redraw();
            }
            WindowEvent::CursorLeft { .. } => {
                self.last_click = None;
                if self.heal.painting {
                    self.finish_heal_stroke();
                }
                self.mouse_left_down = false;
                self.mouse_right_down = false;
                self.right_click_start = None;
                self.transform.is_panning = false;
                self.transform.crop_start = None;
                self.compare.dragging_side = None;
            }
            WindowEvent::CloseRequested => self.request_close(event_loop),
            WindowEvent::DroppedFile(path) => {
                if self.show_about
                    || self.show_keyboard_shortcuts
                    || self.show_update
                    || self.show_preferences
                    || self.show_file_associations
                    || self.print_dialog.is_some()
                    || self.resize_dialog.is_some()
                    || self.pending_save.is_some()
                    || self.pending_rating_write.is_some()
                {
                    return;
                }
                self.open_path_request(path);
            }
            WindowEvent::PinchGesture { delta, .. } => {
                if !application_shortcuts_blocked([
                    self.show_about,
                    self.show_keyboard_shortcuts,
                    self.show_update,
                    self.show_preferences,
                    self.show_file_associations,
                    self.print_dialog.is_some(),
                    self.resize_dialog.is_some(),
                    self.pending_save.is_some(),
                    self.pending_rating_write.is_some(),
                    egui_popup_open,
                    self.context_menu_pos.is_some(),
                    text_input_owns_event,
                ]) && let Some(factor) = crate::view::pinch_zoom_factor(delta)
                {
                    if self.compare.is_active() {
                        self.compare_zoom_at_cursor(factor);
                    } else {
                        self.zoom_at_cursor(factor);
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let steps = match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => {
                        if y.is_finite() {
                            y.clamp(-16.0, 16.0)
                        } else {
                            0.0
                        }
                    }
                    winit::event::MouseScrollDelta::PixelDelta(p) => {
                        // Trackpad: ~50 px ≈ one detent.
                        ((p.y as f32) / 50.0).clamp(-4.0, 4.0)
                    }
                };
                if steps.abs() > f32::EPSILON {
                    let factor = 1.15_f32.powf(steps);
                    if self.compare.is_active() {
                        if !application_shortcuts_blocked([
                            self.show_about,
                            self.show_keyboard_shortcuts,
                            self.show_update,
                            self.show_preferences,
                            self.show_file_associations,
                            self.print_dialog.is_some(),
                            self.resize_dialog.is_some(),
                            self.pending_save.is_some(),
                            self.pending_rating_write.is_some(),
                            egui_popup_open,
                            self.context_menu_pos.is_some(),
                            text_input_owns_event,
                        ]) {
                            self.compare_zoom_at_cursor(factor);
                        }
                    } else {
                        self.zoom_at_cursor(factor);
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = state == winit::event::ElementState::Pressed;
                if button == winit::event::MouseButton::Right {
                    if self.compare.is_active() {
                        return;
                    }
                    self.mouse_right_down = pressed;
                    if pressed {
                        self.right_click_start = Some(self.cursor_pos);
                        self.context_menu_pos = None;
                    } else {
                        if let Some(start) = self.right_click_start {
                            let dist =
                                (self.cursor_pos.0 - start.0).hypot(self.cursor_pos.1 - start.1);
                            if dist < 5.0 {
                                let scale = self
                                    .renderer
                                    .as_ref()
                                    .map_or(1.0, Renderer::ui_scale_factor);
                                if scale.is_finite() && scale > 0.0 {
                                    self.context_menu_pos = Some([
                                        (self.cursor_pos.0 / scale) as f32,
                                        (self.cursor_pos.1 / scale) as f32,
                                    ]);
                                }
                                if let Some(renderer) = self.renderer.as_mut() {
                                    renderer.window().request_redraw();
                                }
                            }
                        }
                        self.right_click_start = None;
                    }
                } else if button == winit::event::MouseButton::Left {
                    if self.compare.is_active() {
                        self.mouse_left_down = pressed;
                        if !pressed {
                            self.compare.dragging_side = None;
                            self.request_redraw();
                            return;
                        }
                        let now = Instant::now();
                        let pos = self.cursor_pos;
                        let previous = self
                            .last_click
                            .filter(|(time, _)| {
                                now.duration_since(*time) < Duration::from_millis(350)
                            })
                            .map(|(_, point)| point);
                        let Some((side, double)) = self
                            .compare_panes()
                            .and_then(|panes| crate::compare::pane_press(panes, previous, pos))
                        else {
                            self.last_click = None;
                            return;
                        };
                        self.focus_compare_side(side);
                        if double {
                            self.compare_toggle_fit_actual();
                            self.last_click = None;
                            return;
                        }
                        self.last_click = Some((now, pos));
                        self.compare.dragging_side = Some(side);
                        self.request_redraw();
                        return;
                    }
                    if pressed {
                        self.context_menu_pos = None;
                    }
                    self.mouse_left_down = pressed;
                    if !pressed {
                        self.transform.is_panning = false;
                    }
                    if pressed && !self.transform.is_cropping && !self.heal.active {
                        let now = Instant::now();
                        let pos = self.cursor_pos;
                        if let Some((t, (lx, ly))) = self.last_click {
                            let near = within_click_distance((lx, ly), pos);
                            if near && now.duration_since(t) < Duration::from_millis(350) {
                                self.toggle_fit_actual();
                                self.last_click = None;
                                self.update_cursor_icon();
                                return;
                            }
                        }
                        self.last_click = Some((now, pos));
                    }
                    let tool = canvas_tool(
                        self.transform.is_cropping,
                        self.heal.active,
                        self.space_held,
                    );
                    if !pressed && self.heal.painting {
                        self.finish_heal_stroke();
                    } else if tool == CanvasTool::SpotHeal {
                        if pressed {
                            self.begin_heal_stroke();
                        }
                    } else if tool == CanvasTool::Crop {
                        if pressed {
                            if let Some((x, y)) = self.transform.last_cursor {
                                self.transform.crop_start = self.screen_to_uv(x, y);
                                if let Some(renderer) = self.renderer.as_mut() {
                                    renderer.window().request_redraw();
                                }
                            }
                        } else {
                            self.transform.crop_start = None;
                        }
                    } else {
                        self.transform.is_panning = pressed && self.current_image.is_some();
                    }
                    self.update_cursor_icon();
                } else if pressed
                    && matches!(
                        button,
                        winit::event::MouseButton::Back | winit::event::MouseButton::Forward
                    )
                {
                    let delta = if button == winit::event::MouseButton::Back {
                        -1
                    } else {
                        1
                    };
                    if self.compare.is_active() {
                        self.step_compare_focused(delta);
                    } else {
                        self.navigate(delta);
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let previous = self.cursor_pos;
                let dx = position.x - self.cursor_pos.0;
                self.cursor_pos = (position.x, position.y);
                if self.compare.is_active() {
                    if self.mouse_left_down
                        && let Some(side) = self.compare.dragging_side
                        && let Some(panes) = self.compare_panes()
                    {
                        let Some((dx, dy)) = crate::compare::drag_delta(
                            self.last_click.map(|(_, pos)| pos),
                            previous,
                            self.cursor_pos,
                        ) else {
                            return;
                        };
                        self.last_click = None;
                        let source_size = self.renderer.as_ref().and_then(|renderer| {
                            renderer
                                .mosaic_image_size(side.slot())
                                .map(|size| (side.slot(), size))
                                .or_else(|| {
                                    renderer
                                        .mosaic_image_size(side.other().slot())
                                        .map(|size| (side.other().slot(), size))
                                })
                        });
                        if let Some((source_slot, raw_size)) = source_size {
                            let image_size = self.compare_slot_display_size(source_slot, raw_size);
                            self.compare.camera.pan_by_physical_delta(
                                dx as f32,
                                dy as f32,
                                panes[side.slot()],
                                image_size,
                                self.compare_fit_limit(),
                            );
                            if self.space_held {
                                self.space_dragged = true;
                            }
                            self.request_redraw();
                        }
                    }
                    return;
                }
                if self.mouse_right_down
                    && self.heal.active
                    && !self.heal.is_busy()
                    && !self.heal.painting
                    && self.curation_worker.is_none()
                {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let new_radius = (f64::from(self.heal.brush_radius) + dx * 0.5).clamp(
                        f64::from(crate::heal::MIN_BRUSH_RADIUS),
                        f64::from(crate::heal::MAX_BRUSH_RADIUS),
                    ) as u32;
                    if new_radius != self.heal.brush_radius {
                        self.heal.brush_radius = new_radius;
                        if let Some(renderer) = self.renderer.as_mut() {
                            renderer.window().request_redraw();
                        }
                    }
                } else if self.heal.active
                    && self.heal.painting
                    && self.mouse_left_down
                    && !self.space_held
                {
                    self.continue_heal_stroke();
                    self.request_redraw();
                } else if self.transform.is_cropping
                    && !self.space_held
                    && let Some(start) = self.transform.crop_start
                    && let Some(end) = self.screen_to_uv(position.x, position.y)
                    && let Some(image_size) = self.renderer.as_ref().and_then(Renderer::image_size)
                {
                    let ratio = crop_ratio_for_source(
                        self.transform.crop_ratio,
                        self.transform.rotation_steps,
                    );
                    if let Some(rect) = crop_drag_rect(start, end, image_size, ratio) {
                        let angle = self.effective_straighten_degrees();
                        self.transform.crop_rect =
                            Some(crate::crop::constrain_crop_rect_for_straighten(
                                rect, image_size, angle, ratio,
                            ));
                        if let Some(renderer) = self.renderer.as_mut() {
                            renderer.window().request_redraw();
                        }
                    }
                } else if self.mouse_left_down
                    && self.transform.is_panning
                    && canvas_tool(
                        self.transform.is_cropping,
                        self.heal.active,
                        self.space_held,
                    ) == CanvasTool::Pan
                    && let Some((last_x, last_y)) = self.transform.last_cursor
                {
                    if let Some((_, (click_x, click_y))) = self.last_click
                        && !within_click_distance((click_x, click_y), (position.x, position.y))
                    {
                        self.last_click = None;
                    }
                    if self.space_held {
                        self.space_dragged = true;
                    }
                    let dx = position.x - last_x;
                    let dy = position.y - last_y;
                    if let Some(renderer) = self.renderer.as_mut() {
                        let win_size = renderer.window_size();
                        if win_size.width > 0 && win_size.height > 0 {
                            self.transform.offset_x += (dx as f32) / (win_size.width as f32 / 2.0);
                            self.transform.offset_y -= (dy as f32) / (win_size.height as f32 / 2.0);
                            renderer.window().request_redraw();
                        }
                    }
                    self.constrain_pan();
                }
                self.transform.last_cursor = Some((position.x, position.y));

                self.update_cursor_icon();
            }
            WindowEvent::KeyboardInput {
                event:
                    winit::event::KeyEvent {
                        state,
                        logical_key,
                        repeat,
                        ..
                    },
                ..
            } => {
                use winit::keyboard::{Key, NamedKey};
                let pressed = state == winit::event::ElementState::Pressed;
                let is_space = is_space_key(&logical_key);
                if pressed
                    && !repeat
                    && crate::keyboard_route::is_exit_shortcut(&logical_key, self.modifiers)
                {
                    self.request_close(event_loop);
                    return;
                }
                let shortcuts_blocked = application_shortcuts_blocked([
                    self.show_about,
                    self.show_keyboard_shortcuts,
                    self.show_update,
                    self.show_preferences,
                    self.show_file_associations,
                    self.print_dialog.is_some(),
                    self.resize_dialog.is_some(),
                    self.pending_save.is_some(),
                    self.pending_rating_write.is_some(),
                    egui_popup_open,
                    self.context_menu_pos.is_some(),
                    text_input_owns_event,
                ]);
                if crate::keyboard_route::shortcuts_panel_takes_key(
                    self.show_keyboard_shortcuts,
                    crate::keyboard_route::shortcut_key_is_a_new_press(pressed, repeat),
                    text_input_owns_event,
                    &logical_key,
                ) {
                    self.show_keyboard_shortcuts = false;
                    self.request_redraw();
                    return;
                }
                if loupe_release_must_unwind(&logical_key, state, self.loupe.is_active()) {
                    self.release_loupe();
                    return;
                }
                if is_space && !pressed {
                    if self.space_held {
                        self.space_held = false;
                        self.transform.is_panning = self.mouse_left_down
                            && self.current_image.is_some()
                            && canvas_tool(self.transform.is_cropping, self.heal.active, false)
                                == CanvasTool::Pan;
                        self.update_cursor_icon();
                        if space_tap_fits(self.space_dragged, shortcuts_blocked) {
                            if self.compare.is_active() {
                                self.compare_fit();
                            } else {
                                self.fit_to_view();
                            }
                        }
                        self.space_dragged = false;
                    }
                    return;
                }
                if pressed
                    && !text_input_owns_event
                    && escape_press_reaches_app(repeat, egui_popup_open)
                    && matches!(&logical_key, Key::Named(NamedKey::Escape))
                    && !self.show_about
                    && !self.show_update
                    && !self.show_preferences
                    && !self.show_file_associations
                    && self.print_dialog.is_some()
                {
                    self.close_print_dialog();
                    self.request_redraw();
                    return;
                }
                if pressed
                    && !text_input_owns_event
                    && escape_press_reaches_app(repeat, egui_popup_open)
                    && matches!(&logical_key, Key::Named(NamedKey::Escape))
                    && !self.show_about
                    && !self.show_update
                    && !self.show_preferences
                    && !self.show_file_associations
                    && self.print_dialog.is_none()
                    && self.resize_dialog.is_some()
                {
                    self.close_resize_dialog();
                    self.request_redraw();
                    return;
                }
                if pressed
                    && !text_input_owns_event
                    && escape_press_reaches_app(repeat, egui_popup_open)
                    && matches!(&logical_key, Key::Named(NamedKey::Escape))
                    && !self.show_about
                    && !self.show_update
                    && !self.show_preferences
                    && !self.show_file_associations
                    && self.print_dialog.is_none()
                    && self.resize_dialog.is_none()
                    && self.pending_save.is_none()
                    && self.pending_rating_write.is_none()
                {
                    match escape_action(self.escape_context()) {
                        EscapeAction::CloseContextMenu => {
                            self.context_menu_pos = None;
                            self.request_redraw();
                            return;
                        }
                        EscapeAction::CancelCrop => {
                            self.cancel_crop();
                            return;
                        }
                        EscapeAction::LeaveHeal => {
                            self.toggle_heal_mode();
                            return;
                        }
                        EscapeAction::LeaveCompare => {
                            self.leave_two_up_compare();
                            return;
                        }
                        EscapeAction::LeaveMosaic => {
                            self.leave_full_image_mosaic();
                            return;
                        }
                        EscapeAction::ClearRatingFilter => {
                            self.set_rating_filter(RatingFilter::All);
                            return;
                        }
                        EscapeAction::LeaveFullscreen => {
                            self.toggle_fullscreen();
                            return;
                        }
                        EscapeAction::None => {}
                    }
                }
                if shortcuts_blocked {
                    return;
                }
                let help_blocked = self.transform.is_cropping || self.heal.active;
                if pressed
                    && !repeat
                    && crate::keyboard_route::opens_keyboard_shortcuts(
                        &logical_key,
                        self.modifiers,
                        help_blocked,
                    )
                {
                    self.show_keyboard_shortcuts_panel();
                    return;
                }
                // Space: hold = temporary hand tool; tap (no drag) = fit.
                if is_space {
                    if space_press_starts_hold(self.space_held) {
                        if self.heal.painting {
                            self.finish_heal_stroke();
                        }
                        self.transform.crop_start = None;
                        self.space_held = true;
                        self.space_dragged = false;
                        self.transform.is_panning =
                            self.mouse_left_down && self.current_image.is_some();
                        self.update_cursor_icon();
                    }
                    return;
                }
                if !pressed {
                    return;
                }
                if repeat
                    && !repeated_viewer_action_allowed(&logical_key, self.transform.is_cropping)
                {
                    return;
                }
                if is_fullscreen_toggle_key(&logical_key, self.modifiers) {
                    self.toggle_fullscreen();
                    return;
                }
                if is_loupe_trigger_key(&logical_key, self.modifiers)
                    && !self.compare.is_active()
                    && !self.mosaic.is_active()
                    && !self.transform.is_cropping
                    && !self.heal.active
                {
                    self.start_loupe();
                    return;
                }
                if self.compare.is_active() {
                    match logical_key {
                        Key::Character(c)
                            if c.eq_ignore_ascii_case("e")
                                && single_key_shortcut_allowed(self.modifiers)
                                && !self.modifiers.shift_key() =>
                        {
                            self.toggle_clipping_zebras();
                        }
                        Key::Character(c)
                            if c.eq_ignore_ascii_case("p")
                                && single_key_shortcut_allowed(self.modifiers)
                                && !self.modifiers.shift_key() =>
                        {
                            self.toggle_focus_peaking();
                        }
                        Key::Character(c)
                            if c.eq_ignore_ascii_case("c")
                                && primary_modifier_pressed(self.modifiers)
                                && !self.modifiers.shift_key() =>
                        {
                            self.copy_compare_focused_image();
                        }
                        Key::Character(c)
                            if c.eq_ignore_ascii_case("c")
                                && self.modifiers.shift_key()
                                && !primary_modifier_pressed(self.modifiers) =>
                        {
                            self.leave_two_up_compare();
                        }
                        Key::Character(c)
                            if c.eq_ignore_ascii_case("g")
                                && self.modifiers.shift_key()
                                && !primary_modifier_pressed(self.modifiers) =>
                        {
                            self.toggle_full_image_mosaic();
                        }
                        Key::Named(NamedKey::Tab) if compare_tab_switches_pane(self.modifiers) => {
                            self.toggle_compare_focus();
                        }
                        Key::Named(NamedKey::Enter | NamedKey::ArrowDown) => {
                            self.open_focused_compare_photo();
                        }
                        Key::Named(NamedKey::ArrowRight | NamedKey::PageDown) => {
                            self.step_compare_focused(1);
                        }
                        Key::Named(NamedKey::ArrowLeft | NamedKey::PageUp) => {
                            self.step_compare_focused(-1);
                        }
                        Key::Named(NamedKey::Home) => self.jump_compare_focused(false),
                        Key::Named(NamedKey::End) => self.jump_compare_focused(true),
                        Key::Character(c)
                            if c == "0" && primary_modifier_pressed(self.modifiers) =>
                        {
                            self.compare_fit();
                        }
                        Key::Character(c)
                            if c == "1" && primary_modifier_pressed(self.modifiers) =>
                        {
                            self.compare_actual_size();
                        }
                        Key::Character(c)
                            if (c == "+" || c == "=")
                                && (primary_modifier_pressed(self.modifiers)
                                    || single_key_shortcut_allowed(self.modifiers)) =>
                        {
                            self.compare_step_zoom(1.15);
                        }
                        Key::Character(c)
                            if (c == "-" || c == "_")
                                && (primary_modifier_pressed(self.modifiers)
                                    || single_key_shortcut_allowed(self.modifiers)) =>
                        {
                            self.compare_step_zoom(1.0 / 1.15);
                        }
                        Key::Character(c)
                            if c.eq_ignore_ascii_case("u")
                                && single_key_shortcut_allowed(self.modifiers) =>
                        {
                            self.undo_trash();
                        }
                        Key::Character(c)
                            if (c.eq_ignore_ascii_case("c")
                                || c.eq_ignore_ascii_case("j")
                                || c.eq_ignore_ascii_case("r")
                                || c.eq_ignore_ascii_case("l")
                                || c.eq_ignore_ascii_case("h")
                                || c.eq_ignore_ascii_case("v"))
                                && single_key_shortcut_allowed(self.modifiers) =>
                        {
                            self.show_toast(
                                self.language
                                    .localize(tr!("Leave two-up compare before editing")),
                            );
                        }
                        Key::Character(c) if single_key_shortcut_allowed(self.modifiers) => {
                            if let Some(assignment) = rating_assignment_for_key(c.as_str(), repeat)
                            {
                                self.request_rating_assignment(assignment);
                            }
                        }
                        key if is_trash_shortcut_key(&key) => {
                            match deletion_shortcut(self.modifiers.shift_key()) {
                                DeletionShortcut::PermanentDelete => {
                                    self.permanent_delete_current();
                                }
                                DeletionShortcut::Trash => self.trash_current(),
                            }
                            self.request_redraw();
                        }
                        _ => {}
                    }
                    return;
                }
                if self.mosaic.is_active() {
                    match logical_key {
                        Key::Character(c)
                            if c.eq_ignore_ascii_case("c")
                                && self.modifiers.shift_key()
                                && !primary_modifier_pressed(self.modifiers) =>
                        {
                            self.toggle_two_up_compare();
                        }
                        Key::Character(c)
                            if c.eq_ignore_ascii_case("g")
                                && self.modifiers.shift_key()
                                && !primary_modifier_pressed(self.modifiers) =>
                        {
                            self.leave_full_image_mosaic();
                        }
                        Key::Character(c)
                            if c.eq_ignore_ascii_case("u")
                                && single_key_shortcut_allowed(self.modifiers) =>
                        {
                            self.undo_trash();
                        }
                        Key::Named(NamedKey::Enter) => {
                            self.open_focused_mosaic_photo();
                        }
                        Key::Named(NamedKey::ArrowDown) => self.step_mosaic_density(false),
                        Key::Named(NamedKey::ArrowUp) => self.step_mosaic_density(true),
                        Key::Named(NamedKey::ArrowRight) => {
                            self.move_mosaic_focus(crate::mosaic::FocusDirection::Next);
                        }
                        Key::Named(NamedKey::ArrowLeft) => {
                            self.move_mosaic_focus(crate::mosaic::FocusDirection::Previous);
                        }
                        Key::Named(NamedKey::Home) => {
                            self.move_mosaic_focus(crate::mosaic::FocusDirection::First);
                        }
                        Key::Named(NamedKey::End) => {
                            self.move_mosaic_focus(crate::mosaic::FocusDirection::Last);
                        }
                        Key::Named(NamedKey::PageUp) => self.move_mosaic_page(-1),
                        Key::Named(NamedKey::PageDown) => self.move_mosaic_page(1),
                        key if is_trash_shortcut_key(&key) => {
                            match deletion_shortcut(self.modifiers.shift_key()) {
                                DeletionShortcut::PermanentDelete => {
                                    self.permanent_delete_current();
                                }
                                DeletionShortcut::Trash => self.trash_current(),
                            }
                            self.request_redraw();
                        }
                        _ => {}
                    }
                    return;
                }
                match logical_key {
                    Key::Character(c)
                        if (c == "o" || c == "O")
                            && primary_modifier_pressed(self.modifiers)
                            && self.modifiers.shift_key() =>
                    {
                        self.open_folder_dialog();
                    }
                    Key::Character(c)
                        if (c == "s" || c == "S")
                            && primary_modifier_pressed(self.modifiers)
                            && self.modifiers.shift_key() =>
                    {
                        self.save_as();
                    }
                    Key::Character(c)
                        if (c == "p" || c == "P")
                            && primary_modifier_pressed(self.modifiers)
                            && !self.modifiers.shift_key() =>
                    {
                        self.open_print_preview();
                    }
                    Key::Character(c)
                        if (c == "r" || c == "R")
                            && primary_modifier_pressed(self.modifiers)
                            && self.modifiers.shift_key() =>
                    {
                        self.open_resize_dialog();
                    }
                    Key::Character(c)
                        if (c == "o" || c == "O") && primary_modifier_pressed(self.modifiers) =>
                    {
                        self.open_image_dialog();
                    }
                    Key::Character(c)
                        if (c == "c" || c == "C")
                            && primary_modifier_pressed(self.modifiers)
                            && !self.modifiers.shift_key() =>
                    {
                        self.copy_current_image();
                    }
                    Key::Character(c)
                        if (c == "v" || c == "V") && primary_modifier_pressed(self.modifiers) =>
                    {
                        self.open_clipboard_path();
                    }
                    Key::Character(c)
                        if (c == "z" || c == "Z") && primary_modifier_pressed(self.modifiers) =>
                    {
                        if self.modifiers.shift_key() {
                            self.redo_edit();
                        } else {
                            self.undo_edit();
                        }
                    }
                    Key::Character(c)
                        if (c == "y" || c == "Y") && primary_modifier_pressed(self.modifiers) =>
                    {
                        self.redo_edit();
                    }
                    Key::Character(c) if (c == "0") && primary_modifier_pressed(self.modifiers) => {
                        self.fit_to_view();
                    }
                    Key::Character(c) if (c == "1") && primary_modifier_pressed(self.modifiers) => {
                        self.set_actual_size();
                    }
                    Key::Character(c)
                        if (c == "+" || c == "=") && primary_modifier_pressed(self.modifiers) =>
                    {
                        self.zoom_at_viewport_center(1.15);
                    }
                    Key::Character(c)
                        if (c == "-" || c == "_") && primary_modifier_pressed(self.modifiers) =>
                    {
                        self.zoom_at_viewport_center(1.0 / 1.15);
                    }
                    Key::Character(c) if single_key_shortcut_allowed(self.modifiers) => {
                        self.handle_single_key_shortcut(c.as_str());
                    }
                    Key::Named(NamedKey::Enter) if self.transform.is_cropping => {
                        self.apply_crop_rect();
                    }
                    Key::Named(NamedKey::ArrowRight) if self.transform.is_cropping => {
                        self.adjust_crop_from_keyboard(1.0, 0.0);
                    }
                    Key::Named(NamedKey::ArrowLeft) if self.transform.is_cropping => {
                        self.adjust_crop_from_keyboard(-1.0, 0.0);
                    }
                    Key::Named(NamedKey::ArrowDown) if self.transform.is_cropping => {
                        self.adjust_crop_from_keyboard(0.0, 1.0);
                    }
                    Key::Named(NamedKey::ArrowUp) if self.transform.is_cropping => {
                        self.adjust_crop_from_keyboard(0.0, -1.0);
                    }
                    Key::Named(NamedKey::ArrowUp) => self.toggle_full_image_mosaic(),
                    Key::Named(NamedKey::ArrowRight | NamedKey::PageDown) => self.navigate(1),
                    Key::Named(NamedKey::ArrowLeft | NamedKey::PageUp) => self.navigate(-1),
                    Key::Named(NamedKey::Home) => self.navigate(-999_999),
                    Key::Named(NamedKey::End) => self.navigate(999_999),
                    key if is_trash_shortcut_key(&key) => {
                        match deletion_shortcut(self.modifiers.shift_key()) {
                            DeletionShortcut::PermanentDelete => self.permanent_delete_current(),
                            DeletionShortcut::Trash => self.trash_current(),
                        }
                        self.request_redraw();
                    }
                    Key::Named(NamedKey::F5) => self.reload_current_image(),
                    _ => {}
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.resize(size.width, size.height);
                    renderer.window().request_redraw();
                }
                self.apply_interface_scale();
                self.observe_current_display();
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                self.apply_interface_scale();
                self.observe_current_display();
            }
            WindowEvent::Moved(_) => {
                self.observe_current_display();
            }
            WindowEvent::ThemeChanged(theme) => {
                self.refresh_system_accessibility();
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.set_mode(
                        self.theme_preference
                            .resolve(Some(theme), self.system_accessibility.high_contrast),
                    );
                    renderer.window().request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                if let Some(probe) = self.performance_probe.as_mut()
                    && probe.idle_until.is_some()
                {
                    probe.idle_redraws = probe.idle_redraws.saturating_add(1);
                }
                let mut ui_actions = Vec::new();
                self.toast.expire(Instant::now());
                self.constrain_pan();
                // Snapshot UI/transform state before exclusive borrow of the renderer.
                let scale_factor = self
                    .renderer
                    .as_ref()
                    .map_or(1.0, Renderer::ui_scale_factor);
                let (heal_stroke_screen, heal_cursor_screen, heal_brush_screen_radius) =
                    self.heal_overlay_geometry(scale_factor);
                let crop_screen = self
                    .crop_screen_rect()
                    .and_then(|rect| crate::view::physical_rect_to_logical(rect, scale_factor));
                let image_screen_rect = if self.compare.is_active() || self.mosaic.is_active() {
                    None
                } else {
                    self.image_screen_rect()
                        .and_then(|rect| crate::view::physical_rect_to_logical(rect, scale_factor))
                };
                let playlist_pos = self.playlist.as_ref().and_then(Playlist::catalog_position);
                let rating = self.playlist.as_ref().map_or_else(
                    || crate::ui::RatingUiState {
                        state: self.presented_rating,
                        capability: self.current_rating_capability,
                        write_busy: self.rating_write_worker.is_some(),
                        recovery_unsettled: self.rating_recovery_unsettled,
                        discovery_busy: self.rating_scan_worker.is_some(),
                        pending_disclosure: self
                            .pending_rating_write
                            .as_ref()
                            .map(|pending| pending.assignment),
                        ..crate::ui::RatingUiState::default()
                    },
                    |playlist| crate::ui::RatingUiState {
                        state: self.presented_rating,
                        capability: self.current_rating_capability,
                        filter: playlist.filter(),
                        write_busy: self.rating_write_worker.is_some(),
                        recovery_unsettled: self.rating_recovery_unsettled,
                        discovery_busy: self.rating_scan_worker.is_some(),
                        outside_filter: playlist.outside_filter(),
                        visible_position: playlist
                            .visible_position()
                            .map(|position| (position.saturating_add(1), playlist.visible_len())),
                        match_count: playlist.visible_len(),
                        current_catalog_index: playlist.catalog_index(),
                        folder_count: playlist.catalog_len_for_display(),
                        rated_count: playlist.rated_count(),
                        pending_disclosure: self
                            .pending_rating_write
                            .as_ref()
                            .map(|pending| pending.assignment),
                    },
                );
                if self.show_filmstrip_panel && self.filmstrip_panel_open {
                    self.request_thumbs_for_filmstrip();
                }
                self.poll_thumbnails();
                let filmstrip = if self.filmstrip_is_visible_now() {
                    self.filmstrip_entries()
                } else {
                    Vec::new()
                };
                let toast = self.toast.view();
                let preview_kind = self.preview_job.as_ref().map(|job| job.context().kind);
                let is_opening = image_open_in_progress(self.session.is_loading(), preview_kind);
                let is_loading = self.session.is_loading() || preview_kind.is_some();
                let load_error = self.session.load_error.clone();
                let decoder_detail = self.session.decoder_detail.clone();
                let load_retry_allowed = self.session.load_retry_allowed;
                let save_busy = self.save_job.is_some();
                let print_busy = self.print_export_job.is_some() || self.print_slot_job.is_some();
                let resize_busy =
                    self.resize_job.is_some() || preview_kind == Some(PresentationKind::Resized);
                let copy_busy = self.copy_job.is_some();
                let save_overwrite_pending = self.pending_save.is_some();
                let save_recovery_unsettled = self.save_recovery_unsettled;
                let crop_busy =
                    self.crop_job.is_some() || preview_kind == Some(PresentationKind::Cropped);
                let crop_recovery_unsettled = self.crop_recovery_unsettled;
                let preview_recovery_unsettled = self.preview_recovery_unsettled;
                let preview_load_retry_blocked = self.preview_load_retry_blocked;
                let curation_status = self.curation_worker.as_ref().map(|worker| {
                    worker.status(
                        self.language,
                        self.close_after_curation,
                        self.pending_trash.len(),
                    )
                });
                let trash_move_busy = self
                    .curation_worker
                    .as_ref()
                    .is_some_and(|worker| matches!(worker.context.kind(), CurationKind::Trash));
                let curation_recovery_status = self.curation_recovery.status(self.language);
                let restore_recovery_unsettled =
                    self.curation_recovery.contains(CurationKind::Restore);
                let folder_scan_busy = self.exclusive_folder_scan();
                let source_verification_busy = self.open_with_job.is_some();
                let path_str = self
                    .session
                    .presented_path
                    .as_deref()
                    .or(self.session.selected_path.as_deref())
                    .map(prefetch::privacy_safe_file_name);
                let selected_file_name = self
                    .session
                    .selected_path
                    .as_deref()
                    .map(prefetch::privacy_safe_file_name);
                let retain_exif = self.retain_exif;
                let theme_preference = self.theme_preference;
                let show_about = self.show_about;
                let show_keyboard_shortcuts = self.show_keyboard_shortcuts;
                let show_update = self.show_update;
                let show_preferences = self.show_preferences;
                let show_file_associations = self.show_file_associations;
                let print = self
                    .print_dialog
                    .as_ref()
                    .map(|dialog| dialog.to_ui(self.playlist.as_ref(), print_busy));
                let resize = self
                    .resize_dialog
                    .as_ref()
                    .map(|dialog| dialog.to_ui(self.language, resize_busy));
                let crop_guide = self.crop_guide;
                let view_guide = self.view_guide;
                let guide_orientation = self.guide_orientation;
                let folder_sort = self.folder_sort;
                let language_preference = self.language_preference;
                let language = self.language;
                let external_edit_pending = self.external_edit_pending;
                let source_gone = self.source_gone;
                let source_image_size = self
                    .current_image
                    .as_ref()
                    .map(|image| (image.width, image.height));
                let sequence_enabled = self.sequence_controls_enabled();
                let animation =
                    self.animation
                        .as_ref()
                        .map(|playback| crate::ui::AnimationUiInfo {
                            frame_index: playback.frame_index(),
                            frame_count: playback.frame_count(),
                            is_playing: playback.is_playing(),
                            can_previous: sequence_enabled && playback.can_step(-1),
                            can_next: sequence_enabled && playback.can_step(1),
                        });
                let pages = self.pages.as_ref().map(|cursor| crate::ui::PageUiInfo {
                    index: cursor.index(),
                    count: cursor.count(),
                    noun: cursor.kind().noun(),
                    can_previous: sequence_enabled && cursor.can_step(-1),
                    can_next: sequence_enabled && cursor.can_step(1),
                    visible_label: cursor.visible_copy(self.language),
                    accessibility_label: cursor.accessibility_copy(self.language),
                });
                let details = self.image_details.clone();
                let color_profile = self.current_image.as_ref().map(|image| image.color_profile);
                let decode_proof = self.opened_decode_proof;
                let is_cropping = self.transform.is_cropping;
                let crop_ratio = self.transform.crop_ratio;
                let custom_crop_ratio = self.custom_crop_ratio;
                let heal_busy = self.heal.is_busy();
                let heal_brush_radius = self.heal.brush_radius;
                let heal_feather_percent = self.heal.feather_percent;
                let heal_source = self
                    .heal
                    .refresh
                    .as_ref()
                    .map(|refresh| (refresh.candidate_index, refresh.candidate_count));
                let has_undo_edit = self.heal.history.can_undo();
                let has_redo_edit = self.heal.history.can_redo();
                let has_undo_trash = !self.last_trashed.is_empty();
                let has_unsaved_pixel_edits =
                    self.unsaved_crop || self.heal.history.has_applied_edits();
                let heal_painting = self.heal.painting;
                let is_panning =
                    self.transform.is_panning || (self.space_held && self.mouse_left_down);
                let bg_override = self.bg_override;
                let theme_mode = self.theme_preference.resolve(
                    self.renderer
                        .as_ref()
                        .and_then(|renderer| renderer.window().theme()),
                    self.system_accessibility.high_contrast,
                );
                let zoom_t = self.transform.zoom;
                let offset_x = self.transform.offset_x;
                let offset_y = self.transform.offset_y;
                let rot_steps = self.transform.rotation_steps;
                let flip_h = self.transform.flip_h;
                let flip_v = self.transform.flip_v;
                let crop_rect = self.transform.crop_rect;
                let dock = self.dock_input();
                let viewport_insets = crate::chrome::viewport_insets(
                    crate::chrome::DockViewModel::new(dock).layout(scale_factor),
                );
                let pixel_scale = self.renderer.as_ref().and_then(|renderer| {
                    let size = renderer.window_size();
                    let image = renderer.image_size()?;
                    let rotated90 = rot_steps.rem_euclid(2) != 0;
                    Some(
                        crate::view::fit_pixel_scale_for_mode(
                            (size.width, size.height),
                            image,
                            rotated90,
                            viewport_insets,
                            crate::view::FitLimit::for_view(
                                self.is_fullscreen,
                                self.cap_fit_at_actual_size,
                            ),
                        ) * zoom_t,
                    )
                });
                let image_viewport = self.renderer.as_ref().and_then(|renderer| {
                    let size = renderer.window_size();
                    crate::view::safe_viewport_rect((size.width, size.height), viewport_insets)
                });
                let logical_image_viewport =
                    image_viewport.and_then(|viewport| viewport.logical_bounds(scale_factor));
                let performance_image_path = self.session.presented_path.clone();
                let (mosaic_draws, mosaic_ui, compare_ui) = if self.compare.is_active() {
                    self.sync_compare_gpu();
                    let (draws, ui) = self.compare_frame_geometry(scale_factor);
                    (draws, None, ui)
                } else {
                    if self.mosaic.is_active() {
                        self.sync_mosaic_gpu();
                    }
                    let (draws, ui) = self.mosaic_frame_geometry(scale_factor);
                    (draws, ui, None)
                };
                let (save_path_text, save_path_error) = self.save_path_entry();
                let mut inspect_params = self.inspect.shader_params();
                if self.presented_reduced_from.is_some() {
                    inspect_params[0] = 0.0;
                    inspect_params[1] = 0.0;
                }
                let crop_straighten_effective_degrees = self.effective_straighten_degrees();
                inspect_params[3] = crop_straighten_effective_degrees.to_radians();
                self.ensure_presented_histogram();

                let Some(renderer) = self.renderer.as_mut() else {
                    return;
                };

                renderer.sync_image_background(bg_override, theme_mode);

                let placement = if mosaic_ui.is_none()
                    && compare_ui.is_none()
                    && let Some(size) = renderer.image_size()
                {
                    let win_size = renderer.window_size();
                    let rotated90 = rot_steps.rem_euclid(2) != 0;
                    let mut p = crate::view::fit_to_viewport_for_mode(
                        (win_size.width, win_size.height),
                        size,
                        rotated90,
                        viewport_insets,
                        crate::view::FitLimit::for_view(
                            self.is_fullscreen,
                            self.cap_fit_at_actual_size,
                        ),
                    );

                    p.scale[0] *= zoom_t;
                    p.scale[1] *= zoom_t;
                    p.offset[0] += offset_x;
                    p.offset[1] += offset_y;

                    p.uv_matrix = crate::view::uv_transform(rot_steps, flip_h, flip_v);

                    if let Some(cr) = crop_rect {
                        p.crop_rect = cr;
                    }
                    p.inspect_params = inspect_params;

                    Some(p)
                } else {
                    None
                };

                let img_size = renderer.image_size();
                let heal_supported =
                    image_is_fully_displayed(source_image_size, renderer.image_texture_size());
                let paired_raw_twin_name = self
                    .playlist
                    .as_ref()
                    .filter(|_| dock.show_image_info && !dock.immersive)
                    .and_then(|playlist| {
                        self.session
                            .presented_path
                            .as_deref()
                            .and_then(|path| playlist.raw_twin_for_path(path))
                    })
                    .map(prefetch::privacy_safe_file_name);
                let hidden_raw_twin_count = self
                    .playlist
                    .as_ref()
                    .map_or(0, Playlist::hidden_raw_twin_count);
                let frame = crate::ui::UiFrameOwned {
                    open_path_text: self.open_path_text.clone(),
                    open_path_error: self.open_path_error.clone().map(Localized::into_string),
                    save_path_text,
                    save_path_error,
                    dock,
                    retain_exif,
                    cap_fit_at_actual_size: self.cap_fit_at_actual_size,
                    advance_after_rating: self.advance_after_rating,
                    pair_raw_jpeg: self.pair_raw_jpeg,
                    paired_raw_twin_name,
                    hidden_raw_twin_count,
                    background_override: bg_override,
                    has_transparency: self.presented_has_transparency,
                    theme_preference,
                    theme_mode,
                    show_about,
                    show_keyboard_shortcuts,
                    show_update,
                    show_preferences,
                    show_file_associations,
                    print,
                    folder_sort,
                    language_preference,
                    language,
                    rating,
                    pending_rating_disclosure_name: self
                        .pending_rating_write
                        .as_ref()
                        .map(|pending| prefetch::privacy_safe_file_name(&pending.path)),
                    external_edit_pending,
                    source_gone,
                    file_path: path_str,
                    selected_file_name,
                    img_size,
                    embedded_preview: img_size.is_some()
                        && self
                            .session
                            .presented_path
                            .as_deref()
                            .is_some_and(crate::fs::is_embedded_preview_candidate),
                    reduced_preview: self.presented_reduced_from.is_some(),
                    animation,
                    pages,
                    details,
                    color_profile,
                    decode_proof,
                    display_output: crate::display_state::output_status(
                        self.display_monitor.as_ref(),
                        self.display_hints,
                        self.display_profile_usable,
                    ),
                    is_cropping,
                    crop_ratio,
                    custom_crop_ratio,
                    heal_supported,
                    heal_busy,
                    heal_painting,
                    heal_brush_radius,
                    heal_feather_percent,
                    heal_source,
                    has_undo_edit,
                    has_redo_edit,
                    has_undo_trash,
                    has_unsaved_pixel_edits,
                    restore_recovery_unsettled,
                    removal_recovery_unsettled: self
                        .curation_recovery
                        .contains(CurationKind::Trash)
                        || self
                            .curation_recovery
                            .contains(CurationKind::PermanentDelete),
                    is_panning,
                    space_held: self.space_held,
                    is_loading,
                    is_opening,
                    load_error,
                    decoder_detail,
                    load_retry_allowed,
                    save_busy,
                    print_busy,
                    resize_busy,
                    copy_busy,
                    save_overwrite_pending,
                    save_recovery_unsettled,
                    crop_busy,
                    crop_recovery_unsettled,
                    preview_recovery_unsettled,
                    preview_load_retry_blocked,
                    curation_status,
                    trash_move_busy,
                    curation_recovery_status,
                    folder_scan_busy,
                    source_verification_busy,
                    playlist_pos,
                    pixel_scale: pixel_scale.unwrap_or(0.0),
                    toast,
                    mosaic: mosaic_ui,
                    compare: compare_ui,
                    filmstrip,
                    crop_screen,
                    image_screen_rect,
                    crop_uv: crop_rect,
                    crop_straighten_degrees: self.transform.crop_straighten_degrees,
                    crop_straighten_effective_degrees,
                    crop_swaps_axes: rot_steps.rem_euclid(2) != 0,
                    crop_guide,
                    view_guide,
                    guide_orientation,
                    histogram: self.presented_histogram.get().cloned().flatten(),
                    clipping_zebras: self.inspect.clipping_zebras,
                    focus_peaking: self.inspect.focus_peaking,
                    loupe_active: self.loupe.is_active(),
                    resize,
                    image_viewport: logical_image_viewport,
                    heal_stroke_screen,
                    heal_cursor_screen,
                    heal_brush_screen_radius,
                    context_menu_pos: self.context_menu_pos,
                };

                let frame_output =
                    renderer.render(event_loop, placement, image_viewport, &mosaic_draws, |ui| {
                        ui_actions = crate::ui::render(ui, &frame);
                    });
                match frame_output.result {
                    FrameResult::Presented | FrameResult::Skipped => {}
                    FrameResult::NeedsReconfigure => renderer.reconfigure(),
                }
                if let Some(repaint_after) = frame_output.repaint_after {
                    self.egui_repaint_at = repaint_deadline(Instant::now(), repaint_after);
                }
                if frame_output.presented_single_image {
                    self.session.single_frame_presented = true;
                }
                if self.trash_frame.is_some()
                    && (frame_output.presented_single_image
                        || frame_output.result == FrameResult::Presented)
                {
                    if self.compare.is_active()
                        || self.mosaic.is_active()
                        || self.session.load_error.is_some()
                    {
                        self.trash_frame = None;
                    } else {
                        let ready = frame_output.presented_single_image
                            && self.current_image.is_some()
                            && self.session.selected_path.is_some()
                            && self.session.selected_path == performance_image_path;
                        if let Some(report) = TrashFrameTiming::observe(
                            &mut self.trash_frame,
                            self.session.generation.load(Ordering::Acquire),
                            ready.then_some(self.presented_reduced_from.is_none()),
                            self.prefetch
                                .bytes_with_displayed(self.current_image.as_deref()),
                            Instant::now(),
                        ) {
                            log::info!("{report}");
                        }
                    }
                }
                // A placement can be clipped away. Only credit a frame
                // for which the renderer actually drew the single photo.
                let presented = performance_image_path
                    .as_deref()
                    .filter(|_| frame_output.presented_single_image);
                if frame_output.result == FrameResult::Presented
                    && let Some(probe) = self.performance_probe.as_mut()
                {
                    let now = Instant::now();
                    probe.record_window_ready(now);
                    if let Some(path) = presented {
                        probe.record_presented_image(path, now);
                    }
                }
                if frame_output.result == FrameResult::Presented
                    && let Some(probe) = self.busy_latency_probe.as_mut()
                {
                    let now = Instant::now();
                    let post_release_ready = matches!(
                        probe.phase,
                        crate::busy_latency::BusyProbePhase::VerifyingPostRelease { wait_until, .. }
                            if now >= wait_until
                    ) && probe.rendezvous.held_now() == 0
                        && self.thumbnail_schedule.is_idle();
                    let step_done = probe.observe_presented_frame(
                        presented,
                        self.session.selected_path.as_deref(),
                        self.session.is_loading() || self.preview_job.is_some(),
                        presented.and(self.current_image.as_deref()).map(|image| {
                            crate::busy_latency::MarkerFrame {
                                image,
                                reduced_from: self.presented_reduced_from,
                            }
                        }),
                        now,
                        post_release_ready,
                    );
                    if step_done {
                        let mode = probe.config.mode;
                        if matches!(
                            mode,
                            crate::busy_latency::BusyLatencyMode::FastAbc
                                | crate::busy_latency::BusyLatencyMode::FolderSwitch
                        ) {
                            if let crate::busy_latency::BusyProbePhase::WaitingStep {
                                target_path,
                                expected_id,
                                superseded_path,
                                forbidden_ids,
                                ..
                            } = probe.phase.clone()
                            {
                                probe.phase =
                                    crate::busy_latency::BusyProbePhase::VerifyingPostRelease {
                                        target_path,
                                        expected_id,
                                        superseded_path,
                                        forbidden_ids,
                                        wait_until: now + Duration::from_millis(30),
                                        post_release_frame_seen: false,
                                    };
                                let _ = schedule_performance_wake(
                                    self.event_proxy.clone(),
                                    "viewr-busy-post-release",
                                    now + Duration::from_millis(35),
                                );
                            }
                        } else {
                            probe.phase = crate::busy_latency::BusyProbePhase::ReadyForNextStep;
                            let _ = self.event_proxy.send_event(UserEvent::Wake);
                        }
                    }
                }

                let mut save_overwrite_owns_dispatch = false;
                let mut rating_disclosure_owns_dispatch = false;
                let mut print_modal_owns_dispatch = false;
                let mut resize_modal_owns_dispatch = false;
                let mut update_modal_owns_dispatch = false;
                let mut about_modal_owns_dispatch = false;
                let mut keyboard_shortcuts_modal_owns_dispatch = false;
                let mut preferences_modal_owns_dispatch = false;
                let mut file_associations_modal_owns_dispatch = false;
                for action in ui_actions {
                    if !modal_dispatch_allows(
                        &mut save_overwrite_owns_dispatch,
                        self.pending_save.is_some(),
                        &action,
                        crate::ui::save_overwrite_action_allowed,
                    ) {
                        continue;
                    }
                    if !modal_dispatch_allows(
                        &mut rating_disclosure_owns_dispatch,
                        self.pending_rating_write.is_some(),
                        &action,
                        crate::ui::rating_disclosure_action_allowed,
                    ) {
                        continue;
                    }
                    if !modal_dispatch_allows(
                        &mut print_modal_owns_dispatch,
                        self.print_dialog.is_some(),
                        &action,
                        crate::ui::print_modal_action_allowed,
                    ) {
                        continue;
                    }
                    if !modal_dispatch_allows(
                        &mut resize_modal_owns_dispatch,
                        self.resize_dialog.is_some(),
                        &action,
                        crate::ui::resize_modal_action_allowed,
                    ) {
                        continue;
                    }
                    if !modal_dispatch_allows(
                        &mut update_modal_owns_dispatch,
                        self.show_update,
                        &action,
                        crate::ui::update_modal_action_allowed,
                    ) {
                        continue;
                    }
                    if !modal_dispatch_allows(
                        &mut about_modal_owns_dispatch,
                        self.show_about,
                        &action,
                        crate::ui::about_modal_action_allowed,
                    ) {
                        continue;
                    }
                    if !modal_dispatch_allows(
                        &mut keyboard_shortcuts_modal_owns_dispatch,
                        self.show_keyboard_shortcuts,
                        &action,
                        crate::ui::keyboard_shortcuts_modal_action_allowed,
                    ) {
                        continue;
                    }
                    if !modal_dispatch_allows(
                        &mut preferences_modal_owns_dispatch,
                        self.show_preferences,
                        &action,
                        crate::ui::preferences_modal_action_allowed,
                    ) {
                        continue;
                    }
                    if !modal_dispatch_allows(
                        &mut file_associations_modal_owns_dispatch,
                        self.show_file_associations,
                        &action,
                        crate::ui::file_associations_modal_action_allowed,
                    ) {
                        continue;
                    }
                    match action {
                        crate::ui::UiAction::Exit => self.request_close(event_loop),
                        crate::ui::UiAction::SetOpenPathText(text) => {
                            self.open_path_text = text;
                            self.open_path_error = None;
                        }
                        crate::ui::UiAction::OpenEnteredPath => self.open_entered_path(),
                        crate::ui::UiAction::SetSavePathText(text) => {
                            self.save_path_text = text;
                            self.save_path_edited_for =
                                self.current_loaded_path().map(Path::to_owned);
                            self.save_path_error = None;
                        }
                        crate::ui::UiAction::SaveEnteredPath => self.save_entered_path(),
                        crate::ui::UiAction::Open => {
                            self.open_image_dialog();
                        }
                        crate::ui::UiAction::OpenFolder => self.open_folder_dialog(),
                        crate::ui::UiAction::PastePath => self.open_clipboard_path(),
                        crate::ui::UiAction::CopyImage => {
                            self.context_menu_pos = None;
                            self.copy_current_image();
                        }
                        crate::ui::UiAction::Reload => self.reload_current_image(),
                        crate::ui::UiAction::OpenWith => self.open_current_with(),
                        crate::ui::UiAction::SaveAs => self.save_as(),
                        crate::ui::UiAction::ShowPrint => self.open_print_preview(),
                        crate::ui::UiAction::ShowResize => self.open_resize_dialog(),
                        action @ (crate::ui::UiAction::CloseResize
                        | crate::ui::UiAction::ResizeSetWidthText(_)
                        | crate::ui::UiAction::ResizeSetHeightText(_)
                        | crate::ui::UiAction::ResizeSetLockAspect(_)
                        | crate::ui::UiAction::ResizeApplyPercent(_)
                        | crate::ui::UiAction::ResizeSetFilter(_)
                        | crate::ui::UiAction::ApplyResize) => {
                            self.handle_resize_ui_action(action);
                        }
                        crate::ui::UiAction::SetCropGuide(guide) => {
                            self.crop_guide = guide;
                            self.request_redraw();
                        }
                        crate::ui::UiAction::SetViewGuide(guide) => {
                            self.view_guide = guide;
                            self.request_redraw();
                        }
                        crate::ui::UiAction::FlipGuideOrientation => {
                            self.flip_composition_guide();
                        }
                        crate::ui::UiAction::ToggleClippingZebras => {
                            self.toggle_clipping_zebras();
                        }
                        crate::ui::UiAction::ToggleFocusPeaking => {
                            self.toggle_focus_peaking();
                        }
                        action @ (crate::ui::UiAction::ClosePrint
                        | crate::ui::UiAction::PrintSetMultiPhoto(_)
                        | crate::ui::UiAction::PrintSetStock(_)
                        | crate::ui::UiAction::PrintSetCustomPaperText(_, _)
                        | crate::ui::UiAction::PrintSetOrientation(_)
                        | crate::ui::UiAction::PrintSetSizing(_)
                        | crate::ui::UiAction::PrintSetUnit(_)
                        | crate::ui::UiAction::PrintSetExactDimensionsText(_, _)
                        | crate::ui::UiAction::PrintSetLockAspect(_)
                        | crate::ui::UiAction::PrintSelectSlot(_)
                        | crate::ui::UiAction::PrintSetSlotOffset(_, _, _)
                        | crate::ui::UiAction::PrintAddCurrentSlot
                        | crate::ui::UiAction::PrintAddNextFolderSlot
                        | crate::ui::UiAction::PrintRemoveSlot(_)
                        | crate::ui::UiAction::PrintSetGapText(_)
                        | crate::ui::UiAction::PrintSetTrimMarks(_)
                        | crate::ui::UiAction::PrintOmitTrimMarks
                        | crate::ui::UiAction::PrintSubmit
                        | crate::ui::UiAction::PrintExportPdf
                        | crate::ui::UiAction::PrintSoftProofOff
                        | crate::ui::UiAction::PrintSoftProofGrayscale
                        | crate::ui::UiAction::PrintSoftProofLoadIcc
                        | crate::ui::UiAction::PrintSoftProofSetIntent(_)
                        | crate::ui::UiAction::PrintSoftProofSetGamutWarning(_)) => {
                            self.handle_print_ui_action(action);
                        }
                        crate::ui::UiAction::ConfirmSaveOverwrite => {
                            self.confirm_save_overwrite();
                        }
                        crate::ui::UiAction::CancelSaveOverwrite => {
                            self.cancel_save_overwrite();
                        }
                        crate::ui::UiAction::Trash => {
                            self.trash_current();
                            if let Some(r) = self.renderer.as_mut() {
                                r.window().request_redraw();
                            }
                        }
                        crate::ui::UiAction::PermanentDelete => {
                            self.permanent_delete_current();
                            if let Some(r) = self.renderer.as_mut() {
                                r.window().request_redraw();
                            }
                        }
                        crate::ui::UiAction::UndoTrash => {
                            self.undo_trash();
                            if let Some(r) = self.renderer.as_mut() {
                                r.window().request_redraw();
                            }
                        }
                        crate::ui::UiAction::SetBackground(bg) => {
                            self.bg_override = bg;
                            if let Some(r) = self.renderer.as_mut() {
                                r.window().request_redraw();
                            }
                        }
                        crate::ui::UiAction::SetTheme(preference) => {
                            self.theme_preference = preference;
                            let save_error = crate::theme::save_preference(preference).err();
                            if let Some(renderer) = self.renderer.as_mut() {
                                renderer.window().set_theme(preference.window_theme());
                                let mode = preference.resolve(
                                    renderer.window().theme(),
                                    self.system_accessibility.high_contrast,
                                );
                                renderer.set_mode(mode);
                                renderer.window().request_redraw();
                            }
                            if let Some(error) = save_error {
                                log::warn!(
                                    "appearance preference save failed: {}",
                                    error.diagnostic_name()
                                );
                                self.show_toast(
                                    self.language.localize(appearance_save_failure_message()),
                                );
                            }
                        }
                        crate::ui::UiAction::SetLanguage(preference) => {
                            self.set_language(preference);
                        }
                        crate::ui::UiAction::SetFolderSort(sort) => {
                            self.set_folder_sort(sort);
                        }
                        crate::ui::UiAction::ShowAbout => {
                            self.show_about = true;
                            self.show_keyboard_shortcuts = false;
                            self.show_update = false;
                            self.show_preferences = false;
                            self.show_file_associations = false;
                            self.request_redraw();
                        }
                        crate::ui::UiAction::CloseAbout => {
                            self.show_about = false;
                            self.request_redraw();
                        }
                        crate::ui::UiAction::ShowKeyboardShortcuts => {
                            self.show_keyboard_shortcuts_panel();
                        }
                        crate::ui::UiAction::CloseKeyboardShortcuts => {
                            self.show_keyboard_shortcuts = false;
                            self.request_redraw();
                        }
                        crate::ui::UiAction::ShowUpdate => {
                            self.show_update = true;
                            self.show_about = false;
                            self.show_keyboard_shortcuts = false;
                            self.show_preferences = false;
                            self.show_file_associations = false;
                            self.request_redraw();
                        }
                        crate::ui::UiAction::CloseUpdate => {
                            self.show_update = false;
                            self.request_redraw();
                        }
                        crate::ui::UiAction::ShowPreferences => {
                            self.show_preferences = true;
                            self.show_about = false;
                            self.show_keyboard_shortcuts = false;
                            self.show_update = false;
                            self.show_file_associations = false;
                            self.request_redraw();
                        }
                        crate::ui::UiAction::ClosePreferences => {
                            self.show_preferences = false;
                            self.request_redraw();
                        }
                        crate::ui::UiAction::ShowFileAssociations => {
                            self.show_file_associations = true;
                            self.show_about = false;
                            self.show_keyboard_shortcuts = false;
                            self.show_update = false;
                            self.show_preferences = false;
                            self.request_redraw();
                        }
                        crate::ui::UiAction::CloseFileAssociations => {
                            self.show_file_associations = false;
                            self.request_redraw();
                        }
                        crate::ui::UiAction::AssignRating(assignment) => {
                            self.request_rating_assignment(assignment);
                        }
                        crate::ui::UiAction::SetRatingFilter(filter) => {
                            self.set_rating_filter(filter);
                        }
                        crate::ui::UiAction::ConfirmRatingDisclosure => {
                            self.confirm_rating_disclosure();
                        }
                        crate::ui::UiAction::CancelRatingDisclosure => {
                            self.cancel_rating_disclosure();
                        }
                        crate::ui::UiAction::ShowAllRatings => {
                            self.set_rating_filter(RatingFilter::All);
                        }
                        crate::ui::UiAction::ToggleImageInfo => {
                            self.show_image_info = !self.show_image_info;
                            if let Some(renderer) = self.renderer.as_ref() {
                                renderer.window().request_redraw();
                            }
                        }
                        crate::ui::UiAction::ToggleToolsPanelVisibility => {
                            self.show_tools_panel = !self.show_tools_panel;
                            if let Some(renderer) = self.renderer.as_ref() {
                                renderer.window().request_redraw();
                            }
                        }
                        crate::ui::UiAction::ToggleToolsPanelExpansion => {
                            self.tools_panel_open = !self.tools_panel_open;
                            if let Some(renderer) = self.renderer.as_ref() {
                                renderer.window().request_redraw();
                            }
                        }
                        crate::ui::UiAction::ToggleFilmstripPanelVisibility => {
                            self.show_filmstrip_panel = !self.show_filmstrip_panel;
                            if self.show_filmstrip_panel && self.filmstrip_panel_open {
                                self.request_thumbs_for_filmstrip();
                            }
                            if let Some(renderer) = self.renderer.as_ref() {
                                renderer.window().request_redraw();
                            }
                        }
                        crate::ui::UiAction::ToggleFilmstripPanelExpansion => {
                            self.filmstrip_panel_open = !self.filmstrip_panel_open;
                            if self.show_filmstrip_panel && self.filmstrip_panel_open {
                                self.request_thumbs_for_filmstrip();
                            }
                            if let Some(renderer) = self.renderer.as_ref() {
                                renderer.window().request_redraw();
                            }
                        }
                        crate::ui::UiAction::SetToolsPanelSide(side) => {
                            self.tools_panel_side = side;
                            if let Some(renderer) = self.renderer.as_ref() {
                                renderer.window().request_redraw();
                            }
                        }
                        crate::ui::UiAction::SetImageInfoSide(side) => {
                            self.image_info_side = side;
                            if let Some(renderer) = self.renderer.as_ref() {
                                renderer.window().request_redraw();
                            }
                        }
                        crate::ui::UiAction::ToggleRetainExif => {
                            self.retain_exif = !self.retain_exif;
                            self.show_toast(self.language.localize(if self.retain_exif {
                                tr!("Saved copies will keep camera metadata (session only)")
                            } else {
                                tr!("Saved copies will strip camera metadata (default)")
                            }));
                        }
                        crate::ui::UiAction::ToggleAdvanceAfterRating => {
                            self.advance_after_rating = !self.advance_after_rating;
                            self.show_toast(self.language.localize(if self.advance_after_rating {
                                tr!("Advance after rating is on for this session")
                            } else {
                                tr!("Advance after rating is off")
                            }));
                        }
                        crate::ui::UiAction::TogglePairRawJpeg => {
                            self.toggle_pair_raw_jpeg();
                        }
                        crate::ui::UiAction::ToggleCapFitAtActualSize => {
                            self.cap_fit_at_actual_size = !self.cap_fit_at_actual_size;
                            self.fit_to_view();
                            self.show_toast(self.language.localize(
                                if self.cap_fit_at_actual_size {
                                    tr!("Fit leaves a small photo at actual size (session only)")
                                } else {
                                    tr!("Fit fills the window (default)")
                                },
                            ));
                        }
                        crate::ui::UiAction::ToggleAnimationPlayback => {
                            self.toggle_animation_playback();
                        }
                        crate::ui::UiAction::StepSequence(delta) => {
                            self.step_sequence(delta);
                        }
                        crate::ui::UiAction::RetryLoad => {
                            self.retry_current_image_load();
                        }
                        crate::ui::UiAction::RotateCw => {
                            self.rotate_current(1);
                        }
                        crate::ui::UiAction::RotateCcw => {
                            self.rotate_current(-1);
                        }
                        crate::ui::UiAction::FlipH => {
                            self.flip_current_horizontally();
                        }
                        crate::ui::UiAction::FlipV => {
                            self.flip_current_vertically();
                        }
                        crate::ui::UiAction::ToggleFullscreen => {
                            self.toggle_fullscreen();
                        }
                        crate::ui::UiAction::ToggleMosaic => {
                            self.toggle_full_image_mosaic();
                        }
                        crate::ui::UiAction::OpenMosaicPhoto(index) => {
                            self.open_mosaic_photo(index);
                        }
                        crate::ui::UiAction::ToggleCompare => {
                            self.toggle_two_up_compare();
                        }
                        crate::ui::UiAction::FocusCompareSide(side) => {
                            self.focus_compare_side(side);
                        }
                        crate::ui::UiAction::FitToView => self.fit_to_view(),
                        crate::ui::UiAction::ActualSize => self.set_actual_size(),
                        crate::ui::UiAction::ZoomIn => self.zoom_at_viewport_center(1.15),
                        crate::ui::UiAction::ZoomOut => {
                            self.zoom_at_viewport_center(1.0 / 1.15);
                        }
                        crate::ui::UiAction::NavigateTo(i) => self.navigate_to(i),
                        crate::ui::UiAction::ToggleCrop => {
                            self.toggle_crop_mode();
                        }
                        crate::ui::UiAction::ApplyCrop => {
                            self.apply_crop_rect();
                        }
                        crate::ui::UiAction::CancelCrop => {
                            self.cancel_crop();
                        }
                        crate::ui::UiAction::SetCropRatio(r) => {
                            self.set_crop_ratio(r);
                        }
                        crate::ui::UiAction::SetCustomCropRatio(width, height) => {
                            self.custom_crop_ratio = (width.max(1), height.max(1));
                        }
                        crate::ui::UiAction::SwapCropRatio => {
                            self.swap_crop_ratio();
                        }
                        crate::ui::UiAction::SetCropStraighten(degrees) => {
                            self.set_crop_straighten(degrees);
                        }
                        crate::ui::UiAction::ResetCropStraighten => {
                            self.set_crop_straighten(0.0);
                        }
                        crate::ui::UiAction::MoveCrop { pointer, delta } => {
                            self.move_crop_from_logical_pointer(pointer, delta);
                        }
                        crate::ui::UiAction::ResizeCrop {
                            handle_center,
                            pointer,
                        } => {
                            self.resize_crop_from_logical_pointer(handle_center, pointer);
                        }
                        crate::ui::UiAction::ToggleHeal => self.toggle_heal_mode(),
                        crate::ui::UiAction::CloseContextMenu => {
                            self.context_menu_pos = None;
                        }
                        crate::ui::UiAction::SetHealBrushRadius(radius) => {
                            self.set_heal_brush_radius(radius);
                        }
                        crate::ui::UiAction::SetHealFeather(percent) => {
                            self.set_heal_feather(percent);
                        }
                        crate::ui::UiAction::RefreshHealSource => {
                            self.refresh_heal_source();
                        }
                        crate::ui::UiAction::UndoEdit => self.undo_edit(),
                        crate::ui::UiAction::RedoEdit => self.redo_edit(),
                    }
                }
            }
            _ => {}
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        let _ = event_loop;
        match event {
            UserEvent::OpenFile(path) => {
                if self.show_about
                    || self.show_keyboard_shortcuts
                    || self.show_update
                    || self.show_preferences
                    || self.show_file_associations
                    || self.print_dialog.is_some()
                    || self.resize_dialog.is_some()
                    || self.pending_save.is_some()
                    || self.pending_rating_write.is_some()
                {
                    return;
                }
                self.open_path_request(path);
            }
            UserEvent::Wake => {}
            #[cfg(target_os = "linux")]
            UserEvent::NativeDrawableLost => {
                self.renderer = None;
                self.request_close(event_loop);
            }
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            UserEvent::AccessKit(event) => {
                let Some(renderer) = self.renderer.as_mut() else {
                    return;
                };
                if event.window_id != renderer.window().id() {
                    return;
                }
                match event.window_event {
                    accesskit_winit::WindowEvent::InitialTreeRequested => {
                        renderer.egui_ctx.enable_accesskit();
                        renderer.window().request_redraw();
                    }
                    accesskit_winit::WindowEvent::ActionRequested(request) => {
                        renderer.queue_accessibility_action(request);
                        renderer.window().request_redraw();
                    }
                    accesskit_winit::WindowEvent::AccessibilityDeactivated => {
                        renderer.egui_ctx.disable_accesskit();
                    }
                }
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.poll_background_jobs(event_loop);

        if self.renderer.is_none() {
            event_loop.set_control_flow(ControlFlow::Wait);
            if self.rating_write_worker.is_none()
                && self.curation_worker.is_none()
                && self.save_job.is_none()
                && self.print_export_job.is_none()
            {
                event_loop.exit();
            }
            return;
        }

        if self.poll_folder_scan()
            && let Some(renderer) = self.renderer.as_ref()
        {
            renderer.window().request_redraw();
        }

        self.advance_animation(Instant::now());

        self.advance_performance_probe(event_loop);
        self.advance_busy_latency_probe(event_loop);
        let probe_repaint_at = self
            .performance_probe
            .as_ref()
            .filter(|probe| probe.outcome.is_none())
            .map(|probe| {
                probe
                    .idle_until
                    .unwrap_or(probe.deadline)
                    .min(probe.deadline)
            })
            .or_else(|| {
                self.busy_latency_probe
                    .as_ref()
                    .filter(|probe| probe.outcome.is_none())
                    .map(|probe| match probe.phase {
                        crate::busy_latency::BusyProbePhase::ArmingHold { .. } => {
                            Instant::now() + Duration::from_millis(10)
                        }
                        crate::busy_latency::BusyProbePhase::WaitingStep {
                            b_sent_at: Some(b_sent_at),
                            awaiting_c_index: Some(_),
                            ..
                        } => b_sent_at + Duration::from_millis(4),
                        crate::busy_latency::BusyProbePhase::VerifyingPostRelease {
                            wait_until,
                            ..
                        } => wait_until.min(probe.deadline),
                        crate::busy_latency::BusyProbePhase::WaitingBackgroundDrain {
                            deadline,
                        } => deadline.min(probe.deadline),
                        _ => probe.deadline,
                    })
            });
        let animation_repaint_at = self
            .animation
            .as_ref()
            .and_then(crate::animated::AnimationPlayback::next_deadline);
        let next_repaint = [
            self.egui_repaint_at,
            self.toast.deadline(),
            probe_repaint_at,
            animation_repaint_at,
        ]
        .into_iter()
        .flatten()
        .min();
        match next_repaint {
            Some(deadline) if deadline <= Instant::now() => {
                let egui_repaint_due = self.egui_repaint_at.is_some_and(|at| at <= deadline);
                if egui_repaint_due {
                    self.egui_repaint_at = None;
                    if let Some(probe) = self.performance_probe.as_mut()
                        && probe.idle_until.is_some()
                    {
                        probe.idle_scheduled_egui_repaints =
                            probe.idle_scheduled_egui_repaints.saturating_add(1);
                    }
                }
                if let Some(renderer) = self.renderer.as_ref() {
                    renderer.window().request_redraw();
                }
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            Some(deadline) => event_loop.set_control_flow(ControlFlow::WaitUntil(deadline)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

fn bind_playlist_source_provenance(
    playlist: &mut Playlist,
    path: &Path,
    source: &crate::fs::ImageSource,
    require_existing_provenance: bool,
) -> bool {
    if require_existing_provenance && playlist.scan_provenance(path).is_none() {
        return false;
    }
    let Some(provenance) = source.scan_provenance() else {
        return false;
    };
    playlist.set_scan_provenance(path, Some(provenance))
}

fn performance_navigation_targets(current: usize, len: usize) -> VecDeque<usize> {
    let mut targets = VecDeque::new();
    if len <= 1 {
        return targets;
    }
    for index in [len / 4, len / 2, len.saturating_mul(3) / 4, len - 1] {
        let index = index.min(len - 1);
        if index != current && !targets.contains(&index) {
            targets.push_back(index);
        }
    }
    targets
}

fn repaint_deadline(now: Instant, repaint_after: Duration) -> Option<Instant> {
    if repaint_after == Duration::MAX {
        None
    } else {
        now.checked_add(repaint_after)
    }
}

fn performance_ui_is_settled(egui_repaint_at: Option<Instant>) -> bool {
    egui_repaint_at.is_none()
}

fn idle_window_state(renderer: Option<&Renderer>) -> (bool, bool) {
    renderer.map_or((false, false), |renderer| {
        (
            renderer.window().has_focus(),
            renderer
                .egui_ctx
                .input(|input| input.pointer.hover_pos().is_some()),
        )
    })
}

fn record_idle_event_attribution(
    probe: Option<&mut PerformanceProbe>,
    is_own_window: bool,
    is_redraw_event: bool,
    event_requested_repaint: bool,
) {
    if !is_own_window || is_redraw_event {
        return;
    }
    let Some(probe) = probe else {
        return;
    };
    if probe.idle_until.is_none() {
        return;
    }
    probe.idle_non_redraw_events = probe.idle_non_redraw_events.saturating_add(1);
    if event_requested_repaint {
        probe.idle_event_repaint_requests = probe.idle_event_repaint_requests.saturating_add(1);
    }
}

fn present_image_patch(
    renderer: Option<&mut Renderer>,
    image: &DecodedImage,
    patch: &crate::heal::ImagePatch,
) -> Result<(), String> {
    let renderer = renderer.ok_or_else(|| "renderer is unavailable".to_owned())?;
    let patch_presented = renderer.update_image_patch(patch);
    complete_patch_presentation(patch_presented, || {
        renderer
            .set_image(image, None)
            .map(|_| ())
            .map_err(|error| error.to_string())
    })
}

fn complete_patch_presentation<E>(
    patch_presented: bool,
    full_image_fallback: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    if patch_presented {
        Ok(())
    } else {
        full_image_fallback()
    }
}

fn next_printable_folder_path(playlist: &Playlist, next_offset: &mut usize) -> Option<PathBuf> {
    let visible = playlist.visible_projection();
    if visible.len() <= 1 {
        return None;
    }
    let base_pos = playlist.visible_position().unwrap_or(0);
    for _ in 0..visible.len() {
        let target_pos = (base_pos + *next_offset) % visible.len();
        *next_offset = next_offset.saturating_add(1);
        let catalog_index = visible[target_pos];
        if let Some(path) = playlist.files.get(catalog_index)
            && !crate::fs::is_deferred_camera_raw(path)
            && Some(catalog_index) != playlist.catalog_index()
        {
            return Some(path.clone());
        }
    }
    None
}

fn mutate_resize_dialog(dialog: &mut ResizeDialogState, action: crate::ui::UiAction) {
    match action {
        crate::ui::UiAction::ResizeSetWidthText(width_text) => {
            dialog.width_text = width_text;
            if dialog.lock_aspect
                && let Ok(new_w) = dialog.width_text.trim().parse::<u32>()
                && new_w > 0
            {
                dialog.height_text = crate::edit::linked_resize_height(
                    dialog.source_size.0,
                    dialog.source_size.1,
                    new_w,
                )
                .to_string();
            }
        }
        crate::ui::UiAction::ResizeSetHeightText(height_text) => {
            dialog.height_text = height_text;
            if dialog.lock_aspect
                && let Ok(new_h) = dialog.height_text.trim().parse::<u32>()
                && new_h > 0
            {
                dialog.width_text = crate::edit::linked_resize_width(
                    dialog.source_size.0,
                    dialog.source_size.1,
                    new_h,
                )
                .to_string();
            }
        }
        crate::ui::UiAction::ResizeSetLockAspect(locked) => {
            dialog.lock_aspect = locked;
            if locked
                && let Ok(new_w) = dialog.width_text.trim().parse::<u32>()
                && new_w > 0
            {
                dialog.height_text = crate::edit::linked_resize_height(
                    dialog.source_size.0,
                    dialog.source_size.1,
                    new_w,
                )
                .to_string();
            }
        }
        crate::ui::UiAction::ResizeApplyPercent(percent) => {
            let (width, height) = crate::edit::scaled_resize_dimensions(
                dialog.source_size.0,
                dialog.source_size.1,
                percent,
            );
            dialog.width_text = width.to_string();
            dialog.height_text = height.to_string();
        }
        crate::ui::UiAction::ResizeSetFilter(filter) => {
            dialog.filter = filter;
        }
        _ => {}
    }
}

fn apply_print_dialog_mutation(dialog: &mut PrintDialogState, action: crate::ui::UiAction) {
    match action {
        crate::ui::UiAction::PrintSetMultiPhoto(multi) => {
            dialog.multi_photo = multi;
            dialog.sync_soft_proof_out_of_gamut();
            dialog.notice = None;
        }
        crate::ui::UiAction::PrintSetStock(stock) => {
            dialog.stock = stock;
            dialog.printer_page_size_pt = None;
            dialog.printer_printable_rect_pt = None;
            dialog.printer_devmode_plan_dirty = true;
            dialog.notice = None;
        }
        crate::ui::UiAction::PrintSetCustomPaperText(w, h) => {
            dialog.custom_width_text = w;
            dialog.custom_height_text = h;
            if let (Some(wv), Some(hv)) = (
                crate::print_layout::parse_print_dimension(&dialog.custom_width_text),
                crate::print_layout::parse_print_dimension(&dialog.custom_height_text),
            ) {
                dialog.stock = crate::print_layout::PaperStock::Custom {
                    width_pt: dialog.unit.to_points(wv),
                    height_pt: dialog.unit.to_points(hv),
                };
                dialog.printer_page_size_pt = None;
                dialog.printer_printable_rect_pt = None;
                dialog.printer_devmode_plan_dirty = true;
            }
            dialog.notice = None;
        }
        crate::ui::UiAction::PrintSetOrientation(orientation) => {
            dialog.orientation = orientation;
            dialog.printer_page_size_pt = None;
            dialog.printer_printable_rect_pt = None;
            dialog.printer_devmode_plan_dirty = true;
            dialog.notice = None;
        }
        crate::ui::UiAction::PrintSetSizing(sizing) => {
            dialog.sizing = sizing;
            dialog.notice = None;
        }
        crate::ui::UiAction::PrintSetUnit(new_unit) => {
            if dialog.unit != new_unit {
                for field in [
                    &mut dialog.width_text,
                    &mut dialog.height_text,
                    &mut dialog.gap_text,
                    &mut dialog.custom_width_text,
                    &mut dialog.custom_height_text,
                ] {
                    dialog.unit.convert_field(field, new_unit);
                }
                dialog.unit = new_unit;
            }
        }
        crate::ui::UiAction::PrintSetExactDimensionsText(w, h) => {
            dialog.width_text = w;
            dialog.height_text = h;
            dialog.notice = None;
        }
        crate::ui::UiAction::PrintSetLockAspect(locked) => {
            dialog.lock_aspect = locked;
            dialog.notice = None;
        }
        other => apply_print_sheet_and_slot_mutation(dialog, other),
    }
}

fn apply_print_sheet_and_slot_mutation(dialog: &mut PrintDialogState, action: crate::ui::UiAction) {
    match action {
        crate::ui::UiAction::PrintSelectSlot(index) => {
            if index < dialog.slots.len() {
                dialog.selected_slot = index;
                dialog.sync_soft_proof_out_of_gamut();
            }
        }
        crate::ui::UiAction::PrintSetSlotOffset(index, ox, oy) => {
            if let Some(slot) = dialog.slots.get_mut(index) {
                slot.offset_x = ox.clamp(-1.0, 1.0);
                slot.offset_y = oy.clamp(-1.0, 1.0);
            }
        }
        crate::ui::UiAction::PrintAddCurrentSlot => {
            if dialog.slots.len() < crate::print_layout::MAX_MULTI_PHOTO_TILES
                && let Some(first) = dialog.slots.first()
            {
                let cloned = PrintSlotData {
                    name: first.name.clone(),
                    image: Arc::clone(&first.image),
                    offset_x: 0.0,
                    offset_y: 0.0,
                    texture: first.texture.clone(),
                    out_of_gamut_percent: first.out_of_gamut_percent,
                };
                dialog.slots.push(cloned);
                dialog.selected_slot = dialog.slots.len().saturating_sub(1);
                dialog.sync_soft_proof_out_of_gamut();
            }
        }
        crate::ui::UiAction::PrintRemoveSlot(index) => {
            if dialog.slots.len() > 1 && index < dialog.slots.len() {
                dialog.slots.remove(index);
                dialog.selected_slot = dialog
                    .selected_slot
                    .min(dialog.slots.len().saturating_sub(1));
                dialog.sync_soft_proof_out_of_gamut();
            }
        }
        crate::ui::UiAction::PrintSetGapText(gap) => {
            dialog.gap_text = gap;
        }
        crate::ui::UiAction::PrintSetTrimMarks(trim) => {
            dialog.trim_marks = trim;
        }
        crate::ui::UiAction::PrintOmitTrimMarks => {
            dialog.trim_marks = false;
        }
        _ => {}
    }
}

#[cfg(target_os = "windows")]
mod windows_print {
    use std::sync::Arc;

    use windows_sys::Win32::Foundation::{GlobalFree, HGLOBAL, HWND};
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateICW, CreatePen, DEVMODEW, DIB_RGB_COLORS,
        DM_FORMNAME, DM_ORIENTATION, DM_PAPERLENGTH, DM_PAPERSIZE, DM_PAPERWIDTH, DM_SCALE,
        DMORIENT_LANDSCAPE, DMORIENT_PORTRAIT, DMPAPER_USER, DeleteDC, DeleteObject, GetDeviceCaps,
        HALFTONE, HDC, HORZRES, LOGPIXELSX, LOGPIXELSY, LineTo, MoveToEx, PHYSICALHEIGHT,
        PHYSICALOFFSETX, PHYSICALOFFSETY, PHYSICALWIDTH, PS_SOLID, SRCCOPY, SelectObject,
        SetBrushOrgEx, SetStretchBltMode, StretchDIBits, VERTRES,
    };
    use windows_sys::Win32::Storage::Xps::{
        AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
    };
    use windows_sys::Win32::UI::Controls::Dialogs::{
        DEVNAMES, PD_ALLPAGES, PD_NOCURRENTPAGE, PD_NOPAGENUMS, PD_NOSELECTION, PD_RESULT_APPLY,
        PD_RESULT_PRINT, PD_RETURNDC, PD_RETURNDEFAULT, PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGEXW,
        PrintDlgExW, START_PAGE_GENERAL,
    };

    use crate::decode::DecodedImage;
    use crate::print_layout::{
        DeviceRectPx, DriverScalingStatus, POINTS_PER_INCH, PageOrientation, PageSizePt,
        PaperStock, PrintDialogAction, PrintValidationError, PrintableRectPt,
        PrinterGeometrySnapshot, RecheckOutcome, ResolvedPrintPlan, RgbImageBuffer,
        TrimMarksOutcome, classify_win32_driver_scaling, device_point_for_page_point,
        device_rect_for_page_rect, pack_bgr24_top_down_dib, recheck_printer_settings,
        render_print_tile_rgb24,
    };

    pub(super) struct SavedPrinterHandles {
        pub(super) devmode: Option<Vec<u8>>,
        pub(super) devnames: Option<Vec<u8>>,
    }

    pub(super) enum Win32PrintOutcome {
        Submitted,
        Cancelled,
        Applied(PrinterGeometrySnapshot, SavedPrinterHandles),
        NeedsReconfirmation(PrinterGeometrySnapshot, SavedPrinterHandles),
        BlockedMarginsClip(
            PrinterGeometrySnapshot,
            PrintValidationError,
            SavedPrinterHandles,
        ),
        BlockedIncompatibleScaling(DriverScalingStatus, SavedPrinterHandles),
        Failed(String),
    }

    struct PrintDcGuard(HDC);
    impl Drop for PrintDcGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was created by `PrintDlgExW` or `CreateICW` and belongs exclusively to this guard.
                unsafe {
                    let _ = DeleteDC(self.0);
                }
            }
        }
    }

    struct HGlobalGuard(HGLOBAL);
    impl Drop for HGlobalGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was returned by `PrintDlgExW` and is freed once at scope exit.
                unsafe {
                    let _ = GlobalFree(self.0);
                }
            }
        }
    }

    struct GlobalLockGuard(HGLOBAL);
    impl Drop for GlobalLockGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: paired with a non-null `GlobalLock` return on `self.0`.
                unsafe {
                    let _ = GlobalUnlock(self.0);
                }
            }
        }
    }

    struct DocGuard {
        hdc: HDC,
        active: bool,
    }
    impl Drop for DocGuard {
        fn drop(&mut self) {
            if self.active && !self.hdc.is_null() {
                // SAFETY: an unfinished `StartDocW` job is aborted if `EndDoc` was not reached.
                unsafe {
                    let _ = AbortDoc(self.hdc);
                }
            }
        }
    }

    pub(super) fn validate_devmode_header(
        dm_bytes: usize,
        dm_size: u16,
        dm_driver_extra: u16,
    ) -> bool {
        let min_size = std::mem::size_of::<DEVMODEW>();
        let size = usize::from(dm_size);
        let extra = usize::from(dm_driver_extra);
        dm_bytes >= min_size
            && size >= min_size
            && size
                .checked_add(extra)
                .is_some_and(|total| total <= dm_bytes)
    }

    fn alloc_hglobal_from_bytes(bytes: &[u8]) -> HGLOBAL {
        if bytes.is_empty() {
            return std::ptr::null_mut();
        }
        // SAFETY: allocates a moveable global memory block sized to `bytes.len()`.
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len()) };
        if handle.is_null() {
            return std::ptr::null_mut();
        }
        // SAFETY: `handle` is non-null and valid until unlocked or freed.
        let ptr = unsafe { GlobalLock(handle) };
        if ptr.is_null() {
            // SAFETY: free the un-locked allocation on lock failure.
            unsafe {
                let _ = GlobalFree(handle);
            }
            return std::ptr::null_mut();
        }
        // SAFETY: `ptr` points to a newly allocated block of `bytes.len()` bytes; non-overlapping with `bytes`.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast::<u8>(), bytes.len());
            let _ = GlobalUnlock(handle);
        }
        handle
    }

    fn clone_hglobal_bytes(handle: HGLOBAL) -> Option<Vec<u8>> {
        const MAX_HGLOBAL_CLONE: usize = 16 * 1024 * 1024;
        if handle.is_null() {
            return None;
        }
        // SAFETY: `handle` is a live global memory block returned by `PrintDlgExW`.
        let size = unsafe { GlobalSize(handle) };
        if size == 0 || size > MAX_HGLOBAL_CLONE {
            return None;
        }
        // SAFETY: `handle` is non-null and non-empty.
        let ptr = unsafe { GlobalLock(handle) };
        if ptr.is_null() {
            return None;
        }
        let _unlock = GlobalLockGuard(handle);
        let mut out = Vec::new();
        out.try_reserve_exact(size).ok()?;
        // SAFETY: `ptr` stays locked for the lifetime of `_unlock` and covers `size` bytes.
        let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), size) };
        out.extend_from_slice(bytes);
        Some(out)
    }

    #[derive(Clone, Copy)]
    pub(super) struct Win32PrintSeed<'a> {
        pub(super) stock: PaperStock,
        pub(super) orientation: PageOrientation,
        pub(super) devmode: Option<&'a [u8]>,
        pub(super) devnames: Option<&'a [u8]>,
        pub(super) patch_saved_devmode: bool,
    }

    pub(super) fn patch_devmode_for_plan(
        dm: &mut DEVMODEW,
        stock: PaperStock,
        orientation: PageOrientation,
    ) {
        let orient_code = match orientation {
            PageOrientation::Portrait => i16::try_from(DMORIENT_PORTRAIT).unwrap_or(1),
            PageOrientation::Landscape => i16::try_from(DMORIENT_LANDSCAPE).unwrap_or(2),
        };
        dm.Anonymous1.Anonymous1.dmOrientation = orient_code;
        dm.Anonymous1.Anonymous1.dmScale = 100;
        dm.dmFields = (dm.dmFields | DM_ORIENTATION | DM_SCALE) & !DM_FORMNAME;
        dm.dmFormName = [0; 32];
        if let Some(paper_id) = stock.win32_paper_size_id() {
            dm.Anonymous1.Anonymous1.dmPaperSize = paper_id;
            dm.dmFields = (dm.dmFields | DM_PAPERSIZE) & !(DM_PAPERWIDTH | DM_PAPERLENGTH);
        } else {
            let (w_mm10, h_mm10) = stock.portrait_tenths_mm();
            dm.Anonymous1.Anonymous1.dmPaperSize = i16::try_from(DMPAPER_USER).unwrap_or(256);
            dm.Anonymous1.Anonymous1.dmPaperWidth = w_mm10;
            dm.Anonymous1.Anonymous1.dmPaperLength = h_mm10;
            dm.dmFields |= DM_PAPERSIZE | DM_PAPERWIDTH | DM_PAPERLENGTH;
        }
    }

    fn minimal_devmode_for_devnames(
        devnames_bytes: &[u8],
        stock: PaperStock,
        orientation: PageOrientation,
    ) -> DEVMODEW {
        // SAFETY: `DEVMODEW` is plain old data; all-zero initialization is valid.
        let mut dm: DEVMODEW = unsafe { std::mem::zeroed() };
        dm.dmSize = u16::try_from(std::mem::size_of::<DEVMODEW>()).unwrap_or(0);
        dm.dmSpecVersion = 0x0401;
        let dn_size = std::mem::size_of::<DEVNAMES>();
        if devnames_bytes.len() >= dn_size {
            let mut dn_buf = [0_u8; std::mem::size_of::<DEVNAMES>()];
            dn_buf.copy_from_slice(&devnames_bytes[..dn_size]);
            // SAFETY: `DEVNAMES` is plain old data of `u16` fields copied into an aligned value.
            let dn: DEVNAMES = unsafe { std::mem::transmute_copy(&dn_buf) };
            let wchar_len = devnames_bytes.len() / 2;
            let device_off = usize::from(dn.wDeviceOffset);
            if device_off >= dn_size / 2 && device_off < wchar_len {
                let start = device_off * 2;
                for (dst, chunk) in devnames_bytes[start..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .enumerate()
                {
                    let unit = u16::from_ne_bytes(*chunk);
                    if unit == 0 || dst >= 31 {
                        break;
                    }
                    dm.dmDeviceName[dst] = unit;
                }
            }
        }
        patch_devmode_for_plan(&mut dm, stock, orientation);
        dm
    }

    fn seed_default_printer_handles(
        parent: HWND,
        stock: PaperStock,
        orientation: PageOrientation,
    ) -> Option<SavedPrinterHandles> {
        // SAFETY: `PRINTDLGEXW` is plain old data; `PD_RETURNDEFAULT` queries default printer handles with no UI.
        let mut pd: PRINTDLGEXW = unsafe { std::mem::zeroed() };
        pd.lStructSize = u32::try_from(std::mem::size_of::<PRINTDLGEXW>()).unwrap_or(0);
        pd.hwndOwner = parent;
        pd.Flags = PD_RETURNDEFAULT | PD_ALLPAGES | PD_USEDEVMODECOPIESANDCOLLATE;
        pd.nStartPage = START_PAGE_GENERAL;
        // SAFETY: `pd` is initialized and valid for the synchronous `PD_RETURNDEFAULT` call.
        let hr = unsafe { PrintDlgExW(&raw mut pd) };
        let _dc_guard = PrintDcGuard(pd.hDC);
        let devmode_guard = HGlobalGuard(pd.hDevMode);
        let devnames_guard = HGlobalGuard(pd.hDevNames);
        if hr < 0 {
            return None;
        }
        if !devmode_guard.0.is_null() {
            // SAFETY: `GlobalSize` checks buffer length before locking `devmode_guard.0`.
            let size = unsafe { GlobalSize(devmode_guard.0) };
            if size >= std::mem::size_of::<DEVMODEW>() {
                // SAFETY: `devmode_guard.0` is non-null and large enough for `DEVMODEW`.
                let ptr = unsafe { GlobalLock(devmode_guard.0) };
                if !ptr.is_null() {
                    let _unlock = GlobalLockGuard(devmode_guard.0);
                    // SAFETY: `size >= size_of::<DEVMODEW>()` checked above and exclusively locked.
                    let dm = unsafe { &mut *ptr.cast::<DEVMODEW>() };
                    if validate_devmode_header(size, dm.dmSize, dm.dmDriverExtra) {
                        patch_devmode_for_plan(dm, stock, orientation);
                    }
                }
            }
        }
        Some(SavedPrinterHandles {
            devmode: clone_hglobal_bytes(devmode_guard.0),
            devnames: clone_hglobal_bytes(devnames_guard.0),
        })
    }

    fn alloc_minimal_devmode_handle(
        devnames_bytes: &[u8],
        stock: PaperStock,
        orientation: PageOrientation,
    ) -> HGLOBAL {
        let dm = minimal_devmode_for_devnames(devnames_bytes, stock, orientation);
        // SAFETY: `DEVMODEW` is plain old data initialized above; byte slice lives for this call.
        let dm_bytes = unsafe {
            std::slice::from_raw_parts(
                (&raw const dm).cast::<u8>(),
                std::mem::size_of::<DEVMODEW>(),
            )
        };
        alloc_hglobal_from_bytes(dm_bytes)
    }

    fn build_initial_devmode_handle(
        initial_devmode: Option<&[u8]>,
        initial_devnames: Option<&[u8]>,
        seed: Win32PrintSeed<'_>,
    ) -> HGLOBAL {
        let Some(bytes) = initial_devmode else {
            return initial_devnames.map_or(std::ptr::null_mut(), |names_bytes| {
                alloc_minimal_devmode_handle(names_bytes, seed.stock, seed.orientation)
            });
        };
        let handle = alloc_hglobal_from_bytes(bytes);
        if !(seed.devmode.is_some() && seed.patch_saved_devmode) {
            return handle;
        }
        let mut valid_patched = false;
        if !handle.is_null() {
            // SAFETY: `GlobalSize` checks buffer length before locking `handle`.
            let size = unsafe { GlobalSize(handle) };
            if size >= std::mem::size_of::<DEVMODEW>() {
                // SAFETY: `handle` is non-null and large enough for `DEVMODEW`.
                let ptr = unsafe { GlobalLock(handle) };
                if !ptr.is_null() {
                    let _unlock = GlobalLockGuard(handle);
                    // SAFETY: `size >= size_of::<DEVMODEW>()` checked above and exclusively locked.
                    let dm = unsafe { &mut *ptr.cast::<DEVMODEW>() };
                    if validate_devmode_header(size, dm.dmSize, dm.dmDriverExtra) {
                        patch_devmode_for_plan(dm, seed.stock, seed.orientation);
                        valid_patched = true;
                    }
                }
            }
        }
        if valid_patched {
            return handle;
        }
        if !handle.is_null() {
            // SAFETY: `handle` was allocated above and is still owned by this function.
            unsafe {
                let _ = GlobalFree(handle);
            }
        }
        alloc_minimal_devmode_handle(
            initial_devnames.unwrap_or(&[]),
            seed.stock,
            seed.orientation,
        )
    }

    pub(super) fn run_windows_print_dialog_and_submit<F>(
        parent: HWND,
        plan: &ResolvedPrintPlan,
        slots: &[Arc<DecodedImage>],
        seed: Win32PrintSeed<'_>,
        recompute_with_snapshot: F,
    ) -> Win32PrintOutcome
    where
        F: FnOnce(PrinterGeometrySnapshot) -> Result<ResolvedPrintPlan, PrintValidationError>,
    {
        if parent.is_null() {
            return Win32PrintOutcome::Failed(
                "native print dialog requires a live window".to_owned(),
            );
        }
        let seeded = if seed.devmode.is_none() && seed.devnames.is_none() {
            seed_default_printer_handles(parent, seed.stock, seed.orientation)
        } else {
            None
        };
        let initial_devmode = seed.devmode.or_else(|| {
            seeded
                .as_ref()
                .and_then(|handles| handles.devmode.as_deref())
        });
        let initial_devnames = seed.devnames.or_else(|| {
            seeded
                .as_ref()
                .and_then(|handles| handles.devnames.as_deref())
        });

        // SAFETY: `PRINTDLGEXW` is plain old data; `lStructSize` matches the struct size and `hwndOwner` is live.
        let mut pd: PRINTDLGEXW = unsafe { std::mem::zeroed() };
        pd.lStructSize = u32::try_from(std::mem::size_of::<PRINTDLGEXW>()).unwrap_or(0);
        pd.hwndOwner = parent;
        pd.hDevMode = build_initial_devmode_handle(initial_devmode, initial_devnames, seed);
        if let Some(bytes) = initial_devnames {
            pd.hDevNames = alloc_hglobal_from_bytes(bytes);
        }
        pd.Flags = PD_ALLPAGES
            | PD_RETURNDC
            | PD_USEDEVMODECOPIESANDCOLLATE
            | PD_NOSELECTION
            | PD_NOPAGENUMS
            | PD_NOCURRENTPAGE;
        pd.nMinPage = 1;
        pd.nMaxPage = 1;
        pd.nCopies = 1;
        pd.nStartPage = START_PAGE_GENERAL;

        // SAFETY: `pd` is properly initialized and remains valid for the modal call.
        let hr = unsafe { PrintDlgExW(&raw mut pd) };
        let dc_guard = PrintDcGuard(pd.hDC);
        let devmode_guard = HGlobalGuard(pd.hDevMode);
        let devnames_guard = HGlobalGuard(pd.hDevNames);

        if hr < 0 {
            return Win32PrintOutcome::Failed(format!(
                "print dialog error 0x{:08x}",
                hr.cast_unsigned()
            ));
        }
        let action = match pd.dwResultAction {
            PD_RESULT_PRINT => PrintDialogAction::Print,
            PD_RESULT_APPLY => PrintDialogAction::Apply,
            _ => return Win32PrintOutcome::Cancelled,
        };

        let ic_guard;
        let query_dc = if dc_guard.0.is_null() {
            ic_guard = PrintDcGuard(create_ic_from_handles(devnames_guard.0, devmode_guard.0));
            ic_guard.0
        } else {
            dc_guard.0
        };
        let Some(snapshot) = extract_printer_snapshot(query_dc, devmode_guard.0) else {
            return Win32PrintOutcome::Failed(
                "could not read printer paper dimensions and margins".to_owned(),
            );
        };

        let capture_handles = || SavedPrinterHandles {
            devmode: clone_hglobal_bytes(devmode_guard.0),
            devnames: clone_hglobal_bytes(devnames_guard.0),
        };

        match recheck_printer_settings(plan, action, snapshot, recompute_with_snapshot) {
            RecheckOutcome::Cancelled => Win32PrintOutcome::Cancelled,
            RecheckOutcome::ApplyUpdatedPreview(snap) => {
                Win32PrintOutcome::Applied(snap, capture_handles())
            }
            RecheckOutcome::NeedsReconfirmation(snap) => {
                Win32PrintOutcome::NeedsReconfirmation(snap, capture_handles())
            }
            RecheckOutcome::BlockedMarginsClip {
                snapshot: snap,
                error,
            } => Win32PrintOutcome::BlockedMarginsClip(snap, error, capture_handles()),
            RecheckOutcome::BlockedIncompatibleScaling { scaling, .. } => {
                Win32PrintOutcome::BlockedIncompatibleScaling(scaling, capture_handles())
            }
            RecheckOutcome::SubmitOneJob => {
                if dc_guard.0.is_null() {
                    return Win32PrintOutcome::Failed(
                        "printer device context was unavailable".to_owned(),
                    );
                }
                match submit_win32_gdi_job(dc_guard.0, plan, slots, &snapshot) {
                    Ok(()) => Win32PrintOutcome::Submitted,
                    Err(err) => Win32PrintOutcome::Failed(err),
                }
            }
        }
    }

    fn create_ic_from_handles(hdevnames: HGLOBAL, hdevmode: HGLOBAL) -> HDC {
        if hdevnames.is_null() {
            return std::ptr::null_mut();
        }
        // SAFETY: `GlobalSize` queries an HGLOBAL owned by this thread.
        let names_bytes = unsafe { GlobalSize(hdevnames) };
        if names_bytes < std::mem::size_of::<DEVNAMES>() {
            return std::ptr::null_mut();
        }
        // SAFETY: `hdevnames` is valid and sized at least `DEVNAMES`.
        let names_ptr = unsafe { GlobalLock(hdevnames) };
        if names_ptr.is_null() {
            return std::ptr::null_mut();
        }
        let _names_unlock = GlobalLockGuard(hdevnames);
        // SAFETY: `names_ptr` is aligned and at least `size_of::<DEVNAMES>()`.
        let dn = unsafe { &*names_ptr.cast::<DEVNAMES>() };
        let wchar_len = names_bytes / 2;
        let driver_off = usize::from(dn.wDriverOffset);
        let device_off = usize::from(dn.wDeviceOffset);
        if driver_off >= wchar_len || device_off >= wchar_len {
            return std::ptr::null_mut();
        }
        // SAFETY: `wchar_len` stays inside the locked `GlobalSize` allocation.
        let wchars = unsafe { std::slice::from_raw_parts(names_ptr.cast::<u16>(), wchar_len) };
        if !wchars[driver_off..].contains(&0) || !wchars[device_off..].contains(&0) {
            return std::ptr::null_mut();
        }

        let mut dm_unlock = GlobalLockGuard(std::ptr::null_mut());
        let dm_ptr = lock_valid_devmode(hdevmode, &mut dm_unlock);

        // SAFETY: both NUL-terminated UTF-16 slices live inside `_names_unlock`, and `dm_ptr` inside `dm_unlock`.
        unsafe {
            CreateICW(
                wchars[driver_off..].as_ptr(),
                wchars[device_off..].as_ptr(),
                std::ptr::null(),
                dm_ptr,
            )
        }
    }

    fn lock_valid_devmode(hdevmode: HGLOBAL, unlock: &mut GlobalLockGuard) -> *const DEVMODEW {
        if hdevmode.is_null() {
            return std::ptr::null();
        }
        // SAFETY: `hdevmode` is an HGLOBAL from `PrintDlgExW`.
        let dm_bytes = unsafe { GlobalSize(hdevmode) };
        if dm_bytes < std::mem::size_of::<DEVMODEW>() {
            return std::ptr::null();
        }
        // SAFETY: `hdevmode` is valid and sized for `DEVMODEW`.
        let ptr = unsafe { GlobalLock(hdevmode) };
        if ptr.is_null() {
            return std::ptr::null();
        }
        *unlock = GlobalLockGuard(hdevmode);
        // SAFETY: checked `dm_bytes >= size_of::<DEVMODEW>()`.
        let dm = unsafe { &*ptr.cast::<DEVMODEW>() };
        if validate_devmode_header(dm_bytes, dm.dmSize, dm.dmDriverExtra) {
            ptr.cast::<DEVMODEW>()
        } else {
            std::ptr::null()
        }
    }

    fn extract_printer_snapshot(hdc: HDC, hdevmode: HGLOBAL) -> Option<PrinterGeometrySnapshot> {
        if hdc.is_null() {
            return None;
        }
        // SAFETY: `hdc` is a live printer/information context.
        let (dpi_x, dpi_y, phys_w, phys_h, off_x, off_y, horz_res, vert_res) = unsafe {
            (
                GetDeviceCaps(hdc, LOGPIXELSX.cast_signed()),
                GetDeviceCaps(hdc, LOGPIXELSY.cast_signed()),
                GetDeviceCaps(hdc, PHYSICALWIDTH.cast_signed()),
                GetDeviceCaps(hdc, PHYSICALHEIGHT.cast_signed()),
                GetDeviceCaps(hdc, PHYSICALOFFSETX.cast_signed()),
                GetDeviceCaps(hdc, PHYSICALOFFSETY.cast_signed()),
                GetDeviceCaps(hdc, HORZRES.cast_signed()),
                GetDeviceCaps(hdc, VERTRES.cast_signed()),
            )
        };
        if dpi_x <= 0 || dpi_y <= 0 || phys_w <= 0 || phys_h <= 0 || horz_res <= 0 || vert_res <= 0
        {
            return None;
        }
        let sheet_width_pt = f64::from(phys_w) * POINTS_PER_INCH / f64::from(dpi_x);
        let sheet_height_pt = f64::from(phys_h) * POINTS_PER_INCH / f64::from(dpi_y);
        let left_pt = f64::from(off_x.max(0)) * POINTS_PER_INCH / f64::from(dpi_x);
        let top_pt = f64::from(off_y.max(0)) * POINTS_PER_INCH / f64::from(dpi_y);
        let usable_width_pt = f64::from(horz_res) * POINTS_PER_INCH / f64::from(dpi_x);
        let usable_height_pt = f64::from(vert_res) * POINTS_PER_INCH / f64::from(dpi_y);

        let inferred_orientation = if sheet_width_pt > sheet_height_pt {
            PageOrientation::Landscape
        } else {
            PageOrientation::Portrait
        };

        let (orientation, scaling) = read_devmode_details(hdevmode, inferred_orientation);

        Some(PrinterGeometrySnapshot {
            page_size_pt: PageSizePt {
                width_pt: sheet_width_pt,
                height_pt: sheet_height_pt,
            },
            orientation,
            printable_rect_pt: PrintableRectPt {
                left_pt,
                top_pt,
                width_pt: usable_width_pt,
                height_pt: usable_height_pt,
            },
            dpi_x,
            dpi_y,
            scaling,
        })
    }

    fn read_devmode_details(
        hdevmode: HGLOBAL,
        inferred_orientation: PageOrientation,
    ) -> (PageOrientation, DriverScalingStatus) {
        if hdevmode.is_null() {
            return (inferred_orientation, DriverScalingStatus::Unknown);
        }
        // SAFETY: `GlobalSize` checks the buffer length before locking.
        let size = unsafe { GlobalSize(hdevmode) };
        if size < std::mem::size_of::<DEVMODEW>() {
            return (inferred_orientation, DriverScalingStatus::Unknown);
        }
        // SAFETY: `hdevmode` is a valid non-null HGLOBAL from `PrintDlgExW`.
        let ptr = unsafe { GlobalLock(hdevmode) };
        if ptr.is_null() {
            return (inferred_orientation, DriverScalingStatus::Unknown);
        }
        let _unlock = GlobalLockGuard(hdevmode);
        // SAFETY: `size >= size_of::<DEVMODEW>()` verified above.
        let dm = unsafe { &*ptr.cast::<DEVMODEW>() };
        if !validate_devmode_header(size, dm.dmSize, dm.dmDriverExtra) {
            return (inferred_orientation, DriverScalingStatus::Unknown);
        }
        // SAFETY: accessing the printing union variant of `DEVMODEW` (non-display printer device mode).
        let dev = unsafe { dm.Anonymous1.Anonymous1 };
        // SAFETY: accessing the printer `dmNup` field of `DEVMODEW_1`.
        let dm_nup = unsafe { dm.Anonymous2.dmNup };

        let orientation = if (dm.dmFields & DM_ORIENTATION) != 0 {
            if i32::from(dev.dmOrientation) == DMORIENT_LANDSCAPE.cast_signed() {
                PageOrientation::Landscape
            } else {
                PageOrientation::Portrait
            }
        } else {
            inferred_orientation
        };

        let form_end = dm
            .dmFormName
            .iter()
            .position(|&ch| ch == 0)
            .unwrap_or(dm.dmFormName.len());
        let form_name = String::from_utf16_lossy(&dm.dmFormName[..form_end]).to_ascii_lowercase();
        let borderless_expand =
            form_name.contains("borderless") || form_name.contains("auto expand");

        let scaling =
            classify_win32_driver_scaling(dm.dmFields, dev.dmScale, dm_nup, borderless_expand);
        (orientation, scaling)
    }

    fn render_win32_tile_for_device(
        image: &Arc<DecodedImage>,
        crop: crate::edit::Rect,
        dev: DeviceRectPx,
    ) -> Result<RgbImageBuffer, String> {
        let dev_w = u32::try_from(dev.width).unwrap_or(0);
        let dev_h = u32::try_from(dev.height).unwrap_or(0);
        let prescaled = if dev_w >= 1
            && dev_h >= 1
            && dev_w <= crate::edit::MAX_RESIZE_EDGE
            && dev_h <= crate::edit::MAX_RESIZE_EDGE
            && u64::from(dev_w) * u64::from(dev_h) <= crate::edit::MAX_RESIZE_PIXELS
            && (crop.width > dev_w.saturating_mul(2) || crop.height > dev_h.saturating_mul(2))
        {
            crate::edit::crop(image, crop).ok().and_then(|cropped| {
                crate::edit::resize_image(
                    &cropped,
                    dev_w,
                    dev_h,
                    crate::edit::ResizeFilter::Lanczos3,
                )
                .ok()
            })
        } else {
            None
        };
        if let Some(scaled) = prescaled.as_ref() {
            render_print_tile_rgb24(
                scaled,
                crate::edit::Rect {
                    x: 0,
                    y: 0,
                    width: scaled.width,
                    height: scaled.height,
                },
            )
        } else {
            render_print_tile_rgb24(image, crop)
        }
        .map_err(|error| error.to_string())
    }

    fn submit_win32_gdi_job(
        hdc: HDC,
        plan: &ResolvedPrintPlan,
        slots: &[Arc<DecodedImage>],
        snapshot: &PrinterGeometrySnapshot,
    ) -> Result<(), String> {
        let mut dev_rects = Vec::with_capacity(plan.tiles.len());
        for placement in &plan.tiles {
            if placement.slot_index >= slots.len() {
                return Err("print slot missing".to_owned());
            }
            let dev_rect = device_rect_for_page_rect(placement.dest_pt, snapshot)
                .ok_or_else(|| "print coordinates overflowed device bounds".to_owned())?;
            dev_rects.push(dev_rect);
        }

        let doc_name: Vec<u16> = "viewr photo\0".encode_utf16().collect();
        let cb_size = i32::try_from(std::mem::size_of::<DOCINFOW>())
            .map_err(|_| "DOCINFOW size overflow".to_owned())?;
        let di = DOCINFOW {
            cbSize: cb_size,
            lpszDocName: doc_name.as_ptr(),
            lpszOutput: std::ptr::null(),
            lpszDatatype: std::ptr::null(),
            fwType: 0,
        };
        // SAFETY: `hdc` is a live printer DC and `di` points to a valid NUL-terminated string.
        if unsafe { StartDocW(hdc, &raw const di) } <= 0 {
            return Err("StartDocW failed".to_owned());
        }
        let mut doc_guard = DocGuard { hdc, active: true };
        // SAFETY: `StartDocW` succeeded above.
        if unsafe { StartPage(hdc) } <= 0 {
            return Err("StartPage failed".to_owned());
        }
        // SAFETY: `hdc` has an active page; reset brush origin right after `HALFTONE` per Win32 GDI rules.
        unsafe {
            let _ = SetStretchBltMode(hdc, HALFTONE);
            let _ = SetBrushOrgEx(hdc, 0, 0, std::ptr::null_mut());
        }
        let bmi_size = u32::try_from(std::mem::size_of::<BITMAPINFOHEADER>())
            .map_err(|_| "BITMAPINFOHEADER size overflow".to_owned())?;
        for (placement, dev) in plan.tiles.iter().zip(&dev_rects) {
            let image = &slots[placement.slot_index];
            let rgb = render_win32_tile_for_device(image, placement.source_crop, *dev)?;
            let dib = pack_bgr24_top_down_dib(&rgb).map_err(|error| error.to_string())?;
            let w_i32 = i32::try_from(rgb.width).map_err(|_| "image width overflow".to_owned())?;
            let h_i32 =
                i32::try_from(rgb.height).map_err(|_| "image height overflow".to_owned())?;
            let neg_h_i32 = h_i32
                .checked_neg()
                .ok_or_else(|| "image height overflow".to_owned())?;
            let size_image = u32::try_from(dib.len())
                .map_err(|_| "print DIB buffer exceeds 32-bit size".to_owned())?;
            let mut bmi: BITMAPINFO = unsafe { std::mem::zeroed() };
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: bmi_size,
                biWidth: w_i32,
                // Negative height selects a top-down DIB matching `pack_bgr24_top_down_dib`.
                biHeight: neg_h_i32,
                biPlanes: 1,
                biBitCount: 24,
                biCompression: BI_RGB,
                biSizeImage: size_image,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };
            // SAFETY: `dib` length matches the top-down 24-bit BGR scanlines declared in `bmi`.
            let stretched = unsafe {
                StretchDIBits(
                    hdc,
                    dev.x,
                    dev.y,
                    dev.width,
                    dev.height,
                    0,
                    0,
                    w_i32,
                    h_i32,
                    dib.as_ptr().cast(),
                    &raw const bmi,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                )
            };
            drop(dib);
            drop(rgb);
            if stretched <= 0 {
                return Err("StretchDIBits failed".to_owned());
            }
        }
        if plan.trim_marks_outcome == TrimMarksOutcome::Fit && !plan.trim_mark_lines.is_empty() {
            draw_win32_trim_marks(hdc, &plan.trim_mark_lines, snapshot);
        }
        // SAFETY: `StartPage` succeeded and drawing finished.
        if unsafe { EndPage(hdc) } <= 0 {
            return Err("EndPage failed".to_owned());
        }
        // SAFETY: `EndPage` succeeded.
        if unsafe { EndDoc(hdc) } <= 0 {
            return Err("EndDoc failed".to_owned());
        }
        doc_guard.active = false;
        Ok(())
    }

    fn draw_win32_trim_marks(
        hdc: HDC,
        lines: &[crate::print_layout::TrimMarkLinePt],
        snapshot: &PrinterGeometrySnapshot,
    ) {
        // SAFETY: `CreatePen` creates a stock black hairline pen freed below via `DeleteObject`.
        let pen = unsafe { CreatePen(PS_SOLID, 1, 0) };
        if pen.is_null() {
            return;
        }
        // SAFETY: `hdc` is live and `pen` is a valid GDI pen.
        let old_pen = unsafe { SelectObject(hdc, pen) };
        for line in lines {
            if let (Some((x0, y0)), Some((x1, y1))) = (
                device_point_for_page_point(line.x0_pt, line.y0_pt, snapshot),
                device_point_for_page_point(line.x1_pt, line.y1_pt, snapshot),
            ) {
                // SAFETY: `hdc` has an active page.
                unsafe {
                    let _ = MoveToEx(hdc, x0, y0, std::ptr::null_mut());
                    let _ = LineTo(hdc, x1, y1);
                }
            }
        }
        // SAFETY: restore previous pen before deleting `pen`.
        unsafe {
            let _ = SelectObject(hdc, old_pen);
            let _ = DeleteObject(pen);
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn timed_toast_expires_but_survives_navigation_dismissal() {
        let start = Instant::now();
        let mut toast = StatusToast::default();
        toast.show(
            "Moved to Trash. Undo with U.",
            ToastAnnouncement::Visual,
            start,
        );

        toast.dismiss_navigation_notice();
        assert_eq!(toast.message(), Some("Moved to Trash. Undo with U."));
        assert_eq!(toast.deadline(), Some(start + TOAST_DURATION));

        toast.expire(start + TOAST_DURATION);
        assert!(toast.message().is_some());
        toast.expire(start + TOAST_DURATION + Duration::from_millis(1));
        assert_eq!(toast.message(), None);
        assert_eq!(toast.deadline(), None);
    }

    #[test]
    fn navigation_notice_outlives_timers_until_navigation() {
        let start = Instant::now();
        let mut toast = StatusToast::default();
        toast.show("Rating saved", ToastAnnouncement::PoliteStatus, start);
        toast.show_until_navigation(
            "The selected image is no longer available. Opening the first photo viewr can show.",
        );
        assert_eq!(toast.deadline(), None);
        assert_eq!(
            toast.view().map(|view| view.announcement),
            Some(ToastAnnouncement::Visual),
            "a notice must not inherit the replaced message's announcement"
        );

        toast.expire(start + Duration::from_mins(10));
        assert_eq!(
            toast.message(),
            Some(
                "The selected image is no longer available. Opening the first photo viewr can show."
            )
        );

        toast.dismiss_navigation_notice();
        assert_eq!(toast.message(), None);
    }

    #[test]
    fn newer_timed_toast_replaces_navigation_notice() {
        let start = Instant::now();
        let mut toast = StatusToast::default();
        toast.show_until_navigation("Browsing only this file.");
        toast.show(
            "Moved to Trash. Undo with U.",
            ToastAnnouncement::Visual,
            start,
        );

        toast.dismiss_navigation_notice();
        assert_eq!(toast.message(), Some("Moved to Trash. Undo with U."));
        toast.expire(start + TOAST_DURATION + Duration::from_millis(1));
        assert_eq!(toast.message(), None);
    }

    #[test]
    fn rating_outcome_clears_when_the_visible_photo_changes() {
        let start = Instant::now();
        let mut toast = StatusToast::default();
        toast.show_image_outcome(
            "Rating 4 of 5 saved.",
            ToastAnnouncement::PoliteStatus,
            start,
        );
        assert_eq!(
            toast.view().map(|view| view.announcement),
            Some(ToastAnnouncement::PoliteStatus)
        );

        toast.dismiss_navigation_notice();
        assert_eq!(toast.message(), None);

        toast.show_image_outcome(
            "Rating 4 of 5 saved.",
            ToastAnnouncement::PoliteStatus,
            start,
        );
        toast.expire(start + TOAST_DURATION);
        assert_eq!(toast.message(), Some("Rating 4 of 5 saved."));
        toast.expire(start + TOAST_DURATION + Duration::from_millis(1));
        assert_eq!(toast.message(), None);

        toast.show_image_outcome(
            "Rating 4 of 5 saved.",
            ToastAnnouncement::PoliteStatus,
            start,
        );
        toast.show(
            "Moved to Trash. Undo with U.",
            ToastAnnouncement::Visual,
            start,
        );
        toast.dismiss_navigation_notice();
        assert_eq!(toast.message(), Some("Moved to Trash. Undo with U."));

        toast.show_image_outcome(
            "Rating 4 of 5 saved.",
            ToastAnnouncement::PoliteStatus,
            start,
        );
        toast.dismiss_image_outcome();
        assert_eq!(toast.message(), None);

        toast.show(
            "Moved to Trash. Undo with U.",
            ToastAnnouncement::Visual,
            start,
        );
        toast.dismiss_image_outcome();
        assert_eq!(toast.message(), Some("Moved to Trash. Undo with U."));

        toast.show_until_navigation("Opened the first image in this folder.");
        toast.dismiss_image_outcome();
        assert_eq!(
            toast.message(),
            Some("Opened the first image in this folder.")
        );
    }

    #[test]
    fn status_announcement_travels_with_its_message_and_clears_on_expiry() {
        let start = Instant::now();
        let mut toast = StatusToast::default();
        assert_eq!(toast.view(), None);

        toast.show(
            "Calificación 4 de 5 guardada.",
            ToastAnnouncement::PoliteStatus,
            start,
        );
        assert_eq!(
            toast.view(),
            Some(ToastView {
                text: "Calificación 4 de 5 guardada.".to_owned(),
                announcement: ToastAnnouncement::PoliteStatus,
            }),
            "announcement follows the sender's kind, not English wording"
        );

        toast.show("Saved copy", ToastAnnouncement::Visual, start);
        assert_eq!(
            toast.view().map(|view| view.announcement),
            Some(ToastAnnouncement::Visual)
        );

        toast.show("Rating cleared.", ToastAnnouncement::PoliteStatus, start);
        toast.expire(start + TOAST_DURATION + Duration::from_millis(1));
        assert_eq!(toast.view(), None);
        toast.show_until_navigation("Browsing only this file.");
        assert_eq!(
            toast.view().map(|view| view.announcement),
            Some(ToastAnnouncement::Visual)
        );
    }

    #[test]
    fn source_change_cancels_pending_overwrite_without_touching_destination() {
        let workspace = crate::ephemeral::TempWorkspace::new("cancel_pending_save").unwrap();
        let destination_path = workspace.path().join("existing.png");
        let original = b"existing destination";
        std::fs::write(&destination_path, original).unwrap();
        let mut pending_save = Some(PendingSave {
            source_path: Some(workspace.path().join("source.png")),
            source_image: Arc::new(DecodedImage {
                rgba: vec![10, 20, 30, 255],
                width: 1,
                height: 1,
                color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
                working_color: crate::color::WorkingColorEncoding::SRGB_RGBA8,
                decode_proof: None,
            }),
            source: None,
            destination: crate::edit::prepare_save_destination(&destination_path).unwrap(),
            pixel_transform: crate::edit::PixelTransform::default(),
            options: crate::edit::SaveOptions::default(),
        });

        assert!(cancel_pending_save_for_source_change(&mut pending_save));
        assert!(pending_save.is_none());
        assert_eq!(std::fs::read(&destination_path).unwrap(), original);
        assert!(!cancel_pending_save_for_source_change(&mut pending_save));
    }

    #[test]
    fn source_change_cancels_pending_rating_disclosure() {
        let mut pending_rating_write = Some(PendingRatingWrite {
            path: PathBuf::from("selected.jpg"),
            assignment: RatingAssignment::Set(
                crate::ratings::Rating::new(4).expect("valid test rating"),
            ),
        });

        assert!(cancel_pending_rating_for_source_change(
            &mut pending_rating_write
        ));
        assert!(pending_rating_write.is_none());
        assert!(!cancel_pending_rating_for_source_change(
            &mut pending_rating_write
        ));
    }

    #[test]
    fn every_filter_result_that_can_replace_or_clear_source_revokes_consent() {
        assert!(!filter_selection_changes_source(
            FilterSelection::Stay,
            true
        ));
        assert!(filter_selection_changes_source(
            FilterSelection::Stay,
            false
        ));
        assert!(filter_selection_changes_source(
            FilterSelection::Select(4),
            true
        ));
        assert!(filter_selection_changes_source(
            FilterSelection::Empty,
            true
        ));
    }

    #[test]
    fn overwrite_dispatch_ownership_is_sticky_when_an_action_opens_the_modal() {
        let mut owns_dispatch = false;

        assert!(modal_dispatch_allows(
            &mut owns_dispatch,
            false,
            &crate::ui::UiAction::SaveAs,
            crate::ui::save_overwrite_action_allowed,
        ));
        assert!(!modal_dispatch_allows(
            &mut owns_dispatch,
            true,
            &crate::ui::UiAction::Trash,
            crate::ui::save_overwrite_action_allowed,
        ));
        assert!(modal_dispatch_allows(
            &mut owns_dispatch,
            true,
            &crate::ui::UiAction::CancelSaveOverwrite,
            crate::ui::save_overwrite_action_allowed,
        ));
        assert!(!modal_dispatch_allows(
            &mut owns_dispatch,
            false,
            &crate::ui::UiAction::Open,
            crate::ui::save_overwrite_action_allowed,
        ));
    }

    #[test]
    fn rating_dispatch_ownership_is_sticky_when_an_action_opens_the_modal() {
        let mut owns_dispatch = false;

        assert!(modal_dispatch_allows(
            &mut owns_dispatch,
            false,
            &crate::ui::UiAction::AssignRating(RatingAssignment::Set(
                crate::ratings::Rating::new(4).expect("valid test rating")
            )),
            crate::ui::rating_disclosure_action_allowed,
        ));
        assert!(!modal_dispatch_allows(
            &mut owns_dispatch,
            true,
            &crate::ui::UiAction::Trash,
            crate::ui::rating_disclosure_action_allowed,
        ));
        assert!(modal_dispatch_allows(
            &mut owns_dispatch,
            true,
            &crate::ui::UiAction::CancelRatingDisclosure,
            crate::ui::rating_disclosure_action_allowed,
        ));
        assert!(!modal_dispatch_allows(
            &mut owns_dispatch,
            false,
            &crate::ui::UiAction::Open,
            crate::ui::rating_disclosure_action_allowed,
        ));
    }

    #[test]
    fn informational_modal_dispatch_ownership_is_sticky() {
        let mut update_owns_dispatch = false;
        assert!(modal_dispatch_allows(
            &mut update_owns_dispatch,
            false,
            &crate::ui::UiAction::ShowUpdate,
            crate::ui::update_modal_action_allowed,
        ));
        assert!(!modal_dispatch_allows(
            &mut update_owns_dispatch,
            true,
            &crate::ui::UiAction::Trash,
            crate::ui::update_modal_action_allowed,
        ));
        assert!(modal_dispatch_allows(
            &mut update_owns_dispatch,
            true,
            &crate::ui::UiAction::CloseUpdate,
            crate::ui::update_modal_action_allowed,
        ));
        assert!(!modal_dispatch_allows(
            &mut update_owns_dispatch,
            false,
            &crate::ui::UiAction::Open,
            crate::ui::update_modal_action_allowed,
        ));

        let mut about_owns_dispatch = false;
        assert!(modal_dispatch_allows(
            &mut about_owns_dispatch,
            false,
            &crate::ui::UiAction::ShowAbout,
            crate::ui::about_modal_action_allowed,
        ));
        assert!(!modal_dispatch_allows(
            &mut about_owns_dispatch,
            true,
            &crate::ui::UiAction::SaveAs,
            crate::ui::about_modal_action_allowed,
        ));
        assert!(modal_dispatch_allows(
            &mut about_owns_dispatch,
            true,
            &crate::ui::UiAction::CloseAbout,
            crate::ui::about_modal_action_allowed,
        ));
        assert!(!modal_dispatch_allows(
            &mut about_owns_dispatch,
            false,
            &crate::ui::UiAction::OpenFolder,
            crate::ui::about_modal_action_allowed,
        ));

        let mut preferences_owns_dispatch = false;
        assert!(modal_dispatch_allows(
            &mut preferences_owns_dispatch,
            false,
            &crate::ui::UiAction::ShowPreferences,
            crate::ui::preferences_modal_action_allowed,
        ));
        assert!(!modal_dispatch_allows(
            &mut preferences_owns_dispatch,
            true,
            &crate::ui::UiAction::Trash,
            crate::ui::preferences_modal_action_allowed,
        ));
        assert!(modal_dispatch_allows(
            &mut preferences_owns_dispatch,
            true,
            &crate::ui::UiAction::SetFolderSort(crate::fs::FolderSort::Name),
            crate::ui::preferences_modal_action_allowed,
        ));
        assert!(modal_dispatch_allows(
            &mut preferences_owns_dispatch,
            true,
            &crate::ui::UiAction::ClosePreferences,
            crate::ui::preferences_modal_action_allowed,
        ));

        let mut associations_owns_dispatch = false;
        assert!(modal_dispatch_allows(
            &mut associations_owns_dispatch,
            false,
            &crate::ui::UiAction::ShowFileAssociations,
            crate::ui::file_associations_modal_action_allowed,
        ));
        assert!(!modal_dispatch_allows(
            &mut associations_owns_dispatch,
            true,
            &crate::ui::UiAction::Trash,
            crate::ui::file_associations_modal_action_allowed,
        ));
        assert!(modal_dispatch_allows(
            &mut associations_owns_dispatch,
            true,
            &crate::ui::UiAction::CloseFileAssociations,
            crate::ui::file_associations_modal_action_allowed,
        ));
    }

    fn assert_selected_replacement_stays_bound_to_accepted_source(
        fixture: &str,
        require_existing_provenance: bool,
    ) {
        let workspace = crate::ephemeral::TempWorkspace::new(fixture).unwrap();
        let path = workspace.path().join("selected.png");
        let original = workspace.path().join("original.png");
        let replacement = workspace.path().join("replacement.png");
        image::RgbImage::from_pixel(1, 1, image::Rgb([255, 0, 0]))
            .save(&path)
            .unwrap();
        image::RgbImage::from_pixel(1, 1, image::Rgb([0, 0, 255]))
            .save(&replacement)
            .unwrap();
        let accepted = crate::fs::ImageSource::open_regular(&path).unwrap();
        std::fs::rename(&path, &original).unwrap();
        std::fs::rename(&replacement, &path).unwrap();
        let replacement_source = crate::fs::ImageSource::open_regular(&path).unwrap();
        let mut playlist = Playlist::new(vec![path.clone()], 0);
        playlist.set_scan_provenance(&path, replacement_source.scan_provenance());

        assert!(bind_playlist_source_provenance(
            &mut playlist,
            &path,
            &accepted,
            require_existing_provenance,
        ));

        let provenance = playlist.scan_provenance(&path).unwrap();
        assert!(crate::fs::ImageSource::open_scanned(&path, provenance).is_err());
    }

    #[test]
    fn scan_before_display_preserves_the_explicitly_accepted_source() {
        assert_selected_replacement_stays_bound_to_accepted_source(
            "selected_scan_before_display",
            true,
        );
    }

    #[test]
    fn display_before_scan_preserves_the_explicitly_accepted_source() {
        assert_selected_replacement_stays_bound_to_accepted_source(
            "selected_display_before_scan",
            false,
        );
    }

    #[test]
    fn bare_digits_assign_ratings_and_repeat_never_writes() {
        assert_eq!(
            rating_assignment_for_key("0", false),
            Some(RatingAssignment::Clear)
        );
        for value in 1_u8..=5 {
            assert_eq!(
                rating_assignment_for_key(&value.to_string(), false),
                Some(RatingAssignment::Set(
                    crate::ratings::Rating::new(value).unwrap()
                ))
            );
            assert_eq!(rating_assignment_for_key(&value.to_string(), true), None);
        }
        assert_eq!(rating_assignment_for_key("6", false), None);
        assert_eq!(rating_assignment_for_key("1", true), None);
    }

    #[test]
    fn consumed_numeric_input_is_not_forced_into_rating_shortcuts() {
        for key in ["0", "1", "2", "3", "4", "5"] {
            assert!(!route_consumed_keyboard_key(
                &winit::keyboard::Key::Character(key.into()),
                false,
                false,
                false,
            ));
        }
    }

    #[test]
    fn menus_modals_and_popups_own_keyboard_shortcuts() {
        assert!(!application_shortcuts_blocked([false; 7]));
        for owner in 0..7 {
            let mut owners = [false; 7];
            owners[owner] = true;
            assert!(application_shortcuts_blocked(owners));
        }
    }

    #[test]
    fn held_space_release_unwinds_even_when_an_overlay_takes_shortcuts() {
        use winit::event::ElementState;
        use winit::keyboard::{Key, NamedKey};

        let space = Key::Named(NamedKey::Space);
        assert!(space_release_must_unwind(
            &space,
            ElementState::Released,
            true
        ));
        assert!(!space_release_must_unwind(
            &space,
            ElementState::Released,
            false
        ));
        assert!(!space_release_must_unwind(
            &space,
            ElementState::Pressed,
            true
        ));
    }

    #[test]
    fn filmstrip_layout_uses_the_projected_entry_count() {
        assert!(!filmstrip_is_available(0));
        assert!(!filmstrip_is_available(1));
        assert!(filmstrip_is_available(2));
    }

    #[test]
    fn curation_worker_dispatches_without_waiting_and_wakes_once() {
        let (started_sender, started_receiver) = mpsc::sync_channel(1);
        let (release_sender, release_receiver) = mpsc::sync_channel(1);
        let (wake_sender, wake_receiver) = mpsc::sync_channel(1);
        let (result_receiver, join) = spawn_curation_thread(
            "viewr-test-curation",
            move || {
                started_sender.send(()).unwrap();
                release_receiver.recv().unwrap();
                17_u8
            },
            move || wake_sender.send(()).unwrap(),
        )
        .expect("test worker should spawn");

        started_receiver.recv().unwrap();
        assert!(matches!(poll_worker(&result_receiver), WorkerPoll::Pending));
        release_sender.send(()).unwrap();
        wake_receiver.recv().unwrap();
        assert!(matches!(
            poll_worker(&result_receiver),
            WorkerPoll::Ready(17)
        ));
        join.join().unwrap();
        assert!(matches!(
            wake_receiver.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }

    #[test]
    fn curation_removal_path_is_only_source_removal() {
        let trash = CurationContext::Trash(RemovalContext {
            path: PathBuf::from("queued.png"),
            playlist_index: 2,
            scope: None,
            rating: RatingState::Unrated,
            provenance: None,
        });
        let permanent = CurationContext::PermanentDelete(RemovalContext {
            path: PathBuf::from("gone.png"),
            playlist_index: 0,
            scope: None,
            rating: RatingState::Unrated,
            provenance: None,
        });
        let restore = CurationContext::Restore(RestoreContext {
            submitted: 1,
            scope: None,
        });
        assert_eq!(trash.removal_path(), Some(Path::new("queued.png")));
        assert_eq!(permanent.removal_path(), Some(Path::new("gone.png")));
        assert_eq!(restore.removal_path(), None);
    }

    #[test]
    fn curation_worker_panic_disconnects_and_wakes_once() {
        let (wake_sender, wake_receiver) = mpsc::sync_channel(1);
        let (wake_release_sender, wake_release_receiver) = mpsc::sync_channel(1);
        let (result_receiver, join) = spawn_curation_thread::<u8>(
            "viewr-test-curation-panic",
            || panic!("controlled curation worker panic"),
            move || {
                wake_sender.send(()).unwrap();
                wake_release_receiver.recv().unwrap();
            },
        )
        .expect("test worker should spawn");

        wake_receiver.recv().unwrap();
        assert!(matches!(
            poll_worker(&result_receiver),
            WorkerPoll::Disconnected
        ));
        wake_release_sender.send(()).unwrap();
        assert!(join.join().is_err());
        assert!(matches!(
            wake_receiver.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }

    #[test]
    fn preserved_undo_indices_follow_same_scope_nonundoable_removals() {
        let workspace = crate::ephemeral::TempWorkspace::new("preserved_undo_indices").unwrap();
        let source_path = workspace.path().join("source.png");
        std::fs::write(&source_path, b"source").unwrap();
        let source = Arc::new(crate::fs::ImageSource::open(&source_path).unwrap());
        let record = |name: &str, playlist_index| TrashedFile {
            receipt: crate::curate::TrashReceipt::for_test(
                PathBuf::from(name),
                Arc::clone(&source),
            ),
            playlist_index,
        };
        let scope = Arc::new(PlaylistScope);
        let other_scope = Arc::new(PlaylistScope);
        let mut records = vec![record("b.png", 1), record("d.png", 3)];

        rebase_preserved_trash_action(&mut records, Some(&scope), Some(&scope), &[0]);
        assert_eq!(
            records
                .iter()
                .map(|record| record.playlist_index)
                .collect::<Vec<_>>(),
            vec![0, 2],
            "a permanent delete before the pending action shifts both receipts"
        );
        rebase_preserved_trash_action(&mut records, Some(&scope), Some(&scope), &[0]);
        assert_eq!(
            records
                .iter()
                .map(|record| record.playlist_index)
                .collect::<Vec<_>>(),
            vec![0, 1],
            "a later receiptless Trash move before the trailing receipt shifts it"
        );

        let mut simultaneous = vec![record("b.png", 1), record("d.png", 3)];
        rebase_preserved_trash_action(&mut simultaneous, Some(&scope), Some(&scope), &[0, 2]);
        assert_eq!(
            simultaneous
                .iter()
                .map(|record| record.playlist_index)
                .collect::<Vec<_>>(),
            vec![0, 2],
            "a trailing current item remains after the pending trailing receipt"
        );

        let mut unrelated = vec![record("b.png", 1)];
        rebase_preserved_trash_action(&mut unrelated, Some(&scope), Some(&other_scope), &[0]);
        assert_eq!(unrelated[0].playlist_index, 1);
    }

    #[test]
    fn heal_presentation_failure_keeps_app_state_and_routes_safe_retry_copy() {
        let mut image = DecodedImage {
            rgba: [18, 36, 54, 255].repeat(16 * 16),
            width: 16,
            height: 16,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: crate::color::WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        };
        let job = crate::heal::SpotHealJob::prepare(
            &image,
            &[crate::heal::StrokePoint { x: 8.0, y: 8.0 }],
            crate::heal::MIN_BRUSH_RADIUS,
        )
        .unwrap()
        .unwrap();
        let mut refresh = Some(HealRefresh {
            job,
            candidate_index: 1,
            candidate_count: 3,
        });
        let mut history = crate::heal::PatchHistory::new(64);
        let original_pixels = image.rgba.clone();
        let secret = "C:\\private\\album\\bad\n\u{202e}.png";
        let error = commit_presented_heal(
            &mut image,
            &mut history,
            &mut refresh,
            &crate::heal::SpotHealResult {
                patch: crate::heal::ImagePatch {
                    bounds: crate::edit::Rect {
                        x: 2,
                        y: 3,
                        width: 1,
                        height: 1,
                    },
                    rgba: vec![250, 1, 2, 255],
                },
                candidate_index: 2,
                candidate_count: 4,
            },
            None,
            true,
            |_, _| complete_patch_presentation(false, || Err(secret)),
        )
        .expect_err("the injected full-image fallback must fail");

        assert_eq!(image.rgba, original_pixels);
        assert!(!history.can_undo());
        assert!(!history.can_redo());
        let refresh = refresh.expect("the previous refresh must remain available");
        assert_eq!(refresh.candidate_index, 1);
        assert_eq!(refresh.candidate_count, 3);

        let message = edit_transaction_failure_message(
            crate::locale::Language::English,
            EditAction::SpotHeal,
            &error,
            false,
        );
        assert!(message.ends_with("Try again."));
        assert!(!message.contains("Spot healed"));
        assert!(!message.contains("private"));
        assert!(!message.contains('\n'));
        assert!(!message.contains('\u{202e}'));
    }

    #[test]
    fn spot_heal_success_copy_names_memory_and_save_as_boundaries() {
        let applied = heal_success_message(Language::English, false, 0, 4);
        assert!(applied.as_str().contains("in memory"));
        assert!(applied.as_str().contains("Save As"));
        assert!(applied.as_str().contains("Undo"));
        assert_eq!(
            heal_success_message(Language::English, true, 2, 4).as_str(),
            "Heal source 3 of 4"
        );
        assert_eq!(
            heal_success_message(Language::German, true, 2, 4).as_str(),
            "Reparaturquelle 3 von 4"
        );
    }

    #[test]
    fn preference_recovery_notice_combines_independent_fallbacks() {
        assert_eq!(startup_preference_recovery_notice(None, None, None), None);
        assert_eq!(
            startup_preference_recovery_notice(Some(PreferenceRecovery::Invalid), None, None),
            Some("Could not restore saved appearance. Using System.")
        );
        assert_eq!(
            startup_preference_recovery_notice(
                None,
                Some(crate::folder_sort_preference::Recovery::Oversized),
                None,
            ),
            Some("Could not restore saved folder sort. Using Latest First.")
        );
        assert_eq!(
            startup_preference_recovery_notice(None, None, Some(crate::locale::Recovery::Invalid),),
            Some("Could not restore the saved language. Using System.")
        );
        assert_eq!(
            startup_preference_recovery_notice(
                Some(PreferenceRecovery::Unreadable),
                Some(crate::folder_sort_preference::Recovery::Invalid),
                Some(crate::locale::Recovery::Unreadable),
            ),
            Some("Could not restore some saved preferences. Using safe system defaults for them.")
        );
        for notice in [
            startup_preference_recovery_notice(Some(PreferenceRecovery::Invalid), None, None),
            startup_preference_recovery_notice(
                None,
                Some(crate::folder_sort_preference::Recovery::Invalid),
                None,
            ),
            startup_preference_recovery_notice(None, None, Some(crate::locale::Recovery::Invalid)),
            startup_preference_recovery_notice(
                Some(PreferenceRecovery::Invalid),
                None,
                Some(crate::locale::Recovery::Invalid),
            ),
        ]
        .into_iter()
        .flatten()
        {
            assert!(crate::locale::is_cataloged(notice), "{notice}");
        }
    }

    #[test]
    fn heal_stroke_exit_is_terminal_and_point_collection_is_bounded() {
        let point = crate::heal::StrokePoint { x: 4.0, y: 5.0 };
        let mut stroke = vec![point];
        assert_eq!(
            append_heal_stroke_point(&mut stroke, None, DEFAULT_HEAL_BRUSH_RADIUS),
            HealStrokeUpdate::LeftImage
        );
        assert_eq!(stroke, vec![point]);

        let mut full = vec![point; crate::heal::MAX_STROKE_POINTS];
        assert_eq!(
            append_heal_stroke_point(
                &mut full,
                Some(crate::heal::StrokePoint { x: 100.0, y: 100.0 }),
                DEFAULT_HEAL_BRUSH_RADIUS,
            ),
            HealStrokeUpdate::TooManyPoints
        );
        assert_eq!(full.len(), crate::heal::MAX_STROKE_POINTS);
    }

    #[test]
    fn crop_recovery_preserves_every_auxiliary_job_terminal_state() {
        let path = PathBuf::from("source.png");
        let source_image = Arc::new(DecodedImage {
            rgba: vec![10, 20, 30, 255],
            width: 1,
            height: 1,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: crate::color::WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        });
        let transform = Transform {
            crop_start: Some((0.2, 0.3)),
            ..Transform::default()
        };
        let context = || AuxiliaryLoadContext {
            path: path.clone(),
            generation: 42,
        };
        let recovery = |auxiliary_job| CropRecovery {
            source_path: path.clone(),
            source_generation: 42,
            source_image: Arc::clone(&source_image),
            transform,
            animation: None,
            pages: None,
            auxiliary_job,
        };
        let output = || {
            (
                Ok(AuxiliarySequence::None),
                crate::image_info::ImageDetails::default(),
                RatingObservation {
                    state: RatingState::Unrated,
                    capability: RatingWriteCapability::ReadOnlyFormat,
                },
            )
        };

        let (pending_completion, pending_job) = OneShotJob::new(context(), || {});
        let pending = recovery(Some(pending_job)).into_restored_edit_state();
        assert!(matches!(
            pending.auxiliary_job.as_ref().unwrap().poll(),
            JobPoll::Pending
        ));
        assert_eq!(pending.transform.crop_start, None);
        drop(pending_completion);

        let (ready_completion, ready_job) = OneShotJob::new(context(), || {});
        assert!(ready_completion.complete(output()));
        let ready = recovery(Some(ready_job)).into_restored_edit_state();
        assert!(matches!(
            ready.auxiliary_job.as_ref().unwrap().poll(),
            JobPoll::Ready(_)
        ));

        let (disconnected_completion, disconnected_job) = OneShotJob::new(context(), || {});
        drop(disconnected_completion);
        let disconnected = recovery(Some(disconnected_job)).into_restored_edit_state();
        assert!(matches!(
            disconnected.auxiliary_job.as_ref().unwrap().poll(),
            JobPoll::Disconnected
        ));
    }

    #[test]
    fn worker_poll_distinguishes_pending_ready_and_disconnected() {
        let (sender, receiver) = mpsc::channel();
        assert!(matches!(poll_worker::<u8>(&receiver), WorkerPoll::Pending));
        sender.send(7).unwrap();
        assert!(matches!(poll_worker(&receiver), WorkerPoll::Ready(7)));
        drop(sender);
        assert!(matches!(
            poll_worker::<u8>(&receiver),
            WorkerPoll::Disconnected
        ));
    }

    #[test]
    fn canceling_a_heal_retains_and_invalidates_the_single_worker() {
        let (_sender, result_rx) = mpsc::channel::<HealWorkerOutput>();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut heal = HealTool {
            worker: Some(HealWorker {
                result_rx,
                cancel: cancel.clone(),
                apply_result: true,
                replacing_latest: false,
            }),
            ..HealTool::default()
        };

        heal.cancel_worker();

        assert!(heal.is_busy());
        assert!(cancel.load(Ordering::Relaxed));
        assert!(!heal.worker.as_ref().unwrap().apply_result);
    }

    #[test]
    fn test_load_icon() {
        assert!(load_icon().is_some(), "load_icon returned None!");
    }

    #[test]
    fn trash_undo_scope_requires_the_exact_playlist_instance() {
        let original = Arc::new(PlaylistScope);
        let same = Arc::clone(&original);
        let replacement = Arc::new(PlaylistScope);
        let playlist = Playlist::new(vec![PathBuf::from("active.jpg")], 0);

        assert!(restore_targets_active_playlist(
            Some(&playlist),
            Some(&same),
            Some(&original)
        ));
        assert!(!restore_targets_active_playlist(
            Some(&playlist),
            Some(&replacement),
            Some(&original)
        ));
        assert!(!restore_targets_active_playlist(
            Some(&playlist),
            Some(&original),
            None
        ));
        assert!(!restore_targets_active_playlist(
            Some(&playlist),
            None,
            Some(&original)
        ));
        assert!(!restore_targets_active_playlist(
            None,
            Some(&same),
            Some(&original)
        ));
    }

    #[test]
    fn spot_heal_requires_the_complete_source_image_on_the_gpu() {
        assert!(image_is_fully_displayed(
            Some((16_384, 8_192)),
            Some((16_384, 8_192))
        ));
        assert!(!image_is_fully_displayed(
            Some((32_768, 8_192)),
            Some((16_384, 8_192))
        ));
        assert!(!image_is_fully_displayed(Some((1, 1)), None));
        assert!(!image_is_fully_displayed(None, None));
    }

    #[test]
    fn performance_probe_samples_bounded_distinct_folder_positions() {
        assert!(performance_navigation_targets(0, 0).is_empty());
        assert!(performance_navigation_targets(0, 1).is_empty());
        assert_eq!(
            performance_navigation_targets(0, 100),
            VecDeque::from([25, 50, 75, 99])
        );
        assert_eq!(
            performance_navigation_targets(5, 8),
            VecDeque::from([2, 4, 6, 7])
        );
        assert_eq!(performance_navigation_targets(1, 2), VecDeque::from([0]));
    }

    #[test]
    fn unsettled_ui_restarts_the_idle_observation_window() {
        let mut probe = PerformanceProbe::new(Instant::now());
        probe.idle_until = Some(Instant::now());
        probe.idle_redraws = 42;

        probe.reset_idle_observation();

        assert_eq!(probe.idle_until, None);
        assert_eq!(probe.idle_redraws, 0);
    }

    #[test]
    fn delayed_egui_repaint_is_not_settled_idle() {
        assert!(!performance_ui_is_settled(Some(Instant::now())));
        assert!(performance_ui_is_settled(None));
    }

    #[test]
    fn idle_event_attribution_counts_only_own_non_redraw_events() {
        let mut probe = PerformanceProbe::new(Instant::now());
        probe.idle_until = Some(Instant::now());

        record_idle_event_attribution(Some(&mut probe), true, false, false);
        record_idle_event_attribution(Some(&mut probe), true, false, true);
        record_idle_event_attribution(Some(&mut probe), true, true, true);
        record_idle_event_attribution(Some(&mut probe), false, false, true);
        record_idle_event_attribution(None, true, false, true);

        assert_eq!(probe.idle_non_redraw_events, 2);
        assert_eq!(probe.idle_event_repaint_requests, 1);

        probe.idle_until = None;
        record_idle_event_attribution(Some(&mut probe), true, false, true);
        assert_eq!(probe.idle_non_redraw_events, 2);
        assert_eq!(probe.idle_event_repaint_requests, 1);
    }

    #[test]
    fn egui_repaint_delay_becomes_an_event_loop_deadline() {
        let now = Instant::now();
        assert_eq!(repaint_deadline(now, Duration::MAX), None);
        assert_eq!(repaint_deadline(now, Duration::ZERO), Some(now));
        assert_eq!(
            repaint_deadline(now, Duration::from_millis(500)),
            now.checked_add(Duration::from_millis(500))
        );
    }

    fn synthetic_print_dialog() -> PrintDialogState {
        let image = Arc::new(DecodedImage {
            rgba: vec![255; 8 * 4 * 4],
            width: 8,
            height: 4,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: crate::color::WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        });
        PrintDialogState::new(1, None, "sample.png".to_owned(), image, None)
    }

    #[test]
    fn print_soft_proof_follows_visible_photo_when_switching_sheet_modes() {
        use crate::ui::UiAction;
        let mut dialog = synthetic_print_dialog();
        dialog.soft_proof_profile = Some(crate::color::SoftProofProfile::grayscale_gamma_2_2());
        dialog.slots[0].out_of_gamut_percent = Some(12.0);
        apply_print_dialog_mutation(&mut dialog, UiAction::PrintSetMultiPhoto(true));
        apply_print_dialog_mutation(&mut dialog, UiAction::PrintAddCurrentSlot);
        dialog.slots[1].out_of_gamut_percent = Some(24.0);
        dialog.sync_soft_proof_out_of_gamut();
        assert_eq!(dialog.soft_proof_out_of_gamut_percent, Some(24.0));
        apply_print_dialog_mutation(&mut dialog, UiAction::PrintSetMultiPhoto(false));
        assert_eq!(dialog.soft_proof_out_of_gamut_percent, Some(12.0));
        apply_print_dialog_mutation(&mut dialog, UiAction::PrintSetMultiPhoto(true));
        assert_eq!(dialog.soft_proof_out_of_gamut_percent, Some(24.0));
    }

    #[test]
    fn print_unit_switch_keeps_an_exact_edge_inside_the_preview() {
        use crate::print_layout::{MeasurementUnit, PaperStock};
        use crate::ui::{PrintSizingChoice, UiAction};

        let mut dialog = synthetic_print_dialog();
        dialog.unit = MeasurementUnit::Millimeters;
        dialog.sizing = PrintSizingChoice::ExactSize;
        apply_print_dialog_mutation(
            &mut dialog,
            UiAction::PrintSetCustomPaperText("62,7".into(), "112,7".into()),
        );
        assert!(matches!(dialog.stock, PaperStock::Custom { .. }));
        // 0.25-inch margins on both sides leave precisely 100 x 50 mm.
        apply_print_dialog_mutation(
            &mut dialog,
            UiAction::PrintSetExactDimensionsText("100".into(), "50".into()),
        );
        let before = dialog.compute_plan().0.unwrap();
        for unit in [MeasurementUnit::Inches, MeasurementUnit::Millimeters] {
            apply_print_dialog_mutation(&mut dialog, UiAction::PrintSetUnit(unit));
            let after = dialog.compute_plan().0.unwrap();
            assert_eq!(after.page_size_pt, before.page_size_pt);
            let a = before.tiles[0];
            let b = after.tiles[0];
            assert_eq!(a.source_crop, b.source_crop);
            assert!((a.dest_pt.width_pt - b.dest_pt.width_pt).abs() < 1e-6);
            assert!((a.dest_pt.height_pt - b.dest_pt.height_pt).abs() < 1e-6);
        }
    }

    #[test]
    fn print_and_resize_dialog_state_validate_custom_paper_and_aspect_lock() {
        let img = Arc::new(DecodedImage {
            rgba: vec![255; 8 * 4 * 4],
            width: 8,
            height: 4,
            color_profile: crate::decode::ColorProfileStatus::AssumedSrgb,
            working_color: crate::color::WorkingColorEncoding::SRGB_RGBA8,
            decode_proof: None,
        });
        let mut dialog = PrintDialogState::new(1, None, "sample.png".to_owned(), img, None);
        dialog.stock = crate::print_layout::PaperStock::Custom {
            width_pt: 400.0,
            height_pt: 600.0,
        };
        dialog.custom_width_text = "abc".to_owned();
        let (plan, invalid) = dialog.compute_plan();
        assert!(plan.is_err());
        assert!(invalid);

        dialog.custom_width_text = "99999".to_owned();
        let (plan, invalid) = dialog.compute_plan();
        assert!(plan.is_err());
        assert!(invalid);

        let mut resize = ResizeDialogState::new(2, (1920, 1080));
        mutate_resize_dialog(
            &mut resize,
            crate::ui::UiAction::ResizeSetWidthText("960".to_owned()),
        );
        assert_eq!(resize.height_text, "540");
        mutate_resize_dialog(&mut resize, crate::ui::UiAction::ResizeApplyPercent(50));
        assert_eq!(
            (resize.width_text.as_str(), resize.height_text.as_str()),
            ("960", "540")
        );
        resize.width_text = "0".to_owned();
        assert!(
            resize
                .parsed_target(crate::locale::Language::English)
                .is_err()
        );
        resize.width_text = "10000".to_owned();
        resize.height_text = "10000".to_owned();
        assert!(
            resize
                .parsed_target(crate::locale::Language::English)
                .is_err()
        );

        // Stock/orientation UI edits mark cached DEVMODE dirty so it is patched
        // before opening PrintDlgExW while preserving printer selection and driver extras.
        dialog.printer_devmode_bytes = Some(vec![1, 2, 3, 4]);
        dialog.printer_devnames_bytes = Some(vec![5, 6, 7, 8]);
        dialog.printer_devmode_plan_dirty = false;
        apply_print_dialog_mutation(
            &mut dialog,
            crate::ui::UiAction::PrintSetOrientation(
                crate::print_layout::PageOrientation::Portrait,
            ),
        );
        assert!(dialog.printer_devmode_plan_dirty);
        assert_eq!(
            dialog.printer_devmode_bytes.as_deref(),
            Some(&[1, 2, 3, 4][..])
        );
        assert_eq!(
            dialog.printer_devnames_bytes.as_deref(),
            Some(&[5, 6, 7, 8][..])
        );

        dialog.printer_devmode_bytes = Some(vec![9, 10]);
        dialog.printer_devmode_plan_dirty = false;
        apply_print_dialog_mutation(
            &mut dialog,
            crate::ui::UiAction::PrintSetStock(crate::print_layout::PaperStock::Letter),
        );
        assert!(dialog.printer_devmode_plan_dirty);
        assert_eq!(dialog.printer_devmode_bytes.as_deref(), Some(&[9, 10][..]));
        assert_eq!(
            dialog.printer_devnames_bytes.as_deref(),
            Some(&[5, 6, 7, 8][..])
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn win32_print_devmode_header_and_patch_respect_bounds_and_stocks() {
        let min_size = std::mem::size_of::<windows_sys::Win32::Graphics::Gdi::DEVMODEW>();
        let min_u16 = u16::try_from(min_size).expect("DEVMODEW fits u16");
        assert!(windows_print::validate_devmode_header(min_size, min_u16, 0));
        assert!(windows_print::validate_devmode_header(
            min_size + 64,
            min_u16,
            64
        ));
        assert!(!windows_print::validate_devmode_header(
            min_size - 1,
            min_u16,
            0
        ));
        assert!(!windows_print::validate_devmode_header(
            min_size,
            min_u16 - 1,
            0
        ));
        assert!(!windows_print::validate_devmode_header(
            min_size + 32,
            min_u16,
            64
        ));

        let mut dm: windows_sys::Win32::Graphics::Gdi::DEVMODEW = unsafe { std::mem::zeroed() };
        dm.dmSize = min_u16;
        dm.dmFields = windows_sys::Win32::Graphics::Gdi::DM_FORMNAME;
        dm.dmFormName[0] = u16::from(b'A');
        windows_print::patch_devmode_for_plan(
            &mut dm,
            crate::print_layout::PaperStock::A4,
            crate::print_layout::PageOrientation::Landscape,
        );
        // SAFETY: printer DEVMODEW uses Anonymous1.Anonymous1 fields.
        let dev_a4 = unsafe { dm.Anonymous1.Anonymous1 };
        assert_eq!(
            dm.dmFields & windows_sys::Win32::Graphics::Gdi::DM_FORMNAME,
            0
        );
        assert_eq!(dm.dmFormName, [0; 32]);
        assert_ne!(
            dm.dmFields & windows_sys::Win32::Graphics::Gdi::DM_PAPERSIZE,
            0
        );
        assert_eq!(
            dm.dmFields & windows_sys::Win32::Graphics::Gdi::DM_PAPERWIDTH,
            0
        );
        assert_eq!(dev_a4.dmPaperSize, 9);
        assert_eq!(dev_a4.dmOrientation, 2);
        assert_eq!(dev_a4.dmScale, 100);

        windows_print::patch_devmode_for_plan(
            &mut dm,
            crate::print_layout::PaperStock::Photo4x6In,
            crate::print_layout::PageOrientation::Landscape,
        );
        // SAFETY: printer DEVMODEW uses Anonymous1.Anonymous1 fields.
        let dev_4x6 = unsafe { dm.Anonymous1.Anonymous1 };
        assert_ne!(
            dm.dmFields & windows_sys::Win32::Graphics::Gdi::DM_PAPERWIDTH,
            0
        );
        assert_eq!(dev_4x6.dmPaperSize, 256);
        assert_eq!(dev_4x6.dmPaperWidth, 1016);
        assert_eq!(dev_4x6.dmPaperLength, 1524);

        windows_print::patch_devmode_for_plan(
            &mut dm,
            crate::print_layout::PaperStock::Photo10x15Cm,
            crate::print_layout::PageOrientation::Portrait,
        );
        // SAFETY: printer DEVMODEW uses Anonymous1.Anonymous1 fields.
        let dev_10x15 = unsafe { dm.Anonymous1.Anonymous1 };
        assert_ne!(
            dm.dmFields & windows_sys::Win32::Graphics::Gdi::DM_PAPERWIDTH,
            0
        );
        assert_ne!(
            dm.dmFields & windows_sys::Win32::Graphics::Gdi::DM_PAPERLENGTH,
            0
        );
        assert_eq!(dev_10x15.dmPaperSize, 256);
        assert_eq!(dev_10x15.dmPaperWidth, 1000);
        assert_eq!(dev_10x15.dmPaperLength, 1500);
        assert_eq!(dev_10x15.dmOrientation, 1);
        assert_eq!(dev_10x15.dmScale, 100);
    }
}
