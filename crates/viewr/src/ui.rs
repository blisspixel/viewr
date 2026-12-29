//! Immediate-mode chrome: menus, docked collapsible panels, empty state, crop
//! overlay, and toasts.
//!
//! Design intent (see `docs/DESIGN.md`): persistent controls reserve their own
//! space and never cover the photo. Amber marks active tools only.

use crate::chrome::{
    ChromeControl, ChromeInput, ChromeViewModel, DisclosureDirection, DisclosureView, DockInput,
    PanelKind, PositionedPanel, ToolControlView, folder_previews_heading, spot_heal_panel_heading,
    tools_panel_heading,
};
pub use crate::chrome::{
    ChromeLayout, DockSide, DockState, FILMSTRIP_PANEL_HEIGHT, FILMSTRIP_RAIL_HEIGHT,
    HEAL_PANEL_WIDTH, IMAGE_INFO_PANEL_WIDTH, TOOLS_PANEL_WIDTH, TOOLS_RAIL_WIDTH, TOP_BAR_HEIGHT,
    viewport_insets,
};
pub(crate) use crate::chrome::{RATING_RECOVERY_STATUS, SAVE_RECOVERY_STATUS};
use crate::edit_state::{CanvasTool, canvas_tool};
use crate::locale::{Language, tr};
use crate::shortcuts::{TopMenu, menu_access_keys};
use egui::containers::scroll_area::ScrollBarVisibility;
use egui::text::LayoutJob;
use egui::{
    Align2, Area, Color32, CornerRadius, CursorIcon, FontId, Frame, Panel, Pos2, Rect, RichText,
    Role, ScrollArea, Sense, Stroke, TextFormat, Vec2, WidgetInfo,
};

/// Complete egui-winit input using observed dimensions rather than querying a
/// native drawable that can disappear between event dispatch and presentation.
pub(crate) fn prepare_frame_input(
    mut input: egui::RawInput,
    physical_size: (u32, u32),
    native_scale: f32,
    interface_scale: f32,
    elapsed: f64,
) -> egui::RawInput {
    let points = Vec2::new(physical_size.0 as f32, physical_size.1 as f32)
        / (native_scale * interface_scale);
    input.time = Some(elapsed);
    input.screen_rect =
        (points.x > 0.0 && points.y > 0.0).then(|| Rect::from_min_size(Pos2::ZERO, points));
    input.viewport_id = egui::ViewportId::ROOT;
    input
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .native_pixels_per_point = Some(native_scale);
    input
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ChromeColors {
    accent: Color32,
    accent_ink: Color32,
    text: Color32,
    muted: Color32,
    panel: Color32,
    raised: Color32,
    active: Color32,
    border: Color32,
}

fn chrome_colors_for(mode: crate::theme::Mode) -> ChromeColors {
    let palette = crate::theme::chrome_palette_for(mode);
    let color = |rgba: [u8; 4]| {
        let [red, green, blue, alpha] = rgba;
        Color32::from_rgba_unmultiplied(red, green, blue, alpha)
    };
    ChromeColors {
        accent: color(palette.accent),
        accent_ink: color(palette.accent_ink),
        text: color(palette.text),
        muted: color(palette.muted),
        panel: color(palette.panel),
        raised: color(palette.raised),
        active: color(palette.active),
        border: color(palette.border),
    }
}

fn chrome_colors(ui: &egui::Ui) -> ChromeColors {
    ui.ctx()
        .data(|data| data.get_temp(egui::Id::unique("viewr_chrome_colors")))
        .unwrap_or_else(|| chrome_colors_for(crate::theme::Mode::Dark))
}

fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    let [red, green, blue, _] = color.to_array();
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

#[cfg(target_os = "macos")]
const PRIMARY_MODIFIER: &str = "Cmd";
#[cfg(not(target_os = "macos"))]
const PRIMARY_MODIFIER: &str = "Ctrl";

const TOP_STATUS_MAX_WIDTH: f32 = 220.0;
const TOP_STATUS_COMPACT_MAX_WIDTH: f32 = 172.0;
/// Smallest filename slice kept legible when a status needs the strip.
const TOP_FILE_NAME_MIN_WIDTH: f32 = 120.0;
/// Platform fonts can paint a chip wider than `layout_no_wrap` reports.
/// Hold this much back from a wide-window notice so the filename slice
/// still reaches its minimum on those hosts.
const TOP_STRIP_FONT_SLACK: f32 = 12.0;
const TOP_PAGE_STEP_WIDTH: f32 = 24.0;
const TOP_PAGE_STEP_SPACING: f32 = 2.0;
const TOP_PAGE_STEP_GLYPH_SIZE: f32 = 14.0;
const TOP_PAGE_PREVIOUS_GLYPH: &str = "\u{23F4}";
const TOP_PAGE_NEXT_GLYPH: &str = "\u{23F5}";
const TOP_METADATA_GAP: f32 = 8.0;
/// Extra separation egui adds between the top-bar reading items.
///
/// The reading strip sets this itself so its 8px gaps stay legible whatever
/// spacing the menu titles beside it use.
const TOP_METADATA_SPACING: f32 = 2.0;

const OPEN_FILE_SCOPE_HELP: &str = tr!(
    "Open one image. When access allows, viewr also browses supported images in its folder for this session."
);
const OPEN_FOLDER_SCOPE_HELP: &str =
    tr!("Choose a folder explicitly and browse its supported images for this session.");
const PASTE_PATH_SCOPE_HELP: &str = tr!("Open an image or folder path from the clipboard.");
const OPEN_WITH_HELP: &str = tr!(
    "Opens the original file, including embedded metadata, in an app you choose. Unsaved viewr edits are not included. That app's privacy rules apply. If the other app changes the file, viewr reloads it when that is safe, or asks you to press F5 when unsaved edits would be lost."
);
const COPY_IMAGE_HELP: &str =
    tr!("Copies the image on screen, including unsaved rotation, flips, crop, and Spot Heal.");
const LOCAL_PRIVACY_SUMMARY: &str = "Local only. No cloud or viewr activity log.";
const APPEARANCE_SCOPE_HELP: &str = tr!(
    "Changes app chrome and its default canvas. Image pixels stay unchanged; Image Background overrides the canvas separately."
);
pub(crate) use crate::crop_state::{CROP_RECOVERY_STATUS, PREVIEW_RECOVERY_STATUS};
// Anchor the naturally sized startup card from a stable top-left point on its first sizing pass.
const EMPTY_STATE_EXPECTED_HEIGHT: f32 = 308.0;
const MODAL_FOCUS_STATE: &str = "modal_focus_state";
/// Stable identity of the accessibility node that stands for the image canvas.
const IMAGE_CANVAS_NODE: &str = "viewr image canvas";

/// Actions dispatched from the UI to be handled by the main application logic.
pub(crate) enum UiAction {
    /// Request the same safe close as the native window close control.
    Exit,
    /// Open a new image file dialog.
    Open,
    /// Open a folder with explicit user consent for sibling navigation.
    OpenFolder,
    /// Open an image or folder path copied to the clipboard.
    PastePath,
    /// Copy the on-screen image, including unsaved view edits, to the clipboard.
    CopyImage,
    /// Change the session-only typed path, without opening or persisting it.
    SetOpenPathText(String),
    /// Open the typed path through the same file/folder entry policy.
    OpenEnteredPath,
    /// Change the session-only Save As destination, without writing it.
    SetSavePathText(String),
    /// Save the current image to the typed destination.
    SaveEnteredPath,
    /// Decode the current file from disk again, bypassing the neighbor cache.
    Reload,
    /// Open a save as dialog.
    SaveAs,
    /// Open in-memory Image Resize modal.
    ShowResize,
    /// Close Image Resize modal without changing the image.
    CloseResize,
    /// Update target Resize width input text.
    ResizeSetWidthText(String),
    /// Update target Resize height input text.
    ResizeSetHeightText(String),
    /// Toggle aspect ratio lock inside Image Resize modal.
    ResizeSetLockAspect(bool),
    /// Apply a quick percentage scale preset inside Image Resize modal.
    ResizeApplyPercent(u32),
    /// Choose resampling filter inside Image Resize modal.
    ResizeSetFilter(crate::edit::ResizeFilter),
    /// Execute in-memory Image Resize on a background worker.
    ApplyResize,
    /// Select composition guide shown inside Crop mode.
    SetCropGuide(crate::guides::CompositionGuide),
    /// Select composition guide shown during normal image viewing.
    SetViewGuide(crate::guides::CompositionGuide),
    /// Flip / rotate asymmetric composition guide orientation clockwise.
    FlipGuideOrientation,
    /// Toggle highlight and shadow clipping zebras overlay.
    ToggleClippingZebras,
    /// Toggle GPU focus peaking overlay.
    ToggleFocusPeaking,
    /// Open actual-size Print preview modal.
    ShowPrint,
    /// Close Print preview modal without submitting a job.
    ClosePrint,
    /// Toggle single photo vs multiple photos per sheet.
    PrintSetMultiPhoto(bool),
    /// Select paper stock preset or custom paper.
    PrintSetStock(crate::print_layout::PaperStock),
    /// Update custom paper dimensions text `(width, height)`.
    PrintSetCustomPaperText(String, String),
    /// Change page orientation.
    PrintSetOrientation(crate::print_layout::PageOrientation),
    /// Change sizing mode (Fit, Fill/crop, Exact size).
    PrintSetSizing(PrintSizingChoice),
    /// Change measurement unit (Inches or Millimeters).
    PrintSetUnit(crate::print_layout::MeasurementUnit),
    /// Update exact physical dimensions text `(width, height)`.
    PrintSetExactDimensionsText(String, String),
    /// Toggle aspect ratio lock in Exact size mode.
    PrintSetLockAspect(bool),
    /// Select active tile slot in multi-photo mode.
    PrintSelectSlot(usize),
    /// Adjust normalized crop pan offset `(offset_x, offset_y)` for a tile slot.
    PrintSetSlotOffset(usize, f32, f32),
    /// Add another copy of the current photo to the sheet.
    PrintAddCurrentSlot,
    /// Add the next photo from the open folder to the sheet.
    PrintAddNextFolderSlot,
    /// Remove a slot from the multi-photo sheet.
    PrintRemoveSlot(usize),
    /// Update multi-photo tile gap text in the active unit.
    PrintSetGapText(String),
    /// Toggle optional trim marks on multi-photo sheets.
    PrintSetTrimMarks(bool),
    /// Explicitly omit trim marks when they exceed the printable area.
    PrintOmitTrimMarks,
    /// Hand off to the native print dialog (with post-dialog recheck).
    PrintSubmit,
    /// Export an exact-point lossless PDF locally.
    PrintExportPdf,
    /// Disable Print preview soft-proofing.
    PrintSoftProofOff,
    /// Enable built-in Grayscale (Gamma 2.2) soft-proofing in Print preview.
    PrintSoftProofGrayscale,
    /// Choose a local `.icc`/`.icm` profile for session-only Print preview soft-proofing.
    PrintSoftProofLoadIcc,
    /// Change rendering intent for Print preview soft-proofing.
    PrintSoftProofSetIntent(crate::color::SoftProofIntent),
    /// Toggle out-of-gamut highlight overlay in Print preview.
    PrintSoftProofSetGamutWarning(bool),
    /// Confirm replacement of the exact captured Save As destination.
    ConfirmSaveOverwrite,
    /// Cancel a pending Save As overwrite without changing the destination.
    CancelSaveOverwrite,
    /// Ask the operating system which external app should open the current source.
    OpenWith,
    /// Move the current file to the trash.
    Trash,
    /// Undo the last trash operation.
    UndoTrash,
    /// Set the session-only image background. Checkerboard is not persisted.
    SetBackground(crate::theme::ImageBackground),
    /// Set the application appearance preference.
    SetTheme(crate::theme::Preference),
    /// Set the persisted user-interface language.
    SetLanguage(crate::locale::Preference),
    /// Change and persist the default order of images in folders.
    SetFolderSort(crate::fs::FolderSort),
    /// Open persistent application preferences.
    ShowPreferences,
    /// Close persistent application preferences.
    ClosePreferences,
    /// Open the opt-in operating-system file-association guide.
    ShowFileAssociations,
    /// Close the opt-in operating-system file-association guide.
    CloseFileAssociations,
    /// Open the About viewr surface.
    ShowAbout,
    /// Close the About viewr surface.
    CloseAbout,
    /// Open the keyboard shortcut catalog.
    ShowKeyboardShortcuts,
    /// Close the keyboard shortcut catalog.
    CloseKeyboardShortcuts,
    /// Open the local update-instructions surface.
    ShowUpdate,
    /// Close the local update-instructions surface.
    CloseUpdate,
    /// Assign or clear the current image's embedded rating.
    AssignRating(crate::ratings::RatingAssignment),
    /// Change the session-only folder rating threshold.
    SetRatingFilter(crate::ratings::RatingFilter),
    /// Confirm the first embedded-metadata write in this process session.
    ConfirmRatingDisclosure,
    /// Cancel the pending embedded-metadata write.
    CancelRatingDisclosure,
    /// Clear the active threshold and return to the retained folder position.
    ShowAllRatings,
    /// Toggle the Image Info panel.
    ToggleImageInfo,
    /// Show or fully hide the docked tools panel.
    ToggleToolsPanelVisibility,
    /// Expand or collapse the visible tools panel.
    ToggleToolsPanelExpansion,
    /// Show or fully hide the docked folder-preview panel.
    ToggleFilmstripPanelVisibility,
    /// Expand or collapse the visible folder-preview panel.
    ToggleFilmstripPanelExpansion,
    /// Move the tools panel to a horizontal edge.
    SetToolsPanelSide(DockSide),
    /// Move Image Information to a horizontal edge.
    SetImageInfoSide(DockSide),
    /// Toggle whether Save As retains EXIF (default off = strip).
    ToggleRetainExif,
    /// Keep windowed Fit from enlarging for this session. Not saved.
    ToggleCapFitAtActualSize,
    /// Move to the next photo after an accepted rating. Not saved.
    ToggleAdvanceAfterRating,
    /// Collapse exact same-folder RAW+JPEG pairs to the JPEG for this session. Not saved.
    TogglePairRawJpeg,
    /// Pause or resume the current animated image.
    ToggleAnimationPlayback,
    /// Step the current animation frame or document page without wrapping.
    StepSequence(isize),
    /// Retry decoding the selected path after a load failure.
    RetryLoad,
    /// Rotate the image clockwise.
    RotateCw,
    /// Rotate the image counter-clockwise.
    RotateCcw,
    /// Flip the image horizontally.
    FlipH,
    /// Flip the image vertically.
    FlipV,
    /// Toggle fullscreen mode.
    ToggleFullscreen,
    /// Enter or leave the transient full-image mosaic.
    ToggleMosaic,
    /// Open one fully loaded mosaic photo by canonical playlist index.
    OpenMosaicPhoto(usize),
    /// Enter or leave the transient two-up linked-zoom compare view.
    ToggleCompare,
    /// Move focus to one side of the two-up compare view.
    FocusCompareSide(crate::compare::CompareSide),
    /// Reset the image to fit inside the available viewport.
    FitToView,
    /// Display one image pixel per physical screen pixel.
    ActualSize,
    /// Increase zoom around the image-safe viewport center.
    ZoomIn,
    /// Decrease zoom around the image-safe viewport center.
    ZoomOut,
    /// Jump to an absolute playlist index.
    NavigateTo(usize),
    /// Toggle the crop tool mode.
    ToggleCrop,
    /// Apply the current crop area.
    ApplyCrop,
    /// Cancel crop without applying.
    CancelCrop,
    /// Set the aspect ratio for the crop tool.
    SetCropRatio(crate::crop::CropRatio),
    /// Update the session-local numeric custom crop ratio.
    SetCustomCropRatio(u16, u16),
    /// Swap the active crop ratio between landscape and portrait.
    SwapCropRatio,
    /// Adjust interactive horizon straighten angle in degrees (`-45..=+45`).
    SetCropStraighten(f32),
    /// Reset horizon straighten angle back to zero.
    ResetCropStraighten,
    /// Move the crop selection using a logical-screen pointer delta.
    MoveCrop {
        /// Current logical-screen pointer position.
        pointer: [f32; 2],
        /// Logical-screen movement since the previous frame.
        delta: [f32; 2],
    },
    /// Resize from the handle at `handle_center` toward `pointer`.
    ResizeCrop {
        /// Logical-screen center of the active handle.
        handle_center: [f32; 2],
        /// Current logical-screen pointer position.
        pointer: [f32; 2],
    },
    /// Enter or leave the focused spot-heal tool.
    ToggleHeal,
    /// Close the right-click context menu.
    CloseContextMenu,
    /// Change the spot-heal radius in source-image pixels.
    SetHealBrushRadius(u32),
    /// Change the spot-heal feather as a percentage of brush radius.
    SetHealFeather(u8),
    /// Re-run the latest repair with the next ranked source patch.
    RefreshHealSource,
    /// Undo the latest in-memory pixel edit.
    UndoEdit,
    /// Reapply the latest undone in-memory pixel edit.
    RedoEdit,
    /// Permanently delete the current image (UI will confirm).
    PermanentDelete,
}

/// How a chrome outcome message reaches assistive technology.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ToastAnnouncement {
    /// Visible only; screen readers find it by review, not by announcement.
    #[default]
    Visual,
    /// Announced politely because it is the only feedback for an action the
    /// user just requested. The sender chooses the kind; it is never inferred
    /// from wording, so every catalog language announces the same messages.
    PoliteStatus,
}

/// Transient chrome message and how it is announced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ToastView {
    pub text: String,
    pub announcement: ToastAnnouncement,
}

/// Owned frame inputs for drawing chrome.
#[allow(clippy::struct_excessive_bools)] // independent UI mode bits for one frame
pub(crate) struct UiFrameOwned {
    /// Raw dock facts captured once by the event loop for layout and paint.
    pub(crate) dock: DockInput,
    /// Whether Save As will retain EXIF (default false = strip).
    pub retain_exif: bool,
    /// Session-only cap that keeps windowed Fit from enlarging. Not saved.
    pub cap_fit_at_actual_size: bool,
    /// Session-only cull step after an accepted rating. Not saved.
    pub advance_after_rating: bool,
    /// Session-only exact-stem RAW+JPEG pair collapse. Not saved.
    pub pair_raw_jpeg: bool,
    /// Privacy-safe basename of the paired camera RAW twin for the presented JPEG.
    pub paired_raw_twin_name: Option<String>,
    /// Number of paired camera RAW twins hidden in the current folder.
    pub hidden_raw_twin_count: usize,
    /// Session-only image background. Theme default follows the resolved appearance.
    pub background_override: crate::theme::ImageBackground,
    /// Whether the decoded image has any alpha byte below 255.
    pub has_transparency: bool,
    /// Whether the currently displayed photo is a reduced-IDCT neighbor preview
    /// while full resolution loads in the background.
    pub reduced_preview: bool,
    /// User-selected appearance preference.
    pub theme_preference: crate::theme::Preference,
    /// Resolved appearance after applying the system choice.
    pub theme_mode: crate::theme::Mode,
    /// Whether the About viewr surface is open.
    pub show_about: bool,
    /// Whether the keyboard shortcut catalog is open.
    pub show_keyboard_shortcuts: bool,
    /// Whether the local update-instructions surface is open.
    pub show_update: bool,
    /// Whether persistent application preferences are open.
    pub show_preferences: bool,
    /// Whether the opt-in file-association guide is open.
    pub show_file_associations: bool,
    /// Actual-size Print preview dialog state when open.
    pub print: Option<PrintUiState>,
    /// Persisted default folder ordering.
    pub folder_sort: crate::fs::FolderSort,
    /// Persisted choice and resolved bundled language catalog.
    pub language_preference: crate::locale::Preference,
    pub language: crate::locale::Language,
    /// Current embedded rating, folder filter, and write state.
    pub rating: RatingUiState,
    /// Privacy-safe basename of the file awaiting first-rating write consent.
    pub pending_rating_disclosure_name: Option<String>,
    /// Whether an external handoff may have made the displayed pixels stale.
    pub external_edit_pending: bool,
    /// Whether the selected path no longer names the presented file.
    pub source_gone: bool,
    /// Privacy-safe basename for the currently presented pixels (display only).
    pub file_path: Option<String>,
    /// Privacy-safe basename of the currently selected file.
    pub selected_file_name: Option<String>,
    /// Session-only typed path. Never stored as a preference or history.
    pub open_path_text: String,
    /// Inline feedback for the last typed-path attempt.
    pub open_path_error: Option<String>,
    /// Session-only Save As destination. Never stored as a preference.
    pub save_path_text: String,
    /// Inline feedback for the last typed Save As destination.
    pub save_path_error: Option<String>,
    /// Pixel dimensions of the current image, if any.
    pub img_size: Option<(u32, u32)>,
    /// The dimensions are an embedded DNG or ARW preview, not the sensor image.
    pub embedded_preview: bool,
    /// Playback state for an animated image.
    pub animation: Option<AnimationUiInfo>,
    /// Still-page state for a multi-page TIFF or multi-size ICO.
    pub pages: Option<PageUiInfo>,
    /// Best-effort local file and camera metadata.
    pub details: Option<crate::image_info::ImageDetails>,
    /// How the displayed pixels were normalized for the sRGB render pipeline.
    pub color_profile: Option<crate::decode::ColorProfileStatus>,
    /// Measured local decode for the opened image. Absent until a file decode is published.
    pub decode_proof: Option<crate::decode::DecodeProof>,
    /// How the current sRGB swapchain relates to the display that owns the window.
    pub display_output: crate::display_state::DisplayOutputStatus,
    /// Crop tool active.
    pub is_cropping: bool,
    /// Active crop aspect lock.
    pub crop_ratio: crate::crop::CropRatio,
    /// Session-local custom ratio fields shown by the crop picker.
    pub custom_crop_ratio: (u16, u16),
    /// The displayed texture represents every source pixel Spot Heal can edit.
    pub heal_supported: bool,
    /// A spot-heal worker is processing the current stroke.
    pub heal_busy: bool,
    /// A pointer stroke is actively collecting spot-heal samples.
    pub heal_painting: bool,
    /// Spot-heal radius in source-image pixels.
    pub heal_brush_radius: u32,
    /// Spot-heal feather as a percentage of brush radius.
    pub heal_feather_percent: u8,
    /// Selected and total ranked source patches for the latest repair.
    pub heal_source: Option<(usize, usize)>,
    /// Whether the edit history contains an undo entry before UI gating.
    pub has_undo_edit: bool,
    /// Whether the edit history contains a redo entry before UI gating.
    pub has_redo_edit: bool,
    /// Whether a retained exact Trash receipt exists before UI gating.
    pub has_undo_trash: bool,
    /// Whether crop or Spot Heal pixels differ from the source on disk.
    pub has_unsaved_pixel_edits: bool,
    /// Whether a prior Restore must reconcile before Undo ownership can be replaced.
    pub restore_recovery_unsettled: bool,
    /// A Trash or permanent-delete outcome requires review before more removals.
    pub removal_recovery_unsettled: bool,
    /// Hand tool is currently dragging.
    pub is_panning: bool,
    /// Space is held for the temporary pan tool.
    pub space_held: bool,
    /// A decode or display-preparation job is blocking image actions.
    pub is_loading: bool,
    /// A selected source is decoding or preparing its first display preview.
    pub is_opening: bool,
    /// Most recent decode failure for the selected path.
    pub load_error: Option<String>,
    /// Raw decoder or I/O line for Image Information. Absent for status text.
    pub decoder_detail: Option<String>,
    /// Whether Retry can help the current load error. Status text keeps this true.
    pub load_retry_allowed: bool,
    /// An explicit Save As encode is running.
    pub save_busy: bool,
    /// A print or exact-point PDF export job is running.
    pub print_busy: bool,
    /// An off-UI-thread Image Resize job is running.
    pub resize_busy: bool,
    /// Session-only Resize modal state, if open.
    pub resize: Option<ResizeUiState>,
    /// Composition overlay active while in Crop mode.
    pub crop_guide: crate::guides::CompositionGuide,
    /// Composition overlay active during normal viewing.
    pub view_guide: crate::guides::CompositionGuide,
    /// Orientation flip state for asymmetric composition overlays.
    pub guide_orientation: crate::guides::GuideOrientation,
    /// Bounded RGB and luminance histogram of the presented image.
    pub histogram: Option<std::sync::Arc<crate::inspect::ImageHistogram>>,
    /// Highlight/shadow clipping zebra overlay active.
    pub clipping_zebras: bool,
    /// GPU Sobel focus peaking overlay active.
    pub focus_peaking: bool,
    /// Temporary Hold-to-Inspect 100% loupe active.
    pub loupe_active: bool,
    /// Displayed image bounding rectangle in logical UI coordinates `[x0, y0, x1, y1]`.
    pub image_screen_rect: Option<[f32; 4]>,
    /// A clipboard copy of the on-screen image is running.
    pub copy_busy: bool,
    /// An existing captured destination awaits app-owned overwrite consent.
    pub save_overwrite_pending: bool,
    /// A lost Save As completion requires restart before another export.
    pub save_recovery_unsettled: bool,
    /// A full-resolution crop is being applied off the UI thread.
    pub crop_busy: bool,
    /// A lost crop completion requires restart before another crop.
    pub crop_recovery_unsettled: bool,
    /// A lost display-preview completion requires restart before more preview work.
    pub preview_recovery_unsettled: bool,
    /// Retry for the current load would require the lost display-preview executor.
    pub preview_load_retry_blocked: bool,
    /// Fixed, path-private description of active Trash, delete, or restore work.
    pub curation_status: Option<String>,
    /// Whether the curation owner can accept another displayed image for Trash.
    pub trash_move_busy: bool,
    /// Durable guidance when a worker or provider leaves a curation outcome unknown.
    pub curation_recovery_status: Option<String>,
    /// A folder scan is still deciding the active playlist scope.
    pub folder_scan_busy: bool,
    /// A native Open With request is still verifying the bound source.
    pub source_verification_busy: bool,
    /// 1-based index and total in the folder playlist, if known.
    pub playlist_pos: Option<(usize, usize)>,
    /// Physical display pixels per source-image pixel (`1.0` = actual size).
    pub pixel_scale: f32,
    /// Transient toast message (trash undo hint, etc.).
    pub toast: Option<ToastView>,
    /// Transient full-image mosaic geometry and status.
    pub mosaic: Option<MosaicUiState>,
    /// Transient two-up compare geometry, status, and accessibility state.
    pub compare: Option<CompareUiState>,
    /// Neighbor filmstrip entries.
    pub filmstrip: Vec<FilmstripItem>,
    /// Crop rectangle in screen pixels `[x0, y0, x1, y1]` when previewing.
    pub crop_screen: Option<[f32; 4]>,
    /// Crop rectangle in source-image UV coordinates for exact pixel dimensions.
    pub crop_uv: Option<[f32; 4]>,
    /// Horizon straighten angle in degrees (`-45..=+45`) during Crop mode.
    pub crop_straighten_degrees: f32,
    /// Source-space straighten angle (sign-adjusted for odd flip parity) for
    /// exact pixel-bound readouts matching export.
    pub crop_straighten_effective_degrees: f32,
    /// Whether the visible/exported crop swaps source width and height.
    pub crop_swaps_axes: bool,
    /// Image-safe viewport in logical UI coordinates `[x0, y0, x1, y1]`.
    pub image_viewport: Option<[f32; 4]>,
    /// Current spot-heal stroke projected into logical screen coordinates.
    pub heal_stroke_screen: Vec<[f32; 2]>,
    /// Current pointer position in logical screen coordinates while healing.
    pub heal_cursor_screen: Option<[f32; 2]>,
    /// Brush radius in logical screen pixels.
    pub heal_brush_screen_radius: f32,
    /// Screen position of the right-click context menu, if open.
    pub context_menu_pos: Option<[f32; 2]>,
}

/// One complete photo currently presented by the native mosaic renderer.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MosaicCell {
    pub(crate) catalog_index: usize,
    pub(crate) projection_position: usize,
    pub(crate) projection_total: usize,
    pub(crate) rect: [f32; 4],
    pub(crate) selected: bool,
}

/// Accessible overlay state for the native full-image mosaic.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MosaicUiState {
    pub(crate) cells: Vec<MosaicCell>,
    pub(crate) ready: usize,
    pub(crate) target: usize,
    pub(crate) state: MosaicLoadState,
}

/// Why a mosaic has its current ready-photo count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MosaicLoadState {
    Loading,
    Ready,
    MemoryLimited,
    DisplayLimited,
    Incomplete,
}

/// One pane in the transient two-up compare view.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ComparePaneUi {
    pub(crate) side: crate::compare::CompareSide,
    pub(crate) photo_key: u64,
    pub(crate) file_name: String,
    pub(crate) projection_position: usize,
    pub(crate) projection_total: usize,
    pub(crate) rect: [f32; 4],
    pub(crate) selected: bool,
    pub(crate) rating: crate::ratings::RatingState,
    pub(crate) rating_applicable: bool,
}

/// Accessible overlay state for the transient two-up compare view.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CompareUiState {
    pub(crate) panes: Vec<ComparePaneUi>,
    pub(crate) ready: usize,
    pub(crate) zoom_percent: u32,
    pub(crate) alignment: crate::compare::AlignmentMode,
    pub(crate) state: crate::compare::CompareLoadState,
    pub(crate) is_panning: bool,
}

/// Immutable rating and folder-filter state for one rendered frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // independent write, discovery, filter, and recovery states
pub struct RatingUiState {
    /// Rating attached to the presented source.
    pub state: crate::ratings::RatingState,
    /// Whether source mutation is proven safe for this image.
    pub capability: crate::ratings::RatingWriteCapability,
    /// Active session-only folder threshold.
    pub filter: crate::ratings::RatingFilter,
    /// A rating replacement transaction is in progress.
    pub write_busy: bool,
    /// A prior rating replacement left the source mutation indeterminate.
    pub recovery_unsettled: bool,
    /// Folder rating discovery is in progress.
    pub discovery_busy: bool,
    /// The current image was retained after falling below the threshold.
    pub outside_filter: bool,
    /// One-based position and number of matching images.
    pub visible_position: Option<(usize, usize)>,
    /// Number of entries in the active projection.
    pub match_count: usize,
    /// Canonical zero-based index used by Trash receipts and filmstrip cells.
    pub current_catalog_index: Option<usize>,
    /// Total images in the canonical folder catalog.
    pub folder_count: usize,
    /// Numeric 1-to-5 ratings already read in the folder.
    pub rated_count: usize,
    /// First-write assignment awaiting explicit disclosure confirmation.
    pub pending_disclosure: Option<crate::ratings::RatingAssignment>,
}

impl Default for RatingUiState {
    fn default() -> Self {
        Self {
            state: crate::ratings::RatingState::Loading,
            capability: crate::ratings::RatingWriteCapability::UnsafeSource,
            filter: crate::ratings::RatingFilter::All,
            write_busy: false,
            recovery_unsettled: false,
            discovery_busy: false,
            outside_filter: false,
            visible_position: None,
            match_count: 0,
            current_catalog_index: None,
            folder_count: 0,
            rated_count: 0,
            pending_disclosure: None,
        }
    }
}

/// Animation state shown in Image Information.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnimationUiInfo {
    /// Zero-based displayed frame index.
    pub frame_index: usize,
    /// Total decoded frames.
    pub frame_count: usize,
    /// Whether timed playback is active.
    pub is_playing: bool,
    /// Whether a previous-frame step is available.
    pub can_previous: bool,
    /// Whether a next-frame step is available.
    pub can_next: bool,
}

/// Still-page state shown in Image Information.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageUiInfo {
    /// Zero-based displayed page index.
    pub index: usize,
    /// Total decoded pages or icon frames.
    pub count: usize,
    /// User-facing noun: "Page" or "Icon".
    pub noun: &'static str,
    /// Whether a previous-page step is available.
    pub can_previous: bool,
    /// Whether a next-page step is available.
    pub can_next: bool,
    /// Accessible name including page identity and dimensions.
    pub accessibility_label: String,
    /// Visible page or icon identity, including ICO pixel size.
    pub visible_label: String,
}

impl UiFrameOwned {
    fn text(&self, english: &'static str) -> &'static str {
        self.language.text(english)
    }

    fn chrome_view_model(&self) -> ChromeViewModel {
        ChromeViewModel::new(ChromeInput {
            language: self.language,
            dock: self.dock,
            is_loading: self.is_loading,
            is_opening: self.is_opening,
            load_failed: self.load_error.is_some(),
            save_busy: self.save_busy,
            print_busy: self.print_busy,
            resize_busy: self.resize_busy,
            copy_busy: self.copy_busy,
            crop_busy: self.crop_busy,
            heal_busy: self.heal_busy,
            heal_painting: self.heal_painting,
            curation_busy: self.curation_status.is_some(),
            trash_move_busy: self.trash_move_busy,
            source_verification_busy: self.source_verification_busy,
            folder_scan_busy: self.folder_scan_busy,
            is_cropping: self.is_cropping,
            heal_supported: self.heal_supported,
            has_alternate_heal_source: self
                .heal_source
                .is_some_and(|(_, candidate_count)| candidate_count >= 2),
            has_undo_edit: self.has_undo_edit,
            has_redo_edit: self.has_redo_edit,
            has_unsaved_pixel_edits: self.has_unsaved_pixel_edits,
            has_undo_trash: self.has_undo_trash,
            restore_recovery_unsettled: self.restore_recovery_unsettled,
            removal_recovery_unsettled: self.removal_recovery_unsettled,
            save_recovery_unsettled: self.save_recovery_unsettled,
            crop_recovery_unsettled: self.crop_recovery_unsettled,
            preview_recovery_unsettled: self.preview_recovery_unsettled,
            preview_retry_blocked: self.preview_load_retry_blocked,
            rating_state: self.rating.state,
            rating_capability: self.rating.capability,
            rating_filter: self.rating.filter,
            rating_write_busy: self.rating.write_busy,
            rating_discovery_busy: self.rating.discovery_busy,
            rating_recovery_unsettled: self.rating.recovery_unsettled,
            rating_folder_count: self.rating.folder_count,
            rating_rated_count: self.rating.rated_count,
        })
    }
}

/// Sizing mode choice displayed in Print preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrintSizingChoice {
    Fit,
    FillCrop,
    ExactSize,
}

/// Snapshot of the session-only Image Resize modal state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ResizeUiState {
    pub source_size: (u32, u32),
    pub width_text: String,
    pub height_text: String,
    pub lock_aspect: bool,
    pub filter: crate::edit::ResizeFilter,
    pub validation_error: Option<String>,
    pub busy: bool,
}

/// Non-persistent status banner shown inside Print preview.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PrintNotice {
    #[cfg_attr(not(target_os = "windows"), expect(dead_code))]
    Applied,
    #[cfg_attr(not(target_os = "windows"), expect(dead_code))]
    NeedsReconfirmation {
        width_pt: f64,
        height_pt: f64,
    },
    #[cfg_attr(not(target_os = "windows"), expect(dead_code))]
    BlockedMarginsClip {
        needed_w_pt: f64,
        needed_h_pt: f64,
        available_w_pt: f64,
        available_h_pt: f64,
    },
    #[cfg_attr(not(target_os = "windows"), expect(dead_code))]
    BlockedIncompatibleScaling(crate::print_layout::DriverScalingStatus),
    #[cfg_attr(target_os = "windows", expect(dead_code))]
    PlatformNativeUnavailable,
    Error(String),
}

/// One photo tile slot in Print preview.
#[derive(Clone)]
pub(crate) struct PrintSlotUi {
    pub name: String,
    pub source_size: (u32, u32),
    pub offset_x: f32,
    pub offset_y: f32,
    pub texture: Option<egui::TextureHandle>,
}

/// Snapshot of the session-only Print preview modal state.
#[derive(Clone)]
#[allow(clippy::struct_excessive_bools)] // independent UI control states for one frame
pub(crate) struct PrintUiState {
    pub multi_photo: bool,
    pub stock: crate::print_layout::PaperStock,
    pub custom_width_text: String,
    pub custom_height_text: String,
    pub orientation: crate::print_layout::PageOrientation,
    pub sizing: PrintSizingChoice,
    pub unit: crate::print_layout::MeasurementUnit,
    pub width_text: String,
    pub height_text: String,
    pub lock_aspect: bool,
    pub gap_text: String,
    pub trim_marks: bool,
    pub slots: Vec<PrintSlotUi>,
    pub selected_slot: usize,
    pub can_add_folder_photo: bool,
    pub plan:
        Result<crate::print_layout::ResolvedPrintPlan, crate::print_layout::PrintValidationError>,
    pub numeric_input_invalid: bool,
    pub notice: Option<PrintNotice>,
    pub busy: bool,
    pub soft_proof_label: Option<String>,
    pub soft_proof_grayscale: bool,
    pub soft_proof_intent: crate::color::SoftProofIntent,
    pub soft_proof_gamut_warning: bool,
    pub soft_proof_out_of_gamut_percent: Option<f32>,
}

/// One cell in the progressive bottom filmstrip.
#[derive(Clone)]
pub struct FilmstripItem {
    /// Canonical playlist index used for navigation.
    pub index: usize,
    /// One-based position in the active rating-filter projection.
    pub position: usize,
    /// File basename for tooltip / fallback label.
    pub name: String,
    /// Thumbnail texture when ready.
    pub texture: Option<egui::TextureHandle>,
}

#[must_use]
pub(crate) const fn save_overwrite_action_allowed(action: &UiAction) -> bool {
    matches!(
        action,
        UiAction::ConfirmSaveOverwrite | UiAction::CancelSaveOverwrite
    )
}

#[must_use]
pub(crate) const fn rating_disclosure_action_allowed(action: &UiAction) -> bool {
    matches!(
        action,
        UiAction::ConfirmRatingDisclosure | UiAction::CancelRatingDisclosure
    )
}

#[must_use]
pub(crate) const fn update_modal_action_allowed(action: &UiAction) -> bool {
    matches!(action, UiAction::CloseUpdate)
}

#[must_use]
pub(crate) const fn about_modal_action_allowed(action: &UiAction) -> bool {
    matches!(action, UiAction::CloseAbout)
}

#[must_use]
pub(crate) const fn keyboard_shortcuts_modal_action_allowed(action: &UiAction) -> bool {
    matches!(action, UiAction::CloseKeyboardShortcuts)
}

#[must_use]
pub(crate) const fn file_associations_modal_action_allowed(action: &UiAction) -> bool {
    matches!(action, UiAction::CloseFileAssociations)
}

#[must_use]
pub(crate) const fn print_modal_action_allowed(action: &UiAction) -> bool {
    matches!(
        action,
        UiAction::ClosePrint
            | UiAction::PrintSetMultiPhoto(_)
            | UiAction::PrintSetStock(_)
            | UiAction::PrintSetCustomPaperText(_, _)
            | UiAction::PrintSetOrientation(_)
            | UiAction::PrintSetSizing(_)
            | UiAction::PrintSetUnit(_)
            | UiAction::PrintSetExactDimensionsText(_, _)
            | UiAction::PrintSetLockAspect(_)
            | UiAction::PrintSelectSlot(_)
            | UiAction::PrintSetSlotOffset(_, _, _)
            | UiAction::PrintAddCurrentSlot
            | UiAction::PrintAddNextFolderSlot
            | UiAction::PrintRemoveSlot(_)
            | UiAction::PrintSetGapText(_)
            | UiAction::PrintSetTrimMarks(_)
            | UiAction::PrintOmitTrimMarks
            | UiAction::PrintSubmit
            | UiAction::PrintExportPdf
            | UiAction::PrintSoftProofOff
            | UiAction::PrintSoftProofGrayscale
            | UiAction::PrintSoftProofLoadIcc
            | UiAction::PrintSoftProofSetIntent(_)
            | UiAction::PrintSoftProofSetGamutWarning(_)
    )
}

#[must_use]
pub(crate) const fn resize_modal_action_allowed(action: &UiAction) -> bool {
    matches!(
        action,
        UiAction::CloseResize
            | UiAction::ResizeSetWidthText(_)
            | UiAction::ResizeSetHeightText(_)
            | UiAction::ResizeSetLockAspect(_)
            | UiAction::ResizeApplyPercent(_)
            | UiAction::ResizeSetFilter(_)
            | UiAction::ApplyResize
    )
}

#[must_use]
pub(crate) const fn preferences_modal_action_allowed(action: &UiAction) -> bool {
    matches!(
        action,
        UiAction::ClosePreferences
            | UiAction::SetFolderSort(_)
            | UiAction::SetLanguage(_)
            | UiAction::ShowFileAssociations
    )
}

/// The modal that owns input this frame, in the same priority as rendering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModalKind {
    SaveOverwrite,
    RatingDisclosure,
    Print,
    Resize,
    Update,
    About,
    KeyboardShortcuts,
    Preferences,
    FileAssociations,
}

fn active_modal(frame: &UiFrameOwned) -> Option<ModalKind> {
    if frame.save_overwrite_pending {
        Some(ModalKind::SaveOverwrite)
    } else if frame.rating.pending_disclosure.is_some() {
        Some(ModalKind::RatingDisclosure)
    } else if frame.print.is_some() {
        Some(ModalKind::Print)
    } else if frame.resize.is_some() {
        Some(ModalKind::Resize)
    } else if frame.show_update {
        Some(ModalKind::Update)
    } else if frame.show_about {
        Some(ModalKind::About)
    } else if frame.show_keyboard_shortcuts {
        Some(ModalKind::KeyboardShortcuts)
    } else if frame.show_preferences {
        Some(ModalKind::Preferences)
    } else if frame.show_file_associations {
        Some(ModalKind::FileAssociations)
    } else {
        None
    }
}

/// Keyboard focus ownership for the open modal: which modal it is, whether
/// its default control has taken focus, and what had focus before it opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ModalFocus {
    kind: ModalKind,
    claimed: bool,
    previous: Option<egui::Id>,
}

/// Record the focus a modal displaces when it opens and give it back when the
/// last modal closes. A modal replaced by another keeps the original return
/// target, so focus returns where the user was before the first one opened.
/// Focus returns only to a control that was drawn while the modal was open. A
/// menu item that opened the modal has closed with its menu, and focus on a
/// control that is not drawn names an accessibility node that does not exist.
fn sync_modal_focus(ctx: &egui::Context, active: Option<ModalKind>) {
    let state_id = egui::Id::unique(MODAL_FOCUS_STATE);
    let focused = ctx.memory(egui::Memory::focused);
    let restore = ctx.data_mut(|data| {
        let state = data.get_temp::<ModalFocus>(state_id);
        match (active, state) {
            (Some(kind), Some(state)) if state.kind == kind => None,
            (Some(kind), state) => {
                data.insert_temp(
                    state_id,
                    ModalFocus {
                        kind,
                        claimed: false,
                        previous: state.map_or(focused, |state| state.previous),
                    },
                );
                None
            }
            (None, Some(state)) => {
                data.remove::<ModalFocus>(state_id);
                state.previous
            }
            (None, None) => None,
        }
    });
    if let Some(previous) = restore.filter(|previous| ctx.read_response(*previous).is_some()) {
        ctx.memory_mut(|memory| memory.request_focus(previous));
    }
}

/// Keep an accessibility update's focus on a node that the update contains.
///
/// AccessKit refuses a tree whose focus names a missing node, and an attached
/// screen reader turns that refusal into a crash. egui reports its focus memory
/// unchecked, and focus can name a control that this frame did not draw, so
/// such focus falls back to the tree root.
pub(crate) fn settle_accessibility_focus(update: &mut egui::accesskit::TreeUpdate) {
    let Some(root) = update.tree.as_ref().map(|tree| tree.root) else {
        return;
    };
    if !update.nodes.iter().any(|(id, _)| *id == update.focus) {
        update.focus = root;
    }
}

const FILE_ASSOC_COPIED_STATE: &str = "viewr_file_assoc_copied_state";

fn sync_overlay_focus(ctx: &egui::Context, frame: &UiFrameOwned) {
    if !frame.show_file_associations {
        let id = egui::Id::unique(FILE_ASSOC_COPIED_STATE);
        ctx.data_mut(|data| {
            data.remove::<bool>(id);
        });
    }
}

fn redo_spot_heal_shortcut() -> String {
    format!("{PRIMARY_MODIFIER}+Shift+Z / {PRIMARY_MODIFIER}+Y")
}

fn add_shortcut_button(
    ui: &mut egui::Ui,
    enabled: bool,
    label: impl Into<egui::WidgetText>,
    shortcut: &str,
) -> egui::Response {
    let response = ui.add_enabled(enabled, egui::Button::new(label).shortcut_text(shortcut));
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_keyboard_shortcut(shortcut);
    });
    response
}

/// True exactly once per opened modal, when its default control should take
/// keyboard focus.
fn claim_initial_modal_focus(ctx: &egui::Context) -> bool {
    let state_id = egui::Id::unique(MODAL_FOCUS_STATE);
    ctx.data_mut(|data| {
        let Some(mut state) = data.get_temp::<ModalFocus>(state_id) else {
            return false;
        };
        if state.claimed {
            return false;
        }
        state.claimed = true;
        data.insert_temp(state_id, state);
        true
    })
}

/// A centered modal.
///
/// egui gives `UiKind::Modal` the dialog role on the area content, which
/// is the node that owns the controls. The area response is only the move
/// handle, so it stays unnamed.
fn chrome_modal(id: impl core::hash::Hash + core::fmt::Debug) -> egui::Modal {
    egui::Modal::new(egui::Id::unique(id))
}

/// Name the content container as the one modal dialog.
///
/// The area response is `area_id.with("move")`. That handle is not focusable,
/// so it has no AccessKit node while the content container is built and the
/// controls attach to the container. Naming the handle leaves an empty dialog
/// beside those controls, which a platform cannot enter. The container also
/// takes the area bounds: Windows scopes a modal query to that rectangle.
fn mark_as_modal_dialog(response: &egui::Response, label: &str) {
    let content_id = response.parent_id();
    let bounds = response.rect;
    response.ctx.accesskit_node_builder(content_id, |node| {
        node.set_role(egui::accesskit::Role::Dialog);
        node.set_modal();
        node.set_bounds(egui::accesskit::Rect {
            x0: bounds.min.x.into(),
            y0: bounds.min.y.into(),
            x1: bounds.max.x.into(),
            y1: bounds.max.y.into(),
        });
        if !label.is_empty() {
            node.set_label(label);
        }
    });
}

fn actions_owned_by_modal(mut actions: Vec<UiAction>, frame: &UiFrameOwned) -> Vec<UiAction> {
    if frame.save_overwrite_pending {
        actions.retain(save_overwrite_action_allowed);
    } else if frame.rating.pending_disclosure.is_some() {
        actions.retain(rating_disclosure_action_allowed);
    } else if frame.print.is_some() {
        actions.retain(print_modal_action_allowed);
    } else if frame.resize.is_some() {
        actions.retain(resize_modal_action_allowed);
    } else if frame.show_update {
        actions.retain(update_modal_action_allowed);
    } else if frame.show_about {
        actions.retain(about_modal_action_allowed);
    } else if frame.show_keyboard_shortcuts {
        actions.retain(keyboard_shortcuts_modal_action_allowed);
    } else if frame.show_preferences {
        actions.retain(preferences_modal_action_allowed);
    } else if frame.show_file_associations {
        actions.retain(file_associations_modal_action_allowed);
    }
    actions
}

/// Render the UI overlays and return a list of actions triggered by the user.
pub(crate) fn render(ui: &mut egui::Ui, frame: &UiFrameOwned) -> Vec<UiAction> {
    let mut actions = Vec::new();
    ui.ctx().data_mut(|data| {
        data.insert_temp(egui::Id::unique(HEAL_SLIDER_FOCUSED_KEY), false);
    });
    reserve_zoom_keys_for_the_image(ui.ctx());
    apply_chrome_theme(ui.ctx(), frame.theme_mode);
    let colors = chrome_colors(ui);
    let chrome = frame.chrome_view_model();
    let active_modal = active_modal(frame);
    let modal_active = active_modal.is_some();
    sync_modal_focus(ui.ctx(), active_modal);
    sync_overlay_focus(ui.ctx(), frame);

    if modal_active {
        ui.add_enabled_ui(false, |ui| {
            render_background(ui, &mut actions, frame, chrome, colors);
        });
    } else {
        // A layout scope around the docked panels consumes the root canvas,
        // making egui claim its pointer input before the viewer can pan or zoom.
        render_background(ui, &mut actions, frame, chrome, colors);
    }

    if frame.save_overwrite_pending {
        render_save_overwrite_confirmation(ui, &mut actions, frame);
    } else if frame.rating.pending_disclosure.is_some() {
        render_rating_disclosure(ui, &mut actions, frame);
    } else if let Some(print) = frame.print.as_ref() {
        render_print_modal(ui, &mut actions, frame, print);
    } else if let Some(resize) = frame.resize.as_ref() {
        render_resize_modal(ui, &mut actions, frame, resize);
    } else if frame.show_update {
        render_update(ui, &mut actions, frame);
    } else if frame.show_about {
        render_about(ui, &mut actions, frame);
    } else if frame.show_keyboard_shortcuts {
        render_keyboard_shortcuts(ui, &mut actions, frame);
    } else if frame.show_preferences {
        render_preferences(ui, &mut actions, frame);
    } else if frame.show_file_associations {
        render_file_associations(ui, &mut actions, frame);
    }
    actions_owned_by_modal(actions, frame)
}

/// egui's built-in interface zoom answers the modifier plus `+`, `-`, and `0`,
/// which viewr documents as image zoom, and `0` as Fit. Leaving it on made those
/// keys also rescale the chrome, a hidden state no menu could undo. Interface
/// scale follows the operating system display scale instead.
fn reserve_zoom_keys_for_the_image(ctx: &egui::Context) {
    if ctx.options(|options| options.zoom_with_keyboard) {
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
    }
}

fn render_background(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
    colors: ChromeColors,
) {
    if let Some(compare) = frame.compare.as_ref() {
        render_compare_overlay(ui, actions, compare, colors, frame.language);
        if let Some(toast) = &frame.toast {
            render_toast(ui, toast, frame);
        }
        return;
    }
    if let Some(mosaic) = frame.mosaic.as_ref() {
        render_mosaic_overlay(ui, actions, mosaic, colors, frame.language);
        if let Some(toast) = &frame.toast {
            render_toast(ui, toast, frame);
        }
        return;
    }
    if !frame.dock.immersive {
        render_top_menu(ui, actions, frame, chrome);
    }

    if rating_filter_is_empty(frame) {
        render_filtered_empty_state(ui, actions, frame);
        if should_render_canvas_toast(frame)
            && let Some(toast) = &frame.toast
        {
            render_toast(ui, toast, frame);
        }
        return;
    }

    if !frame.dock.has_image {
        if show_catalog_open_notice(frame) {
            render_catalog_open_notice(ui, actions, frame, chrome);
        } else {
            render_empty_state(ui, actions, frame, chrome);
        }
        if should_render_canvas_toast(frame)
            && let Some(toast) = &frame.toast
        {
            render_toast(ui, toast, frame);
        }
        return;
    }

    render_context_menu(ui, actions, frame, chrome, colors);
    expose_image_canvas(ui.ctx(), frame);

    if let Some(side) = chrome.dock.image_info {
        render_image_info_panel(ui, actions, frame, side);
    }

    if chrome.dock.filmstrip.state != DockState::Hidden {
        render_filmstrip(ui, actions, frame, chrome);
    }

    if chrome.dock.tools.state != DockState::Hidden {
        render_tools_panel(ui, actions, frame, chrome);
    }

    if frame.dock.heal_active {
        render_heal_panel(ui, actions, frame, chrome);
        render_heal_overlay(ui, frame);
    }

    if frame.loupe_active
        && frame.mosaic.is_none()
        && frame.compare.is_none()
        && !frame.is_cropping
        && !frame.dock.heal_active
    {
        render_loupe_pill(ui, frame);
    }

    if should_render_canvas_toast(frame)
        && let Some(toast) = &frame.toast
    {
        render_toast(ui, toast, frame);
    }

    apply_cursor(ui, frame);
    if frame.is_cropping {
        render_crop_overlay(ui, frame, chrome, actions);
    } else if frame.view_guide != crate::guides::CompositionGuide::Off {
        render_view_composition_guide(ui, frame, colors);
    }
}

fn render_mosaic_overlay(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    mosaic: &MosaicUiState,
    colors: ChromeColors,
    language: Language,
) {
    let list_response = ui.scope_builder(
        egui::UiBuilder::new().id_salt("full_image_mosaic_list"),
        |ui| {
            for cell in &mosaic.cells {
                let rect = egui::Rect::from_min_max(
                    egui::pos2(cell.rect[0], cell.rect[1]),
                    egui::pos2(cell.rect[2], cell.rect[3]),
                );
                ui.expand_to_include_rect(rect);
                let response = ui.interact(
                    rect,
                    egui::Id::unique(("full_image_mosaic", cell.catalog_index)),
                    egui::Sense::click(),
                );
                let label = language
                    .fill(
                        tr!("Photo {position} of {total} in the active folder view"),
                        &[
                            ("position", &cell.projection_position.to_string()),
                            ("total", &cell.projection_total.to_string()),
                        ],
                    )
                    .into_string();
                response.widget_info(|| {
                    WidgetInfo::labeled(Role::Button, ui.is_enabled(), label.clone())
                });
                mark_as_list_item(&response, cell.selected);
                // Keep keyboard and AccessKit focus coupled to the active
                // collage selection whenever no modal or popup owns focus, so
                // screen readers always announce the photo that Delete/Enter
                // acts on.
                if ui.is_enabled()
                    && !egui::Popup::is_any_open(ui.ctx())
                    && cell.selected
                    && !response.has_focus()
                {
                    response.request_focus();
                }
                if response.clicked() {
                    actions.push(UiAction::OpenMosaicPhoto(cell.catalog_index));
                }
                let stroke = if cell.selected {
                    egui::Stroke::new(
                        if colors == chrome_colors_for(crate::theme::Mode::Console) {
                            1.5
                        } else {
                            3.0
                        },
                        colors.accent,
                    )
                } else if response.hovered() {
                    egui::Stroke::new(2.0, colors.text)
                } else {
                    egui::Stroke::NONE
                };
                if stroke != egui::Stroke::NONE {
                    let painter = ui.painter();
                    if cell.selected && colors == chrome_colors_for(crate::theme::Mode::Console) {
                        painter.rect_stroke(
                            rect,
                            3.0,
                            Stroke::new(3.0, colors.panel),
                            egui::StrokeKind::Inside,
                        );
                    }
                    painter.rect_stroke(rect, 3.0, stroke, egui::StrokeKind::Inside);
                }
            }
        },
    );
    list_response
        .response
        .ctx
        .accesskit_node_builder(list_response.response.id, |node| {
            node.set_role(egui::accesskit::Role::List);
            node.set_label(language.text(tr!("Full-image collage photos")));
        });

    render_mosaic_status_bar(ui, mosaic, colors, language);
}

fn render_mosaic_status_bar(
    ui: &egui::Ui,
    mosaic: &MosaicUiState,
    colors: ChromeColors,
    language: Language,
) {
    let (status, accessible_status) = mosaic_status(language, mosaic);
    let viewport = ui.ctx().content_rect();
    egui::Area::new(egui::Id::unique("full_image_mosaic_status"))
        .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -14.0])
        .constrain_to(viewport)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            ui.set_max_width((viewport.width() - 28.0).max(viewport.width().min(200.0)));
            egui::Frame::new()
                .fill(colors.panel)
                .stroke(egui::Stroke::new(1.0, colors.border))
                .corner_radius(6.0)
                .inner_margin(egui::Margin::symmetric(12, 7))
                .show(ui, |ui| {
                    let response = ui.add(
                        egui::Label::new(
                            RichText::new(
                                language
                                    .fill(
                                        tr!("{status}  |  Left/Right select  |  Down/Enter opens  |  Page Up/Down groups  |  Esc returns"),
                                        &[("status", &status)],
                                    )
                                    .into_string(),
                            )
                            .size(12.5)
                            .color(colors.text),
                        )
                        .wrap(),
                    );
                    response.ctx.accesskit_node_builder(response.id, |node| {
                        node.set_value(accessible_status);
                        node.set_live(egui::accesskit::Live::Polite);
                    });
                });
        });
}

fn mosaic_status_template(state: MosaicLoadState, ready: usize) -> (&'static str, bool) {
    match (state, ready) {
        (MosaicLoadState::Loading, 0) => {
            (tr!("Full-image collage  0 of {target} photos ready"), false)
        }
        (MosaicLoadState::Loading, 1) => {
            (tr!("Full-image collage  1 of {target} photos ready"), false)
        }
        (MosaicLoadState::Loading, _) => (
            tr!("Full-image collage  {ready} of {target} photos ready"),
            true,
        ),
        (MosaicLoadState::MemoryLimited, 0) => (
            tr!("Full-image collage  0 of {target} photos fit the 640 MiB memory limit"),
            false,
        ),
        (MosaicLoadState::MemoryLimited, 1) => (
            tr!("Full-image collage  1 of {target} photos fits the 640 MiB memory limit"),
            false,
        ),
        (MosaicLoadState::MemoryLimited, _) => (
            tr!("Full-image collage  {ready} of {target} photos fit the 640 MiB memory limit"),
            true,
        ),
        (MosaicLoadState::DisplayLimited, 0) => (
            tr!("Full-image collage  0 of {target} photos meet full-image display limits"),
            false,
        ),
        (MosaicLoadState::DisplayLimited, 1) => (
            tr!("Full-image collage  1 of {target} photos meets full-image display limits"),
            false,
        ),
        (MosaicLoadState::DisplayLimited, _) => (
            tr!("Full-image collage  {ready} of {target} photos meet full-image display limits"),
            true,
        ),
        (MosaicLoadState::Incomplete, 0) => (
            tr!("Full-image collage  0 of {target} photos available"),
            false,
        ),
        (MosaicLoadState::Incomplete, 1) => (
            tr!("Full-image collage  1 of {target} photos available"),
            false,
        ),
        (MosaicLoadState::Incomplete, _) => (
            tr!("Full-image collage  {ready} of {target} photos available"),
            true,
        ),
        (MosaicLoadState::Ready, 1) => (tr!("Full-image collage  1 photo"), false),
        (MosaicLoadState::Ready, _) => (tr!("Full-image collage  {ready} photos"), true),
    }
}

fn mosaic_status(language: Language, mosaic: &MosaicUiState) -> (String, String) {
    let (template, has_ready) = mosaic_status_template(mosaic.state, mosaic.ready);
    let ready = mosaic.ready.to_string();
    let target = mosaic.target.to_string();
    let status = match (mosaic.state == MosaicLoadState::Ready, has_ready) {
        (true, false) => language.text(template).to_owned(),
        (true, true) => language.fill(template, &[("ready", &ready)]).into_string(),
        (false, false) => language
            .fill(template, &[("target", &target)])
            .into_string(),
        (false, true) => language
            .fill(template, &[("ready", &ready), ("target", &target)])
            .into_string(),
    };
    let accessible = if mosaic.state == MosaicLoadState::Loading {
        language
            .text(tr!("Full-image collage loading complete photos"))
            .to_owned()
    } else {
        status.clone()
    };
    (status, accessible)
}

fn render_compare_overlay(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    compare: &CompareUiState,
    colors: ChromeColors,
    language: Language,
) {
    let is_console = colors == chrome_colors_for(crate::theme::Mode::Console);
    let list_response = ui.scope_builder(
        egui::UiBuilder::new().id_salt("two_up_compare_list"),
        |ui| {
            for pane in &compare.panes {
                let rect = egui::Rect::from_min_max(
                    egui::pos2(pane.rect[0], pane.rect[1]),
                    egui::pos2(pane.rect[2], pane.rect[3]),
                );
                ui.expand_to_include_rect(rect);
                // A folder refresh can reuse a catalog index for a different photo
                // or shift an unchanged photo to another index. Keep focus tied to
                // the pane and its photo, independent of position and display text.
                let response = ui.interact(
                    rect,
                    egui::Id::unique(("two_up_compare_pane", pane.side.slot(), pane.photo_key)),
                    egui::Sense::click(),
                );
                let label = compare_pane_accessible_label(pane, language);
                response.widget_info(|| {
                    WidgetInfo::labeled(Role::Button, ui.is_enabled(), label.clone())
                });
                let rating =
                    compare_pane_rating_description(pane.rating, pane.rating_applicable, language);
                if let Some(description) = &rating {
                    response.ctx.accesskit_node_builder(response.id, |node| {
                        node.set_description(description.clone());
                    });
                }
                mark_as_list_item(&response, pane.selected);
                if ui.is_enabled()
                    && !egui::Popup::is_any_open(ui.ctx())
                    && pane.selected
                    && !response.has_focus()
                {
                    response.request_focus();
                }
                if response.clicked() {
                    actions.push(UiAction::FocusCompareSide(pane.side));
                }
                if response.hovered() {
                    ui.ctx().set_cursor_icon(if compare.is_panning {
                        egui::CursorIcon::Grabbing
                    } else {
                        egui::CursorIcon::Grab
                    });
                }

                let stroke = if pane.selected {
                    egui::Stroke::new(if is_console { 1.5 } else { 3.0 }, colors.accent)
                } else if response.hovered() {
                    egui::Stroke::new(1.5, colors.text)
                } else {
                    egui::Stroke::new(1.0, colors.border)
                };
                let painter = ui.painter();
                if pane.selected && is_console {
                    painter.rect_stroke(
                        rect,
                        2.0,
                        Stroke::new(3.0, colors.panel),
                        egui::StrokeKind::Inside,
                    );
                }
                painter.rect_stroke(rect, 2.0, stroke, egui::StrokeKind::Inside);
                render_compare_pane_badge(ui, pane, rect, colors, language, rating.as_deref());
            }
        },
    );
    list_response
        .response
        .ctx
        .accesskit_node_builder(list_response.response.id, |node| {
            node.set_role(egui::accesskit::Role::List);
            node.set_label(language.text(tr!("Two-up compare panes")));
        });

    render_compare_status_bar(ui, compare, colors, language);
}

fn render_compare_status_bar(
    ui: &egui::Ui,
    compare: &CompareUiState,
    colors: ChromeColors,
    language: Language,
) {
    let (status, accessible_status) = compare_status(language, compare);
    let hint = language.text(tr!(
        "Tab switches side  |  0-5 rates  |  Left/Right steps  |  Enter opens  |  Esc returns"
    ));
    let viewport = ui.ctx().content_rect();
    egui::Area::new(egui::Id::unique("two_up_compare_status"))
        .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -14.0])
        .constrain_to(viewport)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            ui.set_max_width((viewport.width() - 28.0).max(viewport.width().min(200.0)));
            egui::Frame::new()
                .fill(colors.panel)
                .stroke(egui::Stroke::new(1.0, colors.border))
                .corner_radius(6.0)
                .inner_margin(egui::Margin::symmetric(12, 6))
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        let response = ui.add(
                            egui::Label::new(RichText::new(&status).size(12.5).color(colors.text))
                                .wrap(),
                        );
                        response.ctx.accesskit_node_builder(response.id, |node| {
                            node.set_value(accessible_status);
                            node.set_live(egui::accesskit::Live::Polite);
                        });
                        ui.add(
                            egui::Label::new(RichText::new(hint).size(11.5).color(colors.muted))
                                .wrap(),
                        );
                    });
                });
        });
}

fn compare_pane_accessible_label(pane: &ComparePaneUi, language: Language) -> String {
    let position = pane.projection_position.to_string();
    let total = pane.projection_total.to_string();
    if pane.file_name.is_empty() {
        let template = match pane.side {
            crate::compare::CompareSide::Left => {
                tr!("Left compare pane, photo {position} of {total}")
            }
            crate::compare::CompareSide::Right => {
                tr!("Right compare pane, photo {position} of {total}")
            }
        };
        language
            .fill(template, &[("position", &position), ("total", &total)])
            .into_string()
    } else {
        let template = match pane.side {
            crate::compare::CompareSide::Left => {
                tr!("Left compare pane, {name}, photo {position} of {total}")
            }
            crate::compare::CompareSide::Right => {
                tr!("Right compare pane, {name}, photo {position} of {total}")
            }
        };
        language
            .fill(
                template,
                &[
                    ("name", pane.file_name.as_str()),
                    ("position", &position),
                    ("total", &total),
                ],
            )
            .into_string()
    }
}

fn compare_pane_rating_description(
    rating: crate::ratings::RatingState,
    rating_applicable: bool,
    language: Language,
) -> Option<String> {
    match rating {
        crate::ratings::RatingState::Rated(rating) => Some(
            language
                .fill(
                    tr!("{rating} of 5"),
                    &[("rating", &rating.get().to_string())],
                )
                .into_string(),
        ),
        crate::ratings::RatingState::Unrated if rating_applicable => {
            Some(language.text(tr!("Unrated")).to_owned())
        }
        _ if rating_applicable => Some(crate::chrome::rating_status_label(language, rating)),
        _ => None,
    }
}

fn render_compare_pane_badge(
    ui: &egui::Ui,
    pane: &ComparePaneUi,
    rect: egui::Rect,
    colors: ChromeColors,
    language: Language,
    rating_badge: Option<&str>,
) {
    let side_name = match pane.side {
        crate::compare::CompareSide::Left => language.text(tr!("Left")),
        crate::compare::CompareSide::Right => language.text(tr!("Right")),
    };
    let position = pane.projection_position.to_string();
    let total = pane.projection_total.to_string();
    let badge = |show_name, show_rating| {
        let template = match (show_name, show_rating) {
            (true, true) => tr!("{side} · {name} · {position} / {total} · {rating}"),
            (true, false) => tr!("{side} · {name} · {position} / {total}"),
            (false, true) => tr!("{side} · {position} / {total} · {rating}"),
            (false, false) => tr!("{side} · {position} / {total}"),
        };
        language
            .fill(
                template,
                &[
                    ("side", side_name),
                    ("name", pane.file_name.as_str()),
                    ("position", &position),
                    ("total", &total),
                    ("rating", rating_badge.unwrap_or_default()),
                ],
            )
            .into_string()
    };
    // Paint the badge directly so the visual pill shows the filename and rating
    // without adding duplicate StaticText nodes beside the pane ListItem.
    let max_text_width = (rect.width() - 36.0).max(40.0);
    let painter = ui.painter();
    let line = |text| {
        let mut job =
            egui::text::LayoutJob::simple_singleline(text, ui_font_id(ui, 12.0), colors.text);
        job.wrap = egui::text::TextWrapping {
            max_width: max_text_width,
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        painter.layout_job(job)
    };
    // A long name must not push the rating off the end of the pane. Give
    // the filename its own elidable line only when the single line overflows.
    let mut galley = line(badge(!pane.file_name.is_empty(), rating_badge.is_some()));
    let name_line = if galley.elided && !pane.file_name.is_empty() {
        galley = line(badge(false, rating_badge.is_some()));
        Some(line(pane.file_name.clone()))
    } else {
        None
    };
    // A localized error plus two five-digit positions can overflow even
    // without the filename. Keep the status together on its own line.
    let rating_line = if galley.elided
        && let Some(rating) = rating_badge
    {
        galley = line(badge(false, false));
        Some(line(rating.to_owned()))
    } else {
        None
    };
    let lines = [Some(galley), rating_line, name_line];
    let mut size = Vec2::ZERO;
    for row in lines.iter().flatten() {
        size.x = size.x.max(row.size().x);
        size.y += row.size().y;
    }
    let padding = Vec2::new(8.0, 4.0);
    let badge_pos = egui::pos2(rect.left() + 10.0, rect.top() + 10.0);
    let badge_rect = egui::Rect::from_min_size(badge_pos, size + padding * 2.0);
    let border_color = if pane.selected {
        colors.accent
    } else {
        colors.border
    };
    painter.rect(
        badge_rect,
        5.0,
        colors.panel,
        egui::Stroke::new(1.0, border_color),
        egui::StrokeKind::Inside,
    );
    let mut pos = badge_pos + padding;
    for row in lines.into_iter().flatten() {
        let height = row.size().y;
        painter.galley(pos, row, colors.text);
        pos.y += height;
    }
}

fn compare_status(language: Language, compare: &CompareUiState) -> (String, String) {
    let status = match (compare.state, compare.ready) {
        (crate::compare::CompareLoadState::Loading, 0) => language
            .text(tr!("Two-up compare  0 of 2 photos ready"))
            .to_owned(),
        (crate::compare::CompareLoadState::Loading, 1) => language
            .text(tr!("Two-up compare  1 of 2 photos ready"))
            .to_owned(),
        (crate::compare::CompareLoadState::Loading, _) => language
            .fill(
                tr!("Two-up compare  {ready} of 2 photos ready"),
                &[("ready", &compare.ready.to_string())],
            )
            .into_string(),
        (crate::compare::CompareLoadState::MemoryLimited, 0) => language
            .text(tr!(
                "Two-up compare  0 of 2 photos fit the 640 MiB memory limit"
            ))
            .to_owned(),
        (crate::compare::CompareLoadState::MemoryLimited, 1) => language
            .text(tr!(
                "Two-up compare  1 of 2 photos fits the 640 MiB memory limit"
            ))
            .to_owned(),
        (crate::compare::CompareLoadState::MemoryLimited, _) => language
            .fill(
                tr!("Two-up compare  {ready} of 2 photos fit the 640 MiB memory limit"),
                &[("ready", &compare.ready.to_string())],
            )
            .into_string(),
        (crate::compare::CompareLoadState::DisplayLimited, 0) => language
            .text(tr!("Two-up compare  0 of 2 photos meet display limits"))
            .to_owned(),
        (crate::compare::CompareLoadState::DisplayLimited, 1) => language
            .text(tr!("Two-up compare  1 of 2 photos meets display limits"))
            .to_owned(),
        (crate::compare::CompareLoadState::DisplayLimited, _) => language
            .fill(
                tr!("Two-up compare  {ready} of 2 photos meet display limits"),
                &[("ready", &compare.ready.to_string())],
            )
            .into_string(),
        (crate::compare::CompareLoadState::Incomplete, 0) => language
            .text(tr!("Two-up compare  0 of 2 photos available"))
            .to_owned(),
        (crate::compare::CompareLoadState::Incomplete, 1) => language
            .text(tr!("Two-up compare  1 of 2 photos available"))
            .to_owned(),
        (crate::compare::CompareLoadState::Incomplete, _) => language
            .fill(
                tr!("Two-up compare  {ready} of 2 photos available"),
                &[("ready", &compare.ready.to_string())],
            )
            .into_string(),
        (crate::compare::CompareLoadState::Ready, _) => {
            let alignment = match compare.alignment {
                crate::compare::AlignmentMode::PixelAligned => language.text(tr!("Pixel-aligned")),
                crate::compare::AlignmentMode::Relative => {
                    language.text(tr!("Relative alignment (different sizes)"))
                }
            };
            language
                .fill(
                    tr!("Two-up compare  {zoom}%  |  {alignment}"),
                    &[
                        ("zoom", &compare.zoom_percent.to_string()),
                        ("alignment", alignment),
                    ],
                )
                .into_string()
        }
    };
    let accessible = if compare.state == crate::compare::CompareLoadState::Loading {
        language
            .text(tr!("Two-up compare loading photos"))
            .to_owned()
    } else {
        status.clone()
    };
    (status, accessible)
}

fn render_context_menu(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
    colors: ChromeColors,
) {
    let Some(pos) = frame.context_menu_pos else {
        return;
    };
    let bg_enabled = ui.is_enabled();
    let mut close = false;
    egui::Window::new(frame.text(tr!("Quick Tools")))
        .id(egui::Id::unique("quick_tools"))
        .fixed_pos(Pos2::new(pos[0], pos[1]))
        .constrain_to(ui.ctx().content_rect())
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .show(ui.ctx(), |ui| {
            ui.add_enabled_ui(bg_enabled, |ui| {
                ui.set_max_width(320.0);
                ui.horizontal(|ui| {
                    let heal = chrome.heal_control();
                    if context_tool_button(ui, frame.language, heal).clicked() {
                        actions.push(UiAction::ToggleHeal);
                        close = true;
                    }
                    let crop = chrome.crop_control();
                    if context_tool_button(ui, frame.language, crop).clicked() {
                        actions.push(UiAction::ToggleCrop);
                        close = true;
                    }
                });
                if frame.dock.heal_active {
                    ui.separator();
                    let mut radius = frame.heal_brush_radius;
                    ui.label(
                        RichText::new(frame.text(tr!("Heal Brush Radius")))
                            .size(11.5)
                            .color(colors.muted),
                    );
                    let slider = egui::Slider::new(
                        &mut radius,
                        crate::heal::MIN_BRUSH_RADIUS..=crate::heal::MAX_BRUSH_RADIUS,
                    )
                    .suffix(" px");
                    let adjust_enabled = chrome.is_enabled(ChromeControl::HealAdjust);
                    let response = ui.add_enabled(adjust_enabled, slider);
                    response.widget_info(|| {
                        WidgetInfo::slider(
                            ui.is_enabled() && adjust_enabled,
                            f64::from(radius),
                            frame.text(tr!("Heal brush radius")),
                        )
                    });
                    if response.changed() {
                        actions.push(UiAction::SetHealBrushRadius(radius));
                    }
                    let mut feather = frame.heal_feather_percent;
                    ui.label(
                        RichText::new(frame.text(tr!("Heal Feather")))
                            .size(11.5)
                            .color(colors.muted),
                    );
                    let response = ui.add_enabled(
                        adjust_enabled,
                        egui::Slider::new(&mut feather, 0..=crate::heal::MAX_FEATHER_PERCENT)
                            .suffix("%"),
                    );
                    response.widget_info(|| {
                        WidgetInfo::slider(
                            ui.is_enabled() && adjust_enabled,
                            f64::from(feather),
                            frame.text(tr!("Heal feather")),
                        )
                    });
                    if response.changed() {
                        actions.push(UiAction::SetHealFeather(feather));
                    }
                }
                ui.separator();
                if context_copy_button(ui, frame, chrome) {
                    actions.push(UiAction::CopyImage);
                    close = true;
                }
                if context_open_with_button(ui, frame, chrome) {
                    actions.push(UiAction::OpenWith);
                    close = true;
                }
                ui.label(
                    RichText::new(frame.text(OPEN_WITH_HELP))
                        .size(11.0)
                        .color(colors.muted),
                );
            });
        });

    if close || (ui.ctx().input(|i| i.pointer.any_pressed()) && !ui.ctx().is_pointer_over_egui()) {
        actions.push(UiAction::CloseContextMenu);
    }
}

fn context_open_with_button(
    ui: &mut egui::Ui,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) -> bool {
    let enabled = chrome.is_enabled(ChromeControl::OpenWith);
    let label = frame.text(tr!("Open With..."));
    let response = ui.add_enabled(enabled, egui::Button::new(label));
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled() && enabled, label));
    response.on_hover_text(frame.text(OPEN_WITH_HELP)).clicked()
}

fn context_copy_button(ui: &mut egui::Ui, frame: &UiFrameOwned, chrome: ChromeViewModel) -> bool {
    let copy_enabled = chrome.is_enabled(ChromeControl::CopyImage);
    let copy_shortcut = format!("{PRIMARY_MODIFIER}+C");
    let copy = ui.add_enabled(
        copy_enabled,
        egui::Button::new(frame.text(tr!("Copy"))).shortcut_text(&copy_shortcut),
    );
    copy.widget_info(|| {
        WidgetInfo::labeled(
            Role::Button,
            ui.is_enabled() && copy_enabled,
            frame.text(tr!("Copy")),
        )
    });
    copy.ctx.accesskit_node_builder(copy.id, |node| {
        node.set_keyboard_shortcut(copy_shortcut.as_str());
        node.set_description(frame.text(COPY_IMAGE_HELP));
    });
    copy.on_hover_text(frame.text(COPY_IMAGE_HELP)).clicked()
}

fn menu_tool_button(ui: &mut egui::Ui, view: ToolControlView) -> egui::Response {
    let enabled = ui.is_enabled() && view.enabled;
    let response = ui.add_enabled(
        view.enabled,
        egui::Button::new(view.label)
            .shortcut_text(view.shortcut)
            .selected(view.selected),
    );
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, view.selected, view.label));
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_keyboard_shortcut(view.shortcut);
    });
    response
}

fn context_tool_button(
    ui: &mut egui::Ui,
    language: Language,
    view: ToolControlView,
) -> egui::Response {
    let label = crate::chrome::name_with_shortcut(language, view.label, view.shortcut);
    let enabled = ui.is_enabled() && view.enabled;
    let response = ui.add_enabled(
        view.enabled,
        egui::Button::new(&label).selected(view.selected),
    );
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, view.selected, &label));
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_keyboard_shortcut(view.shortcut);
    });
    response
}

fn ui_font_id(ui: &egui::Ui, size: f32) -> FontId {
    let family = ui
        .style()
        .text_styles
        .get(&egui::TextStyle::Body)
        .map_or(egui::FontFamily::Proportional, |font| font.family.clone());
    FontId::new(size, family)
}

fn overlay_safe_rect(ctx: &egui::Context, frame: &UiFrameOwned) -> Rect {
    let screen = ctx.content_rect();
    if frame.dock.immersive {
        screen
    } else {
        Rect::from_min_max(
            Pos2::new(
                screen.left(),
                (screen.top() + TOP_BAR_HEIGHT).min(screen.bottom()),
            ),
            screen.max,
        )
    }
}

fn apply_chrome_theme(ctx: &egui::Context, mode: crate::theme::Mode) {
    let colors = chrome_colors_for(mode);
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique("viewr_chrome_colors"), colors));
    let mut visuals = if mode.is_light() {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    visuals.override_text_color = Some(colors.text);
    // egui fades secondary text such as menu shortcut hints from the text
    // color, which fell below the contrast floor. Use the palette's muted
    // color, which is held to the same floor as primary text.
    visuals.weak_text_color = Some(colors.muted);
    visuals.panel_fill = colors.panel;
    visuals.window_fill = colors.panel;
    visuals.extreme_bg_color = colors.panel;
    visuals.faint_bg_color = colors.raised;
    visuals.window_stroke = Stroke::new(1.0, colors.border);
    visuals.widgets.noninteractive.fg_stroke.color = colors.text;
    visuals.widgets.inactive.fg_stroke.color = colors.text;
    visuals.widgets.inactive.bg_fill = colors.raised;
    visuals.widgets.inactive.weak_bg_fill = colors.panel;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, colors.border);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, colors.border);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, colors.accent);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, colors.accent);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, colors.accent);
    visuals.widgets.hovered.fg_stroke.color = colors.text;
    visuals.widgets.hovered.bg_fill = colors.raised;
    visuals.widgets.hovered.weak_bg_fill = colors.raised;
    visuals.widgets.active.fg_stroke.color = colors.text;
    visuals.widgets.active.bg_fill = colors.active;
    visuals.widgets.active.weak_bg_fill = colors.active;
    visuals.widgets.open.fg_stroke.color = colors.text;
    visuals.widgets.open.bg_fill = colors.raised;
    visuals.widgets.open.weak_bg_fill = colors.raised;
    visuals.selection.bg_fill = with_alpha(colors.accent, 48);
    visuals.selection.stroke = Stroke::new(1.0, colors.accent);
    visuals.hyperlink_color = colors.accent;
    if ctx.style_of(ctx.theme()).visuals != visuals {
        ctx.set_visuals(visuals);
    }
    let desired_family = |text_style: &egui::TextStyle| {
        if mode == crate::theme::Mode::Console || matches!(text_style, egui::TextStyle::Monospace) {
            egui::FontFamily::Monospace
        } else {
            egui::FontFamily::Proportional
        }
    };
    let family_changed = ctx
        .style_of(ctx.theme())
        .text_styles
        .iter()
        .any(|(text_style, font)| font.family != desired_family(text_style));
    if family_changed {
        ctx.style_mut_of(ctx.theme(), |style| {
            for (text_style, font) in &mut style.text_styles {
                font.family = desired_family(text_style);
            }
        });
    }
}

fn menu_frame(colors: ChromeColors) -> Frame {
    Frame::new()
        .fill(colors.panel)
        .inner_margin(egui::Margin::symmetric(10, 4))
        .stroke(Stroke::new(1.0, colors.border))
}

fn docked_frame(colors: ChromeColors) -> Frame {
    Frame::new()
        .fill(colors.panel)
        .stroke(Stroke::new(1.0, colors.border))
        .inner_margin(4.0)
}

/// Horizontal padding on each side of a top-bar menu title.
///
/// Desktop menu bars separate titles by roughly twice this value. macOS sets
/// the gap with title padding alone and lets neighboring highlights meet, so
/// the pointer crossing an open menu bar never falls through a dead seam. viewr
/// follows that: 8 points a side, no extra spacing between titles.
const MENU_TITLE_PADDING_X: f32 = 8.0;

fn configure_top_menu_widgets(ui: &mut egui::Ui, colors: ChromeColors) {
    ui.spacing_mut().button_padding = Vec2::new(MENU_TITLE_PADDING_X, 4.0);
    ui.visuals_mut().widgets.inactive.bg_fill = Color32::TRANSPARENT;
    ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
    ui.visuals_mut().widgets.hovered.bg_fill = colors.raised;
    ui.visuals_mut().widgets.hovered.weak_bg_fill = colors.raised;
    ui.visuals_mut().widgets.active.bg_fill = colors.active;
}

#[allow(
    clippy::too_many_lines,
    reason = "the menu bar keeps its ordered menus and responsive status strip together"
)]
fn render_top_menu(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) {
    let colors = chrome_colors(ui);
    Panel::top("top_panel")
        .exact_size(TOP_BAR_HEIGHT)
        .resizable(false)
        .frame(menu_frame(colors))
        .show(ui, |ui| {
            configure_top_menu_widgets(ui, colors);
            let requested = requested_top_menu(ui, frame.language);
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let menus = [
                    (TopMenu::File, file_menu(ui, actions, frame, chrome)),
                    (TopMenu::Edit, edit_menu(ui, actions, frame, chrome)),
                    (TopMenu::View, view_menu(ui, actions, frame, chrome)),
                    (TopMenu::Tools, tools_menu(ui, actions, frame, chrome)),
                    (TopMenu::Help, help_menu(ui, actions, frame)),
                ];
                if let Some((_, button)) = menus.iter().find(|(menu, _)| Some(*menu) == requested) {
                    open_top_menu(button);
                }
                // The centered row can round the menu titles and the metadata
                // strip onto the same pixel. One point keeps their hit targets apart.
                ui.add_space(1.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // The reading strip owns its own separation instead of
                    // inheriting whatever spacing the menu titles need.
                    ui.spacing_mut().item_spacing.x = TOP_METADATA_SPACING;
                    let reserve = top_metadata_reserve(ui, frame, chrome);
                    render_top_operation_status(ui, actions, frame, chrome, colors, reserve);
                    render_top_rating_position(ui, frame, colors);
                    render_top_page_position(ui, actions, frame, colors);
                    render_top_image_facts(ui, actions, frame, chrome, colors);
                });
            });
        });
}

/// Keyboard access to the menu bar: F10 opens File, and on Windows and Linux
/// Alt plus a menu's access letter opens that menu. macOS reserves Option
/// for typing characters and reaches its menus through the system instead.
/// A disabled menu bar, behind a modal, never consumes the keys.
fn requested_top_menu(ui: &egui::Ui, language: crate::locale::Language) -> Option<TopMenu> {
    if !ui.is_enabled() {
        return None;
    }
    ui.input_mut(|input| {
        if input.consume_key(egui::Modifiers::NONE, egui::Key::F10) {
            return Some(TopMenu::File);
        }
        if cfg!(target_os = "macos") {
            return None;
        }
        menu_access_keys(language)
            .into_iter()
            .find_map(|(menu, letter)| {
                let key = egui::Key::from_name(&letter.to_ascii_uppercase().to_string())?;
                input.consume_key(egui::Modifiers::ALT, key).then_some(menu)
            })
    })
}

/// Open a top-level menu from the keyboard and give its title focus, so arrow
/// keys and Escape continue from the menu the user asked for.
fn open_top_menu(button: &egui::Response) {
    egui::Popup::open_id(&button.ctx, egui::Popup::default_response_id(button));
    button.request_focus();
    button.ctx.request_repaint();
}

fn render_top_operation_status(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
    colors: ChromeColors,
    metadata_reserve: f32,
) {
    let content_width = ui.ctx().content_rect().width();
    // The reserve is spent once, on this cap. Notices inside the cap use the
    // width that remains, so a 220px status cannot cover the filename slice
    // and the notice is not charged for the reserve a second time.
    if let Some(budget) =
        top_operation_budget(ui.available_width(), metadata_reserve, content_width)
    {
        ui.scope(|ui| {
            ui.set_max_width(budget);
            render_top_operation_cluster(ui, actions, frame, chrome, colors, 0.0);
        });
        return;
    }
    render_top_operation_cluster(ui, actions, frame, chrome, colors, metadata_reserve);
}

/// Retry for a failed open. A cap of zero still paints an ellipsis and
/// expands into the notice, so the button stays off and the notice keeps
/// the cluster.
fn add_failed_open_retry(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
    colors: ChromeColors,
    open_failure: bool,
) {
    if !frame.load_retry_allowed {
        return;
    }
    let retry_cap = if open_failure {
        failed_open_retry_allowance(ui, frame, colors.muted)
    } else {
        ui.available_width()
    };
    if retry_cap < 1.0 {
        return;
    }
    ui.scope(|ui| {
        ui.set_max_width(retry_cap);
        ui.add_enabled_ui(chrome.is_enabled(ChromeControl::RetryLoad), |ui| {
            add_retry_button(
                ui,
                actions,
                frame.language,
                frame.selected_file_name.as_deref(),
            );
        });
    });
}

fn render_top_operation_cluster(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
    colors: ChromeColors,
    metadata_reserve: f32,
) {
    let add_status = |ui: &mut egui::Ui, status: &str| {
        add_top_status_with_external_edit(
            ui,
            frame,
            Some(status),
            colors,
            top_status_max_width(ui),
        );
    };
    let add_toast = |ui: &mut egui::Ui, text: &str, announcement: ToastAnnouncement| {
        add_top_toast(ui, text, announcement, colors, metadata_reserve);
    };
    if let Some(status) = frame.curation_status.as_deref() {
        ui.add(egui::Spinner::new().size(14.0).color(colors.accent));
        add_status(ui, status);
    } else if frame.rating.write_busy {
        ui.add(egui::Spinner::new().size(14.0).color(colors.accent));
        add_status(ui, frame.text(tr!("Saving rating...")));
    } else if frame.rating.discovery_busy {
        ui.add(egui::Spinner::new().size(14.0).color(colors.accent));
        add_status(ui, frame.text(tr!("Reading folder ratings...")));
    } else if frame.dock.has_image && frame.load_error.is_some() {
        let open_failure = !(frame.save_recovery_unsettled
            || frame.crop_recovery_unsettled
            || frame.preview_recovery_unsettled
            || frame.rating.recovery_unsettled);
        add_failed_open_retry(ui, actions, frame, chrome, colors, open_failure);
        if frame.save_recovery_unsettled {
            add_status(ui, frame.text(SAVE_RECOVERY_STATUS));
        } else if frame.crop_recovery_unsettled {
            add_status(ui, frame.text(CROP_RECOVERY_STATUS));
        } else if frame.preview_recovery_unsettled {
            add_status(ui, frame.text(PREVIEW_RECOVERY_STATUS));
        } else if frame.rating.recovery_unsettled {
            add_status(ui, frame.text(RATING_RECOVERY_STATUS));
        } else {
            render_open_failure_notices(ui, frame, colors, metadata_reserve);
        }
    } else if frame.dock.has_image && frame.is_opening {
        ui.add(egui::Spinner::new().size(14.0).color(colors.accent));
        if let Some(status) = image_open_status(
            frame.language,
            true,
            false,
            frame.selected_file_name.as_deref(),
        ) {
            add_status(ui, &status);
        }
    } else if frame.dock.has_image && frame.is_loading {
        ui.add(egui::Spinner::new().size(14.0).color(colors.accent));
        add_status(ui, frame.text(tr!("Preparing preview...")));
    } else if frame.dock.has_image && frame.save_busy {
        ui.add(egui::Spinner::new().size(14.0).color(colors.accent));
        add_status(ui, frame.text(tr!("Saving...")));
    } else if frame.dock.has_image && frame.crop_busy {
        ui.add(egui::Spinner::new().size(14.0).color(colors.accent));
        add_status(ui, frame.text(tr!("Applying crop...")));
    } else if frame.save_recovery_unsettled {
        add_status(ui, frame.text(SAVE_RECOVERY_STATUS));
    } else if frame.crop_recovery_unsettled {
        add_status(ui, frame.text(CROP_RECOVERY_STATUS));
    } else if frame.preview_recovery_unsettled {
        add_status(ui, frame.text(PREVIEW_RECOVERY_STATUS));
    } else if frame.rating.recovery_unsettled {
        add_status(ui, frame.text(RATING_RECOVERY_STATUS));
    } else if let Some(status) = frame.curation_recovery_status.as_deref() {
        add_status(ui, status);
    } else if frame.source_gone {
        add_top_status(ui, frame.text(crate::file_coherence::CURRENT_GONE), colors);
    } else if frame.external_edit_pending {
        add_top_status_with_external_edit(ui, frame, None, colors, top_status_max_width(ui));
    } else if frame.rating.outside_filter {
        add_top_status(
            ui,
            frame.text(tr!(
                "Outside current filter. Next or Previous returns to matching images."
            )),
            colors,
        );
    } else if frame.folder_scan_busy {
        ui.add(egui::Spinner::new().size(14.0).color(colors.accent));
        add_status(ui, frame.text(tr!("Reading folder...")));
    } else if let Some(toast) = frame.toast.as_ref() {
        add_toast(ui, &toast.text, toast.announcement);
    } else if frame.has_unsaved_pixel_edits {
        add_toast(
            ui,
            frame.text(tr!("Edited pixels are in memory. Save As writes a copy.")),
            ToastAnnouncement::Visual,
        );
    }
}

fn top_bar_shows_toast(frame: &UiFrameOwned) -> bool {
    if frame.dock.immersive || frame.toast.is_none() {
        return false;
    }
    !(frame.curation_status.is_some()
        || frame.rating.write_busy
        || frame.rating.discovery_busy
        || (frame.dock.has_image && frame.load_error.is_some())
        || (frame.dock.has_image && frame.is_opening)
        || (frame.dock.has_image && frame.is_loading)
        || (frame.dock.has_image && frame.save_busy)
        || (frame.dock.has_image && frame.crop_busy)
        || frame.save_recovery_unsettled
        || frame.crop_recovery_unsettled
        || frame.preview_recovery_unsettled
        || frame.rating.recovery_unsettled
        || frame.curation_recovery_status.is_some()
        || frame.source_gone
        || frame.external_edit_pending
        || frame.rating.outside_filter
        || frame.folder_scan_busy)
}

/// Render the canvas toast when in immersive mode or when a polite status
/// toast (such as a rating saved that moved the photo outside the active
/// filter) was displaced by a persistent top-bar notice.
fn should_render_canvas_toast(frame: &UiFrameOwned) -> bool {
    let Some(toast) = frame.toast.as_ref() else {
        return false;
    };
    if frame.dock.immersive {
        return true;
    }
    if toast.announcement != ToastAnnouncement::PoliteStatus {
        return false;
    }
    let open_failure_renders_toast = frame.dock.has_image
        && frame.load_error.is_some()
        && !(frame.curation_status.is_some()
            || frame.rating.write_busy
            || frame.rating.discovery_busy
            || frame.save_recovery_unsettled
            || frame.crop_recovery_unsettled
            || frame.preview_recovery_unsettled
            || frame.rating.recovery_unsettled);
    !open_failure_renders_toast && !top_bar_shows_toast(frame)
}

/// Failed-open status and the notice that explains it. They are separate
/// items, so they keep the same reading gap as the metadata chips. The notice
/// is drawn last and still leaves the filename slice. A rating notice that
/// does not fit in two lines beside the status uses the shorter instruction.
fn render_open_failure_notices(
    ui: &mut egui::Ui,
    frame: &UiFrameOwned,
    colors: ChromeColors,
    metadata_reserve: f32,
) {
    let status = image_open_status(
        frame.language,
        false,
        true,
        frame.selected_file_name.as_deref(),
    );
    let notice = frame.toast.as_ref().map(|toast| {
        let (visible, need) =
            failed_open_notice_choice(ui, frame, &toast.text, ui.available_width(), colors.muted);
        (visible, toast.text.clone(), need, toast.announcement)
    });
    let status_limit = notice.as_ref().map_or_else(
        || top_status_max_width(ui),
        |(_, _, need, _)| {
            if is_compact_width(ui.ctx().content_rect().width()) {
                top_status_max_width(ui)
            } else {
                failed_open_status_limit(ui.available_width(), *need, top_status_max_width(ui))
            }
        },
    );
    // A limit of zero still paints an ellipsis and the reading gap, which
    // squeezes the notice. The status returns when the notice clears.
    let draw_status = status.is_some() && status_limit >= 1.0;
    if draw_status {
        add_top_status_with_external_edit(ui, frame, status.as_deref(), colors, status_limit);
    }
    if let Some((visible, accessible, _, announcement)) = notice {
        if draw_status {
            ui.add_space(TOP_METADATA_GAP);
        }
        add_top_notice(
            ui,
            &visible,
            &accessible,
            announcement,
            colors,
            metadata_reserve,
        );
    }
}

fn add_top_status_with_external_edit(
    ui: &mut egui::Ui,
    frame: &UiFrameOwned,
    detail: Option<&str>,
    colors: ChromeColors,
    max_width: f32,
) -> Option<(egui::Response, egui::Response)> {
    let language = frame.language;
    let visible = if let Some(status) = detail {
        status
    } else if frame.external_edit_pending {
        crate::file_coherence::external_edit_short_status(language)
    } else {
        return None;
    };
    if !frame.external_edit_pending {
        add_top_status_width(ui, visible, colors, max_width);
        return None;
    }
    let accessible_status =
        crate::file_coherence::external_edit_accessible_status(language, detail);
    let badge = crate::file_coherence::external_edit_badge(language);
    let reminder = crate::file_coherence::reload_reminder_copy(language);
    let responses = ui.scope(|ui| {
        ui.set_max_width(max_width);
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.horizontal(|ui| {
            let badge_response = ui
                .add(egui::Label::new(
                    RichText::new(badge).size(11.5).color(colors.accent),
                ))
                .on_hover_text(reminder);
            badge_response
                .ctx
                .accesskit_node_builder(badge_response.id, |node| {
                    node.set_hidden();
                });
            let response = ui
                .add(
                    egui::Label::new(RichText::new(visible).size(12.5).color(colors.muted))
                        .truncate(),
                )
                .on_hover_text(&accessible_status);
            response.ctx.accesskit_node_builder(response.id, |node| {
                node.set_value(accessible_status);
                node.set_live(egui::accesskit::Live::Polite);
            });
            (badge_response, response)
        })
        .inner
    });
    Some(responses.inner)
}

fn render_top_rating_position(ui: &mut egui::Ui, frame: &UiFrameOwned, colors: ChromeColors) {
    if let Some(label) = top_rating_position_label(frame) {
        Frame::new()
            .fill(colors.raised)
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(8, 3))
            .show(ui, |ui| {
                ui.label(RichText::new(label).size(12.5).color(colors.muted));
            });
        ui.add_space(TOP_METADATA_GAP);
    }
}

fn active_view_position(frame: &UiFrameOwned) -> Option<(usize, usize)> {
    match frame.rating.filter {
        crate::ratings::RatingFilter::All => frame.playlist_pos,
        crate::ratings::RatingFilter::Unrated | crate::ratings::RatingFilter::AtLeast(_) => {
            frame.rating.visible_position
        }
    }
}

fn known_folder_position(language: Language, index: usize, total: usize) -> String {
    let index = index.to_string();
    let total = total.to_string();
    language
        .fill(
            tr!("{index} / {total}"),
            &[("index", index.as_str()), ("total", total.as_str())],
        )
        .into_string()
}

fn scanning_folder_position(language: Language, index: usize) -> String {
    let index = index.to_string();
    language
        .fill(tr!("{index} / ..."), &[("index", index.as_str())])
        .into_string()
}

fn filtered_view_position_label(
    language: Language,
    filter: crate::ratings::RatingFilter,
    index: usize,
    total: usize,
) -> String {
    let index_text = index.to_string();
    match filter {
        crate::ratings::RatingFilter::AtLeast(minimum) => {
            let rating_text = minimum.get().to_string();
            if total == 1 {
                language
                    .fill(
                        tr!("{index} / 1 rated {rating}+"),
                        &[("index", &index_text), ("rating", &rating_text)],
                    )
                    .into_string()
            } else {
                language
                    .fill(
                        tr!("{index} / {total} rated {rating}+"),
                        &[
                            ("index", &index_text),
                            ("total", &total.to_string()),
                            ("rating", &rating_text),
                        ],
                    )
                    .into_string()
            }
        }
        crate::ratings::RatingFilter::Unrated => {
            if total == 1 {
                language
                    .fill(tr!("{index} / 1 unrated"), &[("index", &index_text)])
                    .into_string()
            } else {
                language
                    .fill(
                        tr!("{index} / {total} unrated"),
                        &[("index", &index_text), ("total", &total.to_string())],
                    )
                    .into_string()
            }
        }
        crate::ratings::RatingFilter::All => known_folder_position(language, index, total),
    }
}

fn top_rating_position_label(frame: &UiFrameOwned) -> Option<String> {
    let displayed_position = active_view_position(frame);
    if let Some((index, total)) = displayed_position {
        Some(match frame.rating.filter {
            crate::ratings::RatingFilter::All => {
                if frame.folder_scan_busy && total == 1 {
                    scanning_folder_position(frame.language, index)
                } else {
                    known_folder_position(frame.language, index, total)
                }
            }
            filter @ (crate::ratings::RatingFilter::AtLeast(_)
            | crate::ratings::RatingFilter::Unrated) => {
                let position = filtered_view_position_label(frame.language, filter, index, total);
                let progress = crate::chrome::rated_progress_label(
                    frame.language,
                    frame.rating.rated_count,
                    frame.rating.folder_count,
                );
                frame
                    .language
                    .fill(
                        tr!("{position} · {progress}"),
                        &[("position", &position), ("progress", &progress)],
                    )
                    .into_string()
            }
        })
    } else if !matches!(frame.rating.filter, crate::ratings::RatingFilter::All)
        && frame.rating.match_count > 0
    {
        let total_text = frame.rating.folder_count.to_string();
        Some(if frame.rating.match_count == 1 {
            frame
                .language
                .fill(tr!("1 matching · {total} total"), &[("total", &total_text)])
                .into_string()
        } else {
            frame
                .language
                .fill(
                    tr!("{matching} matching · {total} total"),
                    &[
                        ("matching", &frame.rating.match_count.to_string()),
                        ("total", &total_text),
                    ],
                )
                .into_string()
        })
    } else {
        None
    }
}

/// Keep TIFF page and ICO icon identity beside the folder position so a
/// multi-page file never reads as a single still image.
fn render_top_page_position(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    colors: ChromeColors,
) {
    let Some(pages) = frame.pages.as_ref().filter(|_| frame.dock.has_image) else {
        return;
    };
    let (previous_source, next_source) = sequence_step_names(pages);
    let previous_name = frame.text(previous_source);
    let next_name = frame.text(next_source);
    let previous_hover = crate::chrome::name_with_shortcut(frame.language, previous_name, "[");
    let next_hover = crate::chrome::name_with_shortcut(frame.language, next_name, "]");
    Frame::new()
        .fill(colors.raised)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(4, 1))
        .show(ui, |ui| {
            // The strip lays out right to left; the chip reads left to right
            // so keyboard focus meets Previous before Next, as drawn. A
            // left-to-right child claims all remaining width unless it is
            // sized to its content first.
            let step_width = strip_step_width(ui);
            let content = Vec2::new(
                2.0 * (step_width + TOP_PAGE_STEP_SPACING)
                    + strip_text_width(ui, &pages.visible_label, 12.5),
                ui.available_height(),
            );
            ui.allocate_ui_with_layout(
                content,
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = TOP_PAGE_STEP_SPACING;
                    render_sequence_step_button(
                        ui,
                        actions,
                        strip_step_button(TOP_PAGE_PREVIOUS_GLYPH, step_width, colors),
                        SequenceStep {
                            accessible_name: previous_name,
                            hover: &previous_hover,
                            shortcut: "[",
                        },
                        pages.can_previous,
                        -1,
                    );
                    let page_label = ui
                        .label(
                            RichText::new(&pages.visible_label)
                                .size(12.5)
                                .color(colors.muted),
                        )
                        .on_hover_text(&pages.accessibility_label);
                    page_label
                        .ctx
                        .accesskit_node_builder(page_label.id, |node| {
                            node.set_value(pages.accessibility_label.clone());
                        });
                    render_sequence_step_button(
                        ui,
                        actions,
                        strip_step_button(TOP_PAGE_NEXT_GLYPH, step_width, colors),
                        SequenceStep {
                            accessible_name: next_name,
                            hover: &next_hover,
                            shortcut: "]",
                        },
                        pages.can_next,
                        1,
                    );
                },
            );
        });
    ui.add_space(TOP_METADATA_GAP);
}

/// Width of one page step. Each step is sized to exactly this, the wider
/// glyph plus button padding and never below the minimum hit width, so the
/// strip reserve and the drawn chip agree in every appearance. A frameless
/// egui button still keeps its style margin, and Console glyphs are wider.
fn strip_step_width(ui: &egui::Ui) -> f32 {
    let glyph = strip_text_width(ui, TOP_PAGE_PREVIOUS_GLYPH, TOP_PAGE_STEP_GLYPH_SIZE).max(
        strip_text_width(ui, TOP_PAGE_NEXT_GLYPH, TOP_PAGE_STEP_GLYPH_SIZE),
    );
    (glyph + 2.0 * ui.spacing().button_padding.x).max(TOP_PAGE_STEP_WIDTH)
}

fn strip_step_button(
    glyph: &'static str,
    width: f32,
    colors: ChromeColors,
) -> egui::Button<'static> {
    egui::Button::new(
        RichText::new(glyph)
            .size(TOP_PAGE_STEP_GLYPH_SIZE)
            .color(colors.text),
    )
    .frame(false)
    .min_size(Vec2::new(width, 24.0))
}

/// Unwrapped width of strip text in the active body family. Console
/// appearance draws every text style in the monospace family.
fn strip_text_width(ui: &egui::Ui, text: &str, size: f32) -> f32 {
    let family = ui
        .style()
        .text_styles
        .get(&egui::TextStyle::Body)
        .map_or(egui::FontFamily::Proportional, |font| font.family.clone());
    ui.painter()
        .layout_no_wrap(
            text.to_owned(),
            egui::FontId::new(size, family),
            Color32::WHITE,
        )
        .size()
        .x
}

/// Width the top strip needs to the left of the operation status: the
/// metadata pills, which never shrink, plus the smaller of the filename or
/// its minimum legible slice. The status may use whatever remains, so a long
/// explanation is shown whole whenever the window has room for it.
fn top_metadata_reserve(ui: &egui::Ui, frame: &UiFrameOwned, chrome: ChromeViewModel) -> f32 {
    // Widgets round their allocations separately. Reserve each text width
    // upward so accumulated fractions cannot clip the final filename.
    let measure = |text: &str, size: f32| strip_text_width(ui, text, size).ceil();
    // A chip is its text, its 8px side margins, the strip spacing, and the
    // reading gap added after it.
    let chip = |text: &str| measure(text, 12.5) + 16.0 + TOP_METADATA_SPACING + TOP_METADATA_GAP;
    let mut reserve = 0.0;
    if let Some(label) = top_rating_position_label(frame) {
        reserve += chip(&label);
    }
    if let Some(pages) = frame.pages.as_ref().filter(|_| frame.dock.has_image) {
        // 4px side margins instead of 8, plus two steps with their spacing.
        reserve +=
            chip(&pages.visible_label) - 8.0 + 2.0 * (strip_step_width(ui) + TOP_PAGE_STEP_SPACING);
    }
    if !frame.dock.has_image {
        return reserve;
    }
    if let Some(label) = top_rating_strip_label(frame, chrome) {
        reserve += chip(&label);
    }
    reserve += measure(&zoom_percent_label(frame.language, frame.pixel_scale), 12.5)
        + 2.0 * ui.spacing().button_padding.x
        + TOP_METADATA_SPACING;
    if is_compact_width(ui.ctx().content_rect().width()) {
        return reserve;
    }
    if let Some((width, height)) = frame.img_size {
        let label = pixel_size_label(frame.language, frame.embedded_preview, width, height);
        reserve += TOP_METADATA_GAP + measure(&label, 12.5) + TOP_METADATA_SPACING;
    }
    if let Some(path) = frame.file_path.as_ref() {
        let name = crate::prefetch::privacy_safe_file_name(std::path::Path::new(path));
        reserve += TOP_METADATA_GAP + measure(&name, 13.5).min(TOP_FILE_NAME_MIN_WIDTH);
    }
    reserve += TOP_STRIP_FONT_SLACK;
    reserve
}

/// Width for a toast or navigation notice in the top strip. It is the last
/// operation-status item. In a wide window it takes only the width the
/// metadata chips and the filename slice do not need. It is not raised to the
/// standard cap when that would cover the filename, which a Preview chip
/// beside a failed open would otherwise do. Compact windows keep the compact
/// cap.
fn top_toast_max_width(available: f32, metadata_reserve: f32, content_width: f32) -> f32 {
    if is_compact_width(content_width) {
        return available.min(TOP_STATUS_COMPACT_MAX_WIDTH);
    }
    (available - metadata_reserve).max(0.0)
}

/// Width the operation cluster may use in a wide window.
///
/// `None` on a compact window, which keeps the compact status and toast caps.
/// The reserve is the metadata chips plus the filename slice. The cluster
/// stops before that reserve, so a long status cannot spend the filename.
fn top_operation_budget(available: f32, metadata_reserve: f32, content_width: f32) -> Option<f32> {
    if is_compact_width(content_width) {
        return None;
    }
    Some((available - metadata_reserve).max(0.0))
}

/// Status width when a failed-open notice shares the cluster.
///
/// The notice is drawn after the status and needs `notice_need` pixels plus
/// the reading gap. The status keeps its cap when that still fits.
fn failed_open_status_limit(budget: f32, notice_need: f32, status_cap: f32) -> f32 {
    let separation = TOP_METADATA_GAP + TOP_METADATA_SPACING;
    status_cap.min((budget - separation - notice_need).max(0.0))
}

fn is_compact_width(content_width: f32) -> bool {
    content_width < 720.0
}

fn pixel_size_label(
    language: crate::locale::Language,
    preview: bool,
    width: u32,
    height: u32,
) -> String {
    let width = width.to_string();
    let height = height.to_string();
    let template = if preview {
        tr!("Preview {width} × {height}")
    } else {
        tr!("{width} × {height}")
    };
    language
        .fill(
            template,
            &[("width", width.as_str()), ("height", height.as_str())],
        )
        .into_string()
}

/// Rating chip for the top strip. A kept RAW preview has no JPEG rating to
/// show, including while a later file fails to open and the chip would
/// otherwise say Unrated or stay on Reading.
fn top_rating_strip_label(frame: &UiFrameOwned, chrome: ChromeViewModel) -> Option<String> {
    if frame.embedded_preview {
        return None;
    }
    chrome.rating_strip_label()
}

fn render_top_image_facts(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
    colors: ChromeColors,
) {
    if let Some(label) = top_rating_strip_label(frame, chrome) {
        Frame::new()
            .fill(colors.raised)
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(8, 3))
            .show(ui, |ui| {
                ui.label(RichText::new(label).size(12.5).color(colors.muted));
            });
        ui.add_space(TOP_METADATA_GAP);
    }
    let mut has_detail = false;
    if frame.dock.has_image {
        render_image_zoom(ui, actions, frame, chrome, colors);
        has_detail = true;
    }
    if is_compact_width(ui.ctx().content_rect().width()) {
        return;
    }
    if let Some((width, height)) = frame.img_size {
        if has_detail {
            ui.add_space(TOP_METADATA_GAP);
        }
        ui.label(
            RichText::new(pixel_size_label(
                frame.language,
                frame.embedded_preview,
                width,
                height,
            ))
            .size(12.5)
            .color(colors.muted),
        );
    }
    if let Some(path) = frame.file_path.as_ref() {
        let name = crate::prefetch::privacy_safe_file_name(std::path::Path::new(path));
        ui.add_space(TOP_METADATA_GAP);
        let response = ui.add(
            egui::Label::new(RichText::new(&name).size(13.5).strong().color(colors.text))
                .truncate(),
        );
        let _ = response.on_hover_text(name);
    }
}

fn zoom_percent_label(language: Language, pixel_scale: f32) -> String {
    let percent = format!("{:.0}", pixel_scale * 100.0);
    language
        .fill(tr!("{percent}%"), &[("percent", percent.as_str())])
        .into_string()
}

fn render_image_zoom(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
    colors: ChromeColors,
) -> egui::Response {
    let value = zoom_percent_label(frame.language, frame.pixel_scale);
    let label = frame
        .language
        .fill(tr!("Image zoom: {value}"), &[("value", &value)]);
    let enabled = chrome.is_enabled(ChromeControl::ViewImage);
    let response = ui
        .add_enabled_ui(enabled, |ui| {
            ui.menu_button(RichText::new(value).size(12.5).color(colors.muted), |ui| {
                view_zoom_menu(ui, actions, chrome, frame.cap_fit_at_actual_size);
            })
            .response
        })
        .inner;
    response.widget_info(|| {
        WidgetInfo::labeled(Role::Button, ui.is_enabled() && enabled, label.as_str())
    });
    response.on_hover_text(label.as_str())
}

fn file_menu(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) -> egui::Response {
    let colors = chrome_colors(ui);
    ui.menu_button(
        RichText::new(frame.text(tr!("File")))
            .size(13.5)
            .color(colors.text),
        |ui| {
            ui.set_min_width(238.0);
            let open_file = add_shortcut_button(
                ui,
                chrome.is_enabled(ChromeControl::OpenSource),
                frame.text(tr!("Open File...")),
                &format!("{PRIMARY_MODIFIER}+O"),
            )
            .on_hover_text(frame.text(OPEN_FILE_SCOPE_HELP));
            if open_file.clicked() {
                actions.push(UiAction::Open);
                ui.close();
            }
            let open_folder = add_shortcut_button(
                ui,
                chrome.is_enabled(ChromeControl::OpenSource),
                frame.text(tr!("Open Folder...")),
                &format!("{PRIMARY_MODIFIER}+Shift+O"),
            )
            .on_hover_text(frame.text(OPEN_FOLDER_SCOPE_HELP));
            if open_folder.clicked() {
                actions.push(UiAction::OpenFolder);
                ui.close();
            }
            let paste_path = add_shortcut_button(
                ui,
                chrome.is_enabled(ChromeControl::OpenSource),
                frame.text(tr!("Paste Path")),
                &format!("{PRIMARY_MODIFIER}+V"),
            )
            .on_hover_text(frame.text(PASTE_PATH_SCOPE_HELP));
            if paste_path.clicked() {
                actions.push(UiAction::PastePath);
                ui.close();
            }
            render_file_open_path_menu(ui, actions, frame, chrome);
            if add_shortcut_button(
                ui,
                chrome.is_enabled(ChromeControl::Reload),
                frame.text(tr!("Reload File")),
                "F5",
            )
            .clicked()
            {
                actions.push(UiAction::Reload);
                ui.close();
            }
            let open_with = ui
                .add_enabled(
                    chrome.is_enabled(ChromeControl::OpenWith),
                    egui::Button::new(frame.text(tr!("Open With..."))),
                )
                .on_hover_text(frame.text(OPEN_WITH_HELP));
            if open_with.clicked() {
                actions.push(UiAction::OpenWith);
                ui.close();
            }
            if add_shortcut_button(
                ui,
                chrome.is_enabled(ChromeControl::SaveAs),
                frame.text(tr!("Save As...")),
                &format!("{PRIMARY_MODIFIER}+Shift+S"),
            )
            .clicked()
            {
                actions.push(UiAction::SaveAs);
                ui.close();
            }
            save_path_menu_item(ui, actions, frame, chrome);
            print_menu_item(ui, actions, frame, chrome);
            ui.separator();
            if ui.button(frame.text(tr!("Preferences..."))).clicked() {
                actions.push(UiAction::ShowPreferences);
                ui.close();
            }
            if ui
                .button(frame.text(tr!("Default Image Viewer...")))
                .on_hover_text(frame.text(tr!(
                    "Choose whether PNG, JPEG, or other image types open with viewr."
                )))
                .clicked()
            {
                actions.push(UiAction::ShowFileAssociations);
                ui.close();
            }
            ui.separator();
            removal_menu_items(ui, actions, frame, chrome);
            ui.separator();
            exit_menu_item(ui, actions, frame.language);
        },
    )
    .response
}

fn save_path_menu_item(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) {
    ui.add_enabled_ui(chrome.is_enabled(ChromeControl::SaveAs), |ui| {
        ui.menu_button(frame.text(tr!("Save Path...")), |ui| {
            ui.set_width(330.0);
            render_save_path_entry(ui, actions, frame);
        })
        .response
        .on_hover_text(frame.text(tr!(
            "Type a destination when no file chooser is available. The original stays unchanged."
        )));
    });
}

fn print_menu_item(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) {
    let print_btn = add_shortcut_button(
        ui,
        chrome.is_enabled(ChromeControl::Print),
        frame.text(tr!("Print...")),
        &format!("{PRIMARY_MODIFIER}+P"),
    )
    .on_hover_text(frame.text(tr!("Open Print preview for the current photo.")));
    if print_btn.clicked() {
        actions.push(UiAction::ShowPrint);
        ui.close();
    }
}

fn exit_menu_item(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, language: Language) {
    let shortcut = format!("{PRIMARY_MODIFIER}+Q");
    let label = if cfg!(target_os = "macos") {
        tr!("Quit viewr")
    } else {
        tr!("Exit")
    };
    let response = ui.add(egui::Button::new(language.text(label)).shortcut_text(&shortcut));
    // Some native accessibility backends omit keyboard_shortcut, so include
    // the accelerator in the name. Each language owns that frame.
    let accessible_name =
        crate::chrome::name_before_shortcut(language, language.text(label), &shortcut);
    response.widget_info(|| {
        WidgetInfo::labeled(Role::Button, ui.is_enabled(), accessible_name.as_str())
    });
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_keyboard_shortcut(shortcut.as_str());
    });
    if response.clicked() {
        actions.push(UiAction::Exit);
        ui.close();
    }
}

fn removal_menu_items(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) {
    if add_shortcut_button(
        ui,
        chrome.is_enabled(ChromeControl::MoveToTrash),
        frame.text(tr!("Move to Trash")),
        "Delete",
    )
    .clicked()
    {
        actions.push(UiAction::Trash);
        ui.close();
    }
    if add_shortcut_button(
        ui,
        chrome.is_enabled(ChromeControl::PermanentDelete),
        frame.text(tr!("Permanently Delete...")),
        "Shift+Delete",
    )
    .clicked()
    {
        actions.push(UiAction::PermanentDelete);
        ui.close();
    }
    undo_trash_menu_item(ui, actions, chrome);
}

fn undo_trash_menu_item(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, chrome: ChromeViewModel) {
    let view = chrome.undo_trash();
    let response = add_shortcut_button(ui, view.enabled, view.label, view.shortcut);
    response.widget_info(|| {
        WidgetInfo::labeled(
            Role::Button,
            ui.is_enabled() && view.enabled,
            &view.accessibility_label,
        )
    });
    if response.on_hover_text(view.help).clicked() {
        actions.push(UiAction::UndoTrash);
        ui.close();
    }
}

fn edit_menu(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) -> egui::Response {
    let colors = chrome_colors(ui);
    ui.menu_button(
        RichText::new(frame.text(tr!("Edit")))
            .size(13.5)
            .color(colors.text),
        |ui| {
            ui.set_min_width(210.0);
            let copy_shortcut = format!("{PRIMARY_MODIFIER}+C");
            let copy = ui
                .add_enabled(
                    chrome.is_enabled(ChromeControl::CopyImage),
                    egui::Button::new(frame.text(tr!("Copy"))).shortcut_text(&copy_shortcut),
                )
                .on_hover_text(frame.text(COPY_IMAGE_HELP));
            copy.ctx.accesskit_node_builder(copy.id, |node| {
                node.set_keyboard_shortcut(copy_shortcut.as_str());
                node.set_description(frame.text(COPY_IMAGE_HELP));
            });
            if copy.clicked() {
                actions.push(UiAction::CopyImage);
                ui.close();
            }
            ui.separator();
            let crop = chrome.crop_control();
            if menu_tool_button(ui, crop).clicked() {
                actions.push(UiAction::ToggleCrop);
                ui.close();
            }
            if frame.is_cropping
                && add_shortcut_button(
                    ui,
                    chrome.is_enabled(ChromeControl::ApplyCrop),
                    frame.text(tr!("Apply Crop")),
                    "Enter",
                )
                .clicked()
            {
                actions.push(UiAction::ApplyCrop);
                ui.close();
            }
            spot_heal_menu_items(ui, actions, frame, chrome);
            resize_menu_item(ui, actions, frame, chrome);
            ui.separator();
            if add_shortcut_button(
                ui,
                chrome.is_enabled(ChromeControl::EditTransform),
                frame.text(tr!("Rotate Clockwise")),
                "R",
            )
            .clicked()
            {
                actions.push(UiAction::RotateCw);
                ui.close();
            }
            if add_shortcut_button(
                ui,
                chrome.is_enabled(ChromeControl::EditTransform),
                frame.text(tr!("Rotate Counterclockwise")),
                "L",
            )
            .clicked()
            {
                actions.push(UiAction::RotateCcw);
                ui.close();
            }
            if add_shortcut_button(
                ui,
                chrome.is_enabled(ChromeControl::EditTransform),
                frame.text(tr!("Flip Horizontally")),
                "H",
            )
            .clicked()
            {
                actions.push(UiAction::FlipH);
                ui.close();
            }
            if add_shortcut_button(
                ui,
                chrome.is_enabled(ChromeControl::EditTransform),
                frame.text(tr!("Flip Vertically")),
                "V",
            )
            .clicked()
            {
                actions.push(UiAction::FlipV);
                ui.close();
            }
            ui.separator();
            let label = chrome.rating_menu_label();
            ui.add_enabled_ui(chrome.is_enabled(ChromeControl::RatingMenu), |ui| {
                ui.menu_button(label, |ui| rating_menu(ui, actions, chrome));
            });
        },
    )
    .response
}

fn resize_menu_item(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) {
    let shortcut = format!("{PRIMARY_MODIFIER}+Shift+R");
    if add_shortcut_button(
        ui,
        chrome.is_enabled(ChromeControl::Resize),
        frame.text(tr!("Resize...")),
        &shortcut,
    )
    .on_hover_text(frame.text(tr!("Resize the displayed photo in memory.")))
    .clicked()
    {
        actions.push(UiAction::ShowResize);
        ui.close();
    }
}

fn rating_menu(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, chrome: ChromeViewModel) {
    ui.set_min_width(220.0);
    let choices = chrome.rating_choices();
    for choice in choices {
        let response = ui.add_enabled(
            choice.enabled,
            egui::RadioButton::new(choice.selected, choice.visible.as_str()),
        );
        response.widget_info(|| {
            WidgetInfo::selected(
                Role::RadioButton,
                ui.is_enabled() && choice.enabled,
                choice.selected,
                &choice.accessibility_label,
            )
        });
        if response.clicked() {
            actions.push(UiAction::AssignRating(choice.assignment));
            ui.close();
        }
    }
    if !chrome.is_enabled(ChromeControl::RatingChoice) {
        ui.separator();
        ui.label(
            RichText::new(chrome.rating_unavailable_text())
                .size(11.0)
                .color(chrome_colors(ui).muted),
        );
    }
}

fn tools_menu(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) -> egui::Response {
    let colors = chrome_colors(ui);
    ui.menu_button(
        RichText::new(frame.text(tr!("Tools")))
            .size(13.5)
            .color(colors.text),
        |ui| {
            ui.set_min_width(210.0);
            let crop = chrome.crop_control();
            if menu_tool_button(ui, crop).clicked() {
                actions.push(UiAction::ToggleCrop);
                ui.close();
            }

            let heal = chrome.heal_control();
            if menu_tool_button(ui, heal).clicked() {
                actions.push(UiAction::ToggleHeal);
                ui.close();
            }
        },
    )
    .response
}

fn spot_heal_menu_items(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) {
    let heal = chrome.heal_control();
    if menu_tool_button(ui, heal).clicked() {
        actions.push(UiAction::ToggleHeal);
        ui.close();
    }
    ui.separator();
    if add_shortcut_button(
        ui,
        chrome.is_enabled(ChromeControl::UndoEdit),
        frame.text(tr!("Undo Spot Heal")),
        &format!("{PRIMARY_MODIFIER}+Z"),
    )
    .clicked()
    {
        actions.push(UiAction::UndoEdit);
        ui.close();
    }
    if add_shortcut_button(
        ui,
        chrome.is_enabled(ChromeControl::RedoEdit),
        frame.text(tr!("Redo Spot Heal")),
        &redo_spot_heal_shortcut(),
    )
    .clicked()
    {
        actions.push(UiAction::RedoEdit);
        ui.close();
    }
}

fn add_top_status(ui: &mut egui::Ui, status: &str, colors: ChromeColors) {
    add_top_status_width(ui, status, colors, top_status_max_width(ui));
}

fn add_top_status_width(ui: &mut egui::Ui, status: &str, colors: ChromeColors, max_width: f32) {
    ui.scope(|ui| {
        ui.set_max_width(max_width);
        let response = ui.add(
            egui::Label::new(RichText::new(status).size(12.5).color(colors.muted))
                .truncate()
                .show_tooltip_when_elided(true),
        );
        mark_as_polite_status(&response);
    });
}

fn add_top_toast(
    ui: &mut egui::Ui,
    message: &str,
    announcement: ToastAnnouncement,
    colors: ChromeColors,
    metadata_reserve: f32,
) {
    add_top_notice(ui, message, message, announcement, colors, metadata_reserve);
}

fn add_top_notice(
    ui: &mut egui::Ui,
    visible: &str,
    accessible: &str,
    announcement: ToastAnnouncement,
    colors: ChromeColors,
    metadata_reserve: f32,
) {
    let max_width = top_toast_max_width(
        ui.available_width(),
        metadata_reserve,
        ui.ctx().content_rect().width(),
    );
    ui.scope(|ui| {
        ui.set_max_width(max_width);
        let text = toast_layout_job(ui, visible, colors.muted, max_width);
        let shortened = visible != accessible;
        let response = ui.add(
            egui::Label::new(text)
                .wrap()
                .show_tooltip_when_elided(!shortened),
        );
        if announcement == ToastAnnouncement::PoliteStatus {
            mark_as_polite_status(&response);
        }
        if shortened {
            response.ctx.accesskit_node_builder(response.id, |node| {
                node.set_value(accessible);
            });
            let _ = response.on_hover_text(accessible);
        }
    });
}

/// Two-line toast layout. The row cap matches the fixed top bar.
fn toast_layout_job(ui: &egui::Ui, message: &str, color: Color32, max_width: f32) -> LayoutJob {
    let family = ui
        .style()
        .text_styles
        .get(&egui::TextStyle::Body)
        .map_or(egui::FontFamily::Proportional, |font| font.family.clone());
    let mut text = LayoutJob::simple(
        message.to_owned(),
        FontId::new(12.5, family),
        color,
        max_width,
    );
    text.wrap.max_rows = 2;
    text
}

fn notice_galley(
    ui: &egui::Ui,
    text: &str,
    color: Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    ui.painter()
        .layout_job(toast_layout_job(ui, text, color, max_width))
}

/// Smallest wrap width at which `text` fits in two lines.
fn two_line_notice_width(ui: &egui::Ui, text: &str, color: Color32) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let single = notice_galley(ui, text, color, f32::INFINITY).size().x;
    if single <= 1.0 {
        return single.ceil();
    }
    let mut low = 0.0;
    let mut high = single.ceil();
    for _ in 0..16 {
        if high - low < 1.0 {
            break;
        }
        let mid = f32::midpoint(low, high);
        if notice_galley(ui, text, color, mid).elided {
            low = mid;
        } else {
            high = mid;
        }
    }
    let width = high.ceil();
    if notice_galley(ui, text, color, width).elided {
        single.ceil()
    } else {
        width
    }
}

/// Visible failed-open notice and the width it needs.
///
/// The full sentence stays when it fits beside the normal status cap. A
/// failed-open rating sentence that does not fit uses the shorter
/// instruction. Any other notice keeps its text and asks for the two-line
/// width, so the status gives that width back instead of leaving a sliver.
fn failed_open_notice_choice(
    ui: &egui::Ui,
    frame: &UiFrameOwned,
    toast: &str,
    budget: f32,
    color: Color32,
) -> (String, f32) {
    let full_width = two_line_notice_width(ui, toast, color);
    if is_compact_width(ui.ctx().content_rect().width()) {
        return (toast.to_owned(), full_width);
    }
    let beside_status =
        (budget - TOP_METADATA_GAP - TOP_METADATA_SPACING - TOP_STATUS_MAX_WIDTH).max(0.0);
    if full_width <= beside_status + 0.5 {
        return (toast.to_owned(), full_width);
    }
    let Some(name) = frame.selected_file_name.as_deref() else {
        return (toast.to_owned(), full_width);
    };
    let rating = crate::rating_state::rating_key_refusal_message(
        frame.language,
        crate::rating_state::RatingKeyRefusal::SelectedFailed,
        name,
    );
    if toast != rating.as_str() {
        return (toast.to_owned(), full_width);
    }
    let short = crate::rating_state::failed_open_rating_short_message(frame.language).into_string();
    let short_width = two_line_notice_width(ui, &short, color);
    (short, short_width)
}

/// Width left for Retry after the failed-open status and notice take the
/// room they need. A wide translation of Retry must not spend the notice.
fn failed_open_retry_allowance(ui: &egui::Ui, frame: &UiFrameOwned, color: Color32) -> f32 {
    let budget = ui.available_width();
    if is_compact_width(ui.ctx().content_rect().width()) {
        return budget;
    }
    let status_cap = top_status_max_width(ui);
    let (status, notice) = if let Some(toast) = frame.toast.as_ref() {
        let need = failed_open_notice_choice(ui, frame, &toast.text, budget, color).1;
        (
            failed_open_status_limit(budget, need, status_cap),
            TOP_METADATA_GAP + TOP_METADATA_SPACING + need,
        )
    } else {
        (status_cap.min(budget), 0.0)
    };
    (budget - status - notice - TOP_METADATA_SPACING).max(0.0)
}

fn top_status_max_width(ui: &egui::Ui) -> f32 {
    let responsive_limit = if is_compact_width(ui.ctx().content_rect().width()) {
        TOP_STATUS_COMPACT_MAX_WIDTH
    } else {
        TOP_STATUS_MAX_WIDTH
    };
    ui.available_width().min(responsive_limit)
}

/// Expose one item of a selectable group, such as a collage photo or a folder
/// preview, as a list item with native selected state. egui reports a selected
/// button as a pressed toggle, which screen readers announce as "on".
fn mark_as_list_item(response: &egui::Response, selected: bool) {
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_role(egui::accesskit::Role::ListItem);
        node.clear_toggled();
        node.set_selected(selected);
    });
}

fn mark_as_polite_status(response: &egui::Response) {
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_live(egui::accesskit::Live::Polite);
    });
}

fn image_open_status(
    language: Language,
    is_opening: bool,
    has_error: bool,
    selected_file_name: Option<&str>,
) -> Option<String> {
    crate::shortcuts::open_status(language, is_opening, has_error, selected_file_name)
}

fn retry_open_label(language: Language, selected_file_name: Option<&str>) -> String {
    crate::shortcuts::retry_label(language, selected_file_name)
}

fn add_retry_button(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    language: Language,
    selected_file_name: Option<&str>,
) {
    let label = retry_open_label(language, selected_file_name);
    let min_width = 58.0_f32.min(ui.available_width().max(0.0));
    let response = ui
        .add(
            egui::Button::new(language.text(tr!("Retry")))
                .truncate()
                .min_size(Vec2::new(min_width, 30.0)),
        )
        .on_hover_text(&label);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), &label));
    if response.clicked() {
        actions.push(UiAction::RetryLoad);
    }
}

fn empty_card_button(label: &str, primary: bool, colors: ChromeColors) -> egui::Button<'_> {
    if primary {
        egui::Button::new(RichText::new(label).color(colors.accent_ink))
            .fill(colors.accent)
            .min_size(Vec2::new(116.0, 36.0))
    } else {
        egui::Button::new(label).min_size(Vec2::new(116.0, 36.0))
    }
}

fn add_empty_retry_button(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    language: Language,
    selected_file_name: Option<&str>,
    colors: ChromeColors,
) {
    let label = retry_open_label(language, selected_file_name);
    let response = ui
        .add(
            egui::Button::new(RichText::new(language.text(tr!("Retry"))).color(colors.accent_ink))
                .fill(colors.accent)
                .min_size(Vec2::new(92.0, 36.0)),
        )
        .on_hover_text(&label);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), &label));
    if response.clicked() {
        actions.push(UiAction::RetryLoad);
    }
}

fn folder_sort_menu_label(language: Language, sort: &str) -> String {
    language
        .fill(tr!("Folder Sort: {sort}"), &[("sort", sort)])
        .into_string()
}

fn view_menu(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) -> egui::Response {
    let colors = chrome_colors(ui);
    ui.menu_button(
        RichText::new(frame.text(tr!("View")))
            .size(13.5)
            .color(colors.text),
        |ui| {
            ui.set_min_width(228.0);
            view_zoom_menu(ui, actions, chrome, frame.cap_fit_at_actual_size);
            view_sequence_menu(ui, actions, frame);
            ui.separator();
            ui.add_enabled_ui(chrome.is_enabled(ChromeControl::ViewImage), |ui| {
                ui.menu_button(frame.text(tr!("Composition Guide")), |ui| {
                    composition_guide_menu(ui, actions, frame);
                });
                view_inspection_menu_items(ui, actions, frame);
            });
            ui.separator();
            view_overview_menu_items(ui, actions, frame, chrome);
            ui.separator();
            let mut advance = frame.advance_after_rating;
            if ui
                .checkbox(
                    &mut advance,
                    frame.text(tr!("Advance after rating")),
                )
                .on_hover_text(frame.text(tr!(
                    "On for this session only. After a rating is saved, the next photo opens. The last photo stays put. This choice is not saved."
                )))
                .changed()
            {
                actions.push(UiAction::ToggleAdvanceAfterRating);
                ui.close();
            }
            let mut pair_raw_jpeg = frame.pair_raw_jpeg;
            if ui
                .checkbox(
                    &mut pair_raw_jpeg,
                    frame.text(tr!("Show RAW+JPEG pairs once")),
                )
                .on_hover_text(frame.text(tr!(
                    "On for this session only. Hides the matching camera RAW file beside its JPEG while browsing and filtering. Ratings write to the JPEG only. Trash moves only the JPEG and reveals its RAW twin. This choice is not saved."
                )))
                .changed()
            {
                actions.push(UiAction::TogglePairRawJpeg);
                ui.close();
            }
            ui.separator();
            let rating_filter_label = chrome.rating_filter_menu_label();
            ui.add_enabled_ui(chrome.is_enabled(ChromeControl::RatingFilterMenu), |ui| {
                ui.menu_button(rating_filter_label, |ui| {
                    rating_filter_menu(ui, actions, chrome);
                });
            });
            ui.menu_button(
                folder_sort_menu_label(
                    frame.language,
                    frame.text(frame.folder_sort.label()),
                ),
                |ui| folder_sort_menu(ui, actions, frame),
            );
            ui.separator();
            view_fullscreen_menu(ui, actions, frame);
            ui.separator();
            ui.menu_button(frame.text(tr!("Panels")), |ui| {
                panels_menu(ui, actions, chrome);
            });
            ui.menu_button(frame.text(tr!("Panel Position")), |ui| {
                panel_position_menu(ui, actions, chrome, frame.language);
            });
            ui.separator();
            ui.menu_button(frame.text(tr!("Image Background")), |ui| {
                background_menu(ui, actions, frame.background_override, frame.language);
            });
            ui.menu_button(
                crate::chrome::appearance_menu_label(frame.language, frame.theme_preference),
                |ui| {
                    appearance_menu(
                        ui,
                        actions,
                        frame.language,
                        frame.theme_preference,
                        frame.theme_mode,
                    );
                },
            );
        },
    )
    .response
}

fn inspect_toggle_button(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    label: &str,
    shortcut: &str,
    tooltip: &str,
    selected: bool,
    action: UiAction,
) {
    let response = ui
        .add(
            egui::Button::new(label)
                .shortcut_text(shortcut)
                .selected(selected),
        )
        .on_hover_text(tooltip);
    response.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), selected, label));
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_keyboard_shortcut(shortcut);
    });
    if response.clicked() {
        actions.push(action);
        ui.close();
    }
}

fn view_inspection_menu_items(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
) {
    inspect_toggle_button(
        ui,
        actions,
        frame.text(tr!("Exposure Clipping")),
        "E",
        frame.text(tr!(
            "Highlight and shadow clipping zebras (E). Red stripes mark clipped highlights (254-255); blue stripes mark clipped shadows (0-1)."
        )),
        frame.clipping_zebras,
        UiAction::ToggleClippingZebras,
    );
    inspect_toggle_button(
        ui,
        actions,
        frame.text(tr!("Focus Peaking")),
        "P",
        frame.text(tr!(
            "Highlight sharp in-focus edges using a GPU edge detector (P)"
        )),
        frame.focus_peaking,
        UiAction::ToggleFocusPeaking,
    );
}

fn composition_guide_menu(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, frame: &UiFrameOwned) {
    ui.set_min_width(220.0);
    let current = if frame.is_cropping {
        frame.crop_guide
    } else {
        frame.view_guide
    };
    for guide in crate::guides::CompositionGuide::ALL {
        let label = frame.text(guide.label());
        let response = ui.radio(current == guide, label);
        response.widget_info(|| {
            WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), current == guide, label)
        });
        if response.clicked() {
            actions.push(if frame.is_cropping {
                UiAction::SetCropGuide(guide)
            } else {
                UiAction::SetViewGuide(guide)
            });
            ui.close();
        }
    }
    ui.separator();
    if add_shortcut_button(
        ui,
        current.supports_orientation(),
        frame.text(tr!("Flip / Rotate Guide")),
        "Shift+K",
    )
    .on_hover_text(frame.text(tr!(
        "Flip the active composition guide orientation clockwise (Shift+K)"
    )))
    .clicked()
    {
        actions.push(UiAction::FlipGuideOrientation);
        ui.close();
    }
}

fn folder_sort_menu(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, frame: &UiFrameOwned) {
    ui.set_min_width(210.0);
    let enabled = frame.chrome_view_model().can_change_folder_sort();
    ui.add_enabled_ui(enabled, |ui| {
        folder_sort_radios(ui, actions, frame.folder_sort, frame.language, true);
    });
    ui.separator();
    ui.label(
        RichText::new(frame.text(tr!(
            "Latest First uses file modification time. The selection becomes the default for future folders and launches. This viewr build does not receive the file manager's current sort when an image opens."
        )))
        .size(11.0)
        .color(chrome_colors(ui).muted),
    );
}

fn folder_sort_radios(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    selected: crate::fs::FolderSort,
    language: Language,
    close_menu: bool,
) {
    for sort in [crate::fs::FolderSort::Latest, crate::fs::FolderSort::Name] {
        let label = language.text(sort.label());
        let response = ui.radio(selected == sort, label);
        response.widget_info(|| {
            WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), selected == sort, label)
        });
        if response.clicked() {
            actions.push(UiAction::SetFolderSort(sort));
            if close_menu {
                ui.close();
            }
        }
    }
}

fn view_zoom_menu(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    chrome: ChromeViewModel,
    cap_fit_at_actual_size: bool,
) {
    let enabled = chrome.is_enabled(ChromeControl::ViewImage);
    if add_shortcut_button(
        ui,
        enabled,
        chrome.language().text(tr!("Fit Image to View")),
        &format!("{PRIMARY_MODIFIER}+0"),
    )
    .clicked()
    {
        actions.push(UiAction::FitToView);
        ui.close();
    }
    if add_shortcut_button(
        ui,
        enabled,
        chrome.language().text(tr!("Actual Size")),
        &format!("{PRIMARY_MODIFIER}+1"),
    )
    .clicked()
    {
        actions.push(UiAction::ActualSize);
        ui.close();
    }
    if add_shortcut_button(ui, enabled, chrome.language().text(tr!("Zoom In")), "+").clicked() {
        actions.push(UiAction::ZoomIn);
        ui.close();
    }
    if add_shortcut_button(ui, enabled, chrome.language().text(tr!("Zoom Out")), "-").clicked() {
        actions.push(UiAction::ZoomOut);
        ui.close();
    }
    ui.separator();
    let mut cap_fit = cap_fit_at_actual_size;
    if ui
        .checkbox(
            &mut cap_fit,
            chrome.language().text(tr!("Cap Fit at actual size")),
        )
        .on_hover_text(chrome.language().text(tr!(
            "On for this session only. Fit then leaves a small photo at actual size instead of filling the window. This choice is not saved."
        )))
        .changed()
    {
        actions.push(UiAction::ToggleCapFitAtActualSize);
        ui.close();
    }
}

fn view_sequence_menu(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, frame: &UiFrameOwned) {
    let Some((previous, next, can_previous, can_next)) = sequence_menu_items(frame) else {
        return;
    };
    ui.separator();
    if let Some(animation) = frame.animation {
        let label = if animation.is_playing {
            frame.text(tr!("Pause Animation"))
        } else {
            frame.text(tr!("Play Animation"))
        };
        let can_toggle = frame.chrome_view_model().can_control_sequence()
            && frame.mosaic.is_none()
            && frame.compare.is_none();
        if ui
            .add_enabled(can_toggle, egui::Button::new(label))
            .clicked()
        {
            actions.push(UiAction::ToggleAnimationPlayback);
            ui.close();
        }
    }
    if add_shortcut_button(ui, can_previous, frame.text(previous), "[").clicked() {
        actions.push(UiAction::StepSequence(-1));
        ui.close();
    }
    if add_shortcut_button(ui, can_next, frame.text(next), "]").clicked() {
        actions.push(UiAction::StepSequence(1));
        ui.close();
    }
}

fn view_fullscreen_menu(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, frame: &UiFrameOwned) {
    let fullscreen_label = if frame.dock.immersive {
        frame.text(tr!("Exit Fullscreen"))
    } else {
        frame.text(tr!("Fullscreen"))
    };
    let response = ui.add(
        egui::Button::new(fullscreen_label)
            .shortcut_text("F / F11")
            .selected(frame.dock.immersive),
    );
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_keyboard_shortcut("F / F11");
    });
    if response.clicked() {
        actions.push(UiAction::ToggleFullscreen);
        ui.close();
    }
}

fn rating_filter_menu(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, chrome: ChromeViewModel) {
    ui.set_min_width(220.0);
    for choice in chrome.rating_filter_choices() {
        let response = ui.radio(choice.selected, &choice.label);
        response.widget_info(|| {
            WidgetInfo::selected(
                Role::RadioButton,
                ui.is_enabled(),
                choice.selected,
                &choice.accessibility_label,
            )
        });
        if response.clicked() {
            actions.push(UiAction::SetRatingFilter(choice.filter));
            ui.close();
        }
    }
    if let Some(progress) = chrome.rated_progress_text() {
        ui.separator();
        // Role::Label stores its text as the AccessKit value. The menu line
        // also needs an accessible name so a screen reader announces the count.
        ui.label(
            RichText::new(progress.clone())
                .size(12.0)
                .color(chrome_colors(ui).muted),
        )
        .accessible_name(progress);
    }
}

fn panels_menu(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, chrome: ChromeViewModel) {
    ui.set_min_width(224.0);
    for choice in chrome.dock.panel_toggles() {
        let translated_label = chrome.language().text(choice.label);
        let response = ui
            .add_enabled(
                choice.enabled,
                egui::Button::new(translated_label)
                    .shortcut_text(choice.shortcut)
                    .selected(choice.selected)
                    .min_size(Vec2::new(ui.available_width(), 0.0)),
            )
            .on_hover_text(
                chrome
                    .language()
                    .fill(
                        tr!("Toggle {panel} ({shortcut})"),
                        &[("panel", translated_label), ("shortcut", choice.shortcut)],
                    )
                    .into_string(),
            );
        response.ctx.accesskit_node_builder(response.id, |node| {
            node.set_keyboard_shortcut(choice.shortcut);
        });
        if response.clicked() {
            actions.push(match choice.kind {
                PanelKind::Tools => UiAction::ToggleToolsPanelVisibility,
                PanelKind::Filmstrip => UiAction::ToggleFilmstripPanelVisibility,
                PanelKind::ImageInfo => UiAction::ToggleImageInfo,
            });
            ui.close();
        }
    }
}

fn panel_position_menu(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    chrome: ChromeViewModel,
    language: Language,
) {
    ui.set_min_width(224.0);
    render_dock_side_choices(
        language,
        ui,
        actions,
        language.text(tr!("TOOLS")),
        PositionedPanel::Tools,
        chrome.dock.tools.side,
        UiAction::SetToolsPanelSide,
    );
    ui.separator();
    render_dock_side_choices(
        language,
        ui,
        actions,
        language.text(tr!("IMAGE INFORMATION")),
        PositionedPanel::ImageInfo,
        chrome.dock.image_info_side,
        UiAction::SetImageInfoSide,
    );
}

fn render_dock_side_choices(
    language: Language,
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    heading: &str,
    panel: PositionedPanel,
    current: DockSide,
    action: fn(DockSide) -> UiAction,
) {
    let colors = chrome_colors(ui);
    ui.label(
        RichText::new(heading)
            .size(10.0)
            .color(colors.muted)
            .strong(),
    );
    for choice in crate::chrome::dock_side_choices(language, panel, current) {
        let response = ui.radio(choice.selected, choice.label);
        response.widget_info(|| {
            WidgetInfo::selected(
                Role::RadioButton,
                ui.is_enabled(),
                choice.selected,
                &choice.accessibility_label,
            )
        });
        if response.clicked() {
            actions.push(action(choice.side));
            ui.close();
        }
    }
}

fn render_file_open_path_menu(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) {
    ui.add_enabled_ui(chrome.is_enabled(ChromeControl::OpenSource), |ui| {
        let open_path = ui.menu_button(frame.text(tr!("Open Path...")), |ui| {
            ui.set_width(330.0);
            render_path_entry(ui, actions, frame, chrome, "menu_path_input");
        });
        open_path
            .response
            .on_hover_text(frame.text(tr!("Type an image or folder path to open directly")));
    });
}

fn view_overview_menu_items(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) {
    let nav_ready = chrome.is_enabled(ChromeControl::NavigateFilmstrip);
    let overview_ready = nav_ready && frame.rating.match_count > 1;
    let disabled_hint = if !nav_ready
        && frame.rating.match_count > 1
        && (frame.is_cropping || frame.dock.heal_active)
    {
        frame.text(tr!("Finish or cancel the active edit first"))
    } else {
        frame.text(tr!(
            "Requires at least two matching photos in an open folder"
        ))
    };
    let collage = ui
        .add_enabled(
            overview_ready,
            egui::Button::new(frame.text(tr!("Full-Image Collage"))).shortcut_text("Up / Shift+G"),
        )
        .on_disabled_hover_text(disabled_hint);
    collage.ctx.accesskit_node_builder(collage.id, |node| {
        node.set_keyboard_shortcut("Up / Shift+G");
    });
    if collage.clicked() {
        actions.push(UiAction::ToggleMosaic);
        ui.close();
    }
    let compare = ui
        .add_enabled(
            overview_ready,
            egui::Button::new(frame.text(tr!("Two-Up Compare"))).shortcut_text("Shift+C"),
        )
        .on_disabled_hover_text(disabled_hint);
    compare.ctx.accesskit_node_builder(compare.id, |node| {
        node.set_keyboard_shortcut("Shift+C");
    });
    if compare.clicked() {
        actions.push(UiAction::ToggleCompare);
        ui.close();
    }
}

fn background_menu(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    current: crate::theme::ImageBackground,
    language: Language,
) {
    ui.set_min_width(172.0);
    for choice in crate::chrome::background_choices(language, current) {
        let response = ui.radio(choice.selected, choice.label);
        response.widget_info(|| {
            WidgetInfo::selected(
                Role::RadioButton,
                ui.is_enabled(),
                choice.selected,
                choice.label,
            )
        });
        if response.clicked() {
            actions.push(UiAction::SetBackground(choice.value));
            ui.close();
        }
    }
}

fn appearance_menu(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    language: Language,
    current: crate::theme::Preference,
    resolved: crate::theme::Mode,
) {
    const MENU_WIDTH: f32 = 320.0;
    const TEXT_WIDTH: f32 = 282.0;
    let colors = chrome_colors(ui);
    ui.set_width(MENU_WIDTH);
    ui.add(
        egui::Label::new(
            RichText::new(language.text(APPEARANCE_SCOPE_HELP))
                .size(11.5)
                .color(colors.muted),
        )
        .wrap(),
    );
    ui.separator();
    for choice in crate::chrome::appearance_choices(language, current, resolved) {
        let mut label = LayoutJob::default();
        label.wrap.max_width = TEXT_WIDTH;
        label.append(
            choice.label,
            0.0,
            TextFormat {
                font_id: ui_font_id(ui, 13.0),
                color: colors.text,
                ..TextFormat::default()
            },
        );
        label.append(
            "\n",
            0.0,
            TextFormat {
                font_id: ui_font_id(ui, 11.5),
                color: colors.muted,
                ..TextFormat::default()
            },
        );
        label.append(
            &choice.description,
            0.0,
            TextFormat {
                font_id: ui_font_id(ui, 11.5),
                color: colors.muted,
                ..TextFormat::default()
            },
        );
        let response = ui.add(egui::RadioButton::new(choice.selected, label));
        response.widget_info(|| {
            WidgetInfo::selected(
                Role::RadioButton,
                ui.is_enabled(),
                choice.selected,
                &choice.accessibility_label,
            )
        });
        if response.clicked() {
            actions.push(UiAction::SetTheme(choice.preference));
            ui.close();
        }
    }
}

fn help_menu(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
) -> egui::Response {
    let colors = chrome_colors(ui);
    ui.menu_button(
        RichText::new(frame.text(tr!("Help")))
            .size(13.5)
            .color(colors.text),
        |ui| {
            ui.set_min_width(180.0);
            if ui
                .button(frame.text(tr!("Get latest release...")))
                .on_hover_text(frame.text(tr!(
                    "Open the latest official GitHub release. No background check."
                )))
                .clicked()
            {
                actions.push(UiAction::ShowUpdate);
                ui.close();
            }
            ui.separator();
            let shortcuts_btn = ui.add(
                egui::Button::new(frame.text(tr!("Keyboard shortcuts"))).shortcut_text("F1 / ?"),
            );
            shortcuts_btn
                .ctx
                .accesskit_node_builder(shortcuts_btn.id, |node| {
                    node.set_keyboard_shortcut("F1 / ?");
                });
            if shortcuts_btn.clicked() {
                actions.push(UiAction::ShowKeyboardShortcuts);
                ui.close();
            }
            if ui.button(frame.text(tr!("About viewr"))).clicked() {
                actions.push(UiAction::ShowAbout);
                ui.close();
            }
        },
    )
    .response
}

fn render_about(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, frame: &UiFrameOwned) {
    let colors = chrome_colors(ui);
    let mut close_clicked = false;
    let focus_close = claim_initial_modal_focus(ui.ctx());
    let response = chrome_modal("about_viewr")
        .backdrop_color(Color32::from_black_alpha(140))
        .frame(
            Frame::new()
                .fill(colors.panel)
                .stroke(Stroke::new(1.0, colors.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(20)),
        )
        .show(ui.ctx(), |ui| {
            ui.set_max_width(520.0);
            let body_height = (ui.ctx().content_rect().height() - 104.0).clamp(160.0, 640.0);
            ScrollArea::vertical()
                .id_salt("about_body")
                .max_height(body_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.heading(
                            RichText::new(frame.text(tr!("About viewr")))
                                .size(22.0)
                                .color(colors.text),
                        );
                        ui.label(
                            RichText::new(frame.text(tr!("A private, local-first image viewer")))
                                .size(13.0)
                                .color(colors.muted),
                        );
                    });
                    render_about_facts(ui, frame, colors);
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(frame.text(tr!("Shortcuts")))
                            .color(colors.muted)
                            .small()
                            .strong(),
                    );
                    ui.add_space(4.0);
                    render_about_shortcut_groups(ui, colors, frame);
                });
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let close = ui.add(
                    egui::Button::new(frame.text(tr!("Close"))).min_size(Vec2::new(72.0, 36.0)),
                );
                if focus_close {
                    close.request_focus();
                }
                if close.clicked() {
                    close_clicked = true;
                }
            });
        });
    mark_as_modal_dialog(
        &response.response,
        frame.text(tr!(
            "About viewr. Private local-first image viewer. No network access, telemetry, accounts, or background indexing."
        )),
    );
    if close_clicked || response.should_close() {
        actions.push(UiAction::CloseAbout);
    }
}

fn render_keyboard_shortcuts(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, frame: &UiFrameOwned) {
    let colors = chrome_colors(ui);
    let mut close_clicked = false;
    let focus_close = claim_initial_modal_focus(ui.ctx());
    let response = chrome_modal("keyboard_shortcuts")
        .backdrop_color(Color32::from_black_alpha(140))
        .frame(
            Frame::new()
                .fill(colors.panel)
                .stroke(Stroke::new(1.0, colors.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(20)),
        )
        .show(ui.ctx(), |ui| {
            ui.set_max_width(520.0);
            let body_height = (ui.ctx().content_rect().height() - 104.0).clamp(160.0, 640.0);
            ScrollArea::vertical()
                .id_salt("keyboard_shortcuts_body")
                .max_height(body_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.heading(
                            RichText::new(frame.text(tr!("Keyboard shortcuts")))
                                .size(22.0)
                                .color(colors.text),
                        );
                    });
                    ui.add_space(8.0);
                    render_about_shortcut_groups(ui, colors, frame);
                });
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let close = ui.add(
                    egui::Button::new(frame.text(tr!("Close"))).min_size(Vec2::new(72.0, 36.0)),
                );
                if focus_close {
                    close.request_focus();
                }
                if close.clicked() {
                    close_clicked = true;
                }
            });
        });
    mark_as_modal_dialog(&response.response, frame.text(tr!("Keyboard shortcuts")));
    if close_clicked || response.should_close() {
        actions.push(UiAction::CloseKeyboardShortcuts);
    }
}

/// Privacy promises and build facts shown in About.
fn render_about_facts(ui: &mut egui::Ui, frame: &UiFrameOwned, colors: ChromeColors) {
    ui.add_space(8.0);
    Frame::new()
        .fill(colors.raised)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.label(
                RichText::new(frame.text(tr!("No network access")))
                    .color(colors.text)
                    .strong(),
            );
            ui.label(frame.text(tr!(
                "No telemetry, accounts, cloud sync, or background indexing."
            )));
            ui.label(frame.text(tr!(
                "Photos and edits stay local unless you explicitly save a copy."
            )));
        });
    ui.add_space(8.0);
    egui::Grid::new("about_build_details")
        .num_columns(2)
        .spacing(Vec2::new(16.0, 4.0))
        .show(ui, |ui| {
            ui.label(RichText::new(frame.text(tr!("Version"))).color(colors.muted));
            ui.label(env!("CARGO_PKG_VERSION"));
            ui.end_row();
            ui.label(RichText::new(frame.text(tr!("Platform"))).color(colors.muted));
            ui.label(platform_identity(
                frame.language,
                std::env::consts::OS,
                std::env::consts::ARCH,
            ));
            ui.end_row();
            ui.label(RichText::new(frame.text(tr!("License"))).color(colors.muted));
            ui.label(env!("CARGO_PKG_LICENSE"));
            ui.end_row();
        });
}

fn render_about_shortcut_groups(ui: &mut egui::Ui, colors: ChromeColors, frame: &UiFrameOwned) {
    egui::Grid::new("about_shortcuts")
        .num_columns(2)
        .max_col_width(((ui.available_width() - 20.0) * 0.5).max(1.0))
        .spacing(Vec2::new(20.0, 8.0))
        .show(ui, |ui| {
            for (index, group) in crate::shortcuts::ABOUT_SHORTCUT_GROUPS.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(frame.text(group.heading))
                            .size(12.0)
                            .color(colors.text)
                            .strong(),
                    );
                    for item in group.items {
                        let text = if item.keys.is_empty() {
                            frame.text(item.action).to_owned()
                        } else {
                            crate::shortcuts::shortcut_row(
                                frame.language,
                                &crate::shortcuts::format_shortcut_keys(
                                    item.keys,
                                    PRIMARY_MODIFIER,
                                ),
                                item.action,
                            )
                        };
                        ui.add(
                            egui::Label::new(RichText::new(text).size(12.0).color(colors.muted))
                                .wrap(),
                        );
                    }
                });
                if index % 2 == 1 {
                    ui.end_row();
                }
            }
        });
}

const PLATFORM_IDENTITY: &str = "{os} / {arch}";

/// Join the operating system and architecture once.
///
/// The slash and its spaces stay in every language. A brace inside either
/// half stays literal.
fn platform_identity(language: Language, os: &str, arch: &str) -> String {
    const _: () = crate::locale::assert_cataloged(PLATFORM_IDENTITY);
    language
        .fill(PLATFORM_IDENTITY, &[("os", os), ("arch", arch)])
        .into_string()
}

fn current_version_line(language: Language, version: &str) -> String {
    language
        .fill(tr!("Current version: {version}"), &[("version", version)])
        .into_string()
}

fn render_update_body(ui: &mut egui::Ui, frame: &UiFrameOwned, colors: ChromeColors) -> bool {
    ui.heading(
        RichText::new(frame.text(tr!("Update viewr")))
            .size(22.0)
            .color(colors.text),
    );
    ui.label(
        RichText::new(current_version_line(
            frame.language,
            env!("CARGO_PKG_VERSION"),
        ))
        .size(13.0)
        .color(colors.muted),
    );
    ui.add_space(12.0);
    ui.label(
        RichText::new(frame.text(tr!(
            "viewr never checks for or downloads updates by itself."
        )))
        .size(13.0)
        .color(colors.text),
    );
    ui.label(
        RichText::new(frame.text(tr!(
            "Updates are explicit and come from the official GitHub release."
        )))
        .size(13.0)
        .color(colors.muted),
    );
    ui.label(
        RichText::new(frame.text(tr!(
            "Open the latest stable release in your browser, review its version and checksums, then close viewr before installing it."
        )))
        .size(13.0)
        .color(colors.text),
    );
    ui.add_space(10.0);
    let mut handoff = false;
    if ui
        .add(
            egui::Button::new(
                RichText::new(frame.text(tr!("Get latest release")))
                    .strong()
                    .color(colors.accent_ink),
            )
            .fill(colors.accent)
            .min_size(Vec2::new(180.0, 36.0)),
        )
        .on_hover_text(crate::cli::OFFICIAL_LATEST_RELEASE_URL)
        .clicked()
    {
        ui.ctx().open_url(egui::OpenUrl::new_tab(
            crate::cli::OFFICIAL_LATEST_RELEASE_URL,
        ));
        handoff = true;
    }
    ui.label(
        RichText::new(frame.text(tr!(
            "This hands off only the release URL to your default browser. viewr itself does not connect to GitHub or run an updater."
        )))
        .size(12.0)
        .color(colors.muted),
    );
    handoff
}

fn render_update(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, frame: &UiFrameOwned) {
    let colors = chrome_colors(ui);
    let mut close_clicked = false;
    let focus_close = claim_initial_modal_focus(ui.ctx());
    let response = chrome_modal("update_viewr")
        .backdrop_color(Color32::from_black_alpha(140))
        .frame(
            Frame::new()
                .fill(colors.panel)
                .stroke(Stroke::new(1.0, colors.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(20)),
        )
        .show(ui.ctx(), |ui| {
            ui.set_max_width(560.0);
            ui.vertical(|ui| {
                let body_height = (ui.ctx().content_rect().height() - 104.0).clamp(160.0, 640.0);
                let mut handoff = false;
                ScrollArea::vertical()
                    .id_salt("update_body")
                    .max_height(body_height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        handoff = render_update_body(ui, frame, colors);
                    });
                if handoff {
                    close_clicked = true;
                }
                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close = ui.add(
                        egui::Button::new(frame.text(tr!("Close"))).min_size(Vec2::new(72.0, 36.0)),
                    );
                    if focus_close {
                        close.request_focus();
                    }
                    if close.clicked() {
                        close_clicked = true;
                    }
                });
            });
        });
    mark_as_modal_dialog(
        &response.response,
        frame.text(tr!(
            "Update viewr. One explicit action opens the latest official GitHub release. No automatic network check or background updater."
        )),
    );
    if close_clicked || response.should_close() {
        actions.push(UiAction::CloseUpdate);
    }
}

fn render_preferences(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, frame: &UiFrameOwned) {
    let colors = chrome_colors(ui);
    let mut close_clicked = false;
    let focus_close = claim_initial_modal_focus(ui.ctx());
    let response = chrome_modal("preferences")
        .backdrop_color(Color32::from_black_alpha(140))
        .frame(
            Frame::new()
                .fill(colors.panel)
                .stroke(Stroke::new(1.0, colors.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(20)),
        )
        .show(ui.ctx(), |ui| {
            ui.set_max_width(500.0);
            let body_height = (ui.ctx().content_rect().height() - 104.0).clamp(160.0, 620.0);
            ScrollArea::vertical()
                .id_salt("preferences_body")
                .max_height(body_height)
                .auto_shrink([false, true])
                .show(ui, |ui| render_preferences_body(ui, actions, frame, colors));
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let close = ui.add(
                    egui::Button::new(frame.text(tr!("Close"))).min_size(Vec2::new(72.0, 36.0)),
                );
                if focus_close {
                    close.request_focus();
                }
                if close.clicked() {
                    close_clicked = true;
                }
            });
        });
    mark_as_modal_dialog(
        &response.response,
        frame.text(tr!(
            "Preferences. Language, default folder sort, and opt-in default image viewer settings."
        )),
    );
    if close_clicked || response.should_close() {
        actions.push(UiAction::ClosePreferences);
    }
}

fn render_preferences_body(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    colors: ChromeColors,
) {
    ui.heading(
        RichText::new(frame.text(tr!("Preferences")))
            .size(22.0)
            .color(colors.text),
    );
    ui.add_space(10.0);
    render_language_preferences(ui, actions, frame, colors);
    ui.add_space(14.0);
    ui.separator();
    ui.add_space(10.0);
    ui.label(
        RichText::new(frame.text(tr!("Default folder sort")))
            .size(15.0)
            .strong()
            .color(colors.text),
    );
    ui.label(
        RichText::new(frame.text(tr!(
            "Used for future folders, launches, Folder Previews, and full-image collage groups. The file you open stays selected."
        )))
        .size(12.5)
        .color(colors.muted),
    );
    ui.add_space(6.0);
    let sort_enabled = frame.chrome_view_model().can_change_folder_sort();
    ui.add_enabled_ui(sort_enabled, |ui| {
        folder_sort_radios(ui, actions, frame.folder_sort, frame.language, false);
    });
    ui.label(
        RichText::new(frame.text(tr!(
            "Latest First uses file modification time. Name uses natural filename order."
        )))
        .size(12.0)
        .color(colors.muted),
    );
    ui.add_space(14.0);
    ui.separator();
    ui.add_space(10.0);
    ui.label(
        RichText::new(frame.text(tr!("Default image viewer")))
            .size(15.0)
            .strong()
            .color(colors.text),
    );
    ui.label(
        RichText::new(frame.text(tr!(
            "File associations remain opt in and are selected per image type."
        )))
        .size(12.5)
        .color(colors.muted),
    );
    if ui
        .add(
            egui::Button::new(frame.text(tr!("Open Default Image Viewer Guide...")))
                .min_size(Vec2::new(0.0, 36.0)),
        )
        .clicked()
    {
        actions.push(UiAction::ShowFileAssociations);
    }
}

fn render_language_preferences(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    colors: ChromeColors,
) {
    ui.label(
        RichText::new(frame.text(tr!("Language")))
            .size(15.0)
            .strong()
            .color(colors.text),
    );
    ui.label(
        RichText::new(frame.text(tr!(
            "Follow the operating-system language, or choose a language for viewr."
        )))
        .size(12.5)
        .color(colors.muted),
    );
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        for preference in crate::locale::Preference::ALL {
            let label = if matches!(preference, crate::locale::Preference::System) {
                frame.text(tr!("System"))
            } else {
                preference.native_name()
            };
            let selected = frame.language_preference == preference;
            let response = ui.radio(selected, label);
            response.widget_info(|| {
                WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), selected, label)
            });
            if response.clicked() {
                actions.push(UiAction::SetLanguage(preference));
            }
        }
    });
}

fn render_file_associations(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, frame: &UiFrameOwned) {
    let colors = chrome_colors(ui);
    let mut close_clicked = false;
    let focus_close = claim_initial_modal_focus(ui.ctx());
    let response = chrome_modal("file_associations")
        .backdrop_color(Color32::from_black_alpha(140))
        .frame(
            Frame::new()
                .fill(colors.panel)
                .stroke(Stroke::new(1.0, colors.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(20)),
        )
        .show(ui.ctx(), |ui| {
            ui.set_max_width(560.0);
            ui.vertical(|ui| {
                let body_height = (ui.ctx().content_rect().height() - 104.0).clamp(160.0, 640.0);
                ScrollArea::vertical()
                    .id_salt("file_associations_body")
                    .max_height(body_height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.heading(
                            RichText::new(frame.text(tr!("Default image viewer")))
                                .size(22.0)
                                .color(colors.text),
                        );
                        ui.label(
                            RichText::new(
                                frame.text(tr!("viewr never changes file associations during installation or startup.")),
                            )
                            .size(13.0)
                            .color(colors.text),
                        );
                        ui.label(
                            RichText::new(
                                frame.text(tr!("Defaults are selected per file type. Start with PNG and JPEG, then add only the formats you want viewr to open.")),
                            )
                            .size(13.0)
                            .color(colors.muted),
                        );
                        ui.label(
                            RichText::new(
                                frame.text(tr!("This viewr build receives the selected file, but not the file manager's current folder sort. Use View > Folder Sort for Latest First or Name.")),
                            )
                            .size(13.0)
                            .color(colors.muted),
                        );
                        ui.add_space(12.0);
                        render_platform_file_association_steps(ui, colors, frame.language, &mut close_clicked);
                    });
                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close = ui.add(
                        egui::Button::new(frame.text(tr!("Close"))).min_size(Vec2::new(72.0, 36.0)),
                    );
                    if focus_close {
                        close.request_focus();
                    }
                    if close.clicked() {
                        close_clicked = true;
                    }
                });
            });
        });
    mark_as_modal_dialog(
        &response.response,
        frame.text(tr!(
            "Default image viewer. File associations change only after an explicit operating-system choice."
        )),
    );
    if close_clicked || response.should_close() {
        actions.push(UiAction::CloseFileAssociations);
    }
}

fn render_platform_file_association_steps(
    ui: &mut egui::Ui,
    colors: ChromeColors,
    language: Language,
    close_clicked: &mut bool,
) {
    #[cfg(not(target_os = "windows"))]
    let _ = close_clicked;
    #[cfg(target_os = "windows")]
    {
        ui.label(
            RichText::new(language.text(tr!("In Windows Default Apps, search for .png, .jpg, and .jpeg, then choose viewr for each type. If viewr is not listed, use a file's Open with menu, choose another app, browse to viewr.exe, and select Always.")))
            .size(13.0)
            .color(colors.text),
        );
        ui.add_space(10.0);
        if ui
            .add(
                egui::Button::new(
                    RichText::new(language.text(tr!("Open Windows Default Apps")))
                        .strong()
                        .color(colors.accent_ink),
                )
                .fill(colors.accent)
                .min_size(Vec2::new(208.0, 36.0)),
            )
            .clicked()
        {
            ui.ctx()
                .open_url(egui::OpenUrl::same_tab("ms-settings:defaultapps"));
            *close_clicked = true;
        }
    }
    #[cfg(target_os = "linux")]
    {
        const COMMANDS: &str = "xdg-mime default io.github.blisspixel.viewr.desktop image/png\nxdg-mime default io.github.blisspixel.viewr.desktop image/jpeg";
        ui.label(
            RichText::new(language.text(tr!("Use your desktop's file properties or Default Applications screen to choose viewr for PNG and JPEG. The viewr installer registers the desktop entry but does not change a default.")))
            .size(13.0)
            .color(colors.text),
        );
        ui.add_space(8.0);
        ui.label(
            RichText::new(COMMANDS)
                .monospace()
                .size(12.0)
                .color(colors.muted),
        );
        let copied_id = egui::Id::unique(FILE_ASSOC_COPIED_STATE);
        if ui
            .button(language.text(tr!("Copy PNG/JPEG commands")))
            .clicked()
        {
            ui.ctx().copy_text(COMMANDS.to_owned());
            ui.ctx().data_mut(|data| {
                data.insert_temp(copied_id, true);
            });
        }
        if ui
            .ctx()
            .data(|data| data.get_temp::<bool>(copied_id) == Some(true))
        {
            let notice = ui.label(
                RichText::new(language.text(tr!("Commands copied to clipboard.")))
                    .size(12.0)
                    .color(colors.accent),
            );
            mark_as_polite_status(&notice);
        }
    }
    #[cfg(target_os = "macos")]
    {
        ui.label(
            RichText::new(language.text(tr!("For a viewr app bundle, select a PNG in Finder, choose File > Get Info, choose viewr under Open with, then select Change All. Repeat with a JPEG. Portable command-line builds are not app bundles and cannot appear as a Finder default.")))
            .size(13.0)
            .color(colors.text),
        );
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        ui.label(
            RichText::new(language.text(tr!("Use the operating system's default applications settings to choose viewr for PNG and JPEG.")))
            .size(13.0)
            .color(colors.text),
        );
    }
}

fn render_save_overwrite_confirmation(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
) {
    let colors = chrome_colors(ui);
    let mut confirm_clicked = false;
    let mut cancel_clicked = false;
    let focus_cancel = claim_initial_modal_focus(ui.ctx());
    let response = chrome_modal("save_overwrite_confirmation")
        .backdrop_color(Color32::from_black_alpha(140))
        .frame(
            Frame::new()
                .fill(colors.panel)
                .stroke(Stroke::new(1.0, colors.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(20)),
        )
        .show(ui.ctx(), |ui| {
            ui.set_max_width(430.0);
            let body_height = (ui.ctx().content_rect().height() - 104.0).clamp(160.0, 640.0);
            ScrollArea::vertical()
                .id_salt("save_overwrite_body")
                .max_height(body_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.heading(
                        RichText::new(frame.text(tr!("Replace existing file?")))
                            .size(25.0)
                            .color(colors.text),
                    );
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(frame.text(tr!(
                            "The selected Save As destination exists. Replace that exact file with this exported copy?"
                        )))
                        .size(13.5)
                        .color(colors.text),
                    );
                    ui.label(
                        RichText::new(frame.text(tr!(
                            "viewr rechecks this exact file immediately before replacement and stops if that check detects a change."
                        )))
                        .size(12.5)
                        .color(colors.muted),
                    );
                });
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(frame.text(tr!("Replace file")))
                            .min_size(Vec2::new(72.0, 36.0)),
                    )
                    .clicked()
                {
                    confirm_clicked = true;
                }
                let cancel = ui.add(
                    egui::Button::new(frame.text(tr!("Cancel"))).min_size(Vec2::new(72.0, 36.0)),
                );
                if focus_cancel {
                    cancel.request_focus();
                }
                if cancel.clicked() {
                    cancel_clicked = true;
                }
            });
        });
    mark_as_modal_dialog(
        &response.response,
        frame.text(tr!(
            "Replace existing file? The selected Save As destination exists. Confirm replacement or cancel without changing it."
        )),
    );
    if confirm_clicked {
        actions.push(UiAction::ConfirmSaveOverwrite);
    } else if cancel_clicked || response.should_close() {
        actions.push(UiAction::CancelSaveOverwrite);
    }
}

fn render_rating_disclosure(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, frame: &UiFrameOwned) {
    let Some(assignment) = frame.rating.pending_disclosure else {
        return;
    };
    let colors = chrome_colors(ui);
    let (title, confirm) = match assignment {
        crate::ratings::RatingAssignment::Clear => (
            frame.text(tr!("Clear this rating?")).to_owned(),
            frame.text(tr!("Clear rating")),
        ),
        crate::ratings::RatingAssignment::Set(rating) => (
            frame
                .language
                .fill(
                    tr!("Save rating {rating} of 5?"),
                    &[("rating", &rating.get().to_string())],
                )
                .into_string(),
            frame.text(tr!("Save rating")),
        ),
    };
    let mut confirm_clicked = false;
    let mut cancel_clicked = false;
    let focus_cancel = claim_initial_modal_focus(ui.ctx());
    let response = chrome_modal("rating_write_disclosure")
        .backdrop_color(Color32::from_black_alpha(140))
        .frame(
            Frame::new()
                .fill(colors.panel)
                .stroke(Stroke::new(1.0, colors.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(20)),
        )
        .show(ui.ctx(), |ui| {
            ui.set_max_width(430.0);
            let body_height = (ui.ctx().content_rect().height() - 104.0).clamp(160.0, 640.0);
            ScrollArea::vertical()
                .id_salt("rating_disclosure_body")
                .max_height(body_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    render_rating_disclosure_body(ui, frame, colors, &title);
                });
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(egui::Button::new(confirm).min_size(Vec2::new(72.0, 36.0)))
                    .clicked()
                {
                    confirm_clicked = true;
                }
                let cancel = ui.add(
                    egui::Button::new(frame.text(tr!("Cancel"))).min_size(Vec2::new(72.0, 36.0)),
                );
                if focus_cancel {
                    cancel.request_focus();
                }
                if cancel.clicked() {
                    cancel_clicked = true;
                }
            });
        });
    let disclosure = rating_disclosure_accessible_description(
        frame.language,
        &title,
        frame.pending_rating_disclosure_name.as_deref(),
    );
    mark_as_modal_dialog(&response.response, &disclosure);
    if confirm_clicked {
        actions.push(UiAction::ConfirmRatingDisclosure);
    } else if cancel_clicked || response.should_close() {
        actions.push(UiAction::CancelRatingDisclosure);
    }
}

fn render_rating_disclosure_body(
    ui: &mut egui::Ui,
    frame: &UiFrameOwned,
    colors: ChromeColors,
    title: &str,
) {
    ui.heading(RichText::new(title).size(25.0).color(colors.text));
    if let Some(name) = frame
        .pending_rating_disclosure_name
        .as_deref()
        .filter(|name| !name.is_empty())
    {
        ui.add_space(6.0);
        ui.label(
            RichText::new(
                frame
                    .language
                    .fill(tr!("File: {name}"), &[("name", name)])
                    .into_string(),
            )
            .size(13.0)
            .strong()
            .color(colors.text),
        );
    }
    ui.add_space(10.0);
    ui.label(
        RichText::new(frame.text(tr!(
            "Ratings are written into this image file and may be visible to other apps."
        )))
        .size(13.5)
        .color(colors.text),
    );
    ui.label(
        RichText::new(frame.text(tr!(
            "viewr updates embedded metadata in the source JPEG. It does not create a database or sidecar."
        )))
        .size(12.5)
        .color(colors.muted),
    );
}

fn format_print_pair(
    language: Language,
    unit: crate::print_layout::MeasurementUnit,
    width_pt: f64,
    height_pt: f64,
) -> String {
    let w = language.format_decimal(unit.from_points(width_pt), 2);
    let h = language.format_decimal(unit.from_points(height_pt), 2);
    let unit_label = language.text(unit.suffix());
    format!("{w} x {h} {unit_label}")
}

fn render_print_modal(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    print: &PrintUiState,
) {
    let colors = chrome_colors(ui);
    let mut close_clicked = false;
    let focus_cancel = claim_initial_modal_focus(ui.ctx());
    let response = chrome_modal("print_preview")
        .backdrop_color(Color32::from_black_alpha(140))
        .frame(
            Frame::new()
                .fill(colors.panel)
                .stroke(Stroke::new(1.0, colors.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(16)),
        )
        .show(ui.ctx(), |ui| {
            let max_w = (ui.ctx().content_rect().width() - 32.0).clamp(320.0, 580.0);
            ui.set_max_width(max_w);
            let body_height = (ui.ctx().content_rect().height() - 104.0).clamp(160.0, 580.0);
            ScrollArea::vertical()
                .id_salt("print_preview_body")
                .max_height(body_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.heading(
                        RichText::new(frame.text(tr!("Print preview")))
                            .size(20.0)
                            .color(colors.text),
                    );
                    ui.label(
                        RichText::new(frame.text(tr!(
                            "Preview physical photo size and margins before sending a print job or saving a PDF."
                        )))
                        .size(12.0)
                        .color(colors.muted),
                    );
                    ui.add_space(8.0);
                    render_print_preview_canvas(ui, print, colors);
                    ui.add_space(8.0);
                    render_print_status_banners(ui, actions, frame, print, colors);
                    render_print_controls(ui, actions, frame, print, colors);
                    ui.add_space(6.0);
                    render_print_geometry_readouts(ui, frame, print, colors);
                });
            ui.add_space(10.0);
            render_print_footer(
                ui,
                actions,
                frame,
                print,
                colors,
                focus_cancel,
                &mut close_clicked,
            );
        });
    mark_as_modal_dialog(
        &response.response,
        frame.text(tr!(
            "Print preview. Choose paper size, orientation, fit or exact physical dimensions, and verify margins before printing or exporting PDF."
        )),
    );
    if close_clicked || response.should_close() {
        actions.push(UiAction::ClosePrint);
    }
}

fn render_resize_modal(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    resize: &ResizeUiState,
) {
    let colors = chrome_colors(ui);
    let mut close_clicked = false;
    let focus_cancel = claim_initial_modal_focus(ui.ctx());
    let response = chrome_modal("resize_image")
        .backdrop_color(Color32::from_black_alpha(140))
        .frame(
            Frame::new()
                .fill(colors.panel)
                .stroke(Stroke::new(1.0, colors.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(16)),
        )
        .show(ui.ctx(), |ui| {
            let max_w = (ui.ctx().content_rect().width() - 32.0).clamp(300.0, 440.0);
            ui.set_max_width(max_w);
            let body_height = (ui.ctx().content_rect().height() - 104.0).clamp(140.0, 440.0);
            ScrollArea::vertical()
                .id_salt("resize_image_body")
                .max_height(body_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    render_resize_body(ui, actions, frame, resize, colors);
                });
            ui.add_space(10.0);
            render_resize_footer(
                ui,
                actions,
                frame,
                resize,
                colors,
                focus_cancel,
                &mut close_clicked,
            );
        });
    mark_as_modal_dialog(
        &response.response,
        frame.text(tr!("Resize the displayed photo in memory.")),
    );
    if close_clicked || response.should_close() {
        actions.push(UiAction::CloseResize);
    }
}

fn render_resize_body(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    resize: &ResizeUiState,
    colors: ChromeColors,
) {
    ui.heading(
        RichText::new(frame.text(tr!("Resize Image")))
            .size(20.0)
            .color(colors.text),
    );
    let orig = frame
        .language
        .fill(
            tr!("Original size: {width} x {height} px"),
            &[
                ("width", &resize.source_size.0.to_string()),
                ("height", &resize.source_size.1.to_string()),
            ],
        )
        .into_string();
    ui.label(RichText::new(orig).size(12.0).color(colors.muted));
    ui.add_space(8.0);
    render_resize_dimensions_inputs(ui, actions, frame, resize, colors);
    render_resize_presets_and_filter(ui, actions, frame, resize, colors);
    if let Some(error) = resize.validation_error.as_deref() {
        ui.add_space(4.0);
        render_print_notice_box(ui, colors, error, None);
    }
    ui.add_space(4.0);
    ui.label(
        RichText::new(frame.text(tr!(
            "Resizing stays in memory. Use Save As to keep the resized copy."
        )))
        .size(11.5)
        .color(colors.muted),
    );
}

fn render_resize_dimensions_inputs(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    resize: &ResizeUiState,
    colors: ChromeColors,
) {
    let mut width_text = resize.width_text.clone();
    let mut height_text = resize.height_text.clone();
    let mut lock_aspect = resize.lock_aspect;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(frame.text(tr!("Width"))).color(colors.muted));
        if ui
            .add(
                egui::TextEdit::singleline(&mut width_text)
                    .id_salt("resize_width_input")
                    .desired_width(68.0),
            )
            .changed()
        {
            actions.push(UiAction::ResizeSetWidthText(width_text));
        }
        ui.label(RichText::new(frame.text(tr!("Height"))).color(colors.muted));
        if ui
            .add(
                egui::TextEdit::singleline(&mut height_text)
                    .id_salt("resize_height_input")
                    .desired_width(68.0),
            )
            .changed()
        {
            actions.push(UiAction::ResizeSetHeightText(height_text));
        }
    });
    if ui
        .checkbox(&mut lock_aspect, frame.text(tr!("Lock aspect ratio")))
        .changed()
    {
        actions.push(UiAction::ResizeSetLockAspect(lock_aspect));
    }
}

fn render_resize_presets_and_filter(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    resize: &ResizeUiState,
    colors: ChromeColors,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(frame.text(tr!("Scale"))).color(colors.muted));
        for pct in [25_u32, 50, 75, 200] {
            if ui.button(format!("{pct}%")).clicked() {
                actions.push(UiAction::ResizeApplyPercent(pct));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(frame.text(tr!("Resampling filter"))).color(colors.muted));
        for filter in crate::edit::ResizeFilter::ALL {
            if ui
                .radio(resize.filter == filter, frame.text(filter.label()))
                .clicked()
            {
                actions.push(UiAction::ResizeSetFilter(filter));
            }
        }
    });
}

fn render_resize_footer(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    resize: &ResizeUiState,
    colors: ChromeColors,
    focus_cancel: bool,
    close_clicked: &mut bool,
) {
    ui.horizontal_wrapped(|ui| {
        let can_apply = resize.validation_error.is_none() && !resize.busy;
        let apply_label = if resize.busy {
            frame.text(tr!("Resizing..."))
        } else {
            frame.text(tr!("Apply Resize"))
        };
        let apply = ui.add_enabled(
            can_apply,
            egui::Button::new(RichText::new(apply_label).color(colors.accent_ink))
                .fill(colors.accent),
        );
        if apply.clicked() {
            actions.push(UiAction::ApplyResize);
        }
        let cancel = ui.button(frame.text(tr!("Cancel")));
        if focus_cancel {
            cancel.request_focus();
        }
        if cancel.clicked() {
            *close_clicked = true;
        }
    });
}

fn render_print_footer(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    print: &PrintUiState,
    colors: ChromeColors,
    focus_cancel: bool,
    close_clicked: &mut bool,
) {
    let valid_plan = print.plan.is_ok() && !print.numeric_input_invalid && !print.busy;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let print_btn = ui.add_enabled(
            valid_plan,
            egui::Button::new(
                RichText::new(frame.text(tr!("Print")))
                    .strong()
                    .color(colors.accent_ink),
            )
            .fill(colors.accent)
            .min_size(Vec2::new(72.0, 34.0)),
        );
        if print_btn.clicked() {
            actions.push(UiAction::PrintSubmit);
        }
        let pdf_label = if print.busy {
            frame.text(tr!("Exporting PDF..."))
        } else {
            frame.text(tr!("Export PDF..."))
        };
        if ui
            .add_enabled(
                valid_plan,
                egui::Button::new(pdf_label).min_size(Vec2::new(96.0, 34.0)),
            )
            .clicked()
        {
            actions.push(UiAction::PrintExportPdf);
        }
        let cancel =
            ui.add(egui::Button::new(frame.text(tr!("Cancel"))).min_size(Vec2::new(72.0, 34.0)));
        if focus_cancel {
            cancel.request_focus();
        }
        if cancel.clicked() {
            *close_clicked = true;
        }
    });
}

fn render_print_preview_canvas(ui: &mut egui::Ui, print: &PrintUiState, colors: ChromeColors) {
    let preview_width = ui.available_width().max(200.0);
    let preview_height = 176.0_f32;
    let (outer_rect, _) =
        ui.allocate_exact_size(Vec2::new(preview_width, preview_height), Sense::hover());
    let painter = ui.painter_at(outer_rect);
    painter.rect_filled(outer_rect, CornerRadius::same(6), colors.raised);
    painter.rect_stroke(
        outer_rect,
        CornerRadius::same(6),
        Stroke::new(1.0, colors.border),
        egui::StrokeKind::Inside,
    );

    let (page_pt, printable_pt) = match &print.plan {
        Ok(plan) => (plan.page_size_pt, plan.printable_rect_pt),
        Err(_) => (
            print.stock.page_size(print.orientation),
            print.stock.default_printable_rect(print.orientation),
        ),
    };
    let pad = 12.0_f32;
    let inner_w = (outer_rect.width() - 2.0 * pad).max(40.0);
    let inner_h = (outer_rect.height() - 2.0 * pad).max(40.0);
    let scale = (inner_w / (page_pt.width_pt as f32).max(1.0))
        .min(inner_h / (page_pt.height_pt as f32).max(1.0));
    let sheet_size = Vec2::new(
        (page_pt.width_pt as f32) * scale,
        (page_pt.height_pt as f32) * scale,
    );
    let sheet_rect = Rect::from_center_size(outer_rect.center(), sheet_size);
    painter.rect_filled(sheet_rect, CornerRadius::ZERO, Color32::WHITE);
    painter.rect_stroke(
        sheet_rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, Color32::from_gray(110)),
        egui::StrokeKind::Outside,
    );

    let printable_screen = Rect::from_min_size(
        Pos2::new(
            sheet_rect.min.x + (printable_pt.left_pt as f32) * scale,
            sheet_rect.min.y + (printable_pt.top_pt as f32) * scale,
        ),
        Vec2::new(
            (printable_pt.width_pt as f32) * scale,
            (printable_pt.height_pt as f32) * scale,
        ),
    );
    painter.rect_stroke(
        printable_screen,
        CornerRadius::ZERO,
        Stroke::new(1.0, with_alpha(colors.accent, 180)),
        egui::StrokeKind::Inside,
    );

    let Ok(plan) = &print.plan else {
        return;
    };
    render_print_preview_tiles(&painter, print, plan, sheet_rect, scale, colors);
}

fn render_print_preview_tiles(
    painter: &egui::Painter,
    print: &PrintUiState,
    plan: &crate::print_layout::ResolvedPrintPlan,
    sheet_rect: Rect,
    scale: f32,
    colors: ChromeColors,
) {
    for tile in &plan.tiles {
        let tile_rect = Rect::from_min_size(
            Pos2::new(
                sheet_rect.min.x + (tile.dest_pt.x_pt as f32) * scale,
                sheet_rect.min.y + (tile.dest_pt.y_pt as f32) * scale,
            ),
            Vec2::new(
                (tile.dest_pt.width_pt as f32) * scale,
                (tile.dest_pt.height_pt as f32) * scale,
            ),
        );
        if let Some(slot) = print.slots.get(tile.slot_index) {
            if let Some(texture) = slot.texture.as_ref()
                && slot.source_size.0 > 0
                && slot.source_size.1 > 0
            {
                let sw = slot.source_size.0 as f32;
                let sh = slot.source_size.1 as f32;
                let uv = Rect::from_min_max(
                    Pos2::new(
                        tile.source_crop.x as f32 / sw,
                        tile.source_crop.y as f32 / sh,
                    ),
                    Pos2::new(
                        (tile.source_crop.x + tile.source_crop.width) as f32 / sw,
                        (tile.source_crop.y + tile.source_crop.height) as f32 / sh,
                    ),
                );
                painter.image(texture.id(), tile_rect, uv, Color32::WHITE);
            } else {
                painter.rect_filled(tile_rect, CornerRadius::ZERO, with_alpha(colors.accent, 90));
            }
            if print.multi_photo && tile.slot_index == print.selected_slot {
                painter.rect_stroke(
                    tile_rect,
                    CornerRadius::ZERO,
                    Stroke::new(2.0, colors.accent),
                    egui::StrokeKind::Outside,
                );
            }
        }
    }
    if plan.trim_marks_outcome == crate::print_layout::TrimMarksOutcome::Fit {
        for line in &plan.trim_mark_lines {
            let p0 = Pos2::new(
                sheet_rect.min.x + (line.x0_pt as f32) * scale,
                sheet_rect.min.y + (line.y0_pt as f32) * scale,
            );
            let p1 = Pos2::new(
                sheet_rect.min.x + (line.x1_pt as f32) * scale,
                sheet_rect.min.y + (line.y1_pt as f32) * scale,
            );
            painter.line_segment([p0, p1], Stroke::new(1.0, Color32::BLACK));
        }
    }
}

fn render_print_status_banners(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    print: &PrintUiState,
    colors: ChromeColors,
) {
    let language = frame.language;
    if print.numeric_input_invalid {
        render_print_notice_box(
            ui,
            colors,
            language.text(tr!("Dimensions must be positive numbers.")),
            None,
        );
    }
    if let Err(crate::print_layout::PrintValidationError::ExceedsPrintableArea {
        needed_width_pt,
        needed_height_pt,
        available_width_pt,
        available_height_pt,
    }) = print.plan
    {
        let needed = format_print_pair(language, print.unit, needed_width_pt, needed_height_pt);
        let available = format_print_pair(
            language,
            print.unit,
            available_width_pt,
            available_height_pt,
        );
        let msg = language
            .fill(
                tr!(
                    "Chosen dimensions ({needed}) exceed the printable area ({available}). Choose smaller dimensions or a larger paper size; viewr will not shrink or stretch exact prints."
                ),
                &[("needed", &needed), ("available", &available)],
            )
            .into_string();
        render_print_notice_box(ui, colors, &msg, None);
    } else if let Ok(plan) = &print.plan {
        if let Some(alt) = plan.no_shrink_alternative {
            let msg = match alt {
                crate::print_layout::NoShrinkAlternative::TwoRowL => language.text(tr!(
                    "Arranged in a no-shrink two-row L layout so every photo keeps its exact physical size."
                )),
                crate::print_layout::NoShrinkAlternative::SingleColumn
                | crate::print_layout::NoShrinkAlternative::Grid { .. } => language.text(tr!(
                    "Arranged in a no-shrink multi-photo layout so every photo keeps its exact physical size."
                )),
            };
            render_print_notice_box(ui, colors, msg, None);
        }
        if plan.trim_marks_outcome == crate::print_layout::TrimMarksOutcome::CannotFitOfferOmit {
            let msg = language.text(tr!(
                "Images fit at exact size, but trim marks extend past the printable area. Omit trim marks to keep the exact photo sizes."
            ));
            let omit_label = language.text(tr!("Omit trim marks"));
            render_print_notice_box(
                ui,
                colors,
                msg,
                Some((omit_label, UiAction::PrintOmitTrimMarks, actions)),
            );
        }
        if plan.resolution_quality() == crate::print_layout::PrintResolutionQuality::Low {
            render_print_notice_box(
                ui,
                colors,
                language.text(tr!(
                    "Low source resolution for this print size (under 150 PPI); details may appear soft."
                )),
                None,
            );
        }
    }
    if let Some(notice) = &print.notice {
        let text = format_print_notice(language, print.unit, notice);
        render_print_notice_box(ui, colors, &text, None);
    } else if !cfg!(target_os = "windows") {
        render_print_notice_box(
            ui,
            colors,
            language.text(tr!(
                "Native system printing is not yet qualified on this platform. Use Export PDF... to create an exact-point PDF locally."
            )),
            None,
        );
    }
}

fn format_print_notice(
    language: Language,
    unit: crate::print_layout::MeasurementUnit,
    notice: &PrintNotice,
) -> String {
    match notice {
        PrintNotice::Applied => language
            .text(tr!(
                "Printer settings applied to the preview. No print job was sent."
            ))
            .to_owned(),
        PrintNotice::NeedsReconfirmation {
            width_pt,
            height_pt,
        } => {
            let w = language.format_decimal(unit.from_points(*width_pt), 2);
            let h = language.format_decimal(unit.from_points(*height_pt), 2);
            let unit_label = language.text(unit.suffix());
            language
                .fill(
                    tr!(
                        "Printer settings changed ({width} x {height} {unit}). Review the updated preview, then select Print to confirm."
                    ),
                    &[("width", &w), ("height", &h), ("unit", unit_label)],
                )
                .into_string()
        }
        PrintNotice::BlockedMarginsClip {
            needed_w_pt,
            needed_h_pt,
            available_w_pt,
            available_h_pt,
        } => {
            let needed = format_print_pair(language, unit, *needed_w_pt, *needed_h_pt);
            let available = format_print_pair(language, unit, *available_w_pt, *available_h_pt);
            language
                .fill(
                    tr!(
                        "Printer margins clip the exact print layout ({needed} needed, {available} printable). Adjust the size or paper before printing."
                    ),
                    &[("needed", &needed), ("available", &available)],
                )
                .into_string()
        }
        PrintNotice::BlockedIncompatibleScaling(scaling) => {
            let detail = match scaling {
                crate::print_layout::DriverScalingStatus::ScaledPercent(percent) => language
                    .fill(
                        tr!("driver scaling at {percent}%"),
                        &[("percent", &percent.to_string())],
                    )
                    .into_string(),
                crate::print_layout::DriverScalingStatus::BorderlessAutoExpand => {
                    language.text(tr!("borderless auto-expansion")).to_owned()
                }
                crate::print_layout::DriverScalingStatus::Unknown
                | crate::print_layout::DriverScalingStatus::Exact100Percent => {
                    language.text(tr!("unknown driver scaling")).to_owned()
                }
            };
            language
                .fill(
                    tr!(
                        "Exact physical size is unverified because the printer driver reported {detail}. Export an exact-point PDF or choose 100% unscaled output."
                    ),
                    &[("detail", &detail)],
                )
                .into_string()
        }
        PrintNotice::PlatformNativeUnavailable => language
            .text(tr!(
                "Native system printing is not yet qualified on this platform. Use Export PDF... to create an exact-point PDF locally."
            ))
            .to_owned(),
        PrintNotice::Error(error) => language
            .fill(tr!("Print failed: {error}"), &[("error", error)])
            .into_string(),
    }
}

fn render_print_notice_box(
    ui: &mut egui::Ui,
    colors: ChromeColors,
    text: &str,
    action: Option<(&str, UiAction, &mut Vec<UiAction>)>,
) {
    Frame::new()
        .fill(colors.raised)
        .stroke(Stroke::new(1.0, colors.border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).size(12.0).color(colors.text)).wrap());
            if let Some((label, pending_action, actions)) = action
                && ui.button(label).clicked()
            {
                actions.push(pending_action);
            }
        });
    ui.add_space(4.0);
}

fn render_print_controls(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    print: &PrintUiState,
    colors: ChromeColors,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(frame.text(tr!("Layout"))).color(colors.muted));
        if ui
            .radio(!print.multi_photo, frame.text(tr!("Single photo")))
            .clicked()
        {
            actions.push(UiAction::PrintSetMultiPhoto(false));
        }
        if ui
            .radio(
                print.multi_photo,
                frame.text(tr!("Multiple photos per sheet")),
            )
            .clicked()
        {
            actions.push(UiAction::PrintSetMultiPhoto(true));
        }
    });
    render_print_paper_controls(ui, actions, frame, print, colors);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(frame.text(tr!("Orientation"))).color(colors.muted));
        if ui
            .radio(
                print.orientation == crate::print_layout::PageOrientation::Portrait,
                frame.text(tr!("Portrait")),
            )
            .clicked()
        {
            actions.push(UiAction::PrintSetOrientation(
                crate::print_layout::PageOrientation::Portrait,
            ));
        }
        if ui
            .radio(
                print.orientation == crate::print_layout::PageOrientation::Landscape,
                frame.text(tr!("Landscape")),
            )
            .clicked()
        {
            actions.push(UiAction::PrintSetOrientation(
                crate::print_layout::PageOrientation::Landscape,
            ));
        }
        ui.separator();
        ui.label(RichText::new(frame.text(tr!("Units"))).color(colors.muted));
        if ui
            .radio(
                print.unit == crate::print_layout::MeasurementUnit::Inches,
                frame.text(tr!("Inches")),
            )
            .clicked()
        {
            actions.push(UiAction::PrintSetUnit(
                crate::print_layout::MeasurementUnit::Inches,
            ));
        }
        if ui
            .radio(
                print.unit == crate::print_layout::MeasurementUnit::Millimeters,
                frame.text(tr!("Millimeters")),
            )
            .clicked()
        {
            actions.push(UiAction::PrintSetUnit(
                crate::print_layout::MeasurementUnit::Millimeters,
            ));
        }
    });
    render_print_sizing_controls(ui, actions, frame, print, colors);
    if print.multi_photo {
        render_print_multi_controls(ui, actions, frame, print, colors);
    }
    render_print_soft_proof_controls(ui, actions, frame, print, colors);
}

fn render_print_soft_proof_controls(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    print: &PrintUiState,
    colors: ChromeColors,
) {
    let active = print.soft_proof_label.is_some();
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(frame.text(tr!("Soft proof"))).color(colors.muted));
        if ui.radio(!active, frame.text(tr!("Off"))).clicked() {
            actions.push(UiAction::PrintSoftProofOff);
        }
        if ui
            .radio(
                print.soft_proof_grayscale,
                frame.text(tr!("Grayscale (2.2)")),
            )
            .clicked()
        {
            actions.push(UiAction::PrintSoftProofGrayscale);
        }
        if ui.button(frame.text(tr!("ICC Profile..."))).clicked() {
            actions.push(UiAction::PrintSoftProofLoadIcc);
        }
        if let Some(label) = print.soft_proof_label.as_deref()
            && !print.soft_proof_grayscale
        {
            ui.label(RichText::new(label).size(11.5).color(colors.text));
        }
    });
    if active {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(frame.text(tr!("Intent"))).color(colors.muted));
            for intent in crate::color::SoftProofIntent::ALL {
                if ui
                    .radio(
                        print.soft_proof_intent == intent,
                        frame.text(intent.label()),
                    )
                    .clicked()
                {
                    actions.push(UiAction::PrintSoftProofSetIntent(intent));
                }
            }
            let mut gamut = print.soft_proof_gamut_warning;
            if ui
                .checkbox(&mut gamut, frame.text(tr!("Gamut warning")))
                .changed()
            {
                actions.push(UiAction::PrintSoftProofSetGamutWarning(gamut));
            }
            if let Some(percent) = print.soft_proof_out_of_gamut_percent {
                let formatted = frame.language.format_decimal(f64::from(percent), 1);
                let text = frame
                    .language
                    .fill(tr!("Out of gamut: {percent}%"), &[("percent", &formatted)])
                    .into_string();
                ui.label(RichText::new(text).size(11.5).color(colors.muted));
            }
        });
        ui.label(
            RichText::new(frame.text(tr!(
                "Soft proof affects Print preview only; printed and PDF output stay sRGB."
            )))
            .size(11.0)
            .color(colors.muted),
        );
    }
}

fn render_print_paper_controls(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    print: &PrintUiState,
    colors: ChromeColors,
) {
    let is_custom = matches!(print.stock, crate::print_layout::PaperStock::Custom { .. });
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(frame.text(tr!("Paper size"))).color(colors.muted));
        for preset in crate::print_layout::PaperStock::PRESETS {
            if ui
                .selectable_label(print.stock == preset, frame.text(preset.catalog_label()))
                .clicked()
            {
                actions.push(UiAction::PrintSetStock(preset));
            }
        }
        if ui
            .selectable_label(is_custom, frame.text(tr!("Custom paper")))
            .clicked()
        {
            let (def_w, def_h) = print.stock.portrait_points();
            let custom_width_pt =
                crate::print_layout::parse_print_dimension(&print.custom_width_text)
                    .map_or(def_w, |v| print.unit.to_points(v));
            let custom_height_pt =
                crate::print_layout::parse_print_dimension(&print.custom_height_text)
                    .map_or(def_h, |v| print.unit.to_points(v));
            actions.push(UiAction::PrintSetStock(
                crate::print_layout::PaperStock::Custom {
                    width_pt: custom_width_pt,
                    height_pt: custom_height_pt,
                },
            ));
        }
    });
    if is_custom {
        let mut custom_width_text = print.custom_width_text.clone();
        let mut custom_height_text = print.custom_height_text.clone();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(frame.text(tr!("Width"))).color(colors.muted));
            let w_edit = ui.add(
                egui::TextEdit::singleline(&mut custom_width_text)
                    .id_salt("print_custom_paper_width_input")
                    .desired_width(56.0),
            );
            ui.label(frame.text(print.unit.suffix()));
            ui.label(RichText::new(frame.text(tr!("Height"))).color(colors.muted));
            let h_edit = ui.add(
                egui::TextEdit::singleline(&mut custom_height_text)
                    .id_salt("print_custom_paper_height_input")
                    .desired_width(56.0),
            );
            ui.label(frame.text(print.unit.suffix()));
            if w_edit.changed() || h_edit.changed() {
                actions.push(UiAction::PrintSetCustomPaperText(
                    custom_width_text,
                    custom_height_text,
                ));
            }
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PrintCropAxis {
    Horizontal,
    Vertical,
}

impl PrintUiState {
    // An aspect-filling crop has room to pan on at most one axis. A sheet
    // selection may persist after returning to the single-photo preview.
    fn crop_control(&self) -> Option<(usize, PrintCropAxis)> {
        let index = if self.multi_photo {
            self.selected_slot
        } else {
            0
        };
        let source = self.slots.get(index)?.source_size;
        let crop = self
            .plan
            .as_ref()
            .ok()?
            .tiles
            .iter()
            .find(|tile| tile.slot_index == index)?
            .source_crop;
        if crop.width < source.0 {
            Some((index, PrintCropAxis::Horizontal))
        } else if crop.height < source.1 {
            Some((index, PrintCropAxis::Vertical))
        } else {
            None
        }
    }
}

fn render_print_sizing_controls(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    print: &PrintUiState,
    colors: ChromeColors,
) {
    if !print.multi_photo {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(frame.text(tr!("Sizing"))).color(colors.muted));
            if ui
                .radio(
                    print.sizing == PrintSizingChoice::Fit,
                    frame.text(tr!("Fit")),
                )
                .clicked()
            {
                actions.push(UiAction::PrintSetSizing(PrintSizingChoice::Fit));
            }
            if ui
                .radio(
                    print.sizing == PrintSizingChoice::FillCrop,
                    frame.text(tr!("Fill / crop")),
                )
                .clicked()
            {
                actions.push(UiAction::PrintSetSizing(PrintSizingChoice::FillCrop));
            }
            if ui
                .radio(
                    print.sizing == PrintSizingChoice::ExactSize,
                    frame.text(tr!("Exact size")),
                )
                .clicked()
            {
                actions.push(UiAction::PrintSetSizing(PrintSizingChoice::ExactSize));
            }
        });
    }
    if print.multi_photo || print.sizing == PrintSizingChoice::ExactSize {
        let mut width_text = print.width_text.clone();
        let mut height_text = print.height_text.clone();
        let mut lock_aspect = print.lock_aspect && !print.multi_photo;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(frame.text(tr!("Width"))).color(colors.muted));
            let w_edit = ui.add(
                egui::TextEdit::singleline(&mut width_text)
                    .id_salt("print_width_input")
                    .desired_width(56.0),
            );
            ui.label(frame.text(print.unit.suffix()));
            if !lock_aspect {
                ui.label(RichText::new(frame.text(tr!("Height"))).color(colors.muted));
                let h_edit = ui.add(
                    egui::TextEdit::singleline(&mut height_text)
                        .id_salt("print_height_input")
                        .desired_width(56.0),
                );
                ui.label(frame.text(print.unit.suffix()));
                if h_edit.changed() {
                    actions.push(UiAction::PrintSetExactDimensionsText(
                        width_text.clone(),
                        height_text.clone(),
                    ));
                }
            }
            if w_edit.changed() {
                actions.push(UiAction::PrintSetExactDimensionsText(
                    width_text,
                    height_text,
                ));
            }
            if !print.multi_photo
                && ui
                    .checkbox(&mut lock_aspect, frame.text(tr!("Lock aspect ratio")))
                    .changed()
            {
                actions.push(UiAction::PrintSetLockAspect(lock_aspect));
            }
        });
    }
    if let Some((index, axis)) = print.crop_control() {
        let slot = &print.slots[index];
        let mut ox = slot.offset_x;
        let mut oy = slot.offset_y;
        ui.horizontal_wrapped(|ui| {
            let (label, offset) = match axis {
                PrintCropAxis::Horizontal => (tr!("Crop offset X"), &mut ox),
                PrintCropAxis::Vertical => (tr!("Crop offset Y"), &mut oy),
            };
            let label = ui.label(RichText::new(frame.text(label)).color(colors.muted));
            let response = ui
                .add(egui::Slider::new(offset, -1.0..=1.0).show_value(false))
                .labelled_by(label.id);
            if response.changed() {
                actions.push(UiAction::PrintSetSlotOffset(index, ox, oy));
            }
        });
    }
}

fn render_print_multi_controls(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    print: &PrintUiState,
    colors: ChromeColors,
) {
    let mut gap_text = print.gap_text.clone();
    let mut trim_marks = print.trim_marks;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(frame.text(tr!("Gap"))).color(colors.muted));
        if ui
            .add(
                egui::TextEdit::singleline(&mut gap_text)
                    .id_salt("print_gap_input")
                    .desired_width(48.0),
            )
            .changed()
        {
            actions.push(UiAction::PrintSetGapText(gap_text));
        }
        ui.label(frame.text(print.unit.suffix()));
        if ui
            .checkbox(&mut trim_marks, frame.text(tr!("Trim marks")))
            .changed()
        {
            actions.push(UiAction::PrintSetTrimMarks(trim_marks));
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(frame.text(tr!("Photos on sheet"))).color(colors.muted));
        if ui
            .add_enabled(
                print.slots.len() < crate::print_layout::MAX_MULTI_PHOTO_TILES,
                egui::Button::new(frame.text(tr!("Add current photo"))),
            )
            .clicked()
        {
            actions.push(UiAction::PrintAddCurrentSlot);
        }
        if ui
            .add_enabled(
                print.can_add_folder_photo
                    && print.slots.len() < crate::print_layout::MAX_MULTI_PHOTO_TILES,
                egui::Button::new(frame.text(tr!("Add folder photo"))),
            )
            .clicked()
        {
            actions.push(UiAction::PrintAddNextFolderSlot);
        }
        if ui
            .add_enabled(
                print.slots.len() > 1,
                egui::Button::new(frame.text(tr!("Remove slot"))),
            )
            .clicked()
        {
            actions.push(UiAction::PrintRemoveSlot(print.selected_slot));
        }
    });
    ui.horizontal_wrapped(|ui| {
        for (index, slot) in print.slots.iter().enumerate() {
            let label = frame
                .language
                .fill(
                    tr!("Slot {slot}: {name}"),
                    &[("slot", &(index + 1).to_string()), ("name", &slot.name)],
                )
                .into_string();
            if ui
                .selectable_label(index == print.selected_slot, label)
                .clicked()
            {
                actions.push(UiAction::PrintSelectSlot(index));
            }
        }
    });
}

fn render_print_geometry_readouts(
    ui: &mut egui::Ui,
    frame: &UiFrameOwned,
    print: &PrintUiState,
    colors: ChromeColors,
) {
    let language = frame.language;
    let unit = print.unit;
    let unit_label = language.text(unit.suffix());
    let (page, printable, first_tile, min_ppi) = match &print.plan {
        Ok(plan) => (
            plan.page_size_pt,
            plan.printable_rect_pt,
            plan.tiles.first().copied(),
            Some(plan.min_effective_ppi),
        ),
        Err(_) => (
            print.stock.page_size(print.orientation),
            print.stock.default_printable_rect(print.orientation),
            None,
            None,
        ),
    };
    let page_line = language
        .fill(
            tr!("Page: {width} x {height} {unit} ({pts_w} x {pts_h} pt)"),
            &[
                (
                    "width",
                    &language.format_decimal(unit.from_points(page.width_pt), 2),
                ),
                (
                    "height",
                    &language.format_decimal(unit.from_points(page.height_pt), 2),
                ),
                ("unit", unit_label),
                ("pts_w", &language.format_decimal(page.width_pt, 1)),
                ("pts_h", &language.format_decimal(page.height_pt, 1)),
            ],
        )
        .into_string();
    let printable_line = language
        .fill(
            tr!("Printable area: {width} x {height} {unit}"),
            &[
                (
                    "width",
                    &language.format_decimal(unit.from_points(printable.width_pt), 2),
                ),
                (
                    "height",
                    &language.format_decimal(unit.from_points(printable.height_pt), 2),
                ),
                ("unit", unit_label),
            ],
        )
        .into_string();
    let margins_line = language
        .fill(
            tr!("Margins: L {left}, T {top}, R {right}, B {bottom} {unit}"),
            &[
                (
                    "left",
                    &language.format_decimal(unit.from_points(printable.left_pt), 2),
                ),
                (
                    "top",
                    &language.format_decimal(unit.from_points(printable.top_pt), 2),
                ),
                (
                    "right",
                    &language.format_decimal(unit.from_points(printable.right_margin_pt(page)), 2),
                ),
                (
                    "bottom",
                    &language.format_decimal(unit.from_points(printable.bottom_margin_pt(page)), 2),
                ),
                ("unit", unit_label),
            ],
        )
        .into_string();
    ui.label(RichText::new(page_line).size(11.5).color(colors.muted));
    ui.label(RichText::new(printable_line).size(11.5).color(colors.muted));
    ui.label(RichText::new(margins_line).size(11.5).color(colors.muted));
    if let Some(tile) = first_tile {
        render_print_tile_readout(ui, language, unit, tile, min_ppi, colors);
    }
}

fn render_print_tile_readout(
    ui: &mut egui::Ui,
    language: Language,
    unit: crate::print_layout::MeasurementUnit,
    tile: crate::print_layout::PrintTilePlacement,
    min_ppi: Option<f64>,
    colors: ChromeColors,
) {
    let unit_label = language.text(unit.suffix());
    let photo_line = language
        .fill(
            tr!("Printed photo: {width} x {height} {unit} ({pts_w} x {pts_h} pt)"),
            &[
                (
                    "width",
                    &language.format_decimal(unit.from_points(tile.dest_pt.width_pt), 2),
                ),
                (
                    "height",
                    &language.format_decimal(unit.from_points(tile.dest_pt.height_pt), 2),
                ),
                ("unit", unit_label),
                ("pts_w", &language.format_decimal(tile.dest_pt.width_pt, 1)),
                ("pts_h", &language.format_decimal(tile.dest_pt.height_pt, 1)),
            ],
        )
        .into_string();
    let effective_ppi = min_ppi.unwrap_or_else(|| tile.effective_ppi_x.min(tile.effective_ppi_y));
    let dpi = effective_ppi.round() as i64;
    let dpi_line = language
        .fill(
            tr!("Source resolution: {dpi} PPI"),
            &[("dpi", &dpi.to_string())],
        )
        .into_string();
    ui.label(RichText::new(photo_line).size(11.5).color(colors.text));
    ui.label(RichText::new(dpi_line).size(11.5).color(colors.muted));
}

fn rating_disclosure_accessible_description(
    language: Language,
    title: &str,
    file_name: Option<&str>,
) -> String {
    if let Some(name) = file_name.filter(|name| !name.is_empty()) {
        language
            .fill(
                tr!(
                    "{title} File: {name}. Ratings are written into this image file and may be visible to other apps."
                ),
                &[("title", title), ("name", name)],
            )
            .into_string()
    } else {
        language
            .fill(
                tr!(
                    "{title} Ratings are written into this image file and may be visible to other apps."
                ),
                &[("title", title)],
            )
            .into_string()
    }
}

fn rating_filter_is_empty(frame: &UiFrameOwned) -> bool {
    !frame.rating.discovery_busy
        && !frame.rating.outside_filter
        && !matches!(frame.rating.filter, crate::ratings::RatingFilter::All)
        && frame.rating.match_count == 0
}

fn render_filtered_empty_state(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
) {
    let heading = match frame.rating.filter {
        crate::ratings::RatingFilter::All => return,
        crate::ratings::RatingFilter::AtLeast(minimum) => frame
            .language
            .fill(
                tr!("No images are rated {rating} or higher."),
                &[("rating", &minimum.get().to_string())],
            )
            .into_string(),
        crate::ratings::RatingFilter::Unrated => {
            frame.text(tr!("No images are unrated.")).to_owned()
        }
    };
    let colors = chrome_colors(ui);
    let bg_enabled = ui.is_enabled();
    let safe_rect = overlay_safe_rect(ui.ctx(), frame);
    let card_width = (safe_rect.width() - 40.0).clamp(280.0, 430.0);
    Area::new(egui::Id::unique("rating_filter_empty_state"))
        .fixed_pos(safe_rect.center())
        .pivot(Align2::CENTER_CENTER)
        .constrain_to(safe_rect)
        .movable(false)
        .fade_in(false)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            ui.add_enabled_ui(bg_enabled, |ui| {
                ui.set_width(card_width);
                let card = Frame::new()
                    .fill(colors.panel)
                    .corner_radius(CornerRadius::same(12))
                    .stroke(Stroke::new(1.0, colors.border))
                    .inner_margin(egui::Margin::symmetric(28, 24))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            let heading_response =
                                ui.heading(RichText::new(&heading).size(20.0).color(colors.text));
                            heading_response.widget_info(|| {
                                WidgetInfo::labeled(Role::Label, ui.is_enabled(), &heading)
                            });
                            mark_as_polite_status(&heading_response);
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(if frame.rating.folder_count == 1 {
                                    frame
                                        .text(tr!("1 image remains loaded in this folder."))
                                        .to_owned()
                                } else {
                                    frame
                                        .language
                                        .fill(
                                            tr!("{count} images remain loaded in this folder."),
                                            &[("count", &frame.rating.folder_count.to_string())],
                                        )
                                        .into_string()
                                })
                                .size(13.0)
                                .color(colors.muted),
                            );
                            ui.add_space(16.0);
                            let show_all = ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(frame.text(tr!("Show all images")))
                                            .color(colors.accent_ink)
                                            .strong(),
                                    )
                                    .fill(colors.accent)
                                    .min_size(Vec2::new(140.0, 36.0))
                                    .shortcut_text("Esc"),
                                )
                                .on_hover_text(
                                    frame.text(tr!("Esc or Left/Right also shows all images")),
                                );
                            show_all.widget_info(|| {
                                WidgetInfo::labeled(
                                    Role::Button,
                                    ui.is_enabled(),
                                    frame.text(tr!("Show all images")),
                                )
                            });
                            show_all.ctx.accesskit_node_builder(show_all.id, |node| {
                                node.set_keyboard_shortcut("Esc");
                            });
                            if show_all.clicked() {
                                actions.push(UiAction::ShowAllRatings);
                            }
                        });
                    });
                card.response.widget_info(|| {
                    WidgetInfo::labeled(
                        Role::Pane,
                        ui.is_enabled(),
                        frame.text(tr!("No images match rating filter")),
                    )
                });
            });
        });
}

/// A folder is open, the selected file failed, and that open is no longer running.
fn show_catalog_open_notice(frame: &UiFrameOwned) -> bool {
    frame.playlist_pos.is_some()
        && !frame.dock.has_image
        && frame.load_error.is_some()
        && !frame.is_opening
        && !frame.folder_scan_busy
}

/// Right reaches a later photo in the same position the top bar is showing.
fn later_photo_in_active_view(frame: &UiFrameOwned) -> bool {
    active_view_position(frame).is_some_and(|(index, total)| index < total)
}

/// Compact failure for one file inside an already open folder.
///
/// Open File, Open Folder, and Paste Path stay on the startup card. This notice
/// does not take keyboard focus, so Right still browses the folder.
fn render_catalog_open_notice(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) {
    let copy = crate::shortcuts::empty_state_copy(
        frame.language,
        false,
        frame.load_error.as_deref(),
        frame.load_retry_allowed,
        frame.selected_file_name.as_deref(),
    );
    let colors = chrome_colors(ui);
    let bg_enabled = ui.is_enabled();
    let safe_rect = overlay_safe_rect(ui.ctx(), frame);
    let card_width = (safe_rect.width() - 40.0).clamp(280.0, 420.0);
    let card_position = Pos2::new(
        safe_rect.center().x - card_width * 0.5,
        (safe_rect.center().y - 72.0).max(safe_rect.top() + 12.0),
    );
    Area::new(egui::Id::unique("catalog_open_notice"))
        .fixed_pos(card_position)
        .constrain_to(safe_rect)
        .movable(false)
        .fade_in(false)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            ui.add_enabled_ui(bg_enabled, |ui| {
                ui.set_width(card_width);
                let card = Frame::new()
                    .fill(colors.panel)
                    .corner_radius(CornerRadius::same(12))
                    .stroke(Stroke::new(1.0, colors.border))
                    .inner_margin(egui::Margin::symmetric(24, 20))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            let (icon_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                            paint_failed_image_icon(ui.painter(), icon_rect, colors);
                            ui.add_space(10.0);
                            let heading = ui.add(
                                egui::Label::new(
                                    RichText::new(&copy.heading)
                                        .size(18.0)
                                        .color(colors.text)
                                        .strong(),
                                )
                                .truncate()
                                .show_tooltip_when_elided(true),
                            );
                            mark_as_polite_status(&heading);
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(&copy.description)
                                    .size(13.0)
                                    .color(colors.muted),
                            );
                            if later_photo_in_active_view(frame) {
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(frame.text(tr!("Right for the next photo.")))
                                        .size(13.0)
                                        .color(colors.text),
                                );
                            }
                            if copy.show_retry {
                                ui.add_space(12.0);
                                ui.add_enabled_ui(
                                    chrome.is_enabled(ChromeControl::OpenSource)
                                        && chrome.is_enabled(ChromeControl::RetryLoad),
                                    |ui| {
                                        add_empty_retry_button(
                                            ui,
                                            actions,
                                            frame.language,
                                            frame.selected_file_name.as_deref(),
                                            colors,
                                        );
                                    },
                                );
                            }
                        });
                    });
                card.response.widget_info(|| {
                    WidgetInfo::labeled(Role::Pane, ui.is_enabled(), copy.heading.as_str())
                });
            });
        });
}

fn render_empty_state(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) {
    let folder_scan_busy = frame.folder_scan_busy;
    let is_opening = frame.is_opening || folder_scan_busy;
    let load_error = if folder_scan_busy {
        None
    } else {
        frame.load_error.as_deref()
    };
    let selected_file_name = frame.selected_file_name.as_deref();
    let colors = chrome_colors(ui);
    let bg_enabled = ui.is_enabled();
    let safe_rect = overlay_safe_rect(ui.ctx(), frame);
    let card_width = (safe_rect.width() - 40.0).clamp(280.0, 420.0);
    let minimum_card_top = safe_rect.top() + 12.0;
    let maximum_card_top =
        (safe_rect.bottom() - 12.0 - EMPTY_STATE_EXPECTED_HEIGHT).max(minimum_card_top);
    let card_position = Pos2::new(
        safe_rect.center().x - card_width * 0.5,
        (safe_rect.center().y - EMPTY_STATE_EXPECTED_HEIGHT * 0.5)
            .clamp(minimum_card_top, maximum_card_top),
    );
    let copy = if folder_scan_busy {
        crate::shortcuts::EmptyStateCopy {
            heading: frame.text(tr!("Reading folder...")).to_owned(),
            description: frame.text(crate::shortcuts::FIRST_RUN_SCOPE).to_owned(),
            show_retry: false,
        }
    } else {
        crate::shortcuts::empty_state_copy(
            frame.language,
            is_opening,
            load_error,
            frame.load_retry_allowed,
            selected_file_name,
        )
    };
    let max_body_height = (safe_rect.height() - 72.0).max(160.0);
    Area::new(egui::Id::unique("empty_state"))
        .fixed_pos(card_position)
        .constrain_to(safe_rect)
        .movable(false)
        .fade_in(false)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            ui.add_enabled_ui(bg_enabled, |ui| {
                ui.set_width(card_width);
                let card = Frame::new()
                    .fill(colors.panel)
                    .corner_radius(CornerRadius::same(12))
                    .stroke(Stroke::new(1.0, colors.border))
                    .inner_margin(egui::Margin::symmetric(28, 24))
                    .show(ui, |ui| {
                        ScrollArea::vertical()
                            .id_salt("empty_state_scroll")
                            .max_height(max_body_height)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                render_empty_state_body(
                                    ui, actions, frame, chrome, colors, &copy, is_opening,
                                );
                            });
                    });
                card.response.widget_info(|| {
                    WidgetInfo::labeled(Role::Pane, ui.is_enabled(), copy.heading.as_str())
                });
            });
        });
}

fn render_empty_state_body(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
    colors: ChromeColors,
    copy: &crate::shortcuts::EmptyStateCopy,
    is_opening: bool,
) {
    let has_load_error = !frame.folder_scan_busy && frame.load_error.is_some();
    ui.vertical_centered(|ui| {
        if is_opening {
            ui.add(egui::Spinner::new().size(28.0).color(colors.accent));
        } else {
            let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
            if has_load_error {
                paint_failed_image_icon(ui.painter(), icon_rect, colors);
            } else {
                paint_empty_image_icon(ui.painter(), icon_rect, colors);
            }
        }
        ui.add_space(12.0);
        let heading_response = ui.add(
            egui::Label::new(
                RichText::new(&copy.heading)
                    .size(20.0)
                    .color(colors.text)
                    .strong(),
            )
            .truncate()
            .show_tooltip_when_elided(true),
        );
        if is_opening || has_load_error {
            mark_as_polite_status(&heading_response);
        }
        ui.add_space(8.0);
        ui.label(
            RichText::new(&copy.description)
                .size(13.0)
                .color(colors.muted),
        );
        if !is_opening {
            render_empty_state_actions(ui, actions, frame, chrome, colors);
        }
        ui.label(
            RichText::new(frame.text(LOCAL_PRIVACY_SUMMARY))
                .size(12.0)
                .color(colors.muted),
        );
    });
}

fn render_empty_state_actions(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
    colors: ChromeColors,
) {
    let load_error = frame.load_error.as_deref();
    let selected_file_name = frame.selected_file_name.as_deref();
    let show_retry = load_error.is_some() && frame.load_retry_allowed;
    ui.add_space(16.0);
    ui.horizontal_wrapped(|ui| {
        if show_retry {
            ui.add_enabled_ui(
                chrome.is_enabled(ChromeControl::OpenSource)
                    && chrome.is_enabled(ChromeControl::RetryLoad),
                |ui| {
                    add_empty_retry_button(ui, actions, frame.language, selected_file_name, colors);
                },
            );
        }
        let open_file = ui
            .add_enabled(
                chrome.is_enabled(ChromeControl::OpenSource),
                empty_card_button(
                    frame.text(tr!("Open File")),
                    load_error.is_some() && !show_retry,
                    colors,
                ),
            )
            .on_hover_text(frame.text(OPEN_FILE_SCOPE_HELP));
        if open_file.clicked() {
            actions.push(UiAction::Open);
        }
        let open_folder = ui
            .add_enabled(
                chrome.is_enabled(ChromeControl::OpenSource),
                egui::Button::new(frame.text(tr!("Open Folder"))).min_size(Vec2::new(116.0, 36.0)),
            )
            .on_hover_text(frame.text(OPEN_FOLDER_SCOPE_HELP));
        if open_folder.clicked() {
            actions.push(UiAction::OpenFolder);
        }
    });
    ui.add_space(8.0);
    let paste_path = ui
        .add_enabled(
            chrome.is_enabled(ChromeControl::OpenSource),
            egui::Button::new(frame.text(tr!("Paste Path"))).min_size(Vec2::new(116.0, 32.0)),
        )
        .on_hover_text(frame.text(PASTE_PATH_SCOPE_HELP));
    if paste_path.clicked() {
        actions.push(UiAction::PastePath);
    }
    ui.add_space(8.0);
    render_path_entry(ui, actions, frame, chrome, "empty_path_input");
    ui.add_space(12.0);
}

fn render_path_entry(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
    field_id: &'static str,
) {
    ui.add_enabled_ui(chrome.is_enabled(ChromeControl::OpenSource), |ui| {
        let mut text = frame.open_path_text.clone();
        let (field, open_clicked) = ui
            .vertical(|ui| {
                ui.label(frame.text(tr!("Image or folder path")));
                ui.horizontal(|ui| {
                    let width =
                        (ui.available_width() - 80.0 - ui.spacing().item_spacing.x).max(80.0);
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut text)
                            .id(egui::Id::unique(field_id))
                            .desired_width(width)
                            .min_size(Vec2::new(0.0, 32.0))
                            .margin(egui::Margin::symmetric(6, 8))
                            .char_limit(32_768),
                    );
                    let open_clicked = ui
                        .add_enabled(
                            !text.trim().is_empty(),
                            egui::Button::new(frame.text(tr!("Open")))
                                .min_size(Vec2::new(72.0, 32.0)),
                        )
                        .clicked();
                    (field, open_clicked)
                })
                .inner
            })
            .inner;
        field.widget_info(|| {
            WidgetInfo::text_edit(
                ui.is_enabled(),
                &frame.open_path_text,
                &text,
                frame.text(tr!("Image or folder path")),
            )
        });
        field.ctx.accesskit_node_builder(field.id, |node| {
            node.set_label(frame.text(tr!("Image or folder path")));
        });
        let submit = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        if field.changed() {
            actions.push(UiAction::SetOpenPathText(text.clone()));
        }
        if open_clicked || submit {
            actions.push(UiAction::OpenEnteredPath);
            if submit {
                field.request_focus();
            }
        }
        if let Some(error) = &frame.open_path_error {
            ScrollArea::vertical().max_height(72.0).show(ui, |ui| {
                let response = ui.add(egui::Label::new(error).wrap());
                mark_as_polite_status(&response);
            });
        }
    });
}

fn render_save_path_entry(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, frame: &UiFrameOwned) {
    let mut text = frame.save_path_text.clone();
    let (field, save_clicked) = ui
        .vertical(|ui| {
            ui.label(frame.text(tr!("Destination path")));
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 80.0 - ui.spacing().item_spacing.x).max(80.0);
                let field = ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .id(egui::Id::unique("menu_save_path_input"))
                        .desired_width(width)
                        .min_size(Vec2::new(0.0, 32.0))
                        .margin(egui::Margin::symmetric(6, 8))
                        .char_limit(32_768),
                );
                let save_clicked = ui
                    .add_enabled(
                        !text.trim().is_empty(),
                        egui::Button::new(frame.text(tr!("Save"))).min_size(Vec2::new(72.0, 32.0)),
                    )
                    .clicked();
                (field, save_clicked)
            })
            .inner
        })
        .inner;
    field.widget_info(|| {
        WidgetInfo::text_edit(
            ui.is_enabled(),
            &frame.save_path_text,
            &text,
            frame.text(tr!("Destination path")),
        )
    });
    field.ctx.accesskit_node_builder(field.id, |node| {
        node.set_label(frame.text(tr!("Destination path")));
    });
    let submit = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
    if field.changed() {
        actions.push(UiAction::SetSavePathText(text.clone()));
    }
    if save_clicked || submit {
        actions.push(UiAction::SaveEnteredPath);
        if submit {
            field.request_focus();
        }
    }
    if let Some(error) = &frame.save_path_error {
        ScrollArea::vertical().max_height(72.0).show(ui, |ui| {
            let response = ui.add(egui::Label::new(error).wrap());
            mark_as_polite_status(&response);
        });
    }
    ui.horizontal_wrapped(|ui| {
        for (label, ext) in [
            ("JPEG", "jpg"),
            ("PNG", "png"),
            ("WebP", "webp"),
            ("BMP", "bmp"),
            ("TIFF", "tif"),
            ("QOI", "qoi"),
        ] {
            let base = frame.save_path_text.trim();
            let active = std::path::Path::new(base)
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| {
                    e.eq_ignore_ascii_case(ext)
                        || (ext == "jpg" && e.eq_ignore_ascii_case("jpeg"))
                        || (ext == "tif" && e.eq_ignore_ascii_case("tiff"))
                });
            if !base.is_empty() && ui.selectable_label(active, label).clicked() {
                let updated = std::path::Path::new(base).with_extension(ext);
                actions.push(UiAction::SetSavePathText(
                    updated.to_string_lossy().into_owned(),
                ));
            }
        }
    });
}

const HEAL_SLIDER_FOCUSED_KEY: &str = "heal_slider_focused";

pub(crate) fn path_input_has_focus(ctx: &egui::Context) -> bool {
    let focused = ctx.memory(egui::Memory::focused);
    let Some(focused_id) = focused else {
        return false;
    };
    let is_named_path = [
        "menu_path_input",
        "empty_path_input",
        "menu_save_path_input",
    ]
    .into_iter()
    .any(|id| focused_id == egui::Id::unique(id));
    is_named_path || egui::TextEdit::load_state(ctx, focused_id).is_some()
}

fn set_heal_slider_focused(ctx: &egui::Context, focused: bool) {
    ctx.data_mut(|data| {
        data.insert_temp(egui::Id::unique(HEAL_SLIDER_FOCUSED_KEY), focused);
    });
}

pub(crate) fn slider_has_focus(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(egui::Id::unique(HEAL_SLIDER_FOCUSED_KEY)))
        .unwrap_or(false)
}

fn paint_empty_image_icon(painter: &egui::Painter, rect: Rect, colors: ChromeColors) {
    let frame = paint_image_icon_frame(painter, rect, colors);
    let mountain = [
        frame.left_bottom() + Vec2::new(7.0, -8.0),
        frame.center() + Vec2::new(-3.0, 2.0),
        frame.center() + Vec2::new(3.0, -3.0),
        frame.right_bottom() + Vec2::new(-6.0, -8.0),
    ];
    painter.line(mountain.to_vec(), Stroke::new(1.75, colors.muted));
    painter.circle_filled(frame.right_top() + Vec2::new(-9.0, 9.0), 3.0, colors.muted);
}

fn paint_failed_image_icon(painter: &egui::Painter, rect: Rect, colors: ChromeColors) {
    let frame = paint_image_icon_frame(painter, rect, colors);
    let inset = frame.shrink(8.0);
    painter.line_segment(
        [inset.left_top(), inset.right_bottom()],
        Stroke::new(1.75, colors.muted),
    );
}

fn paint_image_icon_frame(painter: &egui::Painter, rect: Rect, colors: ChromeColors) -> Rect {
    let frame = rect.shrink(3.0);
    painter.rect_filled(frame, CornerRadius::same(8), colors.raised);
    painter.rect_stroke(
        frame,
        CornerRadius::same(8),
        Stroke::new(1.75, colors.muted),
        egui::StrokeKind::Inside,
    );
    frame
}

fn render_image_info_panel(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    side: DockSide,
) {
    let colors = chrome_colors(ui);
    let panel = match side {
        DockSide::Left => Panel::left("image_info_panel"),
        DockSide::Right => Panel::right("image_info_panel"),
    };
    panel
        .exact_size(IMAGE_INFO_PANEL_WIDTH)
        .resizable(false)
        .frame(docked_frame(colors).inner_margin(16.0))
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), 36.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let close = ui
                        .add(
                            egui::Button::new(frame.text(tr!("Close")))
                                .min_size(Vec2::new(52.0, 36.0)),
                        )
                        .on_hover_text(frame.text(tr!("Close panel (I)")));
                    close.ctx.accesskit_node_builder(close.id, |node| {
                        node.set_keyboard_shortcut("I");
                    });
                    if close.clicked() {
                        actions.push(UiAction::ToggleImageInfo);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(frame.text(tr!("Image Information")))
                                    .heading()
                                    .color(colors.text),
                            )
                            .truncate()
                            .show_tooltip_when_elided(true),
                        );
                    });
                },
            );
            ScrollArea::vertical()
                .id_salt("image_info_body")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    render_file_info(ui, actions, frame);
                    render_histogram_section(ui, frame);
                    render_capture_info(ui, frame);
                    render_source_privacy(ui, frame);
                    render_export_privacy(ui, actions, frame);
                    render_decode_proof(ui, frame);
                });
        });
}

fn render_file_info(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, frame: &UiFrameOwned) {
    let colors = chrome_colors(ui);
    ui.separator();
    ui.label(
        RichText::new(frame.text(tr!("File")))
            .color(colors.muted)
            .small()
            .strong(),
    );
    ui.add_space(4.0);
    if let Some(path) = &frame.file_path {
        let name = crate::prefetch::privacy_safe_file_name(std::path::Path::new(path));
        ui.label(RichText::new(name).color(colors.text));
    }
    if let Some((width, height)) = frame.img_size {
        ui.label(
            RichText::new(pixel_size_label(
                frame.language,
                frame.embedded_preview,
                width,
                height,
            ))
            .color(colors.muted),
        );
        if frame.embedded_preview {
            ui.label(
                RichText::new(frame.text(tr!("Embedded preview, not the full camera RAW.")))
                    .color(colors.muted),
            );
        }
        if frame.reduced_preview {
            ui.label(
                RichText::new(frame.text(tr!(
                    "Shown from a reduced preview; full resolution is loading."
                )))
                .color(colors.muted),
            );
        }
        if let Some(aspect) =
            crate::image_info::localized_aspect_ratio(frame.language, width, height)
        {
            let megapixels = f64::from(width) * f64::from(height) / 1_000_000.0;
            ui.label(
                RichText::new(crate::image_info::megapixel_aspect_label(
                    frame.language,
                    megapixels,
                    &aspect,
                ))
                .color(colors.muted),
            );
        }
    }
    if let Some(value) = frame
        .details
        .as_ref()
        .and_then(|details| format_and_size(details, frame.language))
    {
        ui.label(RichText::new(value).color(colors.muted));
    }
    if frame.has_transparency {
        ui.label(RichText::new(frame.text(tr!("Transparency: yes"))).color(colors.muted));
    }
    render_raw_pair_info(ui, frame, colors);
    if let Some(color_profile) = frame.color_profile {
        ui.label(
            RichText::new(color_profile_line(
                frame.language,
                frame.text(color_profile.label()),
            ))
            .color(colors.muted),
        );
    }
    ui.label(
        RichText::new(display_status_line(
            frame.language,
            frame.text(frame.display_output.label()),
        ))
        .color(colors.muted),
    );
    if let Some(detail) = frame.decoder_detail.as_deref() {
        let visible = crate::shortcuts::bound_user_error(detail);
        let line = frame
            .language
            .fill(tr!("Decoder: {detail}"), &[("detail", visible.as_str())]);
        let response = ui.label(RichText::new(line.as_str()).color(colors.muted));
        if visible.as_str() != detail {
            let _ = response.on_hover_text(detail);
        }
    }
    render_animation_controls(ui, actions, frame, colors);
    render_page_controls(ui, actions, frame, colors);
}

fn render_raw_pair_info(ui: &mut egui::Ui, frame: &UiFrameOwned, colors: ChromeColors) {
    if let Some(twin_name) = frame.paired_raw_twin_name.as_deref() {
        let line = frame
            .language
            .fill(tr!("RAW twin: {name}"), &[("name", twin_name)]);
        ui.label(RichText::new(line.as_str()).color(colors.muted));
        ui.label(
            RichText::new(frame.text(tr!("Paired ratings write to the JPEG only.")))
                .color(colors.muted),
        );
    }
    if frame.hidden_raw_twin_count > 0 {
        let count_text = frame.hidden_raw_twin_count.to_string();
        let line = if frame.hidden_raw_twin_count == 1 {
            frame.language.localize(tr!("1 RAW twin paired in folder"))
        } else {
            frame.language.fill(
                tr!("{count} RAW twins paired in folder"),
                &[("count", count_text.as_str())],
            )
        };
        ui.label(RichText::new(line.as_str()).color(colors.muted));
    }
}

fn color_profile_line(language: Language, profile: &str) -> String {
    language
        .fill(tr!("Color · {profile}"), &[("profile", profile)])
        .into_string()
}

fn display_status_line(language: Language, status: &str) -> String {
    language
        .fill(tr!("Display · {status}"), &[("status", status)])
        .into_string()
}

fn animation_frame_label(language: Language, index: usize, count: usize) -> String {
    let current = index.saturating_add(1).to_string();
    let total = count.to_string();
    language
        .fill(
            tr!("Frame {current} of {total}"),
            &[("current", current.as_str()), ("total", total.as_str())],
        )
        .into_string()
}

fn render_animation_controls(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    colors: ChromeColors,
) {
    let Some(animation) = frame.animation else {
        return;
    };
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        let (label, tooltip) = if animation.is_playing {
            (frame.text(tr!("Pause")), frame.text(tr!("Pause animation")))
        } else {
            (frame.text(tr!("Play")), frame.text(tr!("Play animation")))
        };
        let can_toggle = frame.chrome_view_model().can_control_sequence()
            && frame.mosaic.is_none()
            && frame.compare.is_none();
        if ui
            .add_enabled(
                can_toggle,
                egui::Button::new(label).min_size(Vec2::new(64.0, 36.0)),
            )
            .on_hover_text(tooltip)
            .clicked()
        {
            actions.push(UiAction::ToggleAnimationPlayback);
        }
        let previous_name = frame.text(tr!("Previous frame"));
        let next_name = frame.text(tr!("Next frame"));
        let previous_hover = crate::chrome::name_with_shortcut(frame.language, previous_name, "[");
        let next_hover = crate::chrome::name_with_shortcut(frame.language, next_name, "]");
        render_sequence_step_button(
            ui,
            actions,
            panel_step_button(frame.text(tr!("Previous"))),
            SequenceStep {
                accessible_name: previous_name,
                hover: &previous_hover,
                shortcut: "[",
            },
            animation.can_previous,
            -1,
        );
        render_sequence_step_button(
            ui,
            actions,
            panel_step_button(frame.text(tr!("Next"))),
            SequenceStep {
                accessible_name: next_name,
                hover: &next_hover,
                shortcut: "]",
            },
            animation.can_next,
            1,
        );
        ui.label(
            RichText::new(animation_frame_label(
                frame.language,
                animation.frame_index,
                animation.frame_count,
            ))
            .color(colors.muted),
        );
    });
}

fn render_page_controls(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    colors: ChromeColors,
) {
    let Some(pages) = frame.pages.as_ref() else {
        return;
    };
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        let (previous_source, next_source) = sequence_step_names(pages);
        let previous_name = frame.text(previous_source);
        let next_name = frame.text(next_source);
        let previous_hover = crate::chrome::name_with_shortcut(frame.language, previous_name, "[");
        let next_hover = crate::chrome::name_with_shortcut(frame.language, next_name, "]");
        render_sequence_step_button(
            ui,
            actions,
            panel_step_button(frame.text(tr!("Previous"))),
            SequenceStep {
                accessible_name: previous_name,
                hover: &previous_hover,
                shortcut: "[",
            },
            pages.can_previous,
            -1,
        );
        render_sequence_step_button(
            ui,
            actions,
            panel_step_button(frame.text(tr!("Next"))),
            SequenceStep {
                accessible_name: next_name,
                hover: &next_hover,
                shortcut: "]",
            },
            pages.can_next,
            1,
        );
        let label = pages.visible_label.clone();
        let response = ui.label(RichText::new(&label).color(colors.muted));
        response.widget_info(|| {
            WidgetInfo::labeled(Role::Label, ui.is_enabled(), &pages.accessibility_label)
        });
    });
}

fn sequence_step_names(pages: &PageUiInfo) -> (&'static str, &'static str) {
    match pages.noun {
        "Icon" => (tr!("Previous Icon"), tr!("Next Icon")),
        _ => (tr!("Previous page"), tr!("Next page")),
    }
}

fn panel_step_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(label).min_size(Vec2::new(72.0, 36.0))
}

#[derive(Clone, Copy)]
struct SequenceStep<'a> {
    accessible_name: &'a str,
    hover: &'a str,
    shortcut: &'a str,
}

fn render_sequence_step_button(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    button: egui::Button<'_>,
    step: SequenceStep<'_>,
    enabled: bool,
    delta: isize,
) {
    let response = ui.add_enabled(enabled, button).on_hover_text(step.hover);
    response.widget_info(|| {
        WidgetInfo::labeled(
            Role::Button,
            ui.is_enabled() && enabled,
            step.accessible_name,
        )
    });
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_keyboard_shortcut(step.shortcut);
    });
    if response.clicked() {
        actions.push(UiAction::StepSequence(delta));
    }
}

fn sequence_menu_items(frame: &UiFrameOwned) -> Option<(&'static str, &'static str, bool, bool)> {
    if let Some(pages) = frame.pages.as_ref() {
        let (previous, next) = match pages.noun {
            "Icon" => ("Previous Icon", "Next Icon"),
            _ => ("Previous Page", "Next Page"),
        };
        return Some((previous, next, pages.can_previous, pages.can_next));
    }
    frame.animation.map(|animation| {
        (
            "Previous Frame",
            "Next Frame",
            animation.can_previous,
            animation.can_next,
        )
    })
}

fn localized_format_name(format: &str, language: crate::locale::Language) -> &str {
    if format.eq_ignore_ascii_case("camera raw") {
        language.text(tr!("Camera RAW"))
    } else {
        format
    }
}

fn format_and_size(
    details: &crate::image_info::ImageDetails,
    language: crate::locale::Language,
) -> Option<String> {
    match (&details.format, details.file_bytes) {
        (Some(format), Some(bytes)) => {
            let format = localized_format_name(format, language);
            let size = crate::image_info::format_file_size(bytes, language);
            Some(
                language
                    .fill(
                        tr!("{format} · {size}"),
                        &[("format", format), ("size", size.as_str())],
                    )
                    .into_string(),
            )
        }
        (Some(format), None) => Some(localized_format_name(format, language).to_owned()),
        (None, Some(bytes)) => Some(crate::image_info::format_file_size(bytes, language)),
        (None, None) => None,
    }
}

fn render_histogram_section(ui: &mut egui::Ui, frame: &UiFrameOwned) {
    let Some(histogram) = frame.histogram.as_deref() else {
        return;
    };
    let colors = chrome_colors(ui);
    ui.add_space(8.0);
    ui.separator();
    ui.label(
        RichText::new(frame.text(tr!("Histogram")))
            .color(colors.muted)
            .small()
            .strong(),
    );
    ui.add_space(4.0);

    let plot_width = ui.available_width().max(120.0);
    let (plot_rect, _response) =
        ui.allocate_exact_size(Vec2::new(plot_width, 84.0), Sense::hover());
    if ui.is_rect_visible(plot_rect) {
        let painter = ui.painter();
        painter.rect(
            plot_rect,
            CornerRadius::same(4),
            with_alpha(colors.raised, 232),
            Stroke::new(1.0, colors.border),
            egui::StrokeKind::Inside,
        );
        let inner = plot_rect.shrink(3.0);
        if inner.width() > 4.0 && inner.height() > 4.0 {
            for fraction in [0.25_f32, 0.5, 0.75] {
                let x = inner.left() + inner.width() * fraction;
                painter.line_segment(
                    [Pos2::new(x, inner.top()), Pos2::new(x, inner.bottom())],
                    Stroke::new(1.0, with_alpha(colors.border, 110)),
                );
            }
            let bar_width = (inner.width() / 256.0).max(1.0);
            for (channel, fill) in [
                (
                    crate::inspect::HistogramChannel::Red,
                    Color32::from_rgba_unmultiplied(235, 76, 76, 92),
                ),
                (
                    crate::inspect::HistogramChannel::Green,
                    Color32::from_rgba_unmultiplied(76, 210, 96, 84),
                ),
                (
                    crate::inspect::HistogramChannel::Blue,
                    Color32::from_rgba_unmultiplied(78, 148, 248, 92),
                ),
            ] {
                let bins = histogram.normalized_bins(channel);
                for (index, &height) in bins.iter().enumerate() {
                    if height <= 0.002 {
                        continue;
                    }
                    let x = inner.left() + (index as f32 / 255.0) * inner.width();
                    let y = inner.bottom() - height * inner.height();
                    painter.line_segment(
                        [Pos2::new(x, inner.bottom()), Pos2::new(x, y)],
                        Stroke::new(bar_width, fill),
                    );
                }
            }
            let luma = histogram.normalized_bins(crate::inspect::HistogramChannel::Luma);
            let luma_points: Vec<Pos2> = luma
                .iter()
                .enumerate()
                .map(|(index, &height)| {
                    Pos2::new(
                        inner.left() + (index as f32 / 255.0) * inner.width(),
                        inner.bottom() - height * inner.height(),
                    )
                })
                .collect();
            painter.add(egui::Shape::line(
                luma_points,
                Stroke::new(1.25, with_alpha(colors.text, 210)),
            ));
        }
    }

    ui.add_space(4.0);
    let shadows = frame
        .language
        .format_decimal(histogram.shadow_clipped_percent(), 1);
    let highlights = frame
        .language
        .format_decimal(histogram.highlight_clipped_percent(), 1);
    let summary = frame.language.fill(
        tr!("Shadows {shadows}% · Highlights {highlights}%"),
        &[
            ("shadows", shadows.as_str()),
            ("highlights", highlights.as_str()),
        ],
    );
    ui.label(
        RichText::new(summary.as_str())
            .size(11.5)
            .color(colors.muted),
    );
}

fn render_capture_info(ui: &mut egui::Ui, frame: &UiFrameOwned) {
    let colors = chrome_colors(ui);
    let Some(details) = frame
        .details
        .as_ref()
        .filter(|details| has_camera_details(details))
    else {
        return;
    };
    ui.add_space(8.0);
    ui.separator();
    ui.label(
        RichText::new(frame.text(tr!("Capture")))
            .color(colors.muted)
            .small()
            .strong(),
    );
    ui.add_space(4.0);
    let camera = details.localized_camera(frame.language);
    image_detail_value(ui, frame.text(tr!("Camera")), camera.as_deref());
    image_detail_value(ui, frame.text(tr!("Lens")), details.lens.as_deref());
    image_detail_value(
        ui,
        frame.text(tr!("Captured")),
        details.captured_at.as_deref(),
    );
    let localized_exposure = details.localized_exposure(frame.language);
    let localized_aperture = details.localized_aperture(frame.language);
    let localized_iso = details.localized_iso(frame.language);
    let localized_focal_length = details.localized_focal_length(frame.language);
    let parts = [
        localized_exposure.as_deref(),
        localized_aperture.as_deref(),
        localized_iso.as_deref(),
        localized_focal_length.as_deref(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    let settings = crate::image_info::join_capture_settings(frame.language, &parts);
    image_detail_value(
        ui,
        frame.text(tr!("Settings")),
        (!settings.is_empty()).then_some(settings.as_str()),
    );
}

fn privacy_category_line(language: Language, category: &str) -> String {
    language
        .fill(tr!("Present: {category}"), &[("category", category)])
        .into_string()
}

fn exif_count_line(language: Language, count: usize) -> String {
    let shown = count.to_string();
    let template = if count == 1 {
        tr!("{count} supported EXIF tag detected.")
    } else {
        tr!("{count} supported EXIF tags detected.")
    };
    language
        .fill(template, &[("count", shown.as_str())])
        .into_string()
}

fn render_source_privacy(ui: &mut egui::Ui, frame: &UiFrameOwned) {
    let Some(details) = frame.details.as_ref() else {
        return;
    };
    let colors = chrome_colors(ui);
    ui.add_space(8.0);
    ui.separator();
    ui.label(
        RichText::new(frame.text(tr!("Source Privacy")))
            .color(colors.text)
            .strong(),
    );
    ui.add_space(4.0);
    if details.exif_tag_count == 0 {
        ui.label(RichText::new(frame.text(tr!("No supported EXIF detected."))).color(colors.muted));
    } else {
        ui.label(
            RichText::new(exif_count_line(frame.language, details.exif_tag_count))
                .color(colors.muted),
        );
        let categories = source_privacy_categories(details);
        if categories.is_empty() {
            ui.label(
                RichText::new(frame.text(tr!("No common identity or location fields detected.")))
                    .color(colors.muted),
            );
        } else {
            for category in categories {
                ui.label(
                    RichText::new(privacy_category_line(frame.language, frame.text(category)))
                        .color(colors.text),
                );
            }
            ui.label(
                RichText::new(frame.text(tr!(
                    "Presence only. Sensitive values stay hidden on screen."
                )))
                .size(11.0)
                .color(colors.muted),
            );
        }
    }
    ui.add_space(4.0);
    ui.label(
        RichText::new(frame.text(tr!(
            "Limited EXIF scan. Other metadata or hidden pixel data may still exist."
        )))
        .size(11.0)
        .color(colors.muted),
    );
}

fn source_privacy_categories(details: &crate::image_info::ImageDetails) -> Vec<&'static str> {
    [
        (details.has_location, "location-related data"),
        (details.has_owner_or_author, "owner or author data"),
        (
            details.has_device_identifier,
            "camera, lens, or image identifiers",
        ),
        (
            details.has_description_or_comment,
            "description or comment data",
        ),
        (details.has_software_history, "software history"),
        (details.has_embedded_thumbnail, "embedded thumbnail"),
        (details.has_maker_specific_data, "maker-specific data"),
    ]
    .into_iter()
    .filter_map(|(present, label)| present.then_some(label))
    .collect()
}

fn render_decode_proof(ui: &mut egui::Ui, frame: &UiFrameOwned) {
    let Some(proof) = frame.decode_proof else {
        return;
    };
    let colors = chrome_colors(ui);
    let line = crate::image_info::local_decode_line(frame.language, proof);
    ui.add_space(8.0);
    ui.label(RichText::new(line).color(colors.muted));
}

fn render_export_privacy(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, frame: &UiFrameOwned) {
    let colors = chrome_colors(ui);
    ui.add_space(8.0);
    ui.separator();
    ui.label(
        RichText::new(frame.text(tr!("Export Privacy")))
            .color(colors.text)
            .strong(),
    );
    ui.add_space(4.0);
    let mut retain_exif = frame.retain_exif;
    if ui
        .checkbox(
            &mut retain_exif,
            frame.text(tr!("Keep camera metadata when saving")),
        )
        .on_hover_text(frame.text(tr!(
            "When enabled, Save As keeps supported EXIF tags, including GPS."
        )))
        .changed()
    {
        actions.push(UiAction::ToggleRetainExif);
    }
    ui.add_space(6.0);
    ui.label(
        RichText::new(frame.text(tr!(
            "Off by default. Save As removes supported EXIF metadata, including GPS and camera identifiers. This choice lasts only for this session."
        )))
        .size(11.0)
        .color(colors.muted),
    );
}

fn has_camera_details(details: &crate::image_info::ImageDetails) -> bool {
    details.camera.is_some()
        || details.lens.is_some()
        || details.captured_at.is_some()
        || details.exposure.is_some()
        || details.aperture.is_some()
        || details.iso.is_some()
        || details.focal_length.is_some()
}

fn image_detail_value(ui: &mut egui::Ui, label: &str, value: Option<&str>) {
    let colors = chrome_colors(ui);
    if let Some(value) = value {
        ui.label(RichText::new(label).color(colors.muted).size(10.5));
        ui.label(RichText::new(value).color(colors.text));
    }
}

#[derive(Clone, Copy)]
enum ToolIcon {
    RotateCcw,
    RotateCw,
    FlipH,
    FlipV,
    Crop,
    Heal,
}

#[derive(Clone, Copy)]
enum ChevronDirection {
    Left,
    Right,
    Up,
    Down,
}

const fn map_disclosure_direction(direction: DisclosureDirection) -> ChevronDirection {
    match direction {
        DisclosureDirection::Left => ChevronDirection::Left,
        DisclosureDirection::Right => ChevronDirection::Right,
        DisclosureDirection::Up => ChevronDirection::Up,
        DisclosureDirection::Down => ChevronDirection::Down,
    }
}

fn dock_disclosure_button(ui: &mut egui::Ui, disclosure: DisclosureView) -> egui::Response {
    disclosure_button(
        ui,
        map_disclosure_direction(disclosure.direction),
        disclosure.label,
        disclosure.expanded,
    )
}

fn disclosure_button(
    ui: &mut egui::Ui,
    direction: ChevronDirection,
    label: &str,
    expanded: bool,
) -> egui::Response {
    let colors = chrome_colors(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), expanded, label));
    let response = response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(label);
    let fill = if response.hovered() || response.has_focus() {
        colors.raised
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(2.0, colors.accent),
            egui::StrokeKind::Inside,
        );
    }
    let center = rect.center();
    let points = match direction {
        ChevronDirection::Left => [
            center + Vec2::new(2.5, -5.0),
            center + Vec2::new(-2.5, 0.0),
            center + Vec2::new(2.5, 5.0),
        ],
        ChevronDirection::Right => [
            center + Vec2::new(-2.5, -5.0),
            center + Vec2::new(2.5, 0.0),
            center + Vec2::new(-2.5, 5.0),
        ],
        ChevronDirection::Up => [
            center + Vec2::new(-5.0, 2.5),
            center + Vec2::new(0.0, -2.5),
            center + Vec2::new(5.0, 2.5),
        ],
        ChevronDirection::Down => [
            center + Vec2::new(-5.0, -2.5),
            center + Vec2::new(0.0, 2.5),
            center + Vec2::new(5.0, -2.5),
        ],
    };
    ui.painter()
        .line(points.to_vec(), Stroke::new(1.75, colors.text));
    response
}

fn render_tools_panel(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) {
    let colors = chrome_colors(ui);
    let width = match chrome.dock.tools.state {
        DockState::Expanded => TOOLS_PANEL_WIDTH,
        DockState::Collapsed => TOOLS_RAIL_WIDTH,
        DockState::Hidden => return,
    };
    let panel = match chrome.dock.tools.side {
        DockSide::Left => Panel::left("tools_panel"),
        DockSide::Right => Panel::right("tools_panel"),
    };
    panel
        .exact_size(width)
        .resizable(false)
        .frame(docked_frame(colors))
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                let disclosure = chrome
                    .dock
                    .tools
                    .disclosure(frame.language)
                    .expect("visible tools dock has disclosure state");
                if dock_disclosure_button(ui, disclosure).clicked() {
                    actions.push(UiAction::ToggleToolsPanelExpansion);
                }

                if chrome.dock.tools.state == DockState::Expanded {
                    ui.add(
                        egui::Label::new(
                            RichText::new(tools_panel_heading(frame.language))
                                .size(10.0)
                                .color(colors.muted)
                                .strong(),
                        )
                        .truncate()
                        .show_tooltip_when_elided(true),
                    );
                    ui.separator();
                    ScrollArea::vertical()
                        .id_salt("tools_panel_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            render_tools_panel_buttons(ui, actions, frame, chrome);
                        });
                }
            });
        });
}

fn render_tools_panel_buttons(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) {
    ui.set_width(44.0);
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.add_enabled_ui(chrome.is_enabled(ChromeControl::EditTransform), |ui| {
            icon_btn(
                ui,
                ToolIcon::RotateCcw,
                frame.text(tr!("Rotate counterclockwise (L)")),
                "L",
                false,
                || actions.push(UiAction::RotateCcw),
            );
            icon_btn(
                ui,
                ToolIcon::RotateCw,
                frame.text(tr!("Rotate clockwise (R)")),
                "R",
                false,
                || actions.push(UiAction::RotateCw),
            );
            icon_btn(
                ui,
                ToolIcon::FlipH,
                frame.text(tr!("Flip horizontally (H)")),
                "H",
                false,
                || actions.push(UiAction::FlipH),
            );
            icon_btn(
                ui,
                ToolIcon::FlipV,
                frame.text(tr!("Flip vertically (V)")),
                "V",
                false,
                || actions.push(UiAction::FlipV),
            );
        });
        ui.add_space(4.0);
        let crop = chrome.crop_control();
        let crop_tip = crate::chrome::name_with_shortcut(frame.language, crop.label, crop.shortcut);
        ui.add_enabled_ui(crop.enabled, |ui| {
            icon_btn(
                ui,
                ToolIcon::Crop,
                &crop_tip,
                crop.shortcut,
                crop.selected,
                || actions.push(UiAction::ToggleCrop),
            );
        });
        let heal = chrome.heal_control();
        let heal_tip = if frame.heal_supported {
            crate::chrome::name_with_shortcut(frame.language, heal.label, heal.shortcut)
        } else {
            frame
                .text(tr!(
                    "Spot Heal is unavailable for images larger than the GPU texture limit"
                ))
                .to_owned()
        };
        ui.add_enabled_ui(heal.enabled, |ui| {
            icon_btn(
                ui,
                ToolIcon::Heal,
                &heal_tip,
                if frame.heal_supported {
                    heal.shortcut
                } else {
                    ""
                },
                heal.selected,
                || {
                    actions.push(UiAction::ToggleHeal);
                },
            );
        });
    });
}

fn icon_btn(
    ui: &mut egui::Ui,
    icon: ToolIcon,
    tip: &str,
    shortcut: &str,
    active: bool,
    on_click: impl FnOnce(),
) {
    let colors = chrome_colors(ui);
    let size = Vec2::splat(38.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), active, tip));
    if !shortcut.is_empty() {
        response.ctx.accesskit_node_builder(response.id, |node| {
            node.set_keyboard_shortcut(shortcut);
        });
    }
    let response = response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip);
    let fill = if active {
        with_alpha(colors.accent, 40)
    } else if response.hovered() || response.has_focus() {
        with_alpha(colors.text, 18)
    } else {
        with_alpha(colors.text, 8)
    };
    let border = if active {
        Stroke::new(1.0, colors.accent)
    } else {
        Stroke::new(1.0, colors.border)
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(8), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        border,
        egui::StrokeKind::Inside,
    );
    if response.has_focus() {
        painter.rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(7),
            Stroke::new(2.0, colors.accent),
            egui::StrokeKind::Inside,
        );
    }
    let ink = if active { colors.accent } else { colors.text };
    paint_icon(painter, rect, icon, ink);
    if response.clicked() {
        on_click();
    }
}

#[allow(clippy::too_many_lines)] // one match arm per toolbar glyph
fn paint_icon(painter: &egui::Painter, rect: Rect, icon: ToolIcon, color: Color32) {
    let c = rect.center();
    let s = rect.width() * 0.27;
    let stroke = Stroke::new(2.0, color);
    match icon {
        ToolIcon::RotateCw => {
            let points = (0..=14)
                .map(|step| {
                    let angle = std::f32::consts::PI * (0.15 + step as f32 * 1.55 / 14.0);
                    c + Vec2::angled(angle) * s
                })
                .collect::<Vec<_>>();
            painter.line(points, stroke);
            let tip = c + Vec2::angled(std::f32::consts::PI * 1.70) * s;
            painter.add(egui::Shape::convex_polygon(
                vec![
                    tip + Vec2::new(-1.0, 5.5),
                    tip + Vec2::new(5.5, 1.0),
                    tip + Vec2::new(0.5, -3.0),
                ],
                color,
                Stroke::NONE,
            ));
        }
        ToolIcon::RotateCcw => {
            let points = (0..=14)
                .map(|step| {
                    let angle = std::f32::consts::PI * (0.85 - step as f32 * 1.55 / 14.0);
                    c + Vec2::angled(angle) * s
                })
                .collect::<Vec<_>>();
            painter.line(points, stroke);
            let tip = c + Vec2::angled(-std::f32::consts::PI * 0.70) * s;
            painter.add(egui::Shape::convex_polygon(
                vec![
                    tip + Vec2::new(1.0, 5.5),
                    tip + Vec2::new(-5.5, 1.0),
                    tip + Vec2::new(-0.5, -3.0),
                ],
                color,
                Stroke::NONE,
            ));
        }
        ToolIcon::FlipH => {
            painter.line_segment([c + Vec2::new(0.0, -s), c + Vec2::new(0.0, s)], stroke);
            painter.add(egui::Shape::closed_line(
                vec![
                    c + Vec2::new(-2.5, -s * 0.82),
                    c + Vec2::new(-s, 0.0),
                    c + Vec2::new(-2.5, s * 0.82),
                ],
                stroke,
            ));
            painter.add(egui::Shape::closed_line(
                vec![
                    c + Vec2::new(2.5, -s * 0.82),
                    c + Vec2::new(s, 0.0),
                    c + Vec2::new(2.5, s * 0.82),
                ],
                stroke,
            ));
        }
        ToolIcon::FlipV => {
            painter.line_segment([c + Vec2::new(-s, 0.0), c + Vec2::new(s, 0.0)], stroke);
            painter.add(egui::Shape::closed_line(
                vec![
                    c + Vec2::new(-s * 0.82, -2.5),
                    c + Vec2::new(0.0, -s),
                    c + Vec2::new(s * 0.82, -2.5),
                ],
                stroke,
            ));
            painter.add(egui::Shape::closed_line(
                vec![
                    c + Vec2::new(-s * 0.82, 2.5),
                    c + Vec2::new(0.0, s),
                    c + Vec2::new(s * 0.82, 2.5),
                ],
                stroke,
            ));
        }
        ToolIcon::Crop => {
            let left = c.x - s * 0.62;
            let right = c.x + s * 0.62;
            let top = c.y - s * 0.62;
            let bottom = c.y + s * 0.62;
            painter.line_segment([Pos2::new(left - 4.0, top), Pos2::new(right, top)], stroke);
            painter.line_segment(
                [Pos2::new(left, top - 4.0), Pos2::new(left, bottom)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(left, bottom), Pos2::new(right + 4.0, bottom)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(right, top), Pos2::new(right, bottom + 4.0)],
                stroke,
            );
        }
        ToolIcon::Heal => {
            let bandage = Rect::from_center_size(c, Vec2::new(s * 1.9, s * 0.82));
            painter.rect_stroke(
                bandage,
                CornerRadius::same(4),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.circle_filled(c + Vec2::new(-s * 0.28, 0.0), 1.4, color);
            painter.circle_filled(c + Vec2::new(s * 0.28, 0.0), 1.4, color);
            painter.line_segment(
                [c + Vec2::new(s * 0.72, -s * 0.72), c + Vec2::new(s, -s)],
                stroke,
            );
            painter.line_segment(
                [
                    c + Vec2::new(s * 0.86, -s * 0.62),
                    c + Vec2::new(s * 0.86, -s * 1.1),
                ],
                stroke,
            );
        }
    }
}

fn render_heal_panel(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) {
    let colors = chrome_colors(ui);
    let panel = match chrome.dock.tools.side {
        DockSide::Left => Panel::left("spot_heal_panel"),
        DockSide::Right => Panel::right("spot_heal_panel"),
    };
    panel
        .exact_size(HEAL_PANEL_WIDTH)
        .resizable(false)
        .frame(docked_frame(colors).inner_margin(egui::Margin::same(14)))
        .show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt("spot_heal_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(spot_heal_panel_heading(frame.language))
                                .size(11.0)
                                .color(colors.accent)
                                .strong(),
                        );
                        let heal = chrome.heal_control();
                        let done = ui.add_enabled(
                            heal.enabled,
                            egui::Button::new(frame.text(tr!("Done")))
                                .shortcut_text("Esc")
                                .selected(heal.selected),
                        );
                        done.ctx.accesskit_node_builder(done.id, |node| {
                            node.set_keyboard_shortcut("Esc");
                        });
                        if done.clicked() {
                            actions.push(UiAction::ToggleHeal);
                        }
                    });
                    ui.add_space(8.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(frame.text(tr!(
                                "Paint over a small blemish, then release to repair it."
                            )))
                            .size(12.5)
                            .color(colors.text),
                        )
                        .wrap(),
                    );
                    ui.add_space(12.0);
                    render_heal_controls(ui, actions, frame, chrome, colors);
                    render_heal_guidance(ui, frame, colors);
                });
        });
}

fn render_heal_controls(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
    colors: ChromeColors,
) {
    let mut radius = frame.heal_brush_radius;
    ui.label(
        RichText::new(frame.text(tr!("Brush radius")))
            .size(11.5)
            .color(colors.muted),
    );
    let slider = egui::Slider::new(
        &mut radius,
        crate::heal::MIN_BRUSH_RADIUS..=crate::heal::MAX_BRUSH_RADIUS,
    )
    .suffix(" px");
    let adjust_enabled = chrome.is_enabled(ChromeControl::HealAdjust);
    let radius_response = ui.add_enabled(adjust_enabled, slider);
    radius_response.widget_info(|| {
        WidgetInfo::slider(
            ui.is_enabled() && adjust_enabled,
            f64::from(radius),
            frame.text(tr!("Brush radius")),
        )
    });
    if radius_response.changed() {
        actions.push(UiAction::SetHealBrushRadius(radius));
    }

    ui.add_space(10.0);
    let mut feather = frame.heal_feather_percent;
    ui.label(
        RichText::new(frame.text(tr!("Feather")))
            .size(11.5)
            .color(colors.muted),
    );
    let feather_slider =
        egui::Slider::new(&mut feather, 0..=crate::heal::MAX_FEATHER_PERCENT).suffix("%");
    let feather_response = ui
        .add_enabled(adjust_enabled, feather_slider)
        .on_hover_text(frame.text(tr!("Softens the repair edge outward from the painted area")));
    feather_response.widget_info(|| {
        WidgetInfo::slider(
            ui.is_enabled() && adjust_enabled,
            f64::from(feather),
            frame.text(tr!("Feather")),
        )
    });
    if feather_response.changed() {
        actions.push(UiAction::SetHealFeather(feather));
    }
    set_heal_slider_focused(
        ui.ctx(),
        radius_response.has_focus() || feather_response.has_focus(),
    );

    ui.add_space(12.0);
    let source_label = frame.heal_source.map_or_else(
        || frame.text(tr!("Refresh source")).to_owned(),
        |(index, count)| {
            frame
                .language
                .fill(
                    tr!("Source {index} of {count}"),
                    &[
                        ("index", &(index + 1).to_string()),
                        ("count", &count.to_string()),
                    ],
                )
                .into_string()
        },
    );
    if add_shortcut_button(
        ui,
        chrome.is_enabled(ChromeControl::HealRefreshSource),
        source_label,
        "/",
    )
    .on_hover_text(frame.text(tr!("Try the next ranked clean source patch")))
    .clicked()
    {
        actions.push(UiAction::RefreshHealSource);
    }

    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        if add_shortcut_button(
            ui,
            chrome.is_enabled(ChromeControl::UndoEdit),
            frame.text(tr!("Undo")),
            &format!("{PRIMARY_MODIFIER}+Z"),
        )
        .clicked()
        {
            actions.push(UiAction::UndoEdit);
        }
        if add_shortcut_button(
            ui,
            chrome.is_enabled(ChromeControl::RedoEdit),
            frame.text(tr!("Redo")),
            &redo_spot_heal_shortcut(),
        )
        .clicked()
        {
            actions.push(UiAction::RedoEdit);
        }
    });
}

fn render_heal_guidance(ui: &mut egui::Ui, frame: &UiFrameOwned, colors: ChromeColors) {
    ui.add_space(14.0);
    if frame.heal_busy {
        ui.horizontal(|ui| {
            ui.spinner();
            let status = ui.label(
                RichText::new(frame.text(tr!("Repairing in memory...")))
                    .size(12.0)
                    .color(colors.text),
            );
            mark_as_polite_status(&status);
            status
                .ctx
                .accesskit_node_builder(status.id, egui::accesskit::Node::set_busy);
        });
    }
    ui.add_space(8.0);
    ui.add(
        egui::Label::new(
            RichText::new(frame.text(tr!(
                "The original file stays untouched. Use Save As to keep the edit."
            )))
            .size(11.0)
            .color(colors.muted),
        )
        .wrap(),
    );
}

fn render_heal_overlay(ui: &mut egui::Ui, frame: &UiFrameOwned) {
    let colors = chrome_colors(ui);
    let image_viewport = image_viewport_rect(ui.ctx(), frame);
    let painter = ui
        .ctx()
        .layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("spot_heal_draw"),
        ))
        .with_clip_rect(image_viewport);
    let radius = frame.heal_brush_screen_radius.max(1.0);
    let mask = if frame.heal_busy {
        with_alpha(colors.accent, 72)
    } else {
        with_alpha(colors.accent, 92)
    };
    let outline = Stroke::new(1.25, with_alpha(colors.accent, 240));
    let outline_shadow = Stroke::new(3.25, with_alpha(colors.panel, 220));
    for point in &frame.heal_stroke_screen {
        painter.circle_filled(Pos2::new(point[0], point[1]), radius, mask);
    }
    for pair in frame.heal_stroke_screen.windows(2) {
        if let [a, b] = pair {
            painter.line_segment(
                [Pos2::new(a[0], a[1]), Pos2::new(b[0], b[1])],
                Stroke::new(radius * 2.0, mask),
            );
        }
    }
    if !frame.heal_busy
        && let Some(cursor) = frame.heal_cursor_screen
    {
        painter.circle_stroke(Pos2::new(cursor[0], cursor[1]), radius, outline_shadow);
        painter.circle_stroke(Pos2::new(cursor[0], cursor[1]), radius, outline);
    }
}

fn render_filmstrip(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
) {
    let colors = chrome_colors(ui);
    let current = frame.rating.current_catalog_index;
    let height = match chrome.dock.filmstrip.state {
        DockState::Expanded => FILMSTRIP_PANEL_HEIGHT,
        DockState::Collapsed => FILMSTRIP_RAIL_HEIGHT,
        DockState::Hidden => return,
    };
    Panel::bottom("filmstrip_panel")
        .exact_size(height)
        .resizable(false)
        .frame(docked_frame(colors))
        .show(ui, |ui| {
            if chrome.dock.filmstrip.state == DockState::Expanded {
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(112.0, ui.available_height()),
                        egui::Layout::top_down(egui::Align::Center),
                        |ui| {
                            let disclosure = chrome
                                .dock
                                .filmstrip
                                .disclosure(frame.language)
                                .expect("visible filmstrip has disclosure state");
                            if dock_disclosure_button(ui, disclosure).clicked() {
                                actions.push(UiAction::ToggleFilmstripPanelExpansion);
                            }
                            ui.add(
                                egui::Label::new(
                                    RichText::new(folder_previews_heading(frame.language))
                                        .size(10.0)
                                        .color(colors.muted)
                                        .strong(),
                                )
                                .wrap(),
                            );
                            let position = active_view_position(frame);
                            if let Some((index, total)) = position {
                                ui.label(
                                    RichText::new(position_of_total(frame.language, index, total))
                                        .size(11.0)
                                        .color(colors.muted),
                                );
                            }
                        },
                    );
                    ui.separator();
                    render_filmstrip_items_list(ui, actions, frame, chrome, current);
                });
            } else {
                ui.horizontal_centered(|ui| {
                    let disclosure = chrome
                        .dock
                        .filmstrip
                        .disclosure(frame.language)
                        .expect("visible filmstrip has disclosure state");
                    if dock_disclosure_button(ui, disclosure).clicked() {
                        actions.push(UiAction::ToggleFilmstripPanelExpansion);
                    }
                    let position = active_view_position(frame);
                    ui.label(
                        RichText::new(filmstrip_heading(frame.language, position))
                            .size(12.0)
                            .color(colors.muted),
                    );
                });
            }
        });
}

fn render_filmstrip_items_list(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
    current: Option<usize>,
) {
    ScrollArea::horizontal()
        .id_salt("folder_preview_scroll")
        .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let list_response = ui.scope_builder(
                egui::UiBuilder::new().id_salt("folder_preview_list"),
                |ui| {
                    ui.add_enabled_ui(chrome.is_enabled(ChromeControl::NavigateFilmstrip), |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            for item in &frame.filmstrip {
                                render_filmstrip_item(ui, actions, frame.language, item, current);
                            }
                        });
                    });
                },
            );
            list_response
                .response
                .ctx
                .accesskit_node_builder(list_response.response.id, |node| {
                    node.set_role(egui::accesskit::Role::List);
                    node.set_label(frame.text(tr!("Folder previews")));
                });
        });
}

fn render_filmstrip_item(
    ui: &mut egui::Ui,
    actions: &mut Vec<UiAction>,
    language: Language,
    item: &FilmstripItem,
    current: Option<usize>,
) {
    let colors = chrome_colors(ui);
    let selected = current == Some(item.index);
    let border = if selected {
        Stroke::new(2.0, colors.accent)
    } else {
        Stroke::new(1.0, colors.border)
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(86.0, 78.0), Sense::click());
    let fill = if selected {
        with_alpha(colors.accent, 28)
    } else if response.hovered() {
        with_alpha(colors.text, 12)
    } else {
        colors.panel
    };
    let accessibility_label = filmstrip_accessibility_label(language, item);
    response
        .widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), &accessibility_label));
    mark_as_list_item(&response, selected);
    let response = response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(&item.name);
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(7), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(7),
        border,
        egui::StrokeKind::Inside,
    );
    if response.has_focus() {
        painter.rect_stroke(
            rect.shrink(2.0),
            CornerRadius::same(5),
            Stroke::new(2.0, colors.accent),
            egui::StrokeKind::Inside,
        );
    }
    if let Some(texture) = &item.texture {
        let image_rect = rect.shrink(4.0);
        let size = texture.resolution_vec2();
        let scale = (image_rect.width() / size.x).min(image_rect.height() / size.y);
        let draw = Rect::from_center_size(image_rect.center(), size * scale);
        painter.image(
            texture.id(),
            draw,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            format!("{}", item.position),
            ui_font_id(ui, 14.0),
            colors.muted,
        );
    }
    if response.clicked() {
        actions.push(UiAction::NavigateTo(item.index));
    }
}

fn filmstrip_heading(language: Language, position: Option<(usize, usize)>) -> String {
    position.map_or_else(
        || language.text(tr!("Folder previews")).to_owned(),
        |(index, total)| {
            language
                .fill(
                    tr!("Folder previews  {index} of {total}"),
                    &[("index", &index.to_string()), ("total", &total.to_string())],
                )
                .into_string()
        },
    )
}

/// Compact one-based position such as "3 of 12".
fn position_of_total(language: Language, index: usize, total: usize) -> String {
    language
        .fill(
            tr!("{index} of {total}"),
            &[("index", &index.to_string()), ("total", &total.to_string())],
        )
        .into_string()
}

fn filmstrip_accessibility_label(language: Language, item: &FilmstripItem) -> String {
    language
        .fill(
            tr!("image {position}: {name}"),
            &[
                ("position", &item.position.to_string()),
                ("name", &item.name),
            ],
        )
        .into_string()
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn render_loupe_pill(ui: &mut egui::Ui, frame: &UiFrameOwned) {
    let colors = chrome_colors(ui);
    let image_viewport = image_viewport_rect(ui.ctx(), frame);
    let percent = (frame.pixel_scale * 100.0).round().max(1.0) as u32;
    let percent_text = percent.to_string();
    let label = frame
        .language
        .fill(tr!("Loupe {percent}%"), &[("percent", &percent_text)]);
    Area::new(egui::Id::unique("loupe_pill"))
        .fixed_pos(Pos2::new(
            image_viewport.center().x,
            image_viewport.top() + 12.0,
        ))
        .pivot(Align2::CENTER_TOP)
        .constrain_to(image_viewport)
        .interactable(false)
        .fade_in(false)
        .order(egui::Order::Tooltip)
        .show(ui.ctx(), |ui| {
            Frame::new()
                .fill(with_alpha(colors.panel, 232))
                .corner_radius(CornerRadius::same(6))
                .stroke(Stroke::new(1.0, colors.accent))
                .inner_margin(egui::Margin::symmetric(12, 6))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(label.as_str())
                            .size(12.5)
                            .strong()
                            .color(colors.text),
                    );
                });
        });
}

fn render_toast(ui: &mut egui::Ui, toast: &ToastView, frame: &UiFrameOwned) {
    let colors = chrome_colors(ui);
    let image_viewport = image_viewport_rect(ui.ctx(), frame);
    let bottom_clearance = if frame.compare.is_some() {
        84.0
    } else if frame.mosaic.is_some() {
        56.0
    } else {
        12.0
    };
    Area::new(egui::Id::unique("toast"))
        .fixed_pos(Pos2::new(
            image_viewport.center().x,
            image_viewport.bottom() - bottom_clearance,
        ))
        .pivot(Align2::CENTER_BOTTOM)
        .constrain_to(image_viewport)
        .fade_in(false)
        .order(egui::Order::Tooltip)
        .show(ui.ctx(), |ui| {
            ui.set_max_width(
                (image_viewport.width() - 28.0).max(image_viewport.width().min(200.0)),
            );
            Frame::new()
                .fill(with_alpha(colors.panel, 242))
                .corner_radius(CornerRadius::same(8))
                .stroke(Stroke::new(1.0, colors.accent))
                .inner_margin(egui::Margin::symmetric(14, 8))
                .show(ui, |ui| {
                    let response = ui.add(
                        egui::Label::new(RichText::new(&toast.text).size(13.0).color(colors.text))
                            .wrap(),
                    );
                    if !frame.rating.write_busy
                        && toast.announcement == ToastAnnouncement::PoliteStatus
                    {
                        mark_as_polite_status(&response);
                    }
                });
        });
}

fn render_crop_overlay(
    ui: &mut egui::Ui,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
    actions: &mut Vec<UiAction>,
) {
    render_crop_toolbar(ui, frame, chrome, actions);
    render_crop_selection(ui, frame, actions);
}

fn render_crop_toolbar(
    ui: &mut egui::Ui,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
    actions: &mut Vec<UiAction>,
) {
    let colors = chrome_colors(ui);
    let bg_enabled = ui.is_enabled();
    let image_viewport = image_viewport_rect(ui.ctx(), frame);
    let toolbar_width = (image_viewport.width() - 24.0).clamp(240.0, 520.0);
    let toolbar_origin = Pos2::new(image_viewport.center().x, image_viewport.top() + 8.0);

    Area::new(egui::Id::unique("crop_ratios"))
        .fixed_pos(toolbar_origin)
        .pivot(Align2::CENTER_TOP)
        .constrain_to(image_viewport)
        .fade_in(false)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            ui.add_enabled_ui(bg_enabled, |ui| {
                docked_frame(colors)
                    .corner_radius(CornerRadius::same(8))
                    .show(ui, |ui| {
                        ui.set_width(toolbar_width);
                        ui.vertical(|ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(frame.text(tr!("Crop")))
                                        .color(colors.accent)
                                        .strong(),
                                );
                                ui.separator();
                                crop_ratio_picker(ui, frame, actions);
                                crop_guide_controls(ui, frame, actions);
                                let can_swap = match frame.crop_ratio {
                                    crate::crop::CropRatio::Free => false,
                                    crate::crop::CropRatio::Original => frame
                                        .img_size
                                        .is_none_or(|(width, height)| width != height),
                                    crate::crop::CropRatio::Fixed { width, height } => {
                                        width != height
                                    }
                                };
                                if add_shortcut_button(ui, can_swap, frame.text(tr!("Swap")), "X")
                                    .on_hover_text(frame.text(tr!(
                                        "Swap the crop between landscape and portrait"
                                    )))
                                    .on_disabled_hover_text(frame.text(tr!(
                                        "Choose a non-square aspect ratio to swap orientation"
                                    )))
                                    .clicked()
                                {
                                    actions.push(UiAction::SwapCropRatio);
                                }
                                crop_toolbar_commit_buttons(ui, frame, chrome, actions, colors);
                            });
                            crop_straighten_controls(ui, frame, actions, colors);
                            ui.separator();
                            let move_hint = if cfg!(target_os = "macos") {
                                frame.text(tr!(
                                    "Arrows move  |  Shift+Arrows resize  |  Option fine-tunes"
                                ))
                            } else {
                                frame.text(tr!(
                                    "Arrows move  |  Shift+Arrows resize  |  Ctrl fine-tunes"
                                ))
                            };
                            ui.label(RichText::new(move_hint).size(11.0).color(colors.muted));
                            ui.label(
                                RichText::new(frame.text(tr!(
                                    "Drag to redraw  |  X swaps aspect  |  Enter applies  |  Esc cancels"
                                )))
                                .size(11.0)
                                .color(colors.muted),
                            );
                        });
                    });
            });
        });
}

fn fixed_ratio_label(language: Language, width: &str, height: &str) -> String {
    crate::image_info::fixed_ratio_text(language, width, height)
}

fn crop_toolbar_commit_buttons(
    ui: &mut egui::Ui,
    frame: &UiFrameOwned,
    chrome: ChromeViewModel,
    actions: &mut Vec<UiAction>,
    colors: ChromeColors,
) {
    ui.separator();
    let apply = ui.add_enabled(
        chrome.is_enabled(ChromeControl::ApplyCrop),
        egui::Button::new(RichText::new(frame.text(tr!("Apply"))).color(colors.accent_ink))
            .fill(colors.accent),
    );
    apply.ctx.accesskit_node_builder(apply.id, |node| {
        node.set_keyboard_shortcut("Enter");
    });
    if apply.clicked() {
        actions.push(UiAction::ApplyCrop);
    }
    let cancel = ui.button(frame.text(tr!("Cancel")));
    cancel.ctx.accesskit_node_builder(cancel.id, |node| {
        node.set_keyboard_shortcut("Esc");
    });
    if cancel.clicked() {
        actions.push(UiAction::CancelCrop);
    }
}

fn crop_straighten_controls(
    ui: &mut egui::Ui,
    frame: &UiFrameOwned,
    actions: &mut Vec<UiAction>,
    colors: ChromeColors,
) {
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(frame.text(tr!("Straighten")))
                .size(12.0)
                .color(colors.muted),
        );
        let mut angle = frame.crop_straighten_degrees.clamp(
            -crate::crop::MAX_STRAIGHTEN_DEGREES,
            crate::crop::MAX_STRAIGHTEN_DEGREES,
        );
        let prev_slider_width = ui.spacing().slider_width;
        ui.spacing_mut().slider_width = 140.0;
        let slider = ui
            .add(
                egui::Slider::new(
                    &mut angle,
                    -crate::crop::MAX_STRAIGHTEN_DEGREES..=crate::crop::MAX_STRAIGHTEN_DEGREES,
                )
                .step_by(0.1)
                .fixed_decimals(1)
                .suffix("\u{00B0}"),
            )
            .on_hover_text(frame.text(tr!("Rotate the horizon up to 45 degrees")));
        ui.spacing_mut().slider_width = prev_slider_width;
        slider.widget_info(|| {
            WidgetInfo::slider(
                ui.is_enabled(),
                f64::from(angle),
                frame.text(tr!("Horizon straighten")),
            )
        });
        if slider.changed() {
            actions.push(UiAction::SetCropStraighten(angle));
        }
        let reset = ui
            .add_enabled(
                angle.abs() >= 0.05,
                egui::Button::new(frame.text(tr!("Reset"))),
            )
            .on_hover_text(frame.text(tr!("Reset straighten angle to zero")));
        if reset.clicked() {
            actions.push(UiAction::ResetCropStraighten);
        }
    });
}

fn crop_guide_controls(ui: &mut egui::Ui, frame: &UiFrameOwned, actions: &mut Vec<UiAction>) {
    let label = frame
        .language
        .fill(
            tr!("Guide: {guide}"),
            &[("guide", frame.text(frame.crop_guide.label()))],
        )
        .into_string();
    ui.menu_button(label, |ui| {
        ui.set_min_width(180.0);
        for guide in crate::guides::CompositionGuide::ALL {
            let entry = frame.text(guide.label());
            if ui.radio(frame.crop_guide == guide, entry).clicked() {
                actions.push(UiAction::SetCropGuide(guide));
                ui.close();
            }
        }
    })
    .response
    .on_hover_text(frame.text(tr!(
        "Choose an overlay guide for framing or cropping (K to cycle, Shift+K to flip)"
    )));
    if frame.crop_guide.supports_orientation()
        && ui
            .button(frame.text(tr!("Flip guide")))
            .on_hover_text(frame.text(tr!(
                "Flip the active composition guide orientation clockwise (Shift+K)"
            )))
            .clicked()
    {
        actions.push(UiAction::FlipGuideOrientation);
    }
}

fn crop_ratio_menu_label(frame: &UiFrameOwned) -> String {
    let ratio = match frame.crop_ratio {
        crate::crop::CropRatio::Free => frame.text(tr!("Free")).to_owned(),
        crate::crop::CropRatio::Original => frame.text(tr!("Original")).to_owned(),
        crate::crop::CropRatio::Fixed { width, height } => {
            let width = width.to_string();
            let height = height.to_string();
            fixed_ratio_label(frame.language, &width, &height)
        }
    };
    frame
        .language
        .fill(tr!("Aspect: {ratio}"), &[("ratio", &ratio)])
        .into_string()
}

fn custom_ratio_width_mark(language: Language) -> &'static str {
    language.text(tr!("W"))
}

fn custom_ratio_height_mark(language: Language) -> &'static str {
    language.text(tr!(":  H"))
}

fn landscape_ratio_choices(language: Language) -> [(crate::crop::CropRatio, String); 5] {
    [
        (
            crate::crop::CropRatio::THREE_TWO,
            fixed_ratio_label(language, "3", "2"),
        ),
        (
            crate::crop::CropRatio::FOUR_THREE,
            fixed_ratio_label(language, "4", "3"),
        ),
        (
            crate::crop::CropRatio::FIVE_FOUR,
            fixed_ratio_label(language, "5", "4"),
        ),
        (
            crate::crop::CropRatio::FIVE_THREE,
            fixed_ratio_label(language, "5", "3"),
        ),
        (
            crate::crop::CropRatio::SIXTEEN_NINE,
            fixed_ratio_label(language, "16", "9"),
        ),
    ]
}

fn portrait_ratio_choices(language: Language) -> [(crate::crop::CropRatio, String); 5] {
    [
        (
            crate::crop::CropRatio::TWO_THREE,
            fixed_ratio_label(language, "2", "3"),
        ),
        (
            crate::crop::CropRatio::THREE_FOUR,
            fixed_ratio_label(language, "3", "4"),
        ),
        (
            crate::crop::CropRatio::FOUR_FIVE,
            fixed_ratio_label(language, "4", "5"),
        ),
        (
            crate::crop::CropRatio::THREE_FIVE,
            fixed_ratio_label(language, "3", "5"),
        ),
        (
            crate::crop::CropRatio::NINE_SIXTEEN,
            fixed_ratio_label(language, "9", "16"),
        ),
    ]
}

fn crop_ratio_picker(ui: &mut egui::Ui, frame: &UiFrameOwned, actions: &mut Vec<UiAction>) {
    let colors = chrome_colors(ui);
    let label = crop_ratio_menu_label(frame);
    ui.menu_button(label, |ui| {
        ui.set_min_width(292.0);
        let mut current = frame.crop_ratio;

        for (ratio, label) in [
            (crate::crop::CropRatio::Free, frame.text(tr!("Free"))),
            (
                crate::crop::CropRatio::Original,
                frame.text(tr!("Original")),
            ),
            (
                crate::crop::CropRatio::SQUARE,
                frame.text(tr!("1:1  Square")),
            ),
        ] {
            if ui.selectable_value(&mut current, ratio, label).clicked() {
                actions.push(UiAction::SetCropRatio(current));
                ui.close();
            }
        }

        ui.separator();
        ui.label(
            RichText::new(frame.text(tr!("Landscape")))
                .size(11.0)
                .color(colors.muted),
        );
        ui.horizontal(|ui| {
            for (ratio, label) in landscape_ratio_choices(frame.language) {
                if ui.selectable_value(&mut current, ratio, label).clicked() {
                    actions.push(UiAction::SetCropRatio(current));
                    ui.close();
                }
            }
        });

        ui.label(
            RichText::new(frame.text(tr!("Portrait")))
                .size(11.0)
                .color(colors.muted),
        );
        ui.horizontal(|ui| {
            for (ratio, label) in portrait_ratio_choices(frame.language) {
                if ui.selectable_value(&mut current, ratio, label).clicked() {
                    actions.push(UiAction::SetCropRatio(current));
                    ui.close();
                }
            }
        });

        ui.separator();
        ui.label(
            RichText::new(frame.text(tr!("Custom ratio")))
                .size(11.0)
                .color(colors.muted),
        );
        let (mut custom_width, mut custom_height) = frame.custom_crop_ratio;
        ui.horizontal(|ui| {
            ui.label(custom_ratio_width_mark(frame.language));
            let width_changed = ui
                .add(
                    egui::DragValue::new(&mut custom_width)
                        .range(1..=999)
                        .speed(1),
                )
                .on_hover_text(frame.text(tr!("Custom ratio width")))
                .changed();
            ui.label(custom_ratio_height_mark(frame.language));
            let height_changed = ui
                .add(
                    egui::DragValue::new(&mut custom_height)
                        .range(1..=999)
                        .speed(1),
                )
                .on_hover_text(frame.text(tr!("Custom ratio height")))
                .changed();
            if width_changed || height_changed {
                actions.push(UiAction::SetCustomCropRatio(custom_width, custom_height));
            }
            if ui.button(frame.text(tr!("Use"))).clicked() {
                actions.push(UiAction::SetCustomCropRatio(custom_width, custom_height));
                actions.push(UiAction::SetCropRatio(crate::crop::CropRatio::fixed(
                    custom_width,
                    custom_height,
                )));
                ui.close();
            }
        });
    });
}

/// The picture is painted by the GPU canvas, outside egui, so without this node
/// a screen reader finds menus and panels but no image. The node covers the
/// image viewport, is named by the presented file, and describes its pixel
/// size. It takes no input, so pointer and keyboard handling stay with the
/// canvas.
fn expose_image_canvas(ctx: &egui::Context, frame: &UiFrameOwned) {
    let Some(path) = frame.file_path.as_deref() else {
        return;
    };
    let name = crate::prefetch::privacy_safe_file_name(std::path::Path::new(path));
    let viewport = image_viewport_rect(ctx, frame);
    ctx.accesskit_node_builder(egui::Id::unique(IMAGE_CANVAS_NODE), |node| {
        node.set_role(egui::accesskit::Role::Image);
        node.set_label(name);
        if let Some((width, height)) = frame.img_size {
            node.set_description(pixel_size_label(
                frame.language,
                frame.embedded_preview,
                width,
                height,
            ));
        }
        node.set_bounds(egui::accesskit::Rect {
            x0: viewport.min.x.into(),
            y0: viewport.min.y.into(),
            x1: viewport.max.x.into(),
            y1: viewport.max.y.into(),
        });
    });
}

fn image_viewport_rect(ctx: &egui::Context, frame: &UiFrameOwned) -> Rect {
    frame.image_viewport.map_or_else(
        || ctx.content_rect(),
        |[left, top, right, bottom]| {
            Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, bottom))
        },
    )
}

fn render_crop_selection(ui: &mut egui::Ui, frame: &UiFrameOwned, actions: &mut Vec<UiAction>) {
    let colors = chrome_colors(ui);
    if let Some([x0, y0, x1, y1]) = frame.crop_screen {
        let rect = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
        let image_viewport = image_viewport_rect(ui.ctx(), frame);
        let painter = ui
            .ctx()
            .layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("crop_draw"),
            ))
            .with_clip_rect(image_viewport);
        painter.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(3.0, with_alpha(colors.panel, 220)),
            egui::StrokeKind::Outside,
        );
        painter.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.5, colors.text),
            egui::StrokeKind::Outside,
        );
        paint_composition_guide(
            &painter,
            rect,
            frame.crop_guide,
            frame.guide_orientation,
            colors,
        );

        render_crop_handles(
            ui,
            &painter,
            rect,
            frame.language,
            frame.space_held,
            actions,
        );
        if let (Some((image_width, image_height)), Some(crop_uv)) = (frame.img_size, frame.crop_uv)
        {
            render_crop_dimensions_and_move(
                ui,
                &painter,
                frame.language,
                CropMoveOverlay {
                    rect,
                    image_viewport,
                    image_size: (image_width, image_height),
                    crop_uv,
                    swap_axes: frame.crop_swaps_axes,
                    crop_ratio: frame.crop_ratio,
                    straighten_degrees: frame.crop_straighten_effective_degrees,
                    pan_override: frame.space_held,
                },
                actions,
            );
        }
    }
}

fn render_view_composition_guide(ui: &mut egui::Ui, frame: &UiFrameOwned, colors: ChromeColors) {
    let Some([x0, y0, x1, y1]) = frame.image_screen_rect else {
        return;
    };
    let rect = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
    if rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    let image_viewport = image_viewport_rect(ui.ctx(), frame);
    let painter = ui
        .ctx()
        .layer_painter(egui::LayerId::new(
            egui::Order::Background,
            egui::Id::unique("view_guide_overlay"),
        ))
        .with_clip_rect(image_viewport);
    paint_composition_guide(
        &painter,
        rect,
        frame.view_guide,
        frame.guide_orientation,
        colors,
    );
}

fn paint_composition_guide(
    painter: &egui::Painter,
    rect: Rect,
    guide: crate::guides::CompositionGuide,
    orientation: crate::guides::GuideOrientation,
    colors: ChromeColors,
) {
    let geometry =
        crate::guides::compute_guide_geometry(guide, orientation, rect.width(), rect.height());
    let map = |pt: [f32; 2]| Pos2::new(rect.min.x + pt[0], rect.min.y + pt[1]);
    let halo = Stroke::new(2.2, with_alpha(colors.panel, 110));
    let subtle_halo = Stroke::new(1.6, with_alpha(colors.panel, 70));
    let primary = Stroke::new(1.1, with_alpha(colors.text, 185));
    let subtle = Stroke::new(0.85, with_alpha(colors.text, 110));
    for (a, b) in geometry.subtle_lines {
        let p0 = map(a);
        let p1 = map(b);
        painter.line_segment([p0, p1], subtle_halo);
        painter.line_segment([p0, p1], subtle);
    }
    for (a, b) in geometry.primary_lines {
        let p0 = map(a);
        let p1 = map(b);
        painter.line_segment([p0, p1], halo);
        painter.line_segment([p0, p1], primary);
    }
    for curve in geometry.curves {
        let mapped: Vec<Pos2> = curve.into_iter().map(map).collect();
        if mapped.len() >= 2 {
            painter.add(egui::Shape::line(mapped.clone(), halo));
            painter.add(egui::Shape::line(mapped, primary));
        }
    }
}

#[derive(Clone, Copy)]
struct CropMoveOverlay {
    rect: Rect,
    image_viewport: Rect,
    image_size: (u32, u32),
    crop_uv: [f32; 4],
    swap_axes: bool,
    crop_ratio: crate::crop::CropRatio,
    straighten_degrees: f32,
    pan_override: bool,
}

fn crop_dimension_label(language: Language, width: u32, height: u32) -> String {
    let width = width.to_string();
    let height = height.to_string();
    language
        .fill(
            tr!("{width} × {height} px"),
            &[("width", width.as_str()), ("height", height.as_str())],
        )
        .into_string()
}

fn render_crop_dimensions_and_move(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    language: Language,
    overlay: CropMoveOverlay,
    actions: &mut Vec<UiAction>,
) {
    let colors = chrome_colors(ui);
    let rect = overlay.rect;
    let image_viewport = overlay.image_viewport;
    let pan_override = overlay.pan_override;
    let Some((pixel_x, pixel_y, pixel_width, pixel_height)) = crop_pixel_bounds(
        overlay.image_size,
        overlay.crop_uv,
        overlay.swap_axes,
        overlay.crop_ratio,
        overlay.straighten_degrees,
    ) else {
        return;
    };
    let label = crop_dimension_label(language, pixel_width, pixel_height);
    let galley = painter.layout_no_wrap(label, ui_font_id(ui, 12.0), colors.text);
    let label_size = galley.size() + Vec2::new(12.0, 8.0);
    let below = rect.center_bottom() + Vec2::new(0.0, 20.0);
    let above = rect.center_top() - Vec2::new(0.0, 20.0);
    let center = if below.y + label_size.y * 0.5 <= image_viewport.bottom() {
        below
    } else {
        above
    };
    let center_x = if image_viewport.width() > label_size.x {
        center.x.clamp(
            image_viewport.left() + label_size.x * 0.5,
            image_viewport.right() - label_size.x * 0.5,
        )
    } else {
        image_viewport.center().x
    };
    let center_y = if image_viewport.height() > label_size.y {
        center.y.clamp(
            image_viewport.top() + label_size.y * 0.5,
            image_viewport.bottom() - label_size.y * 0.5,
        )
    } else {
        image_viewport.center().y
    };
    let label_rect = Rect::from_center_size(Pos2::new(center_x, center_y), label_size);
    painter.rect_filled(
        label_rect,
        CornerRadius::same(5),
        with_alpha(colors.panel, 242),
    );
    painter.galley(
        label_rect.center() - galley.size() * 0.5,
        galley,
        colors.text,
    );

    let drag_rect = rect.shrink(10.0).intersect(image_viewport);
    let can_drag = drag_rect.is_positive();
    let semantic_rect = if can_drag {
        drag_rect
    } else {
        rect.intersect(image_viewport)
    };
    if !semantic_rect.is_positive() {
        return;
    }
    if pan_override {
        return;
    }
    let response = ui.interact(
        semantic_rect,
        egui::Id::unique("crop_rect_sense"),
        if can_drag {
            Sense::drag()
        } else {
            Sense::hover()
        },
    );
    let response = if can_drag {
        response.on_hover_cursor(CursorIcon::Grab)
    } else {
        response
    };
    if can_drag
        && response.dragged()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let delta = response.drag_delta();
        if delta != Vec2::ZERO {
            actions.push(UiAction::MoveCrop {
                pointer: [pointer.x, pointer.y],
                delta: [delta.x, delta.y],
            });
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    }
    let accessibility_label = crop_accessibility_label(
        language,
        (pixel_x, pixel_y, pixel_width, pixel_height),
        can_drag,
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Pane, ui.is_enabled(), &accessibility_label));
}

fn crop_accessibility_label(
    language: Language,
    bounds: (u32, u32, u32, u32),
    can_drag: bool,
) -> String {
    let (pixel_x, pixel_y, pixel_width, pixel_height) = bounds;
    let template = if can_drag {
        tr!(
            "Crop selection: {width} by {height} output pixels, source starts at x {x}, y {y}. Drag inside to move. Arrow keys move; Shift plus Arrow keys resize."
        )
    } else {
        tr!(
            "Crop selection: {width} by {height} output pixels, source starts at x {x}, y {y}. Arrow keys move; Shift plus Arrow keys resize."
        )
    };
    language
        .fill(
            template,
            &[
                ("width", &pixel_width.to_string()),
                ("height", &pixel_height.to_string()),
                ("x", &pixel_x.to_string()),
                ("y", &pixel_y.to_string()),
            ],
        )
        .into_string()
}

fn crop_pixel_bounds(
    image_size: (u32, u32),
    crop_uv: [f32; 4],
    swap_axes: bool,
    crop_ratio: crate::crop::CropRatio,
    straighten_degrees: f32,
) -> Option<(u32, u32, u32, u32)> {
    let source_ratio = crate::crop::crop_ratio_for_source(crop_ratio, i32::from(swap_axes));
    let pixel = crate::crop::quantized_crop_pixel_rect_for_straighten(
        crop_uv,
        image_size.0,
        image_size.1,
        source_ratio,
        straighten_degrees,
    )?;
    let (output_width, output_height) = if swap_axes {
        (pixel.height, pixel.width)
    } else {
        (pixel.width, pixel.height)
    };
    Some((pixel.x, pixel.y, output_width, output_height))
}

fn render_crop_handles(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    language: Language,
    pan_override: bool,
    actions: &mut Vec<UiAction>,
) {
    let colors = chrome_colors(ui);
    let centers = [
        (
            rect.left_top(),
            CursorIcon::ResizeNwSe,
            tr!("Resize crop from top left"),
        ),
        (
            rect.center_top(),
            CursorIcon::ResizeVertical,
            tr!("Resize crop from top"),
        ),
        (
            rect.right_top(),
            CursorIcon::ResizeNeSw,
            tr!("Resize crop from top right"),
        ),
        (
            rect.right_center(),
            CursorIcon::ResizeHorizontal,
            tr!("Resize crop from right"),
        ),
        (
            rect.right_bottom(),
            CursorIcon::ResizeNwSe,
            tr!("Resize crop from bottom right"),
        ),
        (
            rect.center_bottom(),
            CursorIcon::ResizeVertical,
            tr!("Resize crop from bottom"),
        ),
        (
            rect.left_bottom(),
            CursorIcon::ResizeNeSw,
            tr!("Resize crop from bottom left"),
        ),
        (
            rect.left_center(),
            CursorIcon::ResizeHorizontal,
            tr!("Resize crop from left"),
        ),
    ];
    for (index, (center, cursor, name)) in centers.into_iter().enumerate() {
        let visual = Rect::from_center_size(center, Vec2::splat(6.0));
        painter.rect_filled(visual, CornerRadius::same(1), colors.text);
        painter.rect_stroke(
            visual,
            CornerRadius::same(1),
            Stroke::new(1.0, colors.accent_ink),
            egui::StrokeKind::Outside,
        );
        if pan_override {
            continue;
        }
        let hit_rect = Rect::from_center_size(center, Vec2::splat(20.0));
        let response = ui
            .interact(
                hit_rect,
                egui::Id::unique(("crop_handle", index)),
                // Pointer only. Keyboard users move and resize the crop from
                // the crop pane, whose name states those keys, so a handle is
                // neither a Tab stop nor a node that cannot be activated.
                Sense::DRAG,
            )
            .on_hover_cursor(cursor);
        response.widget_info(|| {
            WidgetInfo::labeled(Role::Button, ui.is_enabled(), language.text(name))
        });
        response.ctx.accesskit_node_builder(response.id, |node| {
            node.set_hidden();
        });
        if response.dragged()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            actions.push(UiAction::ResizeCrop {
                handle_center: [center.x, center.y],
                pointer: [pointer.x, pointer.y],
            });
        }
    }
}

fn apply_cursor(ui: &mut egui::Ui, frame: &UiFrameOwned) {
    if !ui.is_enabled() || ui.ctx().is_pointer_over_egui() {
        return;
    }
    let cursor = match canvas_tool(frame.is_cropping, frame.dock.heal_active, frame.space_held) {
        CanvasTool::Pan if frame.is_panning => CursorIcon::Grabbing,
        CanvasTool::Pan => CursorIcon::Grab,
        CanvasTool::Crop | CanvasTool::SpotHeal => CursorIcon::Crosshair,
    };
    ui.ctx().set_cursor_icon(cursor);
}

#[cfg(test)]
mod tests {
    #[test]
    fn observed_frame_dimensions_preserve_input_and_follow_dpi_and_minimize() {
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Text("path5".into()));
        input.focused = false;
        let prepared = super::prepare_frame_input(input, (1200, 900), 2.0, 1.5, 3.25);
        assert_eq!(prepared.time, Some(3.25));
        assert_eq!(
            prepared.screen_rect.unwrap().size(),
            egui::Vec2::new(400.0, 300.0)
        );
        assert_eq!(prepared.events, vec![egui::Event::Text("path5".into())]);
        assert!(!prepared.focused);
        assert_eq!(prepared.viewport_id, egui::ViewportId::ROOT);
        assert_eq!(
            prepared.viewports[&egui::ViewportId::ROOT].native_pixels_per_point,
            Some(2.0)
        );
        let minimized = super::prepare_frame_input(prepared, (0, 0), 2.0, 1.5, 4.0);
        assert_eq!(minimized.screen_rect, None);
        let restored = super::prepare_frame_input(minimized, (800, 600), 1.0, 1.0, 5.0);
        assert_eq!(
            restored.screen_rect.unwrap().size(),
            egui::Vec2::new(800.0, 600.0)
        );
        assert_eq!(
            restored.viewports[&egui::ViewportId::ROOT].native_pixels_per_point,
            Some(1.0)
        );
    }

    use super::Language;
    use super::{
        APPEARANCE_SCOPE_HELP, COPY_IMAGE_HELP, CROP_RECOVERY_STATUS, ChromeControl, ComparePaneUi,
        CompareUiState, DockInput, DockSide, FilmstripItem, LOCAL_PRIVACY_SUMMARY, MosaicCell,
        MosaicLoadState, MosaicUiState, OPEN_WITH_HELP, PREVIEW_RECOVERY_STATUS, PageUiInfo,
        SAVE_RECOVERY_STATUS, TOP_BAR_HEIGHT, TOP_STATUS_COMPACT_MAX_WIDTH, TOP_STATUS_MAX_WIDTH,
        UiAction, UiFrameOwned, actions_owned_by_modal, add_top_status_with_external_edit,
        appearance_menu, chrome_colors_for, compare_status, context_tool_button, crop_pixel_bounds,
        folder_sort_menu, image_open_status, menu_tool_button, mosaic_status, panels_menu,
        rating_filter_menu, rating_menu, render, retry_open_label, top_toast_max_width,
        undo_trash_menu_item,
    };
    use super::{TOP_PAGE_NEXT_GLYPH, TOP_PAGE_PREVIOUS_GLYPH, ToastAnnouncement, ToastView};
    use super::{path_input_has_focus, render_path_entry, render_save_path_entry};
    use crate::locale::tr;

    fn visual_toast(text: &str) -> ToastView {
        ToastView {
            text: text.to_owned(),
            announcement: ToastAnnouncement::Visual,
        }
    }

    fn relative_luminance(color: egui::Color32) -> f64 {
        fn linear(channel: u8) -> f64 {
            let value = f64::from(channel) / 255.0;
            if value <= 0.040_45 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        }

        let [red, green, blue, _] = color.to_array();
        0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue)
    }

    fn contrast_ratio(first: egui::Color32, second: egui::Color32) -> f64 {
        let first = relative_luminance(first);
        let second = relative_luminance(second);
        let (lighter, darker) = if first >= second {
            (first, second)
        } else {
            (second, first)
        };
        (lighter + 0.05) / (darker + 0.05)
    }

    fn accessibility_test_rating() -> super::RatingUiState {
        super::RatingUiState {
            state: crate::ratings::RatingState::Unrated,
            capability: crate::ratings::RatingWriteCapability::WritableJpeg,
            filter: crate::ratings::RatingFilter::All,
            write_busy: false,
            recovery_unsettled: false,
            discovery_busy: false,
            outside_filter: false,
            visible_position: None,
            match_count: 2,
            current_catalog_index: Some(0),
            folder_count: 2,
            rated_count: 0,
            pending_disclosure: None,
        }
    }

    fn accessibility_test_dock() -> DockInput {
        DockInput {
            has_image: true,
            has_multiple_images: true,
            show_tools: true,
            tools_expanded: true,
            tools_side: DockSide::Left,
            show_filmstrip: true,
            filmstrip_expanded: true,
            show_image_info: true,
            image_info_side: DockSide::Right,
            heal_active: false,
            immersive: false,
        }
    }

    fn accessibility_test_filmstrip() -> Vec<FilmstripItem> {
        vec![
            FilmstripItem {
                index: 0,
                position: 1,
                name: "current.png".to_owned(),
                texture: None,
            },
            FilmstripItem {
                index: 1,
                position: 2,
                name: "second.png".to_owned(),
                texture: None,
            },
        ]
    }

    #[allow(
        clippy::too_many_lines,
        reason = "struct literal fixture initializing every UiFrameOwned field"
    )]
    fn accessibility_test_frame() -> UiFrameOwned {
        UiFrameOwned {
            dock: accessibility_test_dock(),
            retain_exif: false,
            cap_fit_at_actual_size: false,
            advance_after_rating: false,
            pair_raw_jpeg: false,
            paired_raw_twin_name: None,
            hidden_raw_twin_count: 0,
            background_override: crate::theme::ImageBackground::ThemeDefault,
            has_transparency: false,
            reduced_preview: false,
            theme_preference: crate::theme::Preference::System,
            theme_mode: crate::theme::Mode::Dark,
            show_about: false,
            show_keyboard_shortcuts: false,
            show_update: false,
            show_preferences: false,
            show_file_associations: false,
            print: None,
            folder_sort: crate::fs::FolderSort::Latest,
            language_preference: crate::locale::Preference::System,
            language: crate::locale::Language::English,
            rating: accessibility_test_rating(),
            pending_rating_disclosure_name: None,
            external_edit_pending: false,
            source_gone: false,
            file_path: Some("C:/photos/current.png".to_owned()),
            selected_file_name: Some("current.png".to_owned()),
            open_path_text: String::new(),
            open_path_error: None,
            save_path_text: String::new(),
            save_path_error: None,
            img_size: Some((1920, 1080)),
            embedded_preview: false,
            animation: None,
            pages: None,
            details: None,
            color_profile: Some(crate::decode::ColorProfileStatus::AssumedSrgb),
            decode_proof: None,
            display_output: crate::display_state::DisplayOutputStatus::SrgbFallback,
            is_cropping: false,
            crop_ratio: crate::crop::CropRatio::Free,
            custom_crop_ratio: (3, 5),
            heal_supported: true,
            heal_busy: false,
            heal_painting: false,
            heal_brush_radius: 18,
            heal_feather_percent: crate::heal::DEFAULT_FEATHER_PERCENT,
            heal_source: Some((0, 4)),
            has_undo_edit: false,
            has_redo_edit: false,
            has_undo_trash: true,
            has_unsaved_pixel_edits: false,
            restore_recovery_unsettled: false,
            removal_recovery_unsettled: false,
            is_panning: false,
            space_held: false,
            is_loading: false,
            is_opening: false,
            load_error: None,
            decoder_detail: None,
            load_retry_allowed: true,
            save_busy: false,
            print_busy: false,
            resize_busy: false,
            resize: None,
            crop_guide: crate::guides::CompositionGuide::RuleOfThirds,
            view_guide: crate::guides::CompositionGuide::Off,
            guide_orientation: crate::guides::GuideOrientation::default(),
            histogram: None,
            clipping_zebras: false,
            focus_peaking: false,
            loupe_active: false,
            image_screen_rect: None,
            copy_busy: false,
            save_overwrite_pending: false,
            save_recovery_unsettled: false,
            crop_busy: false,
            crop_recovery_unsettled: false,
            preview_recovery_unsettled: false,
            preview_load_retry_blocked: false,
            curation_status: None,
            trash_move_busy: false,
            curation_recovery_status: None,
            folder_scan_busy: false,
            source_verification_busy: false,
            playlist_pos: Some((1, 2)),
            pixel_scale: 1.0,
            toast: None,
            mosaic: None,
            compare: None,
            filmstrip: accessibility_test_filmstrip(),
            crop_screen: None,
            crop_uv: None,
            crop_straighten_degrees: 0.0,
            crop_straighten_effective_degrees: 0.0,
            crop_swaps_axes: false,
            image_viewport: Some([64.0, 40.0, 896.0, 688.0]),
            heal_stroke_screen: Vec::new(),
            heal_cursor_screen: None,
            heal_brush_screen_radius: 0.0,
            context_menu_pos: None,
        }
    }

    fn control_enabled(frame: &UiFrameOwned, control: ChromeControl) -> bool {
        frame.chrome_view_model().is_enabled(control)
    }

    #[test]
    fn filmstrip_labels_use_projection_position_but_navigation_uses_catalog_index() {
        let item = FilmstripItem {
            index: 8,
            position: 2,
            name: "rated.jpg".to_owned(),
            texture: None,
        };

        assert_eq!(
            super::filmstrip_accessibility_label(Language::English, &item),
            "image 2: rated.jpg"
        );
        assert_eq!(item.index, 8);
    }

    #[test]
    fn trash_undo_copy_reports_availability_without_batch_counts() {
        let mut frame = accessibility_test_frame();
        frame.has_undo_trash = false;
        let unavailable = frame.chrome_view_model().undo_trash();
        assert_eq!(
            unavailable.help,
            "No safely recoverable Trash action is available."
        );
        assert_eq!(unavailable.accessibility_label, "Undo Trash");

        frame.has_undo_trash = true;
        let available = frame.chrome_view_model().undo_trash();
        assert_eq!(
            available.help,
            "Restores the latest safely recoverable Trash action. It may belong to another folder."
        );
        assert_eq!(
            available.accessibility_label,
            "Undo Trash. Restores the latest safely recoverable Trash action. It may belong to another folder."
        );

        frame.restore_recovery_unsettled = true;
        let unsettled = frame.chrome_view_model().undo_trash();
        assert_eq!(
            unsettled.help,
            "Trash restore state is not settled. Follow the current status or recovery guidance before using Undo Trash."
        );
        assert_eq!(
            unsettled.accessibility_label,
            "Undo Trash. Trash restore state is not settled. Follow the current status or recovery guidance before using Undo Trash."
        );
    }

    #[test]
    fn trash_undo_label_fits_its_menu_and_accessibility_node() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let frame = accessibility_test_frame();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(238.0, 80.0),
            )),
            ..egui::RawInput::default()
        };

        let output = run_frame(&context, input, |ui| {
            let mut actions = Vec::new();
            undo_trash_menu_item(ui, &mut actions, frame.chrome_view_model());
            assert!(actions.is_empty());
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let node = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| {
                node.label()
                    == Some(
                        "Undo Trash. Restores the latest safely recoverable Trash action. It may belong to another folder.",
                    )
            })
            .expect("Undo Trash action");

        assert_eq!(node.role(), egui::accesskit::Role::Button);
        assert!(!node.is_disabled());
        let bounds = node.bounds().expect("Undo Trash action bounds");
        assert!(bounds.x0 >= 0.0 && bounds.x1 <= 238.0);
        assert!(bounds.y0 >= 0.0 && bounds.y1 <= 80.0);
    }

    #[test]
    fn uncertain_removal_disables_both_delete_controls_but_keeps_the_prior_undo() {
        let mut frame = accessibility_test_frame();
        assert!(control_enabled(&frame, ChromeControl::PermanentDelete));
        frame.removal_recovery_unsettled = true;
        assert!(!control_enabled(&frame, ChromeControl::MoveToTrash));
        assert!(!control_enabled(&frame, ChromeControl::PermanentDelete));
        assert!(control_enabled(&frame, ChromeControl::UndoTrash));
        assert!(control_enabled(&frame, ChromeControl::Resize));
        assert!(
            frame
                .chrome_view_model()
                .undo_trash()
                .help
                .contains("latest safely recoverable")
        );
    }

    #[test]
    fn trash_and_restore_are_disabled_during_conflicting_visible_work() {
        let mut frame = accessibility_test_frame();
        assert!(control_enabled(&frame, ChromeControl::MoveToTrash));
        assert!(control_enabled(&frame, ChromeControl::UndoTrash));

        frame.restore_recovery_unsettled = true;
        assert!(control_enabled(&frame, ChromeControl::EditTransform));
        assert!(!control_enabled(&frame, ChromeControl::MoveToTrash));
        assert!(control_enabled(&frame, ChromeControl::UndoTrash));
        frame.restore_recovery_unsettled = false;

        frame.is_loading = true;
        assert!(!control_enabled(&frame, ChromeControl::MoveToTrash));
        assert!(!control_enabled(&frame, ChromeControl::UndoTrash));
        frame.is_loading = false;
        frame.crop_busy = true;
        assert!(!control_enabled(&frame, ChromeControl::MoveToTrash));
        assert!(!control_enabled(&frame, ChromeControl::UndoTrash));
        frame.crop_busy = false;
        frame.save_busy = true;
        assert!(!control_enabled(&frame, ChromeControl::MoveToTrash));
        assert!(!control_enabled(&frame, ChromeControl::UndoTrash));
        frame.save_busy = false;
        frame.heal_busy = true;
        assert!(!control_enabled(&frame, ChromeControl::MoveToTrash));
        assert!(!control_enabled(&frame, ChromeControl::UndoTrash));
        frame.heal_busy = false;
        frame.dock.heal_active = true;
        assert!(!control_enabled(&frame, ChromeControl::EditTransform));
        assert!(!control_enabled(&frame, ChromeControl::UndoTrash));
        frame.dock.heal_active = false;
        frame.is_cropping = true;
        assert!(control_enabled(&frame, ChromeControl::EditTransform));
        assert!(!control_enabled(&frame, ChromeControl::UndoTrash));
        frame.is_cropping = false;
        frame.folder_scan_busy = true;
        assert!(!control_enabled(&frame, ChromeControl::UndoTrash));
        frame.folder_scan_busy = false;
        frame.curation_status = Some("Restoring 1 file from Trash...".to_owned());
        assert!(!control_enabled(&frame, ChromeControl::UndoTrash));
        assert!(!control_enabled(&frame, ChromeControl::EditTransform));
    }

    #[test]
    fn rating_discovery_keeps_writes_and_filter_cancellation_available() {
        let mut frame = accessibility_test_frame();
        frame.rating.discovery_busy = true;

        assert!(control_enabled(&frame, ChromeControl::RatingChoice));
        assert!(control_enabled(&frame, ChromeControl::RatingMenu));
        assert!(control_enabled(&frame, ChromeControl::RatingFilterMenu));
    }

    #[test]
    fn active_curation_is_a_polite_status_and_disables_conflicting_surface_actions() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        let status = "Restoring 1 file from Trash...";
        frame.curation_status = Some(status.to_owned());
        frame.context_menu_pos = Some([100.0, 100.0]);
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let nodes = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .collect::<Vec<_>>();

        assert!(nodes.iter().any(|node| {
            node.role() == egui::accesskit::Role::Label
                && node.value() == Some(status)
                && node.live() == Some(egui::accesskit::Live::Polite)
        }));
        for label in [
            "image 1: current.png",
            "image 2: second.png",
            "Spot Heal (J)",
            "Crop (C)",
        ] {
            let node = nodes
                .iter()
                .find(|node| node.label() == Some(label))
                .unwrap_or_else(|| panic!("missing curation control: {label}"));
            assert!(
                node.is_disabled(),
                "curation control stayed enabled: {label}"
            );
        }
        let inspection_control = nodes
            .iter()
            .find(|node| node.label() == Some("Collapse folder previews"))
            .expect("missing non-mutating folder preview control");
        assert!(
            !inspection_control.is_disabled(),
            "non-mutating folder preview control was disabled"
        );

        let empty_context = egui::Context::default();
        empty_context.enable_accesskit();
        frame.dock.has_image = false;
        frame.file_path = None;
        frame.playlist_pos = None;
        frame.filmstrip.clear();
        let empty_output = run_frame(&empty_context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let empty_update = empty_output
            .platform_output
            .accesskit_update
            .expect("empty-state AccessKit update should be generated");
        for label in ["Open File", "Open Folder"] {
            let node = empty_update
                .nodes
                .iter()
                .map(|(_, node)| node)
                .find(|node| node.label() == Some(label))
                .unwrap_or_else(|| panic!("missing empty-state curation control: {label}"));
            assert!(
                node.is_disabled(),
                "curation control stayed enabled: {label}"
            );
        }
    }

    #[test]
    fn failed_save_is_persistent_and_blocks_only_another_save() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.save_recovery_unsettled = true;

        assert!(control_enabled(&frame, ChromeControl::EditTransform));
        assert!(!control_enabled(&frame, ChromeControl::SaveAs));

        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        assert!(update.nodes.iter().any(|(_, node)| {
            node.role() == egui::accesskit::Role::Label
                && node.value() == Some(SAVE_RECOVERY_STATUS)
                && node.live() == Some(egui::accesskit::Live::Polite)
        }));
    }

    #[test]
    fn lost_crop_is_persistent_and_allows_only_cancelling_the_restored_selection() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.crop_recovery_unsettled = true;

        assert!(control_enabled(&frame, ChromeControl::EditTransform));
        assert!(!control_enabled(&frame, ChromeControl::Crop));
        assert!(!control_enabled(&frame, ChromeControl::ApplyCrop));
        frame.is_cropping = true;
        assert!(control_enabled(&frame, ChromeControl::Crop));
        assert!(!control_enabled(&frame, ChromeControl::ApplyCrop));

        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        assert!(update.nodes.iter().any(|(_, node)| {
            node.role() == egui::accesskit::Role::Label
                && node.value() == Some(CROP_RECOVERY_STATUS)
                && node.live() == Some(egui::accesskit::Live::Polite)
        }));
    }

    #[test]
    fn lost_preview_executor_blocks_more_crop_work_but_keeps_other_actions_ready() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.preview_recovery_unsettled = true;

        assert!(control_enabled(&frame, ChromeControl::EditTransform));
        assert!(control_enabled(&frame, ChromeControl::SaveAs));
        assert!(!control_enabled(&frame, ChromeControl::Crop));
        assert!(!control_enabled(&frame, ChromeControl::ApplyCrop));
        frame.is_cropping = true;
        assert!(control_enabled(&frame, ChromeControl::Crop));
        assert!(!control_enabled(&frame, ChromeControl::ApplyCrop));

        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        assert!(update.nodes.iter().any(|(_, node)| {
            node.role() == egui::accesskit::Role::Label
                && node.value() == Some(PREVIEW_RECOVERY_STATUS)
                && node.live() == Some(egui::accesskit::Live::Polite)
        }));

        for has_image in [false, true] {
            let context = egui::Context::default();
            context.enable_accesskit();
            let mut frame = accessibility_test_frame();
            frame.dock.has_image = has_image;
            frame.load_error = Some(PREVIEW_RECOVERY_STATUS.to_owned());
            frame.preview_recovery_unsettled = true;
            frame.preview_load_retry_blocked = true;

            assert!(!control_enabled(&frame, ChromeControl::RetryLoad));
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, &frame);
            });
            let update = output
                .platform_output
                .accesskit_update
                .expect("AccessKit update should be generated");
            let retry = update
                .nodes
                .iter()
                .map(|(_, node)| node)
                .find(|node| node.label() == Some("Retry opening current.png"))
                .expect("preview recovery Retry button");
            assert!(retry.is_disabled());
            assert!(update.nodes.iter().any(|(_, node)| {
                node.role() == egui::accesskit::Role::Label
                    && node.value() == Some(PREVIEW_RECOVERY_STATUS)
                    && node.live() == Some(egui::accesskit::Live::Polite)
            }));
        }

        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.load_error = Some("viewr doesn't have permission to read this file.".to_owned());
        frame.load_retry_allowed = true;
        frame.preview_recovery_unsettled = true;

        assert!(control_enabled(&frame, ChromeControl::RetryLoad));
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let retry = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.label() == Some("Retry opening current.png"))
            .expect("ordinary decode failure Retry button");
        assert!(!retry.is_disabled());
    }

    #[test]
    fn prior_undo_status_remains_visible_during_move_recovery() {
        let mut frame = accessibility_test_frame();
        frame.curation_recovery_status = Some("Check the folder and Trash.".to_owned());
        frame.toast = Some(ToastView {
            text: "Restore destination occupied.".to_owned(),
            announcement: ToastAnnouncement::PoliteStatus,
        });
        assert!(!super::top_bar_shows_toast(&frame));
        assert!(super::should_render_canvas_toast(&frame));
    }

    #[test]
    fn curation_recovery_is_polite_and_yields_to_current_load_failure() {
        let recovery_context = egui::Context::default();
        recovery_context.enable_accesskit();
        let mut recovery_frame = accessibility_test_frame();
        let recovery =
            "Trash restore stopped unexpectedly. Review the folder and system Trash, then retry U.";
        recovery_frame.curation_recovery_status = Some(recovery.to_owned());
        let recovery_output = run_frame(&recovery_context, accessibility_input(), |ui| {
            let _ = render(ui, &recovery_frame);
        });
        let recovery_update = recovery_output
            .platform_output
            .accesskit_update
            .expect("recovery AccessKit update should be generated");
        assert!(
            recovery_update
                .nodes
                .iter()
                .map(|(_, node)| node)
                .any(|node| {
                    node.value() == Some(recovery)
                        && node.live() == Some(egui::accesskit::Live::Polite)
                })
        );

        let load_failure_context = egui::Context::default();
        load_failure_context.enable_accesskit();
        recovery_frame.load_error = Some("controlled load failure".to_owned());
        let load_failure_output = run_frame(&load_failure_context, accessibility_input(), |ui| {
            let _ = render(ui, &recovery_frame);
        });
        let load_failure_update = load_failure_output
            .platform_output
            .accesskit_update
            .expect("load-failure AccessKit update should be generated");
        let load_failure_nodes = load_failure_update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .collect::<Vec<_>>();
        assert!(
            load_failure_nodes
                .iter()
                .any(|node| node.label() == Some("Retry opening current.png"))
        );
        assert!(load_failure_nodes.iter().any(|node| {
            node.value() == Some("Could not open current.png")
                && node.live() == Some(egui::accesskit::Live::Polite)
        }));
    }

    #[test]
    fn rating_recovery_is_persistent_polite_and_disables_rating_mutation() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.rating.recovery_unsettled = true;
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("rating recovery AccessKit update should be generated");
        assert!(update.nodes.iter().any(|(_, node)| {
            node.value() == Some(super::RATING_RECOVERY_STATUS)
                && node.live() == Some(egui::accesskit::Live::Polite)
        }));

        let menu_context = egui::Context::default();
        menu_context.enable_accesskit();
        let menu_output = run_frame(&menu_context, accessibility_input(), |ui| {
            let mut actions = Vec::new();
            rating_menu(ui, &mut actions, frame.chrome_view_model());
            assert!(actions.is_empty());
        });
        let menu_update = menu_output
            .platform_output
            .accesskit_update
            .expect("rating recovery menu AccessKit update should be generated");
        let radios = menu_update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .filter(|node| node.role() == egui::accesskit::Role::RadioButton)
            .collect::<Vec<_>>();
        assert_eq!(radios.len(), 6);
        assert!(radios.iter().all(|node| node.is_disabled()));
        assert_eq!(
            frame.chrome_view_model().rating_unavailable_text(),
            super::RATING_RECOVERY_STATUS
        );
    }

    #[test]
    fn failed_rating_observation_has_truthful_restart_guidance() {
        let mut frame = accessibility_test_frame();
        frame.rating.state = crate::ratings::RatingState::Unreadable;
        frame.rating.capability = crate::ratings::RatingWriteCapability::ObservationFailed;

        assert_eq!(
            frame.chrome_view_model().rating_unavailable_text(),
            "Rating could not be read. Close and reopen viewr before changing it."
        );
        assert_eq!(
            frame.chrome_view_model().rating_menu_label(),
            "Rating: Unreadable"
        );
    }

    /// Accessibility tree after `key` is pressed and the next frame is drawn.
    fn accesskit_update_after_key(
        frame: &UiFrameOwned,
        key: egui::Key,
        modifiers: egui::Modifiers,
    ) -> egui::accesskit::TreeUpdate {
        let context = egui::Context::default();
        context.enable_accesskit();
        let _ = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, frame);
        });
        let mut pressed = accessibility_input();
        pressed.events.push(egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        });
        let _ = run_frame(&context, pressed, |ui| {
            let _ = render(ui, frame);
        });
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, frame);
        });
        output
            .platform_output
            .accesskit_update
            .expect("AccessKit update")
    }

    /// Labels in the accessibility tree after `key` is pressed and the next
    /// frame is drawn.
    fn labels_after_key(
        frame: &UiFrameOwned,
        key: egui::Key,
        modifiers: egui::Modifiers,
    ) -> Vec<String> {
        accesskit_update_after_key(frame, key, modifiers)
            .nodes
            .into_iter()
            .filter_map(|(_, node)| node.label().map(str::to_owned))
            .collect()
    }

    #[test]
    fn f10_and_alt_letters_open_the_top_menus_from_the_keyboard() {
        let frame = accessibility_test_frame();
        let closed = labels_after_key(&frame, egui::Key::Z, egui::Modifiers::NONE);
        assert!(!closed.iter().any(|label| label.starts_with("Open File...")));

        let file = labels_after_key(&frame, egui::Key::F10, egui::Modifiers::NONE);
        assert!(
            file.iter().any(|label| label.starts_with("Open File...")),
            "F10 opens File"
        );

        if !cfg!(target_os = "macos") {
            let view = labels_after_key(&frame, egui::Key::V, egui::Modifiers::ALT);
            assert!(
                view.iter()
                    .any(|label| label.starts_with("Fit Image to View")),
                "Alt+V opens View"
            );
            assert!(
                view.iter()
                    .any(|label| label.starts_with("Cap Fit at actual size")),
                "Alt+V lists the session Fit cap"
            );
            assert!(
                view.iter()
                    .any(|label| label.starts_with("Advance after rating")),
                "Alt+V lists advance after rating"
            );
            let help = labels_after_key(&frame, egui::Key::H, egui::Modifiers::ALT);
            assert!(
                help.iter()
                    .any(|label| label.starts_with("Keyboard shortcuts")),
                "Alt+H opens Help"
            );
            assert!(
                help.iter().any(|label| label.starts_with("About viewr")),
                "Alt+H lists About"
            );
        }

        let mut modal = accessibility_test_frame();
        modal.show_about = true;
        let behind_modal = labels_after_key(&modal, egui::Key::F10, egui::Modifiers::NONE);
        assert!(
            !behind_modal
                .iter()
                .any(|label| label.starts_with("Open File...")),
            "a modal keeps the menu bar closed"
        );
    }

    #[test]
    fn advance_after_rating_checkbox_reports_both_session_states() {
        if cfg!(target_os = "macos") {
            return;
        }
        for (enabled, toggled) in [
            (false, egui::accesskit::Toggled::False),
            (true, egui::accesskit::Toggled::True),
        ] {
            let mut frame = accessibility_test_frame();
            frame.advance_after_rating = enabled;
            let update = accesskit_update_after_key(&frame, egui::Key::V, egui::Modifiers::ALT);
            let node = update
                .nodes
                .iter()
                .map(|(_, node)| node)
                .find(|node| {
                    node.label()
                        .is_some_and(|label| label.starts_with("Advance after rating"))
                })
                .expect("Alt+V lists advance after rating");
            assert_eq!(node.role(), egui::accesskit::Role::CheckBox);
            assert_eq!(node.toggled(), Some(toggled));
        }
    }

    #[test]
    fn pair_raw_jpeg_checkbox_and_image_info_twin_note_render_and_localize() {
        if !cfg!(target_os = "macos") {
            for (enabled, toggled) in [
                (false, egui::accesskit::Toggled::False),
                (true, egui::accesskit::Toggled::True),
            ] {
                let mut frame = accessibility_test_frame();
                frame.pair_raw_jpeg = enabled;
                let update = accesskit_update_after_key(&frame, egui::Key::V, egui::Modifiers::ALT);
                let node = update
                    .nodes
                    .iter()
                    .map(|(_, node)| node)
                    .find(|node| {
                        node.label()
                            .is_some_and(|label| label.starts_with("Show RAW+JPEG pairs once"))
                    })
                    .expect("Alt+V lists Show RAW+JPEG pairs once");
                assert_eq!(node.role(), egui::accesskit::Role::CheckBox);
                assert_eq!(node.toggled(), Some(toggled));
            }
        }
        let mut frame = accessibility_test_frame();
        frame.pair_raw_jpeg = true;
        frame.paired_raw_twin_name = Some("IMG_0001.CR3".to_owned());
        frame.hidden_raw_twin_count = 3;
        let context = egui::Context::default();
        context.enable_accesskit();
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let texts: Vec<String> = output
            .platform_output
            .accesskit_update
            .expect("RAW+JPEG twin AccessKit update should be generated")
            .nodes
            .iter()
            .flat_map(|(_, node)| [node.label(), node.value()])
            .flatten()
            .map(str::to_owned)
            .collect();
        assert!(
            texts.iter().any(|text| text == "RAW twin: IMG_0001.CR3"),
            "Image Info shows paired RAW twin basename: {texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|text| text == "Paired ratings write to the JPEG only."),
            "Image Info states JPEG-only rating boundary: {texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|text| text == "3 RAW twins paired in folder"),
            "Image Info reports hidden RAW twin count: {texts:?}"
        );
    }

    /// Run one egui pass and discard its texture updates.
    ///
    /// egui debug-asserts when texture updates are dropped while they are
    /// still queued. The renderer drains those updates after uploading them.
    /// Tests never upload.
    fn run_frame(
        context: &egui::Context,
        input: egui::RawInput,
        mut add_contents: impl FnMut(&mut egui::Ui),
    ) -> egui::FullOutput {
        // An event-free pass that still wants an immediate repaint is the
        // Area sizing pass: its card and menu are omitted from that tree.
        // One follow-up pass is the tree the next frame presents.
        let follow_up = input.events.is_empty().then(|| input.clone());
        let mut output = paint_frame(context, input, &mut add_contents);
        if let Some(follow_up) = follow_up
            && output
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .is_some_and(|viewport| viewport.repaint_delay == std::time::Duration::ZERO)
        {
            output = paint_frame(context, follow_up, &mut add_contents);
        }
        output
    }

    fn paint_frame(
        context: &egui::Context,
        input: egui::RawInput,
        add_contents: impl FnMut(&mut egui::Ui),
    ) -> egui::FullOutput {
        let mut output = context.run_ui(input, add_contents);
        // egui debug-asserts if texture updates are dropped unapplied.
        // The renderer drains them after upload. Tests never upload.
        output.textures_delta.clear();
        output
    }

    /// Run a pass, then the immediate repaint an `Area` sizing pass requests.
    ///
    /// The first pass of an `Area` is invisible, so its card, notice, and
    /// window are absent from that AccessKit tree. The following pass is the
    /// tree a screen reader receives after the requested repaint.
    fn run_settled_frame(
        context: &egui::Context,
        mut input: impl FnMut() -> egui::RawInput,
        mut add_contents: impl FnMut(&mut egui::Ui),
    ) -> egui::FullOutput {
        let _ = run_frame(context, input(), &mut add_contents);
        run_frame(context, input(), &mut add_contents)
    }

    fn accessibility_input() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1200.0, 800.0),
            )),
            ..egui::RawInput::default()
        }
    }

    fn assert_accesskit_node_within(
        name: &str,
        node: &egui::accesskit::Node,
        container: &egui::accesskit::Node,
    ) {
        let bounds = node.bounds().expect("accessible node bounds");
        let container_bounds = container.bounds().expect("accessible container bounds");
        assert!(
            bounds.x0 >= container_bounds.x0
                && bounds.x1 <= container_bounds.x1
                && bounds.y0 >= container_bounds.y0
                && bounds.y1 <= container_bounds.y1,
            "{name} escaped its container: {bounds:?} outside {container_bounds:?}"
        );
    }

    #[test]
    fn ui_action_variants_exist_for_toolbar() {
        let _ = UiAction::OpenFolder;
        let _ = UiAction::PastePath;
        let _ = UiAction::CopyImage;
        let _ = UiAction::Reload;
        let _ = UiAction::ConfirmSaveOverwrite;
        let _ = UiAction::CancelSaveOverwrite;
        let _ = UiAction::ToggleCrop;
        let _ = UiAction::ApplyCrop;
        let _ = UiAction::CancelCrop;
        let _ = UiAction::SetCropRatio(crate::crop::CropRatio::SQUARE);
        let _ = UiAction::SetCustomCropRatio(3, 5);
        let _ = UiAction::SwapCropRatio;
        let _ = UiAction::MoveCrop {
            pointer: [10.0, 20.0],
            delta: [1.0, 2.0],
        };
        let _ = UiAction::ResizeCrop {
            handle_center: [10.0, 20.0],
            pointer: [12.0, 22.0],
        };
        let _ = UiAction::ToggleHeal;
        let _ = UiAction::SetHealBrushRadius(18);
        let _ = UiAction::SetHealFeather(35);
        let _ = UiAction::RefreshHealSource;
        let _ = UiAction::UndoEdit;
        let _ = UiAction::RedoEdit;
        let _ = UiAction::NavigateTo(0);
        let _ = UiAction::PermanentDelete;
        let _ = UiAction::ToggleImageInfo;
        let _ = UiAction::ToggleAnimationPlayback;
        let _ = UiAction::StepSequence(1);
        let _ = UiAction::RetryLoad;
        let _ = UiAction::ToggleToolsPanelVisibility;
        let _ = UiAction::ToggleToolsPanelExpansion;
        let _ = UiAction::ToggleFilmstripPanelVisibility;
        let _ = UiAction::ToggleFilmstripPanelExpansion;
        let _ = UiAction::ToggleMosaic;
        let _ = UiAction::OpenMosaicPhoto(0);
        let _ = UiAction::ToggleCompare;
        let _ = UiAction::FocusCompareSide(crate::compare::CompareSide::Left);
        let _ = UiAction::SetToolsPanelSide(DockSide::Right);
        let _ = UiAction::SetImageInfoSide(DockSide::Left);
        let _ = UiAction::FitToView;
        let _ = UiAction::ActualSize;
        let _ = UiAction::ZoomIn;
        let _ = UiAction::ZoomOut;
        let _ = UiAction::SetTheme(crate::theme::Preference::Console);
        let _ = UiAction::SetFolderSort(crate::fs::FolderSort::Name);
        let _ = UiAction::ShowPreferences;
        let _ = UiAction::ClosePreferences;
        let _ = UiAction::ShowFileAssociations;
        let _ = UiAction::CloseFileAssociations;
        let _ = UiAction::ShowAbout;
        let _ = UiAction::CloseAbout;
        let _ = UiAction::ShowPrint;
        let _ = UiAction::ClosePrint;
        let _ = UiAction::PrintSubmit;
        let _ = UiAction::PrintExportPdf;
        let _ = UiAction::ShowUpdate;
        let _ = UiAction::CloseUpdate;
    }

    #[test]
    fn secondary_text_such_as_shortcut_hints_meets_the_contrast_floor() {
        for mode in crate::theme::Mode::ALL {
            let context = egui::Context::default();
            super::apply_chrome_theme(&context, mode);
            let colors = chrome_colors_for(mode);
            // Color32 is premultiplied: composite over the panel as drawn.
            let weak = context.style_of(context.theme()).visuals.weak_text_color();
            let cover = 255 - u32::from(weak.a());
            let over = |top: u8, under: u8| {
                let value = u32::from(top) + (u32::from(under) * cover + 127) / 255;
                u8::try_from(value.min(255)).unwrap_or(u8::MAX)
            };
            let weak = egui::Color32::from_rgb(
                over(weak.r(), colors.panel.r()),
                over(weak.g(), colors.panel.g()),
                over(weak.b(), colors.panel.b()),
            );
            let floor = if matches!(
                mode,
                crate::theme::Mode::HighContrastDark | crate::theme::Mode::HighContrastLight
            ) {
                7.0
            } else {
                4.5
            };
            let ratio = contrast_ratio(weak, colors.panel);
            assert!(ratio >= floor, "{mode:?} weak text {ratio:.2} < {floor}");
        }
    }

    #[test]
    fn chrome_text_and_controls_meet_wcag_aa_contrast() {
        for mode in crate::theme::Mode::ALL {
            // High-contrast modes answer an operating-system request, so they
            // meet AAA; the others meet AA.
            let floor = if matches!(
                mode,
                crate::theme::Mode::HighContrastDark | crate::theme::Mode::HighContrastLight
            ) {
                7.0
            } else {
                4.5
            };
            let colors = chrome_colors_for(mode);
            for (name, ratio) in [
                ("text", contrast_ratio(colors.text, colors.panel)),
                ("muted", contrast_ratio(colors.muted, colors.panel)),
                ("accent", contrast_ratio(colors.accent, colors.panel)),
                (
                    "accent ink",
                    contrast_ratio(colors.accent_ink, colors.accent),
                ),
                ("text on raised", contrast_ratio(colors.text, colors.raised)),
                ("text on active", contrast_ratio(colors.text, colors.active)),
            ] {
                assert!(ratio >= floor, "{mode:?} {name} {ratio:.2} < {floor}");
            }
            if floor > 4.5 {
                // Control outlines must be visible without relying on fills.
                let border = contrast_ratio(colors.border, colors.panel);
                assert!(border >= floor, "{mode:?} border {border:.2}");
            }
        }
    }

    #[test]
    fn open_status_copy_names_only_an_active_or_failed_target() {
        assert_eq!(
            image_open_status(Language::English, true, false, Some("target.png")).as_deref(),
            Some("Opening target.png")
        );
        assert_eq!(
            image_open_status(Language::English, false, true, Some("target.png")).as_deref(),
            Some("Could not open target.png")
        );
        assert_eq!(
            image_open_status(Language::English, true, false, None).as_deref(),
            Some("Opening the image")
        );
        assert_eq!(
            image_open_status(Language::English, false, false, Some("target.png")),
            None
        );
        assert_eq!(
            retry_open_label(Language::English, Some("target.png")),
            "Retry opening target.png"
        );
        assert_eq!(
            retry_open_label(Language::English, None),
            "Retry opening the image"
        );
    }

    #[test]
    fn appearance_parent_label_exposes_the_current_preference() {
        for (preference, expected) in [
            (crate::theme::Preference::System, "Appearance: System"),
            (crate::theme::Preference::Light, "Appearance: Light"),
            (crate::theme::Preference::Dark, "Appearance: Dark"),
            (crate::theme::Preference::Console, "Appearance: Console"),
        ] {
            assert_eq!(
                crate::chrome::appearance_menu_label(Language::English, preference),
                expected
            );
        }
    }

    #[test]
    fn replacement_status_names_selected_target_and_keeps_presented_identity() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.file_path = Some("C:/photos/presented.png".to_owned());
        frame.selected_file_name = Some("target.png".to_owned());
        frame.is_loading = true;
        frame.is_opening = true;
        frame.playlist_pos = Some((2, 2));

        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let labels = update
            .nodes
            .iter()
            .filter_map(|(_, node)| node.label())
            .collect::<Vec<_>>();
        let values = update
            .nodes
            .iter()
            .filter_map(|(_, node)| node.value())
            .collect::<Vec<_>>();

        assert!(
            values.contains(&"Opening target.png"),
            "status should name the selected target: labels={labels:?}, values={values:?}"
        );
        assert!(update.nodes.iter().any(|(_, node)| {
            node.value() == Some("Opening target.png")
                && node.live() == Some(egui::accesskit::Live::Polite)
        }));
        assert!(values.contains(&"presented.png"));
        assert!(!values.contains(&"Opening..."));
    }

    #[test]
    fn full_image_mosaic_exposes_photos_as_selected_list_items_without_filenames() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.dock.immersive = true;
        frame.mosaic = Some(MosaicUiState {
            cells: vec![
                MosaicCell {
                    catalog_index: 4,
                    projection_position: 5,
                    projection_total: 20,
                    rect: [10.0, 10.0, 300.0, 220.0],
                    selected: true,
                },
                MosaicCell {
                    catalog_index: 5,
                    projection_position: 6,
                    projection_total: 20,
                    rect: [310.0, 10.0, 600.0, 220.0],
                    selected: false,
                },
            ],
            ready: 2,
            target: 8,
            state: MosaicLoadState::Loading,
        });
        let mut update = None;
        for _ in 0..2 {
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, &frame);
            });
            update = output.platform_output.accesskit_update;
        }
        let update = update.expect("AccessKit update should be generated");
        let photo_nodes = update
            .nodes
            .iter()
            .filter(|(_, node)| {
                node.label()
                    .is_some_and(|label| label.starts_with("Photo "))
            })
            .collect::<Vec<_>>();
        assert_eq!(photo_nodes.len(), 2);
        let (selected_id, selected) = photo_nodes[0];
        assert_eq!(
            selected.label(),
            Some("Photo 5 of 20 in the active folder view"),
            "selection is a state, not part of the name"
        );
        assert_eq!(selected.is_selected(), Some(true));
        assert_eq!(photo_nodes[1].1.is_selected(), Some(false));
        assert_eq!(
            update.focus, *selected_id,
            "keyboard focus stays on the selected photo"
        );
        assert!(photo_nodes.iter().all(|(_, node)| {
            node.role() == egui::accesskit::Role::ListItem
                && node.toggled().is_none()
                && !node.label().unwrap_or_default().contains("current.png")
        }));
        assert!(update.nodes.iter().any(|(_, node)| {
            node.value() == Some("Full-image collage loading complete photos")
                && node.live() == Some(egui::accesskit::Live::Polite)
        }));
    }

    fn compare_accessibility_frame() -> UiFrameOwned {
        let mut frame = accessibility_test_frame();
        frame.dock.immersive = true;
        frame.compare = Some(CompareUiState {
            panes: vec![
                ComparePaneUi {
                    side: crate::compare::CompareSide::Left,
                    photo_key: crate::prefetch::ui_path_key(std::path::Path::new("photo03.jpg")),
                    file_name: "photo03.jpg".to_owned(),
                    projection_position: 3,
                    projection_total: 12,
                    rect: [10.0, 10.0, 490.0, 650.0],
                    selected: true,
                    rating: crate::ratings::RatingState::Rated(
                        crate::ratings::Rating::new(4).expect("rating"),
                    ),
                    rating_applicable: true,
                },
                ComparePaneUi {
                    side: crate::compare::CompareSide::Right,
                    photo_key: crate::prefetch::ui_path_key(std::path::Path::new("photo04.jpg")),
                    file_name: "photo04.jpg".to_owned(),
                    projection_position: 4,
                    projection_total: 12,
                    rect: [500.0, 10.0, 980.0, 650.0],
                    selected: false,
                    rating: crate::ratings::RatingState::Unrated,
                    rating_applicable: true,
                },
            ],
            ready: 2,
            zoom_percent: 100,
            alignment: crate::compare::AlignmentMode::Relative,
            state: crate::compare::CompareLoadState::Ready,
            is_panning: false,
        });
        frame
    }

    #[test]
    fn two_up_unrated_replacement_keeps_focus_on_the_new_right_photo() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = compare_accessibility_frame();
        frame.rating.filter = crate::ratings::RatingFilter::Unrated;
        let compare = frame.compare.as_mut().expect("compare state");
        compare.alignment = crate::compare::AlignmentMode::PixelAligned;
        for (index, name) in ["1-sun.jpg", "2-moon.jpg"].into_iter().enumerate() {
            let pane = &mut compare.panes[index];
            pane.photo_key = crate::prefetch::ui_path_key(std::path::Path::new(name));
            pane.file_name = name.to_owned();
            pane.projection_position = index + 1;
            pane.projection_total = 3;
            pane.rating = crate::ratings::RatingState::Unrated;
        }

        // Render successive selection states in the same accessibility tree.
        let check = |frame: &mut UiFrameOwned, selected: usize, labels: [&str; 2], status: &str| {
            let compare = frame.compare.as_mut().expect("compare state");
            for (index, pane) in compare.panes.iter_mut().enumerate() {
                pane.selected = index == selected;
            }
            let mut update = None;
            for _ in 0..2 {
                let output = run_frame(&context, accessibility_input(), |ui| {
                    let _ = render(ui, frame);
                });
                update = output.platform_output.accesskit_update;
            }
            let update = update.expect("compare tree");
            let ids = labels.map(|label| {
                let (id, node) = update
                    .nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some(label))
                    .expect("current compare pane");
                assert_eq!(node.role(), egui::accesskit::Role::ListItem);
                assert_eq!(node.description(), Some("Unrated"));
                assert_eq!(node.is_selected(), Some(label == labels[selected]));
                *id
            });
            assert_eq!(update.focus, ids[selected]);
            assert!(update.nodes.iter().any(|(_, node)| {
                node.value() == Some(status) && node.live() == Some(egui::accesskit::Live::Polite)
            }));
            (ids, update)
        };
        let initial = [
            "Left compare pane, 1-sun.jpg, photo 1 of 3",
            "Right compare pane, 2-moon.jpg, photo 2 of 3",
        ];
        let pixel = "Two-up compare  100%  |  Pixel-aligned";
        let ([sun, moon], _) = check(&mut frame, 0, initial, pixel);
        assert_eq!(check(&mut frame, 1, initial, pixel).0, [sun, moon]);

        // Rating Moon removes it from Unrated. Star takes its projection position.
        let compare = frame.compare.as_mut().expect("compare state");
        compare.panes[0].projection_total = 2;
        compare.panes[1].projection_total = 2;
        compare.panes[1].photo_key =
            crate::prefetch::ui_path_key(std::path::Path::new("3-star.jpg"));
        compare.panes[1].file_name = "3-star.jpg".to_owned();
        compare.alignment = crate::compare::AlignmentMode::Relative;
        let remaining = [
            "Left compare pane, 1-sun.jpg, photo 1 of 2",
            "Right compare pane, 3-star.jpg, photo 2 of 2",
        ];
        let relative = "Two-up compare  100%  |  Relative alignment (different sizes)";
        let (ids, update) = check(&mut frame, 1, remaining, relative);
        assert_eq!(ids[0], sun);
        assert_ne!(ids[1], moon);
        assert!(update.nodes.iter().all(|(id, _)| *id != moon));
        for selected in [0, 1] {
            assert_eq!(check(&mut frame, selected, remaining, relative).0, ids);
        }
    }

    #[test]
    fn two_up_focus_tracks_the_photo_across_catalog_reconciliation() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = compare_accessibility_frame();
        let observe = |frame: &mut UiFrameOwned, name: &str, position: usize| {
            let pane = &mut frame.compare.as_mut().unwrap().panes[0];
            let path = std::path::Path::new(name);
            pane.photo_key = crate::prefetch::ui_path_key(path);
            pane.file_name = crate::prefetch::privacy_safe_file_name(path);
            pane.projection_position = position;
            let label = format!("Left compare pane, a?b.jpg, photo {position} of 12");
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, frame);
            });
            let update = output
                .platform_output
                .accesskit_update
                .expect("compare tree");
            assert!(update.nodes.iter().any(|(id, node)| {
                *id == update.focus
                    && node.label() == Some(label.as_str())
                    && node.is_selected() == Some(true)
            }));
            update.focus
        };

        // Reordering the same photo must not cause an extra focus transition.
        let first = observe(&mut frame, "a\nb.jpg", 3);
        assert_eq!(first, observe(&mut frame, "a\nb.jpg", 2));
        // The next photo inherits that position and even has the same safe
        // label, but needs its own accessible node.
        assert_ne!(first, observe(&mut frame, "a\tb.jpg", 2));
    }

    #[test]
    fn two_up_compare_names_both_panes_tracks_focus_and_announces_alignment() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = compare_accessibility_frame();
        let mut update = None;
        for _ in 0..2 {
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, &frame);
            });
            update = output.platform_output.accesskit_update;
        }
        let update = update.expect("AccessKit update should be generated");
        let left_node = update
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some("Left compare pane, photo03.jpg, photo 3 of 12"))
            .expect("left compare pane node");
        let right_node = update
            .nodes
            .iter()
            .find(|(_, node)| {
                node.label() == Some("Right compare pane, photo04.jpg, photo 4 of 12")
            })
            .expect("right compare pane node");
        assert_eq!(left_node.1.role(), egui::accesskit::Role::ListItem);
        assert_eq!(left_node.1.is_selected(), Some(true));
        assert_eq!(right_node.1.role(), egui::accesskit::Role::ListItem);
        assert_eq!(right_node.1.is_selected(), Some(false));
        assert_eq!(update.focus, left_node.0);
        // Enclosing Role::List container owns the compare panes.
        assert!(update.nodes.iter().any(|(_, node)| {
            node.role() == egui::accesskit::Role::List
                && node.label() == Some("Two-up compare panes")
        }));
        // Live region carries status only (not keyboard-hint boilerplate).
        assert!(update.nodes.iter().any(|(_, node)| {
            node.value() == Some("Two-up compare  100%  |  Relative alignment (different sizes)")
                && node.live() == Some(egui::accesskit::Live::Polite)
                && !node
                    .value()
                    .unwrap_or_default()
                    .contains("Tab switches side")
        }));

        // Replacing the photo in slot 0 mints a fresh AccessKit NodeId and moves focus.
        let initial_left_id = left_node.0;
        if let Some(compare) = frame.compare.as_mut() {
            compare.panes[0].photo_key =
                crate::prefetch::ui_path_key(std::path::Path::new("photo05.jpg"));
            compare.panes[0].file_name = "photo05.jpg".to_owned();
            compare.panes[0].projection_position = 5;
        }
        let mut next_update = None;
        for _ in 0..2 {
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, &frame);
            });
            next_update = output.platform_output.accesskit_update;
        }
        let next_update = next_update.expect("AccessKit update after pane photo change");
        let replaced_left = next_update
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some("Left compare pane, photo05.jpg, photo 5 of 12"))
            .expect("replaced left compare pane node");
        assert_ne!(
            replaced_left.0, initial_left_id,
            "replacing a compare pane photo must mint a new AccessKit NodeId"
        );
        assert_eq!(next_update.focus, replaced_left.0);

        // Verify loading, memory-limited, display-limited, incomplete, and pixel-aligned statuses.
        let mut state = frame.compare.clone().expect("compare state");
        state.alignment = crate::compare::AlignmentMode::PixelAligned;
        let (pixel_visible, pixel_accessible) = compare_status(Language::English, &state);
        assert_eq!(pixel_visible, "Two-up compare  100%  |  Pixel-aligned");
        assert_eq!(pixel_accessible, pixel_visible);

        state.state = crate::compare::CompareLoadState::Loading;
        state.ready = 1;
        let (loading_visible, loading_accessible) = compare_status(Language::English, &state);
        assert_eq!(loading_visible, "Two-up compare  1 of 2 photos ready");
        assert_eq!(loading_accessible, "Two-up compare loading photos");

        state.state = crate::compare::CompareLoadState::MemoryLimited;
        assert!(
            compare_status(Language::English, &state)
                .0
                .contains("640 MiB")
        );
        state.state = crate::compare::CompareLoadState::DisplayLimited;
        assert!(
            compare_status(Language::English, &state)
                .0
                .contains("display limits")
        );
        state.state = crate::compare::CompareLoadState::Incomplete;
        assert!(
            compare_status(Language::English, &state)
                .0
                .contains("available")
        );
    }

    #[test]
    fn outside_filter_does_not_shadow_polite_rating_toast_in_windowed_view() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.dock.immersive = false;
        frame.rating.outside_filter = true;
        frame.toast = Some(ToastView {
            text: "Rating 4 of 5 saved for photo01.jpg.".to_owned(),
            announcement: ToastAnnouncement::PoliteStatus,
        });
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update");
        assert!(
            update.nodes.iter().any(|(_, node)| {
                node.value() == Some("Rating 4 of 5 saved for photo01.jpg.")
                    && node.live() == Some(egui::accesskit::Live::Polite)
            }),
            "polite rating toast must remain visible and announced even when outside_filter is true"
        );
    }

    #[test]
    fn rating_disclosure_dialog_names_the_target_file() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.rating.pending_disclosure = Some(crate::ratings::RatingAssignment::Set(
            crate::ratings::Rating::new(4).expect("rating"),
        ));
        frame.pending_rating_disclosure_name = Some("alpha.jpg".to_owned());
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update");
        assert!(update.nodes.iter().any(|(_, node)| {
            node.role() == egui::accesskit::Role::Dialog
                && node
                    .label()
                    .is_some_and(|label| label.contains("File: alpha.jpg."))
        }));
    }

    #[test]
    fn two_up_compare_does_not_steal_focus_from_open_modal() {
        let modal_context = egui::Context::default();
        modal_context.enable_accesskit();
        let mut frame = compare_accessibility_frame();
        frame.rating.pending_disclosure = Some(crate::ratings::RatingAssignment::Set(
            crate::ratings::Rating::ALL[3],
        ));
        let mut modal_update = None;
        for _ in 0..3 {
            let output = run_frame(&modal_context, accessibility_input(), |ui| {
                let _ = render(ui, &frame);
            });
            modal_update = output.platform_output.accesskit_update;
        }
        let modal_update = modal_update.expect("AccessKit update with modal");
        let pane_ids: Vec<_> = modal_update
            .nodes
            .iter()
            .filter(|(_, node)| {
                node.label()
                    .is_some_and(|label| label.contains("compare pane"))
            })
            .map(|(id, _)| *id)
            .collect();
        assert!(
            !pane_ids.contains(&modal_update.focus),
            "compare pane must not steal focus while a modal dialog is open"
        );
    }

    #[test]
    fn panels_menu_translates_panel_names_across_languages() {
        for (language, expected_labels) in [
            (
                Language::Spanish,
                [
                    "Herramientas",
                    "Vistas previas de carpeta",
                    "Información de la imagen",
                ],
            ),
            (
                Language::German,
                ["Werkzeuge", "Ordnervorschau", "Bildinformationen"],
            ),
        ] {
            let context = egui::Context::default();
            context.enable_accesskit();
            let mut frame = accessibility_test_frame();
            frame.language = language;
            let chrome = frame.chrome_view_model();
            let mut actions = Vec::new();
            let output = run_frame(&context, accessibility_input(), |ui| {
                panels_menu(ui, &mut actions, chrome);
            });
            let update = output
                .platform_output
                .accesskit_update
                .expect("panels_menu AccessKit update");
            let labels: Vec<_> = update
                .nodes
                .iter()
                .filter_map(|(_, node)| node.label())
                .collect();
            for expected in expected_labels {
                assert!(
                    labels.iter().any(|label| label.contains(expected)),
                    "missing translated panel label '{expected}' for {language:?}; got {labels:?}"
                );
            }
            for raw_english in ["Tools", "Folder Previews", "Image Information"] {
                assert!(
                    !labels.contains(&raw_english),
                    "untranslated English '{raw_english}' appeared in {language:?} panels_menu"
                );
            }
        }
    }

    #[test]
    fn mosaic_loading_announcement_is_stable_until_the_terminal_count() {
        let mut mosaic = MosaicUiState {
            cells: Vec::new(),
            ready: 1,
            target: 12,
            state: MosaicLoadState::Loading,
        };
        let (first_visible, first_accessible) = mosaic_status(Language::English, &mosaic);
        mosaic.ready = 11;
        let (later_visible, later_accessible) = mosaic_status(Language::English, &mosaic);
        assert_ne!(first_visible, later_visible);
        assert_eq!(first_accessible, later_accessible);

        mosaic.state = MosaicLoadState::MemoryLimited;
        let (_, terminal_accessible) = mosaic_status(Language::English, &mosaic);
        assert_eq!(
            terminal_accessible,
            "Full-image collage  11 of 12 photos fit the 640 MiB memory limit"
        );
    }

    #[test]
    fn failed_and_preview_states_publish_specific_semantics() {
        let failed_context = egui::Context::default();
        failed_context.enable_accesskit();
        let mut failed = accessibility_test_frame();
        failed.selected_file_name = Some("target.png".to_owned());
        failed.load_error = Some("Could not decode this image".to_owned());
        failed.toast = Some(visual_toast(
            "Could not display image: adapter rejected upload",
        ));
        let failed_output = run_frame(&failed_context, accessibility_input(), |ui| {
            let _ = render(ui, &failed);
        });
        let failed_update = failed_output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let failed_labels = failed_update
            .nodes
            .iter()
            .filter_map(|(_, node)| node.label())
            .collect::<Vec<_>>();
        assert!(failed_update.nodes.iter().any(|(_, node)| {
            node.value() == Some("Could not open target.png")
                && node.live() == Some(egui::accesskit::Live::Polite)
        }));
        assert!(failed_labels.contains(&"Retry opening target.png"));
        assert!(failed_update.nodes.iter().any(|(_, node)| {
            node.value() == Some("Could not display image: adapter rejected upload")
        }));
        assert!(
            failed_update
                .nodes
                .iter()
                .filter(|(_, node)| {
                    node.value() == Some("Could not display image: adapter rejected upload")
                })
                .all(|(_, node)| node.live() != Some(egui::accesskit::Live::Polite))
        );

        let preview_context = egui::Context::default();
        preview_context.enable_accesskit();
        let mut preview = accessibility_test_frame();
        preview.selected_file_name = Some("target.png".to_owned());
        preview.is_loading = true;
        preview.is_opening = false;
        let preview_output = run_frame(&preview_context, accessibility_input(), |ui| {
            let _ = render(ui, &preview);
        });
        let preview_update = preview_output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let preview_labels = preview_update
            .nodes
            .iter()
            .filter_map(|(_, node)| node.label())
            .collect::<Vec<_>>();
        let preview_values = preview_update
            .nodes
            .iter()
            .filter_map(|(_, node)| node.value())
            .collect::<Vec<_>>();
        assert!(preview_update.nodes.iter().any(|(_, node)| {
            node.value() == Some("Preparing preview...")
                && node.live() == Some(egui::accesskit::Live::Polite)
        }));
        assert!(!preview_values.contains(&"Opening target.png"));
        assert!(!preview_labels.contains(&"Opening target.png"));

        let empty_context = egui::Context::default();
        empty_context.enable_accesskit();
        let mut empty = accessibility_test_frame();
        empty.dock.has_image = false;
        empty.file_path = None;
        empty.is_loading = true;
        empty.is_opening = true;
        empty.playlist_pos = None;
        empty.filmstrip.clear();
        let empty_output = run_frame(&empty_context, accessibility_input(), |ui| {
            let _ = render(ui, &empty);
        });
        let empty_update = empty_output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let empty_labels = empty_update
            .nodes
            .iter()
            .filter_map(|(_, node)| node.label())
            .collect::<Vec<_>>();
        let empty_values = empty_update
            .nodes
            .iter()
            .filter_map(|(_, node)| node.value())
            .collect::<Vec<_>>();
        assert!(
            empty_values.contains(&"Opening current.png"),
            "the empty-state card should name the opening target: labels={empty_labels:?}, values={empty_values:?}"
        );
        assert!(empty_update.nodes.iter().any(|(_, node)| {
            node.value() == Some("Opening current.png")
                && node.live() == Some(egui::accesskit::Live::Polite)
        }));
    }

    #[test]
    fn long_open_target_status_keeps_the_minimum_top_bar_bounded() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        let target_name = format!("{}.png", "x".repeat(92));
        let expected_status = format!("Opening {target_name}");
        frame.selected_file_name = Some(target_name);
        frame.is_loading = true;
        frame.is_opening = true;
        frame.playlist_pos = Some((2, 2));
        frame.dock.show_tools = false;
        frame.dock.show_filmstrip = false;
        frame.dock.show_image_info = false;
        let mut input = accessibility_input();
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(640.0, 480.0),
        ));

        let output = run_frame(&context, input, |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let status_nodes = update
            .nodes
            .iter()
            .filter_map(|(_, node)| (node.value() == Some(&expected_status)).then_some(node))
            .collect::<Vec<_>>();
        assert_ne!(status_nodes, [] as [&egui::accesskit::Node; 0]);
        for node in status_nodes {
            let bounds = node.bounds().expect("status bounds");
            assert!(bounds.x0 >= 0.0 && bounds.x1 <= 640.0);
            assert!(bounds.y0 >= 0.0 && bounds.y1 <= f64::from(TOP_BAR_HEIGHT));
            assert!(bounds.x1 - bounds.x0 <= f64::from(TOP_STATUS_COMPACT_MAX_WIDTH) + 1.0);
        }
        assert!(update.nodes.iter().any(|(_, node)| {
            node.value() == Some("2 / 2")
                && node.bounds().is_some_and(|bounds| {
                    bounds.x0 >= 0.0
                        && bounds.x1 <= 640.0
                        && bounds.y0 >= 0.0
                        && bounds.y1 <= f64::from(TOP_BAR_HEIGHT)
                })
        }));
        for (_, node) in &update.nodes {
            let Some(label) = node.label() else {
                continue;
            };
            if !["File", "Edit", "View", "Tools", "Help"].contains(&label) {
                continue;
            }
            let menu_bounds = node.bounds().expect("menu bounds");
            assert!(
                menu_bounds.x0 >= 0.0
                    && menu_bounds.x1 <= 640.0
                    && menu_bounds.y0 >= 0.0
                    && menu_bounds.y1 <= f64::from(TOP_BAR_HEIGHT),
                "menu {label} escaped the minimum top bar: {menu_bounds:?}"
            );
        }
    }

    #[test]
    fn custom_controls_publish_descriptive_accessibility_nodes() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let frame = accessibility_test_frame();
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let nodes = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .collect::<Vec<_>>();
        for expected in [
            "Collapse tools panel",
            "Rotate clockwise (R)",
            "Spot Heal (J)",
            "Collapse folder previews",
            "image 1: current.png",
            "image 2: second.png",
            "Keep camera metadata when saving",
        ] {
            assert!(
                nodes.iter().any(|node| node.label() == Some(expected)),
                "missing accessibility node: {expected}"
            );
        }
        let current_thumbnail = nodes
            .iter()
            .find(|node| node.label() == Some("image 1: current.png"))
            .expect("current thumbnail node");
        assert_eq!(current_thumbnail.role(), egui::accesskit::Role::ListItem);
        assert_eq!(current_thumbnail.is_selected(), Some(true));
        assert_eq!(current_thumbnail.toggled(), None);
    }

    #[test]
    fn panel_menu_exposes_visible_shortcuts_as_accessible_accelerators() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let frame = accessibility_test_frame();
        let output = run_frame(&context, accessibility_input(), |ui| {
            let mut actions = Vec::new();
            panels_menu(ui, &mut actions, frame.chrome_view_model());
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        for (label, shortcut) in [
            ("Tools", "T"),
            ("Folder Previews", "G"),
            ("Image Information", "I"),
        ] {
            let accessible_label = format!("{label} {shortcut}");
            let node = update
                .nodes
                .iter()
                .map(|(_, node)| node)
                .find(|node| node.label() == Some(accessible_label.as_str()))
                .unwrap_or_else(|| panic!("missing panel menu item: {label}"));
            assert_eq!(node.keyboard_shortcut(), Some(shortcut));
        }
    }

    #[test]
    fn color_and_display_lines_follow_the_selected_language() {
        assert_eq!(
            super::color_profile_line(Language::English, "sRGB"),
            "Color · sRGB"
        );
        assert_eq!(
            super::color_profile_line(Language::Spanish, "sRGB"),
            "Color · sRGB"
        );
        assert_eq!(
            super::color_profile_line(Language::French, "sRGB"),
            "Couleur · sRGB"
        );
        assert_eq!(
            super::color_profile_line(Language::German, "sRGB"),
            "Farbe · sRGB"
        );
        for (language, fallback, line) in [
            (
                Language::English,
                "sRGB fallback",
                "Display · sRGB fallback",
            ),
            (Language::Spanish, "Reserva sRGB", "Pantalla · Reserva sRGB"),
            (Language::French, "Repli sRGB", "Affichage · Repli sRGB"),
            (Language::German, "sRGB-Rückfall", "Anzeige · sRGB-Rückfall"),
        ] {
            let status = language.text(tr!("sRGB fallback"));
            assert_eq!(status, fallback);
            assert_eq!(super::display_status_line(language, status), line);
        }
        let managed = Language::French.text(tr!("sRGB, operating-system managed"));
        assert!(managed.contains('\u{2019}'));
        assert_eq!(
            super::display_status_line(Language::French, managed),
            format!("Affichage · {managed}")
        );
        let applied = Language::French.text(tr!("sRGB, display profile applied"));
        assert_eq!(
            super::display_status_line(Language::French, applied),
            format!("Affichage · {applied}")
        );
        let braced = super::color_profile_line(Language::English, "keep {brace}");
        assert!(braced.contains("keep {brace}"));
        assert!(!braced.contains("{profile}"));
        let pseudo_status = Language::Pseudo.text(tr!("sRGB fallback"));
        let pseudo = super::display_status_line(Language::Pseudo, pseudo_status);
        assert!(pseudo.contains("sRGB fallback"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{status}"));
    }

    #[test]
    fn image_information_reports_display_output_status() {
        fn exposed_text(frame: &UiFrameOwned) -> Vec<String> {
            let context = egui::Context::default();
            context.enable_accesskit();
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, frame);
            });
            output
                .platform_output
                .accesskit_update
                .expect("display-status AccessKit update should be generated")
                .nodes
                .iter()
                .flat_map(|(_, node)| [node.label(), node.value()])
                .flatten()
                .map(str::to_owned)
                .collect()
        }

        let mut frame = accessibility_test_frame();
        frame.display_output = crate::display_state::DisplayOutputStatus::SrgbFallback;
        let fallback = exposed_text(&frame);
        assert!(
            fallback
                .iter()
                .any(|text| text.contains("Display · sRGB fallback")),
            "missing fallback display status; exposed: {fallback:?}"
        );

        frame.display_output = crate::display_state::DisplayOutputStatus::SrgbOperatingSystem;
        let managed = exposed_text(&frame);
        assert!(
            managed
                .iter()
                .any(|text| text.contains("Display · sRGB, operating-system managed")),
            "missing OS-managed display status; exposed: {managed:?}"
        );

        frame.display_output = crate::display_state::DisplayOutputStatus::SrgbDisplayProfileApplied;
        let applied = exposed_text(&frame);
        assert!(
            applied
                .iter()
                .any(|text| text.contains("Display · sRGB, display profile applied")),
            "missing applied display-profile status; exposed: {applied:?}"
        );
    }

    #[test]
    fn image_information_names_transparency_only_when_alpha_is_present() {
        fn exposed_text(frame: &UiFrameOwned) -> Vec<String> {
            let context = egui::Context::default();
            context.enable_accesskit();
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, frame);
            });
            output
                .platform_output
                .accesskit_update
                .expect("transparency AccessKit update should be generated")
                .nodes
                .iter()
                .flat_map(|(_, node)| [node.label(), node.value()])
                .flatten()
                .map(str::to_owned)
                .collect()
        }

        let opaque = exposed_text(&accessibility_test_frame());
        assert!(
            opaque.iter().all(|text| !text.contains("Transparency")),
            "an opaque image published a transparency line: {opaque:?}"
        );

        let mut frame = accessibility_test_frame();
        frame.has_transparency = true;
        let transparent = exposed_text(&frame);
        assert!(
            transparent.iter().any(|text| text == "Transparency: yes"),
            "missing transparency line; exposed: {transparent:?}"
        );
    }

    #[test]
    fn image_information_shows_the_decoder_line_only_for_a_decode_failure() {
        fn exposed_text(frame: &UiFrameOwned) -> Vec<String> {
            let context = egui::Context::default();
            context.enable_accesskit();
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, frame);
            });
            output
                .platform_output
                .accesskit_update
                .expect("decoder-line AccessKit update should be generated")
                .nodes
                .iter()
                .flat_map(|(_, node)| [node.label(), node.value()])
                .flatten()
                .map(str::to_owned)
                .collect()
        }

        let quiet = exposed_text(&accessibility_test_frame());
        assert!(
            quiet.iter().all(|text| !text.starts_with("Decoder:")),
            "a successful image published a decoder line: {quiet:?}"
        );

        let mut frame = accessibility_test_frame();
        frame.decoder_detail = Some("Format error decoding Png: invalid PNG signature".to_owned());
        let shown = exposed_text(&frame);
        assert!(
            shown.iter().any(|text| {
                text == "Decoder: Format error decoding Png: invalid PNG signature"
            }),
            "missing decoder line; exposed: {shown:?}"
        );

        let long = format!("Format error {}", "x".repeat(200));
        frame.decoder_detail = Some(long.clone());
        let bounded = crate::shortcuts::bound_user_error(&long);
        let expected = format!("Decoder: {bounded}");
        let truncated = exposed_text(&frame);
        assert!(
            truncated.iter().any(|text| text == &expected),
            "missing bounded decoder line {expected}; exposed: {truncated:?}"
        );
        assert!(
            truncated.iter().all(|text| !text.contains(&long)),
            "Image Information published the unbounded decoder line: {truncated:?}"
        );
    }

    fn accesskit_texts(frame: &UiFrameOwned) -> Vec<String> {
        let context = egui::Context::default();
        context.enable_accesskit();
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, frame);
        });
        output
            .platform_output
            .accesskit_update
            .expect("decode-proof AccessKit update should be generated")
            .nodes
            .iter()
            .flat_map(|(_, node)| [node.label(), node.value()])
            .flatten()
            .map(str::to_owned)
            .collect()
    }

    #[derive(Debug)]
    struct PlacedText {
        text: String,
        x0: f64,
        x1: f64,
        y0: f64,
        y1: f64,
        text_run: bool,
    }

    fn placed_texts(frame: &UiFrameOwned) -> Vec<PlacedText> {
        let context = egui::Context::default();
        context.enable_accesskit();
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("decode-proof AccessKit update should be generated");
        let mut placed = Vec::new();
        for (_, node) in &update.nodes {
            let Some(bounds) = node.bounds() else {
                continue;
            };
            let text_run = node.role() == egui::accesskit::Role::TextRun;
            for text in [node.label(), node.value()].into_iter().flatten() {
                placed.push(PlacedText {
                    text: text.to_owned(),
                    x0: bounds.x0,
                    x1: bounds.x1,
                    y0: bounds.y0,
                    y1: bounds.y1,
                    text_run,
                });
            }
        }
        placed
    }

    #[test]
    fn image_information_ends_with_the_local_decode_proof() {
        let quiet = accesskit_texts(&accessibility_test_frame());
        assert!(
            quiet.iter().all(|text| !text.contains("Decoded locally")),
            "a frame without a file decode published a proof line: {quiet:?}"
        );

        let mut worker = accessibility_test_frame();
        worker.decode_proof = Some(crate::decode::DecodeProof {
            duration: std::time::Duration::from_micros(6_940),
            route: crate::decode::DecodeRoute::SandboxedWorker,
        });
        let proof = "Decoded locally in 6.9 ms, in the sandboxed worker. No network.";
        let placed = placed_texts(&worker);
        let proof_row = placed
            .iter()
            .find(|row| !row.text_run && row.text == proof)
            .unwrap_or_else(|| panic!("missing worker proof line: {placed:?}"));
        let export_row = placed
            .iter()
            .find(|row| {
                !row.text_run
                    && row.text.contains("Off by default")
                    && row.text.contains("this session")
            })
            .expect("export privacy fact");
        assert!(
            proof_row.y0 > export_row.y0,
            "proof line is not below export privacy: proof {proof_row:?} export {export_row:?}"
        );
        let below: Vec<_> = placed
            .iter()
            .filter(|row| {
                if row.text_run || row.text.is_empty() || row.text == proof {
                    return false;
                }
                let center = f64::midpoint(row.x0, row.x1);
                row.y0 > proof_row.y1 - 0.5
                    && center >= proof_row.x0 - 24.0
                    && center <= proof_row.x1 + 24.0
            })
            .collect();
        assert!(
            below.is_empty(),
            "text follows the proof line in Image Information: {below:?}"
        );

        let mut in_process = worker;
        in_process.decode_proof = Some(crate::decode::DecodeProof {
            duration: std::time::Duration::from_micros(6_940),
            route: crate::decode::DecodeRoute::InProcess,
        });
        let in_process_labels = accesskit_texts(&in_process);
        assert!(
            in_process_labels
                .iter()
                .any(|text| text == "Decoded locally in 6.9 ms, in this process. No network."),
            "missing in-process proof line: {in_process_labels:?}"
        );
        assert!(
            in_process_labels
                .iter()
                .all(|text| !text.contains("sandboxed")),
            "in-process decode named the worker: {in_process_labels:?}"
        );

        for mode in crate::theme::Mode::ALL {
            let mut framed = accessibility_test_frame();
            framed.theme_mode = mode;
            framed.decode_proof = Some(crate::decode::DecodeProof {
                duration: std::time::Duration::from_micros(6_940),
                route: crate::decode::DecodeRoute::SandboxedWorker,
            });
            let colors = chrome_colors_for(mode);
            let context = egui::Context::default();
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, &framed);
            });
            let painted = painted_text_color(&output, proof)
                .unwrap_or_else(|| panic!("{mode:?} did not paint the proof line"));
            assert_eq!(painted, colors.muted, "{mode:?} proof line is not muted");
            assert_ne!(painted, colors.accent, "{mode:?} proof line uses accent");
        }
    }

    fn painted_text_color(output: &egui::FullOutput, needle: &str) -> Option<egui::Color32> {
        fn walk(shape: &egui::epaint::Shape, needle: &str) -> Option<egui::Color32> {
            match shape {
                egui::epaint::Shape::Text(text) if text.galley.job.text.contains(needle) => {
                    Some(glyph_color(text))
                }
                egui::epaint::Shape::Vec(children) => {
                    children.iter().find_map(|child| walk(child, needle))
                }
                _ => None,
            }
        }
        fn glyph_color(text: &egui::epaint::TextShape) -> egui::Color32 {
            if let Some(color) = text.override_text_color {
                return color;
            }
            text.galley
                .job
                .sections
                .iter()
                .find_map(|section| {
                    (section.format.color != egui::Color32::PLACEHOLDER)
                        .then_some(section.format.color)
                })
                .unwrap_or(text.fallback_color)
        }
        output
            .shapes
            .iter()
            .find_map(|clipped| walk(&clipped.shape, needle))
    }

    #[test]
    fn retry_is_offered_only_when_a_later_open_can_succeed() {
        fn labels(frame: &UiFrameOwned) -> Vec<String> {
            let context = egui::Context::default();
            context.enable_accesskit();
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, frame);
            });
            output
                .platform_output
                .accesskit_update
                .expect("retry-policy AccessKit update should be generated")
                .nodes
                .iter()
                .filter_map(|(_, node)| node.label().map(str::to_owned))
                .collect()
        }

        let mut damaged = accessibility_test_frame();
        damaged.load_error = Some("The file is damaged or incomplete.".to_owned());
        damaged.load_retry_allowed = false;
        let damaged_labels = labels(&damaged);
        assert!(
            damaged_labels.iter().all(|label| !label.contains("Retry")),
            "a damaged file offered Retry beside the previous image: {damaged_labels:?}"
        );

        let mut allowed = accessibility_test_frame();
        allowed.load_error = Some("viewr doesn't have permission to read this file.".to_owned());
        let allowed_labels = labels(&allowed);
        assert!(
            allowed_labels
                .iter()
                .any(|label| label == "Retry opening current.png"),
            "a permission failure hid Retry: {allowed_labels:?}"
        );

        let mut card = accessibility_test_frame();
        card.dock.has_image = false;
        card.file_path = None;
        card.playlist_pos = None;
        card.filmstrip.clear();
        card.selected_file_name = Some("night.png".to_owned());
        card.load_error = Some("The file is damaged or incomplete.".to_owned());
        card.load_retry_allowed = false;
        let card_labels = labels(&card);
        assert!(
            card_labels.iter().all(|label| !label.contains("Retry")),
            "a damaged empty card offered Retry: {card_labels:?}"
        );
        assert!(
            card_labels.iter().any(|label| label == "Open File"),
            "Open File left the damaged card: {card_labels:?}"
        );

        card.load_retry_allowed = true;
        card.load_error = Some("viewr doesn't have permission to read this file.".to_owned());
        let retry_card = labels(&card);
        assert!(
            retry_card
                .iter()
                .any(|label| label == "Retry opening night.png"),
            "a permission card hid Retry: {retry_card:?}"
        );
    }

    #[test]
    fn rating_menu_exposes_all_assignments_as_descriptive_radio_buttons() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.rating.state = crate::ratings::RatingState::Rated(
            crate::ratings::Rating::new(4).expect("valid test rating"),
        );
        let output = run_frame(&context, accessibility_input(), |ui| {
            let mut actions = Vec::new();
            rating_menu(ui, &mut actions, frame.chrome_view_model());
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("rating-menu AccessKit update should be generated");
        let radios = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .filter(|node| node.role() == egui::accesskit::Role::RadioButton)
            .collect::<Vec<_>>();
        assert_eq!(radios.len(), 6);
        for (expected, selected) in [
            ("Rating Unrated, shortcut 0", false),
            ("Rating 1 of 5, shortcut 1", false),
            ("Rating 2 of 5, shortcut 2", false),
            ("Rating 3 of 5, shortcut 3", false),
            ("Rating 4 of 5, shortcut 4", true),
            ("Rating 5 of 5, shortcut 5", false),
        ] {
            let node = radios
                .iter()
                .find(|node| node.label() == Some(expected))
                .unwrap_or_else(|| panic!("missing rating choice: {expected}"));
            assert_eq!(
                node.toggled(),
                Some(if selected {
                    egui::accesskit::Toggled::True
                } else {
                    egui::accesskit::Toggled::False
                })
            );
        }
    }

    #[test]
    fn typed_path_entry_owns_typing_and_submit_and_exposes_wrapped_errors() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.open_path_text = "photo.jpg".to_owned();
        frame.open_path_error = Some("Could not find path: very/long/missing/photo.jpg".repeat(5));
        let mut actions = Vec::new();
        let output = run_frame(&context, accessibility_input(), |ui| {
            ui.set_width(330.0);
            render_path_entry(
                ui,
                &mut actions,
                &frame,
                frame.chrome_view_model(),
                "empty_path_input",
            );
        });
        let update = output.platform_output.accesskit_update.unwrap();
        let input = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.role() == egui::accesskit::Role::TextInput)
            .expect("named path input");
        assert_eq!(input.label(), Some("Image or folder path"));
        assert_eq!(input.value(), Some("photo.jpg"));
        let error = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.value() == frame.open_path_error.as_deref())
            .expect("complete inline error");
        assert_eq!(error.live(), Some(egui::accesskit::Live::Polite));
        assert!(error.bounds().unwrap().width() <= 330.0);

        context.memory_mut(|memory| memory.request_focus(egui::Id::unique("empty_path_input")));
        assert!(path_input_has_focus(&context));
        let mut input = accessibility_input();
        input.events = vec![egui::Event::Text("5".to_owned())];
        let _ = run_frame(&context, input, |ui| {
            render_path_entry(
                ui,
                &mut actions,
                &frame,
                frame.chrome_view_model(),
                "empty_path_input",
            );
        });
        let edited = actions
            .iter()
            .find_map(|action| match action {
                UiAction::SetOpenPathText(text) => Some(text.clone()),
                _ => None,
            })
            .expect("typing must update the field");
        assert!(edited.contains('5'));
        frame.open_path_text = edited;
        actions.clear();
        let mut input = accessibility_input();
        input.events = vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }];
        let _ = run_frame(&context, input, |ui| {
            render_path_entry(
                ui,
                &mut actions,
                &frame,
                frame.chrome_view_model(),
                "empty_path_input",
            );
        });
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, UiAction::OpenEnteredPath))
        );
        context.memory_mut(|memory| memory.request_focus(egui::Id::unique("zoom_button")));
        assert!(!path_input_has_focus(&context));
    }

    #[test]
    fn typed_save_path_owns_typing_and_submit_and_exposes_wrapped_errors() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.save_path_text = "photos/edited.jpg".to_owned();
        frame.save_path_error =
            Some("Save failed: could not verify the Save As destination parent".repeat(4));
        let mut actions = Vec::new();
        let output = run_frame(&context, accessibility_input(), |ui| {
            ui.set_width(330.0);
            render_save_path_entry(ui, &mut actions, &frame);
        });
        let update = output.platform_output.accesskit_update.unwrap();
        let input = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.role() == egui::accesskit::Role::TextInput)
            .expect("named save path input");
        assert_eq!(input.label(), Some("Destination path"));
        assert_eq!(input.value(), Some("photos/edited.jpg"));
        let error = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.value() == frame.save_path_error.as_deref())
            .expect("complete inline save error");
        assert_eq!(error.live(), Some(egui::accesskit::Live::Polite));
        assert!(error.bounds().unwrap().width() <= 330.0);

        context.memory_mut(|memory| memory.request_focus(egui::Id::unique("menu_save_path_input")));
        assert!(path_input_has_focus(&context));
        let mut input = accessibility_input();
        input.events = vec![egui::Event::Text("2".to_owned())];
        let _ = run_frame(&context, input, |ui| {
            render_save_path_entry(ui, &mut actions, &frame);
        });
        let edited = actions
            .iter()
            .find_map(|action| match action {
                UiAction::SetSavePathText(text) => Some(text.clone()),
                _ => None,
            })
            .expect("typing must update the save field");
        assert!(edited.contains('2'));
        frame.save_path_text = edited;
        actions.clear();
        let mut input = accessibility_input();
        input.events = vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }];
        let _ = run_frame(&context, input, |ui| {
            render_save_path_entry(ui, &mut actions, &frame);
        });
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, UiAction::SaveEnteredPath))
        );
    }

    #[test]
    fn no_image_rating_surfaces_name_the_required_next_step() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.dock.has_image = false;
        frame.file_path = None;
        frame.playlist_pos = None;
        frame.rating.folder_count = 0;
        frame.rating.current_catalog_index = None;

        assert_eq!(
            frame.chrome_view_model().rating_menu_label(),
            "Rating: Open an image"
        );
        assert_eq!(
            frame.chrome_view_model().rating_filter_menu_label(),
            "Rating Filter: Open a folder"
        );

        frame.is_opening = true;
        frame.folder_scan_busy = true;
        assert_eq!(
            frame.chrome_view_model().rating_menu_label(),
            "Rating: Loading image"
        );
        assert_eq!(
            frame.chrome_view_model().rating_filter_menu_label(),
            "Rating Filter: Reading folder..."
        );
        frame.is_opening = false;
        frame.folder_scan_busy = false;

        let output = run_frame(&context, accessibility_input(), |ui| {
            let mut actions = Vec::new();
            rating_menu(ui, &mut actions, frame.chrome_view_model());
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("unavailable-rating AccessKit update should be generated");
        assert!(update.nodes.iter().any(|(_, node)| {
            node.value() == Some("Open an image to assign a rating.")
                || node.label() == Some("Open an image to assign a rating.")
        }));
        let radios = update
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == egui::accesskit::Role::RadioButton)
            .collect::<Vec<_>>();
        assert_eq!(radios.len(), 6);
        assert!(radios.iter().all(|(_, node)| node.is_disabled()));
    }

    #[test]
    fn rating_filter_menu_exposes_all_thresholds_as_radio_buttons() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.rating.filter = crate::ratings::RatingFilter::AtLeast(
            crate::ratings::Rating::new(3).expect("valid test rating"),
        );
        frame.rating.folder_count = 12;
        frame.rating.rated_count = 4;
        let output = run_frame(&context, accessibility_input(), |ui| {
            let mut actions = Vec::new();
            rating_filter_menu(ui, &mut actions, frame.chrome_view_model());
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("rating-filter AccessKit update should be generated");
        let radios = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .filter(|node| node.role() == egui::accesskit::Role::RadioButton)
            .collect::<Vec<_>>();
        assert_eq!(radios.len(), 7);
        assert!(radios.iter().any(|node| {
            node.label() == Some("All images")
                && node.toggled() == Some(egui::accesskit::Toggled::False)
        }));
        assert!(radios.iter().any(|node| {
            node.label() == Some("Rating filter: Unrated")
                && node.toggled() == Some(egui::accesskit::Toggled::False)
        }));
        for minimum in 1..=5 {
            let expected = format!("Rating filter: At least {minimum}");
            let node = radios
                .iter()
                .find(|node| node.label() == Some(expected.as_str()))
                .unwrap_or_else(|| panic!("missing rating filter: {expected}"));
            assert_eq!(
                node.toggled(),
                Some(if minimum == 3 {
                    egui::accesskit::Toggled::True
                } else {
                    egui::accesskit::Toggled::False
                })
            );
        }
        assert!(
            update
                .nodes
                .iter()
                .any(|(_, node)| { node.label() == Some("4 of 12 rated") })
        );
    }

    #[test]
    fn save_overwrite_confirmation_is_explicit_and_focuses_cancel() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.save_overwrite_pending = true;

        let _ = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("Save As overwrite AccessKit update should be generated");
        let cancel_id = update
            .nodes
            .iter()
            .find_map(|(id, node)| {
                (node.role() == egui::accesskit::Role::Button && node.label() == Some("Cancel"))
                    .then_some(*id)
            })
            .expect("Save As overwrite Cancel button");
        assert_eq!(
            update.focus, cancel_id,
            "the non-destructive overwrite action should receive initial keyboard focus"
        );
        let mut enabled_buttons = update
            .nodes
            .iter()
            .filter_map(|(_, node)| {
                (node.role() == egui::accesskit::Role::Button && !node.is_disabled())
                    .then(|| node.label().map(str::to_owned))
                    .flatten()
            })
            .collect::<Vec<_>>();
        enabled_buttons.sort_unstable();
        assert_eq!(
            enabled_buttons,
            ["Cancel", "Replace file"],
            "only the overwrite dialog may expose enabled accessibility actions"
        );
        let exposed = update
            .nodes
            .iter()
            .flat_map(|(_, node)| [node.label(), node.value()])
            .flatten()
            .collect::<Vec<_>>();
        for expected in [
            "Replace existing file?",
            "The selected Save As destination exists.",
            "viewr rechecks this exact file immediately before replacement",
            "Replace file",
            "Cancel",
        ] {
            assert!(
                exposed.iter().any(|text| text.contains(expected)),
                "missing Save As overwrite content: {expected}; exposed: {exposed:?}"
            );
        }
    }

    #[test]
    fn save_overwrite_modal_discards_every_background_action() {
        let mut frame = accessibility_test_frame();
        frame.save_overwrite_pending = true;
        let actions = actions_owned_by_modal(
            vec![
                UiAction::Open,
                UiAction::Trash,
                UiAction::ConfirmSaveOverwrite,
                UiAction::CancelSaveOverwrite,
                UiAction::ToggleHeal,
            ],
            &frame,
        );

        assert_eq!(actions.len(), 2);
        assert!(matches!(actions[0], UiAction::ConfirmSaveOverwrite));
        assert!(matches!(actions[1], UiAction::CancelSaveOverwrite));
    }

    #[test]
    fn rating_disclosure_discards_every_background_action() {
        let mut frame = accessibility_test_frame();
        frame.rating.pending_disclosure = Some(crate::ratings::RatingAssignment::Set(
            crate::ratings::Rating::new(4).expect("valid test rating"),
        ));
        let actions = actions_owned_by_modal(
            vec![
                UiAction::Open,
                UiAction::Trash,
                UiAction::ConfirmRatingDisclosure,
                UiAction::CancelRatingDisclosure,
                UiAction::ToggleHeal,
            ],
            &frame,
        );

        assert_eq!(actions.len(), 2);
        assert!(matches!(actions[0], UiAction::ConfirmRatingDisclosure));
        assert!(matches!(actions[1], UiAction::CancelRatingDisclosure));
    }

    #[test]
    fn first_rating_write_discloses_file_metadata_effects_and_actions() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.rating.pending_disclosure = Some(crate::ratings::RatingAssignment::Set(
            crate::ratings::Rating::new(4).expect("valid test rating"),
        ));
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("rating-disclosure AccessKit update should be generated");
        let cancel_id = update
            .nodes
            .iter()
            .find_map(|(id, node)| {
                (node.role() == egui::accesskit::Role::Button && node.label() == Some("Cancel"))
                    .then_some(*id)
            })
            .expect("rating disclosure Cancel button");
        assert_eq!(
            update.focus, cancel_id,
            "the safe disclosure action should receive initial keyboard focus"
        );
        let exposed = update
            .nodes
            .iter()
            .flat_map(|(_, node)| [node.label(), node.value()])
            .flatten()
            .collect::<Vec<_>>();
        for expected in [
            "Save rating 4 of 5?",
            "Ratings are written into this image file and may be visible to other apps.",
            "viewr updates embedded metadata in the source JPEG. It does not create a database or sidecar.",
            "Save rating",
            "Cancel",
        ] {
            assert!(
                exposed.iter().any(|text| text.contains(expected)),
                "missing rating disclosure content: {expected}; exposed: {exposed:?}"
            );
        }
        assert!(
            exposed.iter().all(|text| !text.contains("?.")),
            "rating disclosure glued a period to the question: {exposed:?}"
        );

        let mut tab_input = accessibility_input();
        tab_input.events.push(egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let tab_output = run_frame(&context, tab_input, |ui| {
            let _ = render(ui, &frame);
        });
        let tab_update = tab_output
            .platform_output
            .accesskit_update
            .expect("tabbed rating-disclosure AccessKit update should be generated");
        assert_ne!(
            tab_update.focus, cancel_id,
            "the modal should not steal focus back to Cancel after its opening frame"
        );
    }

    #[test]
    fn empty_rating_filter_has_a_specific_recovery_state() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.rating.filter = crate::ratings::RatingFilter::AtLeast(
            crate::ratings::Rating::new(4).expect("valid test rating"),
        );
        frame.rating.match_count = 0;
        frame.rating.visible_position = None;
        frame.rating.folder_count = 12;
        frame.dock.has_image = false;
        frame.file_path = None;
        frame.playlist_pos = None;
        frame.filmstrip.clear();
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("rating-empty-state AccessKit update should be generated");
        let nodes = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .collect::<Vec<_>>();
        assert!(nodes.iter().any(|node| {
            node.role() == egui::accesskit::Role::Pane
                && node.label() == Some("No images match rating filter")
        }));
        assert!(nodes.iter().any(|node| {
            node.value() == Some("No images are rated 4 or higher.")
                && node.live() == Some(egui::accesskit::Live::Polite)
        }));
        for expected in [
            "No images are rated 4 or higher.",
            "12 images remain loaded in this folder.",
        ] {
            assert!(nodes.iter().any(|node| node.value() == Some(expected)));
        }
        assert!(nodes.iter().any(|node| {
            node.role() == egui::accesskit::Role::Button && node.label() == Some("Show all images")
        }));
        assert!(nodes.iter().any(|node| {
            node.role() == egui::accesskit::Role::Button
                && node.label() == Some("Show all images")
                && node.keyboard_shortcut() == Some("Esc")
        }));
        assert!(
            nodes
                .iter()
                .all(|node| { !matches!(node.label(), Some("Open File" | "Open Folder")) })
        );
    }

    #[test]
    fn first_image_names_a_busy_folder_scan() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.folder_scan_busy = true;
        frame.playlist_pos = None;
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("folder-scan status AccessKit update should be generated");
        assert!(update.nodes.iter().any(|(_, node)| {
            node.value() == Some("Reading folder...") || node.label() == Some("Reading folder...")
        }));
    }

    #[test]
    fn empty_window_folder_scan_names_reading_folder_and_shows_progress() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.dock.has_image = false;
        frame.folder_scan_busy = true;
        frame.playlist_pos = None;
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("folder-scan status AccessKit update should be generated");
        assert!(update.nodes.iter().any(|(_, node)| {
            node.value() == Some("Reading folder...") || node.label() == Some("Reading folder...")
        }));
        let labels: Vec<_> = update.nodes.iter().filter_map(|(_, n)| n.label()).collect();
        assert!(!labels.contains(&"Open File"));
        assert!(!labels.contains(&"Open Folder"));
    }

    #[test]
    fn rating_outcome_toast_is_polite_while_ordinary_toast_stays_non_live() {
        let rating_context = egui::Context::default();
        rating_context.enable_accesskit();
        let mut rating_frame = accessibility_test_frame();
        rating_frame.toast = Some(ToastView {
            text: "Rating 4 of 5 saved.".to_owned(),
            announcement: ToastAnnouncement::PoliteStatus,
        });
        let rating_output = run_frame(&rating_context, accessibility_input(), |ui| {
            let _ = render(ui, &rating_frame);
        });
        let rating_update = rating_output
            .platform_output
            .accesskit_update
            .expect("rating-toast AccessKit update should be generated");
        assert!(rating_update.nodes.iter().any(|(_, node)| {
            node.value() == Some("Rating 4 of 5 saved.")
                && node.live() == Some(egui::accesskit::Live::Polite)
        }));

        let ordinary_context = egui::Context::default();
        ordinary_context.enable_accesskit();
        let mut ordinary_frame = accessibility_test_frame();
        ordinary_frame.toast = Some(visual_toast("Saved copy · EXIF retained"));
        let ordinary_output = run_frame(&ordinary_context, accessibility_input(), |ui| {
            let _ = render(ui, &ordinary_frame);
        });
        let ordinary_update = ordinary_output
            .platform_output
            .accesskit_update
            .expect("ordinary-toast AccessKit update should be generated");
        assert!(ordinary_update.nodes.iter().any(|(_, node)| {
            node.value() == Some("Saved copy · EXIF retained")
                && node.live() != Some(egui::accesskit::Live::Polite)
        }));
    }

    #[test]
    fn ordinary_trash_outcome_stays_in_top_chrome() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.toast = Some(visual_toast("Moved to Trash. Undo with U."));
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("trash outcome AccessKit update should be generated");
        let notice = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| {
                node.value() == Some("Moved to Trash. Undo with U.")
                    || node.label() == Some("Moved to Trash. Undo with U.")
            })
            .expect("trash outcome notice");
        let bounds = notice.bounds().expect("trash outcome bounds");
        assert!(bounds.y1 <= f64::from(TOP_BAR_HEIGHT));
        assert_ne!(notice.live(), Some(egui::accesskit::Live::Polite));
    }

    #[test]
    fn edited_pixels_keep_a_non_live_save_as_cue() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.has_unsaved_pixel_edits = true;
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("edited-pixel cue AccessKit update should be generated");
        assert!(update.nodes.iter().any(|(_, node)| {
            (node.value() == Some("Edited pixels are in memory. Save As writes a copy.")
                || node.label() == Some("Edited pixels are in memory. Save As writes a copy."))
                && node.live() != Some(egui::accesskit::Live::Polite)
        }));
    }

    #[test]
    fn folder_sort_menu_has_one_persisted_selection() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let frame = accessibility_test_frame();
        let output = run_frame(&context, accessibility_input(), |ui| {
            folder_sort_menu(ui, &mut Vec::new(), &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("folder-sort AccessKit update should be generated");
        let radios = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .filter(|node| node.role() == egui::accesskit::Role::RadioButton)
            .collect::<Vec<_>>();
        assert_eq!(radios.len(), 2);
        assert_eq!(
            radios
                .iter()
                .filter(|node| node.toggled() == Some(egui::accesskit::Toggled::True))
                .count(),
            1
        );
        assert!(radios.iter().any(|node| {
            node.label() == Some("Latest First")
                && node.toggled() == Some(egui::accesskit::Toggled::True)
        }));
        assert!(update.nodes.iter().any(|(_, node)| {
            node.value().is_some_and(|value| {
                value.contains("does not receive the file manager's current sort")
            })
        }));
    }

    #[test]
    fn folder_sort_menu_label_follows_the_selected_language() {
        assert_eq!(
            super::folder_sort_menu_label(Language::English, "Latest First"),
            "Folder Sort: Latest First"
        );
        assert_eq!(
            super::folder_sort_menu_label(Language::English, "Name"),
            "Folder Sort: Name"
        );
        let spanish = Language::Spanish.text(tr!("Latest First"));
        assert_eq!(spanish, "Más recientes primero");
        assert_eq!(
            super::folder_sort_menu_label(Language::Spanish, spanish),
            "Orden de carpeta: Más recientes primero"
        );
        let french = Language::French.text(tr!("Latest First"));
        assert!(french.contains('\u{2019}'));
        assert_eq!(
            super::folder_sort_menu_label(Language::French, french),
            format!("Tri du dossier : {french}")
        );
        let german = Language::German.text(tr!("Latest First"));
        assert_eq!(german, "Neueste zuerst");
        assert_eq!(
            super::folder_sort_menu_label(Language::German, german),
            "Ordnersortierung: Neueste zuerst"
        );
        let braced = super::folder_sort_menu_label(Language::English, "keep {brace}");
        assert!(braced.contains("keep {brace}"));
        assert!(!braced.contains("{sort}"));
        let pseudo_sort = Language::Pseudo.text(tr!("Name"));
        let pseudo = super::folder_sort_menu_label(Language::Pseudo, pseudo_sort);
        assert!(pseudo.contains("Name"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{sort}"));
    }

    #[test]
    fn privacy_category_line_follows_the_selected_language() {
        for (language, category, line) in [
            (
                Language::English,
                "location-related data",
                "Present: location-related data",
            ),
            (
                Language::Spanish,
                "datos de ubicación",
                "Presente: datos de ubicación",
            ),
            (
                Language::French,
                "données de localisation",
                "Présent : données de localisation",
            ),
            (
                Language::German,
                "ortsbezogene Daten",
                "Vorhanden: ortsbezogene Daten",
            ),
        ] {
            let shown = language.text(tr!("location-related data"));
            assert_eq!(shown, category);
            assert_eq!(super::privacy_category_line(language, shown), line);
        }
        let owner = Language::French.text(tr!("owner or author data"));
        assert!(owner.contains('\u{2019}'));
        assert_eq!(
            super::privacy_category_line(Language::French, owner),
            format!("Présent : {owner}")
        );
        let braced = super::privacy_category_line(Language::English, "keep {brace}");
        assert!(braced.contains("keep {brace}"));
        assert!(!braced.contains("{category}"));
        let pseudo_category = Language::Pseudo.text(tr!("location-related data"));
        let pseudo = super::privacy_category_line(Language::Pseudo, pseudo_category);
        assert!(pseudo.contains("location-related data"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{category}"));
    }

    #[test]
    fn exif_count_line_follows_the_selected_language() {
        assert_eq!(
            super::exif_count_line(Language::English, 1),
            "1 supported EXIF tag detected."
        );
        assert_eq!(
            super::exif_count_line(Language::English, 7),
            "7 supported EXIF tags detected."
        );
        assert_eq!(
            super::exif_count_line(Language::Spanish, 1),
            "1 etiqueta EXIF compatible detectada."
        );
        assert_eq!(
            super::exif_count_line(Language::Spanish, 7),
            "7 etiquetas EXIF compatibles detectadas."
        );
        assert_eq!(
            super::exif_count_line(Language::French, 1),
            "1 balise EXIF prise en charge détectée."
        );
        assert_eq!(
            super::exif_count_line(Language::French, 7),
            "7 balises EXIF prises en charge détectées."
        );
        assert_eq!(
            super::exif_count_line(Language::German, 1),
            "1 unterstütztes EXIF-Tag erkannt."
        );
        assert_eq!(
            super::exif_count_line(Language::German, 7),
            "7 unterstützte EXIF-Tags erkannt."
        );
        let pseudo = super::exif_count_line(Language::Pseudo, 7);
        assert!(pseudo.contains("7 supported EXIF tags detected."));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{count}"));
        let braced = Language::English.fill(
            tr!("{count} supported EXIF tags detected."),
            &[("count", "keep {brace}")],
        );
        assert!(braced.as_str().contains("keep {brace}"));
        assert!(!braced.as_str().contains("{count}"));
    }

    #[test]
    fn source_privacy_reports_categories_and_an_honest_scan_limit() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.details = Some(crate::image_info::ImageDetails {
            exif_tag_count: 7,
            has_location: true,
            has_owner_or_author: true,
            has_device_identifier: true,
            has_description_or_comment: true,
            has_software_history: true,
            has_embedded_thumbnail: true,
            has_maker_specific_data: true,
            ..Default::default()
        });
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let values = update
            .nodes
            .iter()
            .filter_map(|(_, node)| node.value())
            .collect::<Vec<_>>();
        for expected in [
            "Source Privacy",
            "7 supported EXIF tags detected.",
            "Present: location-related data",
            "Present: owner or author data",
            "Present: camera, lens, or image identifiers",
            "Present: description or comment data",
            "Present: software history",
            "Present: embedded thumbnail",
            "Present: maker-specific data",
            "Presence only. Sensitive values stay hidden on screen.",
            "Limited EXIF scan. Other metadata or hidden pixel data may still exist.",
        ] {
            assert!(
                values.contains(&expected),
                "missing privacy text: {expected}"
            );
        }
    }

    #[test]
    fn absent_supported_exif_is_not_presented_as_a_complete_privacy_verdict() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.details = Some(crate::image_info::ImageDetails::default());
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let values = update
            .nodes
            .iter()
            .filter_map(|(_, node)| node.value())
            .collect::<Vec<_>>();
        assert!(values.contains(&"No supported EXIF detected."));
        assert!(
            values.contains(
                &"Limited EXIF scan. Other metadata or hidden pixel data may still exist."
            )
        );
        assert!(!values.iter().any(|value| value.contains("metadata-free")));
    }

    #[test]
    fn page_navigator_publishes_identifiable_accessible_controls() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.pages = Some(PageUiInfo {
            index: 1,
            count: 3,
            noun: "Page",
            can_previous: true,
            can_next: true,
            accessibility_label: "Page 2 of 3, 800 by 600".into(),
            visible_label: "Page 2 of 3".into(),
        });
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let nodes = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .collect::<Vec<_>>();
        assert!(
            nodes.iter().any(|node| {
                node.role() == egui::accesskit::Role::Button
                    && node.label() == Some("Previous page")
            }),
            "missing accessible previous-page action"
        );
        assert!(
            nodes
                .iter()
                .any(|node| node.role() == egui::accesskit::Role::Button
                    && node.label() == Some("Next page")),
            "missing accessible next-page action"
        );
        assert!(
            nodes
                .iter()
                .any(|node| node.label() == Some("Page 2 of 3, 800 by 600")
                    || node.value() == Some("Page 2 of 3, 800 by 600")),
            "missing identifiable page position"
        );
    }

    #[test]
    fn animation_frame_label_follows_the_selected_language() {
        assert_eq!(
            super::animation_frame_label(Language::English, 1, 3),
            "Frame 2 of 3"
        );
        assert_eq!(
            super::animation_frame_label(Language::Spanish, 1, 3),
            "Fotograma 2 de 3"
        );
        assert_eq!(
            super::animation_frame_label(Language::French, 1, 3),
            "Trame 2 sur 3"
        );
        assert_eq!(
            super::animation_frame_label(Language::German, 1, 3),
            "Einzelbild 2 von 3"
        );
        let pseudo = super::animation_frame_label(Language::Pseudo, 1, 3);
        assert!(pseudo.contains("Frame 2 of 3"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{current}"));
        assert!(!pseudo.contains("{total}"));
        let braced = Language::English.fill(
            tr!("Frame {current} of {total}"),
            &[("current", "keep {brace}"), ("total", "3")],
        );
        assert!(braced.as_str().contains("keep {brace}"));
        assert!(braced.as_str().contains(" of 3"));
        assert!(!braced.as_str().contains("{current}"));
        assert!(!braced.as_str().contains("{total}"));
    }

    #[test]
    fn animation_controls_publish_playback_and_step_semantics() {
        for (is_playing, playback_action, hidden_action) in
            [(false, "Play", "Pause"), (true, "Pause", "Play")]
        {
            let context = egui::Context::default();
            context.enable_accesskit();
            let mut frame = accessibility_test_frame();
            frame.animation = Some(super::AnimationUiInfo {
                frame_index: 1,
                frame_count: 3,
                is_playing,
                can_previous: true,
                can_next: true,
            });
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, &frame);
            });
            let update = output
                .platform_output
                .accesskit_update
                .expect("AccessKit update should be generated");
            let nodes = update
                .nodes
                .iter()
                .map(|(_, node)| node)
                .collect::<Vec<_>>();

            for expected in [playback_action, "Previous frame", "Next frame"] {
                assert!(
                    nodes.iter().any(|node| {
                        node.role() == egui::accesskit::Role::Button
                            && node.label() == Some(expected)
                    }),
                    "missing accessible animation action {expected}"
                );
            }
            assert!(
                nodes.iter().all(|node| {
                    node.role() != egui::accesskit::Role::Button
                        || node.label() != Some(hidden_action)
                }),
                "animation exposed both playback actions"
            );
            assert!(
                nodes.iter().any(|node| {
                    node.label() == Some("Frame 2 of 3") || node.value() == Some("Frame 2 of 3")
                }),
                "missing identifiable animation position"
            );
        }
    }

    #[test]
    fn animation_playback_stays_disabled_while_a_copy_is_running() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.copy_busy = true;
        frame.animation = Some(super::AnimationUiInfo {
            frame_index: 1,
            frame_count: 3,
            is_playing: false,
            can_previous: true,
            can_next: true,
        });
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let play = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| {
                node.role() == egui::accesskit::Role::Button && node.label() == Some("Play")
            })
            .expect("Play");
        assert!(play.is_disabled());
        let previous = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.label() == Some("Previous frame"))
            .expect("Previous frame");
        assert!(!previous.is_disabled());
    }

    #[test]
    fn open_with_context_action_explains_source_and_reload_boundaries() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.context_menu_pos = Some([100.0, 100.0]);
        assert!(control_enabled(&frame, ChromeControl::OpenWith));
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let nodes = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .collect::<Vec<_>>();
        assert!(
            nodes.iter().any(|node| {
                node.role() == egui::accesskit::Role::Button && node.label() == Some("Open With...")
            }),
            "missing accessible Open With action"
        );
        assert!(
            nodes
                .iter()
                .any(|node| node.value() == Some(OPEN_WITH_HELP))
        );
    }

    #[test]
    fn context_copy_publishes_the_on_screen_image_action() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.context_menu_pos = Some([100.0, 100.0]);
        assert!(control_enabled(&frame, ChromeControl::CopyImage));
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let copy = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| {
                node.role() == egui::accesskit::Role::Button && node.label() == Some("Copy")
            })
            .expect("accessible Copy action");
        let shortcut = format!("{}+C", super::PRIMARY_MODIFIER);
        assert_eq!(copy.keyboard_shortcut(), Some(shortcut.as_str()));
        assert_eq!(copy.description(), Some(COPY_IMAGE_HELP));

        frame.crop_busy = true;
        assert!(!control_enabled(&frame, ChromeControl::CopyImage));
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        assert!(
            update.nodes.iter().any(|(_, node)| {
                node.role() == egui::accesskit::Role::Button
                    && node.label() == Some("Copy")
                    && node.keyboard_shortcut() == Some(shortcut.as_str())
            }),
            "Copy stays in the right-click menu while a crop is applying"
        );
    }

    #[test]
    fn context_spot_heal_uses_shared_dynamic_state_and_accessibility() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.context_menu_pos = Some([100.0, 100.0]);
        frame.heal_supported = false;
        frame.heal_busy = true;

        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let node = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| {
                node.role() == egui::accesskit::Role::Button
                    && node.label() == Some("Finishing Spot Heal... (J)")
            })
            .expect("dynamic Spot Heal context action");

        assert!(node.is_disabled());
    }

    #[test]
    fn context_tool_labels_follow_the_selected_language() {
        for language in [Language::Spanish, Language::French, Language::German] {
            let context = egui::Context::default();
            context.enable_accesskit();
            let mut frame = accessibility_test_frame();
            frame.language = language;
            frame.context_menu_pos = Some([100.0, 100.0]);
            frame.heal_busy = true;
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, &frame);
            });
            let update = output
                .platform_output
                .accesskit_update
                .expect("AccessKit update");
            let heal = crate::chrome::name_with_shortcut(
                language,
                language.text(tr!("Finishing Spot Heal...")),
                "J",
            );
            let crop = crate::chrome::name_with_shortcut(language, language.text(tr!("Crop")), "C");
            let open_with = language.text(tr!("Open With..."));
            assert_ne!(heal, "Finishing Spot Heal... (J)");
            assert_ne!(crop, "Crop (C)");
            assert_ne!(open_with, "Open With...");
            let labels = update
                .nodes
                .iter()
                .filter_map(|(_, node)| node.label())
                .collect::<Vec<_>>();
            assert!(
                labels.contains(&heal.as_str()),
                "missing translated Spot Heal context label: {heal}; labels: {labels:?}"
            );
            assert!(
                labels.contains(&crop.as_str()),
                "missing translated Crop context label: {crop}; labels: {labels:?}"
            );
            assert!(
                labels.contains(&open_with),
                "missing translated Open With label: {open_with}; labels: {labels:?}"
            );
        }
    }

    #[test]
    fn sequence_step_names_follow_the_selected_language() {
        for (language, noun, previous_source, next_source) in [
            (
                Language::Spanish,
                "Page",
                tr!("Previous page"),
                tr!("Next page"),
            ),
            (
                Language::French,
                "Page",
                tr!("Previous page"),
                tr!("Next page"),
            ),
            (
                Language::German,
                "Page",
                tr!("Previous page"),
                tr!("Next page"),
            ),
            (
                Language::Spanish,
                "Icon",
                tr!("Previous Icon"),
                tr!("Next Icon"),
            ),
        ] {
            let mut frame = accessibility_test_frame();
            frame.language = language;
            frame.pages = Some(PageUiInfo {
                index: 1,
                count: 3,
                noun,
                can_previous: true,
                can_next: true,
                accessibility_label: "2 of 3".into(),
                visible_label: "2 / 3".into(),
            });
            frame.animation = Some(super::AnimationUiInfo {
                frame_index: 1,
                frame_count: 3,
                is_playing: false,
                can_previous: true,
                can_next: true,
            });
            let nodes = accesskit_nodes(&frame);
            for (source, shortcut) in [
                (previous_source, "["),
                (next_source, "]"),
                (tr!("Previous frame"), "["),
                (tr!("Next frame"), "]"),
            ] {
                assert_sequence_step(&nodes, language, source, shortcut);
            }
        }
    }

    fn assert_sequence_step(
        nodes: &[egui::accesskit::Node],
        language: Language,
        english: &'static str,
        shortcut: &str,
    ) {
        let name = language.text(english);
        let buttons: Vec<_> = nodes
            .iter()
            .filter(|node| {
                node.role() == egui::accesskit::Role::Button && node.label() == Some(name)
            })
            .collect();
        assert!(!buttons.is_empty(), "missing accessible step {name}");
        assert!(
            buttons
                .iter()
                .all(|node| node.keyboard_shortcut() == Some(shortcut)),
            "{name} must keep shortcut {shortcut}"
        );
        assert!(
            nodes.iter().all(|node| node.label() != Some(english)),
            "step name stayed English: {english}"
        );
        let hover = crate::chrome::name_with_shortcut(language, name, shortcut);
        assert_ne!(hover, name);
        assert!(
            nodes
                .iter()
                .all(|node| node.label() != Some(hover.as_str())),
            "step hover must not replace the accessible name: {hover}"
        );
    }

    #[test]
    fn active_tools_publish_selected_state_across_shared_adapters() {
        let adapter_context = egui::Context::default();
        adapter_context.enable_accesskit();
        let mut crop_frame = accessibility_test_frame();
        crop_frame.is_cropping = true;
        let crop = crop_frame.chrome_view_model().crop_control();
        let mut heal_frame = accessibility_test_frame();
        heal_frame.dock.heal_active = true;
        heal_frame.heal_busy = true;
        let heal = heal_frame.chrome_view_model().heal_control();
        let adapter_output = run_frame(&adapter_context, accessibility_input(), |ui| {
            let _ = context_tool_button(ui, Language::English, crop);
            let _ = menu_tool_button(ui, heal);
        });
        let adapter_update = adapter_output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        for label in ["Cancel Crop (Esc)", "Finish Spot Heal"] {
            let node = adapter_update
                .nodes
                .iter()
                .map(|(_, node)| node)
                .find(|node| node.label() == Some(label))
                .unwrap_or_else(|| panic!("missing active tool adapter: {label}"));
            assert_eq!(node.toggled(), Some(egui::accesskit::Toggled::True));
            assert_eq!(node.keyboard_shortcut(), Some("Esc"));
            assert!(!node.is_disabled());
        }

        let dock_context = egui::Context::default();
        dock_context.enable_accesskit();
        let dock_output = run_frame(&dock_context, accessibility_input(), |ui| {
            let _ = render(ui, &heal_frame);
        });
        let dock_update = dock_output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let dock_heal = dock_update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.label() == Some("Finish Spot Heal (Esc)"))
            .expect("active dock Spot Heal action");
        assert_eq!(dock_heal.toggled(), Some(egui::accesskit::Toggled::True));
        assert_eq!(dock_heal.keyboard_shortcut(), Some("Esc"));
        assert!(!dock_heal.is_disabled());
    }

    #[test]
    fn a_missing_source_is_persistent_polite_status() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.source_gone = true;
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        assert!(update.nodes.iter().any(|(_, node)| {
            node.role() == egui::accesskit::Role::Label
                && node.value() == Some(crate::file_coherence::CURRENT_GONE)
                && node.live() == Some(egui::accesskit::Live::Polite)
        }));
    }

    #[test]
    fn external_handoff_reminder_is_persistent_polite_status() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.external_edit_pending = true;
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let expected = crate::file_coherence::external_edit_accessible_status(frame.language, None);
        assert!(update.nodes.iter().any(|(_, node)| {
            node.role() == egui::accesskit::Role::Label
                && node.value() == Some(expected.as_str())
                && node.live() == Some(egui::accesskit::Live::Polite)
        }));
    }

    #[test]
    fn external_edit_status_follows_the_selected_language() {
        for language in [Language::Spanish, Language::French, Language::German] {
            let context = egui::Context::default();
            context.enable_accesskit();
            let mut reminder = accessibility_test_frame();
            reminder.language = language;
            reminder.external_edit_pending = true;
            let reminder_output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, &reminder);
            });
            let reminder_update = reminder_output
                .platform_output
                .accesskit_update
                .expect("AccessKit update");
            let reminder_text =
                crate::file_coherence::external_edit_accessible_status(language, None);
            assert_ne!(
                reminder_text,
                crate::file_coherence::RELOAD_REMINDER,
                "standalone external-edit speech stayed English"
            );
            assert!(reminder_update.nodes.iter().any(|(_, node)| {
                node.value() == Some(reminder_text.as_str())
                    && node.live() == Some(egui::accesskit::Live::Polite)
            }));

            let mut failed = accessibility_test_frame();
            failed.language = language;
            failed.external_edit_pending = true;
            failed.selected_file_name = Some("target.png".to_owned());
            failed.load_error = Some("Could not decode this image".to_owned());
            let failed_output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, &failed);
            });
            let failed_update = failed_output
                .platform_output
                .accesskit_update
                .expect("AccessKit update");
            let detail = image_open_status(language, false, true, Some("target.png"))
                .expect("named open failure");
            let combined = crate::file_coherence::external_edit_accessible_status(
                language,
                Some(detail.as_str()),
            );
            assert!(combined.contains(detail.as_str()));
            assert!(combined.contains(reminder_text.as_str()));
            assert_ne!(
                combined,
                format!(
                    "{} {}",
                    crate::file_coherence::RELOAD_REMINDER,
                    "Could not open target.png"
                )
            );
            assert!(
                failed_update.nodes.iter().any(|(_, node)| {
                    node.role() == egui::accesskit::Role::Label
                        && node.value() == Some(combined.as_str())
                        && node.live() == Some(egui::accesskit::Live::Polite)
                }),
                "missing translated external-edit status: {combined}"
            );
            let badge = language.text(tr!("External F5"));
            assert!(
                !failed_update
                    .nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some(badge)),
                "the visual badge must not duplicate speech"
            );
        }
    }

    #[test]
    fn failed_reload_keeps_the_external_handoff_reminder_visible() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.external_edit_pending = true;
        frame.selected_file_name = Some("target.png".to_owned());
        frame.load_error = Some("Could not decode this image".to_owned());
        let mut input = accessibility_input();
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(640.0, 480.0),
        ));
        let mut badge_text_width = 0.0;
        let mut primary_token_width = 0.0;
        let badge_label = frame.language.text(tr!("External F5")).to_owned();
        let output = run_frame(&context, input, |ui| {
            badge_text_width = ui
                .painter()
                .layout_no_wrap(
                    badge_label.clone(),
                    egui::FontId::proportional(11.5),
                    egui::Color32::WHITE,
                )
                .size()
                .x;
            primary_token_width = ui
                .painter()
                .layout_no_wrap(
                    "Could not".to_owned(),
                    egui::FontId::proportional(12.5),
                    egui::Color32::WHITE,
                )
                .size()
                .x;
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        assert!(
            !update
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some(badge_label.as_str())),
            "the visual badge must not duplicate speech"
        );
        let expected = crate::file_coherence::external_edit_accessible_status(
            frame.language,
            Some("Could not open target.png"),
        );
        assert_eq!(
            expected,
            "Source may have changed. Press F5 when it is safe to reload. Could not open target.png"
        );
        let status = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| {
                node.role() == egui::accesskit::Role::Label
                    && node.value() == Some(expected.as_str())
                    && node.live() == Some(egui::accesskit::Live::Polite)
            })
            .expect("combined external-edit and failed-reload status");
        let status_bounds = status.bounds().expect("top status bounds");
        assert!(
            f64::from(primary_token_width) <= status_bounds.x1 - status_bounds.x0,
            "the compact primary status token must fit beside the external badge"
        );

        let layout_context = egui::Context::default();
        let mut layout_input = accessibility_input();
        layout_input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(TOP_STATUS_COMPACT_MAX_WIDTH, 48.0),
        ));
        let mut responses = None;
        let _ = run_frame(&layout_context, layout_input, |ui| {
            let mut layout_frame = accessibility_test_frame();
            layout_frame.external_edit_pending = true;
            responses = add_top_status_with_external_edit(
                ui,
                &layout_frame,
                Some("Could not open target.png"),
                chrome_colors_for(crate::theme::Mode::Dark),
                TOP_STATUS_COMPACT_MAX_WIDTH,
            );
        });
        let (badge, primary) = responses.expect("external badge and primary status responses");
        assert!(
            badge_text_width <= badge.rect.width(),
            "the complete external badge must be visible"
        );
        assert!(
            primary_token_width <= primary.rect.width(),
            "the recognizable primary status token must be visible"
        );
        assert!(
            badge.rect.width() + primary.rect.width() + 4.0 <= TOP_STATUS_COMPACT_MAX_WIDTH + 1.0,
            "both visible status signals must stay inside the compact allocation"
        );
    }

    #[test]
    fn empty_state_publishes_file_access_scope_and_actions() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.dock.has_image = false;
        frame.file_path = None;
        frame.playlist_pos = None;
        frame.filmstrip.clear();
        let mut input = accessibility_input();
        let screen_rect =
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(640.0, 480.0));
        input.screen_rect = Some(screen_rect);

        let output = run_frame(&context, input, |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let nodes = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .collect::<Vec<_>>();
        let labels = nodes
            .iter()
            .filter_map(|node| node.label())
            .collect::<Vec<_>>();
        let values = nodes
            .iter()
            .filter_map(|node| node.value())
            .collect::<Vec<_>>();

        for expected in [crate::shortcuts::FIRST_RUN_SCOPE, LOCAL_PRIVACY_SUMMARY] {
            assert!(
                nodes.iter().any(|node| {
                    node.role() == egui::accesskit::Role::Label && node.value() == Some(expected)
                }),
                "missing empty-state accessible text: {expected}; values: {values:?}"
            );
        }
        for expected in ["Open File", "Open Folder", "Paste Path"] {
            assert!(
                nodes.iter().any(|node| {
                    node.role() == egui::accesskit::Role::Button && node.label() == Some(expected)
                }),
                "missing empty-state action: {expected}; labels: {labels:?}"
            );
        }

        let card = nodes
            .iter()
            .find(|node| {
                node.role() == egui::accesskit::Role::Pane && node.label() == Some("Open an image")
            })
            .expect("empty-state card node");
        let card_bounds = card.bounds().expect("empty-state card bounds");
        assert!(
            card_bounds.x0 >= f64::from(screen_rect.left())
                && card_bounds.x1 <= f64::from(screen_rect.right())
                && card_bounds.y0 >= f64::from(screen_rect.top())
                && card_bounds.y1 <= f64::from(screen_rect.bottom()),
            "empty-state card escaped the minimum window: {card_bounds:?}"
        );
        let scope = nodes
            .iter()
            .find(|node| node.value() == Some(crate::shortcuts::FIRST_RUN_SCOPE))
            .expect("scope text node");
        let open_file = nodes
            .iter()
            .find(|node| node.label() == Some("Open File"))
            .expect("Open File node");
        let open_folder = nodes
            .iter()
            .find(|node| node.label() == Some("Open Folder"))
            .expect("Open Folder node");
        let privacy = nodes
            .iter()
            .find(|node| node.value() == Some(LOCAL_PRIVACY_SUMMARY))
            .expect("privacy text node");
        for (name, node) in [
            ("scope", scope),
            ("Open File", open_file),
            ("Open Folder", open_folder),
            ("privacy", privacy),
        ] {
            assert_accesskit_node_within(name, node, card);
        }
        assert!(
            scope.bounds().expect("scope bounds").y1
                <= open_file.bounds().expect("Open File bounds").y0
        );
        assert!(
            open_file.bounds().expect("Open File bounds").y1
                <= privacy.bounds().expect("privacy bounds").y0
        );
    }

    fn folder_failure_frame(position: (usize, usize), allow_retry: bool) -> UiFrameOwned {
        let mut frame = accessibility_test_frame();
        frame.dock.has_image = false;
        frame.playlist_pos = Some(position);
        frame.selected_file_name = Some("DSC_0001.ARW".to_owned());
        frame.file_path = Some("C:/photos/DSC_0001.ARW".to_owned());
        frame.load_error = Some("viewr does not open camera RAW files yet.".to_owned());
        frame.load_retry_allowed = allow_retry;
        frame.filmstrip.clear();
        frame
    }

    fn accesskit_tree_in(
        frame: &UiFrameOwned,
        size: egui::Vec2,
    ) -> (egui::accesskit::TreeUpdate, egui::Rect) {
        let context = egui::Context::default();
        context.enable_accesskit();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        let mut input = accessibility_input();
        input.screen_rect = Some(screen);
        let output = run_frame(&context, input, |ui| {
            let _ = render(ui, frame);
        });
        (
            output
                .platform_output
                .accesskit_update
                .expect("AccessKit update"),
            screen,
        )
    }

    #[test]
    fn pixel_size_label_follows_the_selected_language() {
        for language in [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
        ] {
            assert_eq!(
                super::pixel_size_label(language, false, 1920, 1080),
                "1920 × 1080"
            );
        }
        assert_eq!(
            super::pixel_size_label(Language::English, true, 1920, 1080),
            "Preview 1920 × 1080"
        );
        assert_eq!(
            super::pixel_size_label(Language::Spanish, true, 1920, 1080),
            "Vista previa 1920 × 1080"
        );
        assert_eq!(
            super::pixel_size_label(Language::French, true, 1920, 1080),
            "Aperçu 1920 × 1080"
        );
        assert_eq!(
            super::pixel_size_label(Language::German, true, 1920, 1080),
            "Vorschau 1920 × 1080"
        );
        let pseudo = super::pixel_size_label(Language::Pseudo, false, 1920, 1080);
        assert!(pseudo.contains("1920"));
        assert!(pseudo.contains("1080"));
        assert!(pseudo.contains('×'));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{width}"));
        assert!(!pseudo.contains("{height}"));
    }

    #[test]
    fn dng_preview_is_labelled_on_the_canvas_and_in_image_information() {
        let mut frame = accessibility_test_frame();
        frame.embedded_preview = true;
        frame.file_path = Some("C:/photos/frame.dng".to_owned());
        let (update, _) = accesskit_tree_in(&frame, egui::Vec2::new(1280.0, 800.0));
        let nodes = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .collect::<Vec<_>>();
        let preview = "Preview 1920 × 1080";
        let sentence = "Embedded preview, not the full camera RAW.";
        let shows = |node: &&egui::accesskit::Node, text| {
            node.value() == Some(text) || node.label() == Some(text)
        };
        assert!(
            nodes.iter().any(|node| {
                shows(node, preview)
                    && node
                        .bounds()
                        .is_some_and(|bounds| bounds.y1 <= f64::from(TOP_BAR_HEIGHT))
            }),
            "top bar names the preview size"
        );
        assert!(
            nodes.iter().any(|node| {
                shows(node, sentence)
                    && node
                        .bounds()
                        .is_some_and(|bounds| bounds.y0 >= f64::from(TOP_BAR_HEIGHT))
            }),
            "image information says this is a preview"
        );
        assert!(nodes.iter().any(|node| {
            node.role() == egui::accesskit::Role::Image && node.description() == Some(preview)
        }));
        assert!(nodes.iter().all(|node| {
            node.value() != Some("1920 × 1080")
                && node.label() != Some("1920 × 1080")
                && node.description() != Some("1920 × 1080")
        }));
    }

    #[test]
    fn folder_failure_keeps_position_and_skips_first_run_actions() {
        let raw_sentence = "viewr does not open camera RAW files yet.";
        let heading = "Could not open DSC_0001.ARW";
        let next_photo = "Right for the next photo.";
        let minimum = egui::Vec2::new(640.0, 480.0);
        let (update, screen) = accesskit_tree_in(&folder_failure_frame((2, 43), false), minimum);
        let nodes = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .collect::<Vec<_>>();
        let labels = nodes
            .iter()
            .filter_map(|node| node.label())
            .collect::<Vec<_>>();
        let values = nodes
            .iter()
            .filter_map(|node| node.value())
            .collect::<Vec<_>>();

        assert!(
            values.contains(&"2 / 43"),
            "folder position left the window: {values:?}"
        );
        assert!(
            nodes.iter().any(|node| {
                node.role() == egui::accesskit::Role::Label
                    && node.value() == Some(heading)
                    && node.live() == Some(egui::accesskit::Live::Polite)
            }),
            "failure heading was not a polite status: {values:?}"
        );
        assert!(
            values.contains(&raw_sentence),
            "missing RAW sentence: {values:?}"
        );
        assert!(
            values.contains(&next_photo),
            "a later photo did not name Right: {values:?}"
        );
        for absent in ["Open File", "Open Folder", "Paste Path"] {
            assert!(
                !labels.contains(&absent),
                "{absent} returned on the folder notice: {labels:?}"
            );
        }
        assert!(
            labels.iter().all(|label| !label.contains("Retry")),
            "a deferred RAW file offered Retry: {labels:?}"
        );
        assert!(
            values.iter().all(|value| *value != LOCAL_PRIVACY_SUMMARY),
            "the folder notice repeated the startup privacy line"
        );
        let card = nodes
            .iter()
            .find(|node| {
                node.role() == egui::accesskit::Role::Pane && node.label() == Some(heading)
            })
            .expect("folder notice card");
        let card_bounds = card.bounds().expect("folder notice bounds");
        assert!(
            card_bounds.x0 >= f64::from(screen.left())
                && card_bounds.x1 <= f64::from(screen.right())
                && card_bounds.y0 >= f64::from(screen.top())
                && card_bounds.y1 <= f64::from(screen.bottom()),
            "folder notice escaped the minimum window: {card_bounds:?}"
        );
        for (name, text) in [
            ("heading", heading),
            ("sentence", raw_sentence),
            ("next photo", next_photo),
        ] {
            let node = nodes
                .iter()
                .find(|node| {
                    node.role() == egui::accesskit::Role::Label && node.value() == Some(text)
                })
                .unwrap_or_else(|| panic!("missing {name}"));
            assert_accesskit_node_within(name, node, card);
        }
        let focused = update
            .nodes
            .iter()
            .find(|(id, _)| *id == update.focus)
            .map(|(_, node)| node.label().unwrap_or(""));
        assert!(
            focused.is_none_or(|label| {
                !label.contains("Open File")
                    && !label.contains("Open Folder")
                    && !label.contains("Paste")
                    && !label.contains("Retry")
            }),
            "folder notice took keyboard focus: {focused:?}"
        );
    }

    #[test]
    fn folder_failure_names_right_only_when_a_later_photo_exists() {
        let raw_sentence = "viewr does not open camera RAW files yet.";
        let next_photo = "Right for the next photo.";
        let minimum = egui::Vec2::new(640.0, 480.0);
        let values = |frame: &UiFrameOwned| {
            accesskit_tree_in(frame, minimum)
                .0
                .nodes
                .iter()
                .filter_map(|(_, node)| node.value().map(str::to_owned))
                .collect::<Vec<_>>()
        };

        let sole = values(&folder_failure_frame((1, 1), false));
        assert!(
            sole.iter().any(|value| value == raw_sentence),
            "a one-file folder hid the failure: {sole:?}"
        );
        assert!(
            sole.iter().all(|value| value != next_photo),
            "a one-file folder promised another photo: {sole:?}"
        );

        let last = values(&folder_failure_frame((43, 43), false));
        assert!(
            last.iter().all(|value| value != next_photo),
            "the last photo promised a later one: {last:?}"
        );

        let mut filtered = folder_failure_frame((43, 43), false);
        filtered.rating.filter = crate::ratings::RatingFilter::AtLeast(
            crate::ratings::Rating::new(4).expect("valid test rating"),
        );
        filtered.rating.visible_position = Some((1, 3));
        let filtered_values = values(&filtered);
        assert!(
            filtered_values.iter().any(|value| value == next_photo),
            "a later filtered photo did not name Right: {filtered_values:?}"
        );
    }

    #[test]
    fn folder_failure_offers_retry_without_startup_actions() {
        let minimum = egui::Vec2::new(640.0, 480.0);
        let retry = accesskit_tree_in(&folder_failure_frame((2, 43), true), minimum).0;
        let labels = retry
            .nodes
            .iter()
            .filter_map(|(_, node)| node.label())
            .collect::<Vec<_>>();
        assert!(
            labels.contains(&"Retry opening DSC_0001.ARW"),
            "a retryable folder failure hid Retry: {labels:?}"
        );
        for absent in ["Open File", "Open Folder", "Paste Path"] {
            assert!(
                !labels.contains(&absent),
                "{absent} returned beside Retry: {labels:?}"
            );
        }
    }

    #[test]
    fn opening_and_folderless_failure_keep_their_existing_cards() {
        let next_photo = "Right for the next photo.";
        let minimum = egui::Vec2::new(640.0, 480.0);
        let mut opening = folder_failure_frame((2, 43), false);
        opening.is_opening = true;
        let opening_tree = accesskit_tree_in(&opening, minimum).0;
        let opening_values = opening_tree
            .nodes
            .iter()
            .filter_map(|(_, node)| node.value())
            .collect::<Vec<_>>();
        assert!(
            opening_values.contains(&"Opening DSC_0001.ARW"),
            "an in-progress open left the startup card: {opening_values:?}"
        );
        assert!(
            opening_values.iter().all(|value| *value != next_photo),
            "an in-progress open promised the next photo: {opening_values:?}"
        );

        let mut startup = folder_failure_frame((1, 1), false);
        startup.playlist_pos = None;
        let startup_tree = accesskit_tree_in(&startup, minimum).0;
        let startup_labels = startup_tree
            .nodes
            .iter()
            .filter_map(|(_, node)| node.label())
            .collect::<Vec<_>>();
        assert!(
            startup_labels.contains(&"Open File"),
            "a failed file with no folder lost the startup card: {startup_labels:?}"
        );
    }

    fn empty_state_pane_label(frame: &UiFrameOwned) -> String {
        if frame.folder_scan_busy {
            return frame
                .text(crate::locale::tr!("Reading folder..."))
                .to_owned();
        }
        crate::shortcuts::empty_state_copy(
            frame.language,
            frame.is_opening,
            frame.load_error.as_deref(),
            frame.load_retry_allowed,
            frame.selected_file_name.as_deref(),
        )
        .heading
    }

    fn assert_empty_state_geometry_stays_stable(frame: &UiFrameOwned, state: &str) {
        let context = egui::Context::default();
        context.enable_accesskit();
        let screen_rect =
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1_000.0, 720.0));
        let mut observed = Vec::new();
        let pane_label = empty_state_pane_label(frame);
        // The first Area pass only measures. Bounds below are the settled card.
        let _ = run_frame(
            &context,
            {
                let mut input = accessibility_input();
                input.screen_rect = Some(screen_rect);
                input
            },
            |ui| {
                let _ = render(ui, frame);
            },
        );

        for _ in 0..8 {
            let mut input = accessibility_input();
            input.screen_rect = Some(screen_rect);
            let output = run_frame(&context, input, |ui| {
                let _ = render(ui, frame);
            });
            let update = output
                .platform_output
                .accesskit_update
                .expect("empty-state AccessKit update should be generated");
            observed.push(
                update
                    .nodes
                    .iter()
                    .find_map(|(_, node)| {
                        (node.role() == egui::accesskit::Role::Pane
                            && node.label() == Some(pane_label.as_str()))
                        .then(|| node.bounds())
                        .flatten()
                    })
                    .expect("empty-state card bounds"),
            );
        }

        for pair in observed.windows(2) {
            let previous = pair[0];
            let current = pair[1];
            assert!(
                (previous.y0 - current.y0).abs() <= 1.0
                    && (previous.height() - current.height()).abs() <= 1.0,
                "unchanged {state} state moved between frames: {observed:?}"
            );
        }
    }

    #[test]
    fn empty_opening_and_error_geometry_stays_stable_across_unchanged_frames() {
        let mut frame = accessibility_test_frame();
        frame.dock.has_image = false;
        frame.file_path = None;
        frame.playlist_pos = None;
        frame.filmstrip.clear();
        assert_empty_state_geometry_stays_stable(&frame, "empty");

        frame.is_opening = true;
        frame.selected_file_name = Some("opening.png".to_owned());
        assert_empty_state_geometry_stays_stable(&frame, "opening");

        frame.is_opening = false;
        frame.load_error = Some("The selected image could not be decoded".to_owned());
        assert_empty_state_geometry_stays_stable(&frame, "error");
    }

    #[test]
    fn top_image_facts_have_distinct_reading_space() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let frame = accessibility_test_frame();
        let mut input = accessibility_input();
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1_200.0, 800.0),
        ));

        let output = run_frame(&context, input, |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("top-bar AccessKit update");
        let bounds_for = |value: &str| {
            update
                .nodes
                .iter()
                .map(|(_, node)| node)
                .find(|node| {
                    (node.value() == Some(value) || node.label() == Some(value))
                        && node.bounds().is_some_and(|bounds| {
                            bounds.y0 >= 0.0 && bounds.y1 <= f64::from(TOP_BAR_HEIGHT)
                        })
                })
                .unwrap_or_else(|| panic!("missing top-bar value: {value}"))
                .bounds()
                .unwrap_or_else(|| panic!("missing top-bar bounds: {value}"))
        };
        let name = bounds_for("current.png");
        let dimensions = bounds_for("1920 × 1080");
        let zoom = bounds_for("Image zoom: 100%");
        let rating = bounds_for("Rating: Unrated");
        let position = bounds_for("1 / 2");

        assert!(
            dimensions.x0 - name.x1 >= 8.0,
            "filename and dimensions are crowded: {name:?}, {dimensions:?}"
        );
        assert!(
            zoom.x0 - dimensions.x1 >= 8.0,
            "dimensions and zoom are crowded: {dimensions:?}, {zoom:?}"
        );
        assert!(
            rating.x0 - zoom.x1 >= 8.0,
            "zoom and rating are crowded: {zoom:?}, {rating:?}"
        );
        assert!(
            position.x0 - rating.x1 >= 8.0,
            "rating and folder position are crowded: {rating:?}, {position:?}"
        );
    }

    fn top_bar_bounds_for(frame: &UiFrameOwned, width: f32, value: &str) -> Option<egui::Rect> {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut input = accessibility_input();
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(width, 800.0),
        ));
        let output = run_frame(&context, input, |ui| {
            let _ = render(ui, frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("top-bar AccessKit update");
        update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .filter(|node| node.value() == Some(value))
            .filter_map(egui::accesskit::Node::bounds)
            .find(|bounds| bounds.y0 >= 0.0 && bounds.y1 <= f64::from(TOP_BAR_HEIGHT))
            .map(|bounds| {
                egui::Rect::from_min_max(
                    egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                    egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                )
            })
    }

    #[test]
    fn top_bar_shows_page_and_icon_identity_beside_folder_position() {
        let mut frame = accessibility_test_frame();
        assert!(
            top_bar_bounds_for(&frame, 1_200.0, "Page 2 of 3").is_none(),
            "a still image must not show a page chip"
        );

        frame.pages = Some(PageUiInfo {
            index: 1,
            count: 3,
            noun: "Page",
            can_previous: true,
            can_next: true,
            accessibility_label: "Page 2 of 3, 800 by 600".into(),
            visible_label: "Page 2 of 3".into(),
        });
        let page = top_bar_bounds_for(&frame, 1_200.0, "Page 2 of 3").expect("TIFF page chip");
        let rating = top_bar_bounds_for(&frame, 1_200.0, "Rating: Unrated").expect("rating chip");
        let position = top_bar_bounds_for(&frame, 1_200.0, "1 / 2").expect("folder position");
        assert!(
            page.min.x - rating.max.x >= 8.0 && position.min.x - page.max.x >= 8.0,
            "page chip must sit between rating and folder position: {rating:?}, {page:?}, {position:?}"
        );
        assert!(
            top_bar_bounds_for(&frame, 640.0, "Page 2 of 3").is_some(),
            "page identity must stay visible when compact chrome hides size and zoom"
        );

        frame.pages = Some(PageUiInfo {
            index: 3,
            count: 4,
            noun: "Icon",
            can_previous: true,
            can_next: false,
            accessibility_label: "Icon 4 of 4, 256 by 256".into(),
            visible_label: "Icon 4 of 4 · 256×256".into(),
        });
        assert!(top_bar_bounds_for(&frame, 1_200.0, "Icon 4 of 4 · 256×256").is_some());
    }

    #[test]
    fn toast_width_grants_wide_windows_the_space_metadata_leaves() {
        let width = |available, reserve, content| top_toast_max_width(available, reserve, content);
        assert!((width(900.0, 400.0, 1_270.0) - 500.0).abs() < f32::EPSILON);
        assert!(
            (width(900.0, 680.0, 1_270.0) - TOP_STATUS_MAX_WIDTH).abs() < f32::EPSILON,
            "a wide strip that can spare the standard cap still grants it"
        );
        assert!(
            (width(900.0, 850.0, 1_270.0) - 50.0).abs() < f32::EPSILON,
            "a Preview chip must not let the notice cover the filename slice"
        );
        assert!((width(150.0, 850.0, 1_270.0) - 0.0).abs() < f32::EPSILON);
        assert!(
            (width(500.0, 100.0, 640.0) - TOP_STATUS_COMPACT_MAX_WIDTH).abs() < f32::EPSILON,
            "compact windows keep the compact cap"
        );
    }

    #[test]
    fn operation_budget_keeps_the_filename_reserve_on_wide_windows() {
        let budget = super::top_operation_budget;
        assert_eq!(budget(500.0, 100.0, 640.0), None);
        assert_eq!(budget(500.0, 100.0, 719.0), None);
        assert_eq!(budget(900.0, 400.0, 720.0), Some(500.0));
        assert_eq!(budget(100.0, 150.0, 1_000.0), Some(0.0));
    }

    #[test]
    fn failed_open_status_leaves_the_notice_its_width() {
        let limit =
            |budget, need| super::failed_open_status_limit(budget, need, TOP_STATUS_MAX_WIDTH);
        assert!((limit(500.0, 180.0) - TOP_STATUS_MAX_WIDTH).abs() < f32::EPSILON);
        assert!((limit(350.0, 180.0) - 160.0).abs() < f32::EPSILON);
        assert!((limit(100.0, 180.0) - 0.0).abs() < f32::EPSILON);
    }

    fn page_frame(can_previous: bool, can_next: bool) -> UiFrameOwned {
        let mut frame = accessibility_test_frame();
        frame.dock.show_tools = false;
        frame.dock.show_filmstrip = false;
        frame.dock.show_image_info = false;
        frame.pages = Some(PageUiInfo {
            index: 1,
            count: 3,
            noun: "Page",
            can_previous,
            can_next,
            accessibility_label: "Page 2 of 3, 800 by 600".into(),
            visible_label: "Page 2 of 3".into(),
        });
        frame
    }

    fn top_bar_node(
        update: &egui::accesskit::TreeUpdate,
        label: &str,
    ) -> Option<egui::accesskit::Node> {
        update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| {
                node.label() == Some(label)
                    && node
                        .bounds()
                        .is_some_and(|bounds| bounds.y1 <= f64::from(TOP_BAR_HEIGHT))
            })
            .cloned()
    }

    const MISSING_NOTICE: &str =
        "The selected image is no longer available. Opening the first photo viewr can show.";

    /// Render twice so a changed appearance has applied its fonts, then return
    /// the second frame's tree, the notice's painted galley, and the
    /// filename width AccessKit reports for the unelided text run.
    fn strip_with_notice(
        frame: &UiFrameOwned,
        width: f32,
    ) -> (
        egui::accesskit::TreeUpdate,
        std::sync::Arc<egui::Galley>,
        f32,
    ) {
        let context = egui::Context::default();
        context.set_fonts(crate::typography::font_definitions());
        context.enable_accesskit();
        let mut notice_galley = None;
        let mut name_width = 0.0;
        let mut update = None;
        for _ in 0..2 {
            let mut input = accessibility_input();
            input.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(width, 750.0),
            ));
            let output = run_frame(&context, input, |ui| {
                let _ = render(ui, frame);
                let galley =
                    egui::WidgetText::from(egui::RichText::new("current.png").size(13.5).strong())
                        .into_galley(
                            ui,
                            Some(egui::TextWrapMode::Extend),
                            f32::INFINITY,
                            egui::FontSelection::Default,
                        );
                // The strip is right-aligned. AccessKit reports the text run's
                // right edge, which is the last glyph's end rather than the
                // sum of advances.
                name_width = galley.rows.first().map_or(galley.size().x, |row| {
                    row.glyphs
                        .last()
                        .map_or(row.rect_without_leading_space().width(), |glyph| {
                            glyph.max_x()
                        })
                });
            });
            let message = &frame.toast.as_ref().expect("notice fixture").text;
            for shape in &output.shapes {
                if let egui::epaint::Shape::Text(text) = &shape.shape
                    && text.galley.job.text == *message
                {
                    let bounds = text.galley.rect.translate(text.pos.to_vec2());
                    assert!(
                        shape.clip_rect.contains_rect(bounds),
                        "painted notice is clipped: {bounds:?} vs {:?}",
                        shape.clip_rect
                    );
                    assert!(bounds.top() >= 0.0 && bounds.bottom() <= TOP_BAR_HEIGHT);
                    assert!(text.galley.rows.len() <= 2);
                    notice_galley = Some(std::sync::Arc::clone(&text.galley));
                }
            }
            update = output.platform_output.accesskit_update;
        }
        (
            update.expect("top-bar AccessKit update"),
            notice_galley.expect("painted notice"),
            name_width,
        )
    }

    fn node_bounds(
        update: &egui::accesskit::TreeUpdate,
        text: &str,
    ) -> Option<egui::accesskit::Rect> {
        update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .filter(|node| node.value() == Some(text) || node.label() == Some(text))
            .filter_map(egui::accesskit::Node::bounds)
            .find(|bounds| bounds.y1 <= f64::from(TOP_BAR_HEIGHT))
    }

    fn assert_notice_whole_beside_metadata(frame: &UiFrameOwned, width: f32) {
        let (update, galley, _) = strip_with_notice(frame, width);
        let notice = node_bounds(&update, MISSING_NOTICE).expect("notice in the top strip");
        assert!(!galley.elided, "notice elided at {width} px: {notice:?}");
        assert!(notice.x1 <= f64::from(width));
        let help = node_bounds(&update, "Help").expect("Help menu title");
        let name = crate::prefetch::privacy_safe_file_name(std::path::Path::new(
            frame.file_path.as_ref().expect("filename fixture"),
        ));
        for value in ["Page 2 of 3", "1 / 2", "Rating: Unrated", &name] {
            let other = node_bounds(&update, value)
                .unwrap_or_else(|| panic!("{value} stays in the strip beside the notice"));
            assert!(
                other.x1 <= notice.x0 || other.x0 >= notice.x1,
                "{value} overlaps the notice: {other:?} vs {notice:?}"
            );
            assert!(
                other.x0 >= help.x1,
                "{value} was pushed into the menu titles: {other:?} vs {help:?}"
            );
        }
    }

    #[test]
    fn long_navigation_notice_is_shown_whole_in_a_wide_strip() {
        let mut frame = page_frame(true, true);
        frame.toast = Some(visual_toast(MISSING_NOTICE));
        assert_notice_whole_beside_metadata(&frame, 1_270.0);

        frame.theme_mode = crate::theme::Mode::Console;
        assert_notice_whole_beside_metadata(&frame, 1_500.0);
    }

    #[test]
    fn navigation_notice_with_a_long_filename_fits_wide_windows() {
        for width in [1_260.0, 1_600.0] {
            let mut frame = page_frame(true, true);
            frame.file_path = Some(format!("C:/photos/{}.jpg", "long-name-".repeat(12)));
            frame.toast = Some(visual_toast(MISSING_NOTICE));
            assert_notice_whole_beside_metadata(&frame, width);
            frame.theme_mode = crate::theme::Mode::Console;
            assert_notice_whole_beside_metadata(&frame, width);
        }
    }

    #[test]
    fn translated_navigation_notices_fit_with_platform_fonts() {
        for language in [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
        ] {
            for mode in [crate::theme::Mode::Dark, crate::theme::Mode::Console] {
                let mut frame = page_frame(true, true);
                frame.language = language;
                frame.theme_mode = mode;
                for sentence in [
                    tr!(
                        "The selected image is no longer available. Opening the first photo viewr can show."
                    ),
                    tr!(
                        "The selected image is no longer available. The other photos cannot be shown yet."
                    ),
                ] {
                    frame.toast = Some(visual_toast(language.text(sentence)));
                    let (_, galley, _) = strip_with_notice(&frame, 1_600.0);
                    assert!(
                        !galley.elided,
                        "{language:?} {mode:?}: clipped recovery copy: {sentence}"
                    );
                }
            }
        }
    }

    #[test]
    fn an_unbounded_notice_never_displaces_the_metadata() {
        let endless = "The selected image is no longer available. ".repeat(12);
        for mode in [crate::theme::Mode::Dark, crate::theme::Mode::Console] {
            let mut frame = page_frame(true, true);
            frame.theme_mode = mode;
            frame.toast = Some(visual_toast(&endless));
            let (update, galley, name_width) = strip_with_notice(&frame, 1_270.0);
            assert!(galley.elided);
            assert_eq!(galley.job.text, endless);
            let help = node_bounds(&update, "Help").expect("Help menu title");
            for value in [
                "Page 2 of 3",
                "1 / 2",
                "Rating: Unrated",
                "Image zoom: 100%",
            ] {
                let chip = node_bounds(&update, value)
                    .unwrap_or_else(|| panic!("{value} stays visible in {mode:?}"));
                assert!(
                    chip.x0 >= help.x1,
                    "{value} was pushed into the menu titles in {mode:?}: {chip:?} vs {help:?}"
                );
            }
            let name = node_bounds(&update, "current.png").expect("filename slice");
            assert!(
                name.x0 >= help.x1
                    && name.x1 - name.x0 + 0.5
                        >= f64::from(name_width.min(super::TOP_FILE_NAME_MIN_WIDTH)),
                "{mode:?}: the filename lost its reserved slice: {name:?} of {name_width}"
            );
        }
    }

    #[test]
    fn a_failed_open_notice_keeps_the_presented_filename_visible() {
        let mut frame = page_frame(true, true);
        frame.toast = Some(visual_toast(MISSING_NOTICE));
        frame.selected_file_name = Some(format!("{}.png", "long-name-".repeat(12)));
        frame.load_error = Some("Could not decode this image".to_owned());
        let (update, galley, name_width) = strip_with_notice(&frame, 1_270.0);
        let notice = node_bounds(&update, MISSING_NOTICE).expect("notice beside the open failure");
        let help = node_bounds(&update, "Help").expect("Help menu title");
        let name = node_bounds(&update, "current.png").expect("presented filename");
        assert!(
            galley.size().x > 0.0 && galley.rows.len() <= 2,
            "the failure notice must stay readable: {notice:?}"
        );
        assert!(
            name.x0 >= help.x1
                && name.x1 - name.x0 + 0.5 >= f64::from(name_width)
                && (name.x1 <= notice.x0 || name.x0 >= notice.x1),
            "a long failure status covered the presented filename: name {name:?} of {name_width}, notice {notice:?}, Help {help:?}"
        );
    }

    #[test]
    fn preview_beside_a_failed_open_keeps_the_filename_and_splits_the_notices() {
        const RAW_NOTICE: &str = "viewr does not open camera RAW files yet.";
        let kept = format!("{}.ARW", "kept-preview-".repeat(6));
        for width in [1_000.0, 1_270.0] {
            let mut frame = page_frame(true, true);
            frame.pages = None;
            frame.file_path = Some(format!("C:/photos/{kept}"));
            frame.selected_file_name = Some("b_raw.dng".to_owned());
            frame.img_size = Some((1_616, 1_080));
            frame.embedded_preview = true;
            frame.playlist_pos = Some((2, 2));
            frame.load_error = Some(RAW_NOTICE.to_owned());
            frame.toast = Some(visual_toast(RAW_NOTICE));
            frame.rating.state = crate::ratings::RatingState::Loading;
            frame.rating.capability = crate::ratings::RatingWriteCapability::UnsafeSource;
            let (update, _, _) = strip_with_notice(&frame, width);
            let help = node_bounds(&update, "Help").expect("Help menu title");
            let status = node_bounds(&update, "Could not open b_raw.dng").expect("open status");
            let notice = node_bounds(&update, RAW_NOTICE).expect("RAW notice");
            assert!(
                status.x0 - notice.x1 >= f64::from(super::TOP_METADATA_GAP) - 1.0,
                "notices run together at {width}: status {status:?} notice {notice:?}"
            );
            let name = node_bounds(&update, &kept).expect("filename of the kept preview");
            assert!(
                name.x0 >= help.x1
                    && name.x1 - name.x0 + 0.5 >= f64::from(super::TOP_FILE_NAME_MIN_WIDTH),
                "filename lost its slice at {width}: {name:?} vs Help {help:?}"
            );
            let preview = super::pixel_size_label(frame.language, true, 1_616, 1_080);
            for value in ["2 / 2", preview.as_str()] {
                let chip = node_bounds(&update, value)
                    .unwrap_or_else(|| panic!("{value} stays visible at {width}"));
                assert!(
                    chip.x0 >= help.x1 && (chip.x1 <= notice.x0 || chip.x0 >= notice.x1),
                    "{value} collides at {width}: {chip:?} notice {notice:?} Help {help:?}"
                );
            }
            assert!(
                node_bounds(&update, "Rating: Unrated").is_none()
                    && node_bounds(&update, "Rating: Reading...").is_none(),
                "a kept preview must not gain a rating chip at {width}"
            );
        }
    }

    fn painted_top_strip(
        frame: &UiFrameOwned,
        width: f32,
    ) -> (
        egui::accesskit::TreeUpdate,
        Vec<std::sync::Arc<egui::Galley>>,
        f32,
    ) {
        let context = egui::Context::default();
        context.set_fonts(crate::typography::font_definitions());
        context.enable_accesskit();
        let file_name = crate::prefetch::privacy_safe_file_name(std::path::Path::new(
            frame.file_path.as_ref().expect("filename fixture"),
        ));
        let mut galleys = Vec::new();
        let mut name_width = 0.0;
        let mut update = None;
        for _ in 0..2 {
            galleys.clear();
            let mut input = accessibility_input();
            input.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(width, 700.0),
            ));
            let output = run_frame(&context, input, |ui| {
                let _ = render(ui, frame);
                let galley = egui::WidgetText::from(
                    egui::RichText::new(file_name.as_str()).size(13.5).strong(),
                )
                .into_galley(
                    ui,
                    Some(egui::TextWrapMode::Extend),
                    f32::INFINITY,
                    egui::FontSelection::Default,
                );
                name_width = galley.rows.first().map_or(galley.size().x, |row| {
                    row.glyphs
                        .last()
                        .map_or(row.rect_without_leading_space().width(), |glyph| {
                            glyph.max_x()
                        })
                });
            });
            for shape in &output.shapes {
                if let egui::epaint::Shape::Text(text) = &shape.shape {
                    let bounds = text.galley.rect.translate(text.pos.to_vec2());
                    if bounds.top() >= 0.0 && bounds.bottom() <= TOP_BAR_HEIGHT {
                        galleys.push(std::sync::Arc::clone(&text.galley));
                    }
                }
            }
            update = output.platform_output.accesskit_update;
        }
        (
            update.expect("top-bar AccessKit update"),
            galleys,
            name_width,
        )
    }

    fn galley_text<'a>(
        galleys: &'a [std::sync::Arc<egui::Galley>],
        text: &str,
    ) -> Option<&'a egui::Galley> {
        galleys
            .iter()
            .find(|galley| galley.job.text == text)
            .map(std::sync::Arc::as_ref)
    }

    fn assert_filename_holds(
        update: &egui::accesskit::TreeUpdate,
        help: &str,
        file_name: &str,
        name_width: f32,
    ) {
        let help_bounds = node_bounds(update, help).unwrap_or_else(|| panic!("missing {help}"));
        let name = node_bounds(update, file_name).unwrap_or_else(|| panic!("missing {file_name}"));
        let floor = f64::from(name_width.min(super::TOP_FILE_NAME_MIN_WIDTH));
        assert!(
            name.x0 >= help_bounds.x1 && name.x1 - name.x0 + 0.5 >= floor,
            "{file_name} lost its slice: {name:?} of {name_width}, Help {help_bounds:?}"
        );
    }

    fn failed_open_language_frame(language: Language, preview: bool, retry: bool) -> UiFrameOwned {
        let mut frame = accessibility_test_frame();
        frame.dock.show_tools = false;
        frame.dock.show_filmstrip = false;
        frame.dock.show_image_info = false;
        frame.pages = None;
        frame.language = language;
        frame.playlist_pos = Some((2, 2));
        frame.pixel_scale = 0.82;
        frame.load_retry_allowed = retry;
        frame.selected_file_name = Some("b_raw.dng".to_owned());
        if preview {
            frame.file_path = Some("C:/photos/a_sony.ARW".to_owned());
            frame.img_size = Some((1_616, 1_080));
            frame.embedded_preview = true;
            frame.rating.state = crate::ratings::RatingState::Loading;
            frame.rating.capability = crate::ratings::RatingWriteCapability::UnsafeSource;
            let notice = language.text(tr!("viewr does not open camera RAW files yet."));
            frame.load_error = Some(notice.to_owned());
            frame.toast = Some(visual_toast(notice));
        } else {
            frame.file_path = Some("C:/photos/a_photo.jpg".to_owned());
            frame.img_size = Some((1_200, 800));
            frame.embedded_preview = false;
            let notice = crate::rating_state::rating_key_refusal_message(
                language,
                crate::rating_state::RatingKeyRefusal::SelectedFailed,
                "b_raw.dng",
            );
            frame.load_error = Some("could not open".to_owned());
            frame.toast = Some(visual_toast(notice.as_str()));
        }
        frame
    }

    fn notice_rows(galley: &egui::Galley) -> String {
        galley
            .rows
            .iter()
            .map(|placed| placed.row.text())
            .collect::<Vec<_>>()
            .join(" / ")
    }

    fn assert_failed_open_rating_strip(
        language: Language,
        mode: crate::theme::Mode,
        width: f32,
        retry: bool,
        require_full: bool,
    ) {
        let mut frame = failed_open_language_frame(language, false, retry);
        frame.theme_mode = mode;
        let full = frame.toast.as_ref().expect("rating notice").text.clone();
        let short = crate::rating_state::failed_open_rating_short_message(language).into_string();
        let help = language.text(tr!("Help")).to_owned();
        let file_name = "a_photo.jpg";
        let (update, galleys, name_width) = painted_top_strip(&frame, width);
        assert_filename_holds(&update, &help, file_name, name_width);
        let painted_full = galley_text(&galleys, &full);
        let painted_short = galley_text(&galleys, &short);
        let visible = match (painted_full, painted_short) {
            (Some(galley), None) => galley,
            (None, Some(galley)) if !require_full => galley,
            _ => panic!(
                "{language:?} {mode:?} {width} retry={retry}: expected one notice, full={}, short={}",
                painted_full.is_some(),
                painted_short.is_some()
            ),
        };
        let status =
            image_open_status(language, false, true, Some("b_raw.dng")).expect("open status");
        let notice_bounds = node_bounds(&update, &full)
            .unwrap_or_else(|| panic!("{language:?}: missing accessible notice {full}"));
        let notice_width = notice_bounds.x1 - notice_bounds.x0;
        // Word wrap keeps the next word on the following line, so the painted
        // width can be narrower than the width the cluster gave the notice.
        let wrap = f64::from(visible.job.wrap.max_width);
        assert!(
            notice_width >= 40.0 && wrap >= 80.0,
            "{language:?} {mode:?} {width} retry={retry}: notice is only a sliver: bounds {notice_bounds:?} wrap {wrap:.1} {}",
            notice_rows(visible)
        );
        if visible.elided {
            assert!(
                !require_full && painted_short.is_some(),
                "{language:?} {mode:?} {width} retry={retry}: notice elided: {}",
                notice_rows(visible)
            );
        }
        if let Some(status_bounds) = node_bounds(&update, &status) {
            assert!(
                status_bounds.x0 - notice_bounds.x1 >= f64::from(super::TOP_METADATA_GAP) - 1.0,
                "{language:?} {mode:?} {width}: notices run together: status {status_bounds:?} notice {notice_bounds:?}"
            );
        }
        let name = node_bounds(&update, file_name).expect("filename");
        assert!(
            name.x1 <= notice_bounds.x0 || name.x0 >= notice_bounds.x1,
            "{language:?}: filename overlaps the notice: {name:?} vs {notice_bounds:?}"
        );

        frame.toast = None;
        let (update, _, name_width) = painted_top_strip(&frame, width);
        assert_filename_holds(&update, &help, file_name, name_width);
        assert!(
            node_bounds(&update, &status).is_some(),
            "{language:?}: the sticky open status disappeared after the notice"
        );
    }

    #[test]
    fn failed_open_in_german_and_french_keeps_the_filename_slice() {
        for language in [Language::German, Language::French, Language::Spanish] {
            for mode in [crate::theme::Mode::Dark, crate::theme::Mode::Console] {
                assert_failed_open_rating_strip(language, mode, 1_000.0, false, false);
                assert_failed_open_rating_strip(language, mode, 1_000.0, true, false);
            }
            assert_failed_open_rating_strip(
                language,
                crate::theme::Mode::Dark,
                1_600.0,
                false,
                true,
            );
        }
        // The English sentence also loses to the filename slice at the
        // default width, so it uses the shorter instruction there. A wide
        // window keeps the full sentence.
        assert_failed_open_rating_strip(
            Language::English,
            crate::theme::Mode::Dark,
            1_000.0,
            false,
            false,
        );
        assert_failed_open_rating_strip(
            Language::English,
            crate::theme::Mode::Dark,
            1_000.0,
            true,
            false,
        );
        assert_failed_open_rating_strip(
            Language::English,
            crate::theme::Mode::Dark,
            1_600.0,
            false,
            true,
        );

        for language in [Language::German, Language::French] {
            for mode in [crate::theme::Mode::Dark, crate::theme::Mode::Console] {
                let frame = failed_open_language_frame(language, true, false);
                let mut frame = frame;
                frame.theme_mode = mode;
                let notice = language.text(tr!("viewr does not open camera RAW files yet."));
                let help = language.text(tr!("Help"));
                let (update, galleys, name_width) = painted_top_strip(&frame, 1_000.0);
                assert_filename_holds(&update, help, "a_sony.ARW", name_width);
                let galley = galley_text(&galleys, notice)
                    .unwrap_or_else(|| panic!("{language:?} {mode:?}: RAW notice was replaced"));
                assert!(
                    !galley.elided && galley.size().x >= 80.0,
                    "{language:?} {mode:?}: RAW notice squeezed: {} at {}",
                    notice_rows(galley),
                    galley.size().x
                );
                assert!(
                    node_bounds(&update, language.text(tr!("Rating: Unrated"))).is_none()
                        && node_bounds(&update, language.text(tr!("Rating: Reading..."))).is_none(),
                    "{language:?}: a kept preview gained a rating chip"
                );
            }
        }
    }

    #[test]
    fn a_jpeg_keeps_its_rating_chip_when_a_preview_would_hide_one() {
        let mut frame = page_frame(true, true);
        frame.pages = None;
        frame.embedded_preview = false;
        frame.rating.state = crate::ratings::RatingState::Unrated;
        frame.toast = Some(visual_toast("Saved."));
        let (update, _, _) = strip_with_notice(&frame, 1_000.0);
        assert!(node_bounds(&update, "Rating: Unrated").is_some());
    }

    #[test]
    fn a_compact_notice_keeps_the_compact_cap() {
        let mut frame = page_frame(true, true);
        frame.toast = Some(visual_toast(MISSING_NOTICE));
        let (update, _, _) = strip_with_notice(&frame, 640.0);
        let notice = node_bounds(&update, MISSING_NOTICE).expect("compact notice");
        assert!(notice.x1 - notice.x0 <= f64::from(TOP_STATUS_COMPACT_MAX_WIDTH) + 1.0);
    }

    #[test]
    fn page_chip_offers_named_steps_that_follow_page_availability() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let frame = page_frame(false, true);
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("top-bar AccessKit update");
        for glyph in [TOP_PAGE_PREVIOUS_GLYPH, TOP_PAGE_NEXT_GLYPH] {
            assert!(
                context
                    .fonts_mut(|fonts| fonts.has_glyphs(&egui::FontId::proportional(14.0), glyph)),
                "bundled chrome font must draw {glyph:?}"
            );
            assert!(
                context.fonts_mut(|fonts| fonts.has_glyphs(&egui::FontId::monospace(14.0), glyph)),
                "Console appearance font must draw {glyph:?}"
            );
        }
        let previous = top_bar_node(&update, "Previous page").expect("previous step in strip");
        let next = top_bar_node(&update, "Next page").expect("next step in strip");
        assert_eq!(previous.role(), egui::accesskit::Role::Button);
        assert!(previous.is_disabled(), "first page has no previous step");
        assert!(!next.is_disabled());
        assert_eq!(previous.keyboard_shortcut(), Some("["));
        assert_eq!(next.keyboard_shortcut(), Some("]"));
        let position = |label: &str| {
            update
                .nodes
                .iter()
                .position(|(_, node)| node.label() == Some(label))
                .expect("step node")
        };
        assert!(
            position("Previous page") < position("Next page"),
            "keyboard order must meet Previous before Next, as drawn"
        );
        let label = top_bar_bounds_for(&frame, 1_200.0, "Page 2 of 3").expect("page identity");
        let previous = previous.bounds().expect("previous bounds");
        let next = next.bounds().expect("next bounds");
        assert!(
            previous.x1 <= f64::from(label.min.x) && next.x0 >= f64::from(label.max.x),
            "steps must flank the identity: {previous:?} {label:?} {next:?}"
        );
        let position = top_bar_bounds_for(&frame, 1_200.0, "1 / 2").expect("folder position");
        assert!(
            f64::from(position.min.x) - next.x1 <= 24.0,
            "the chip must end at its next step, not reserve slack: {next:?} {position:?}"
        );
    }

    #[test]
    fn clicking_the_strip_next_step_turns_the_page() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let frame = page_frame(true, true);
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("top-bar AccessKit update");
        let bounds = top_bar_node(&update, "Next page")
            .and_then(|node| node.bounds())
            .expect("next step bounds");
        let center = egui::pos2(
            f64::midpoint(bounds.x0, bounds.x1) as f32,
            f64::midpoint(bounds.y0, bounds.y1) as f32,
        );
        let mut actions = Vec::new();
        for pressed in [true, false] {
            let mut input = accessibility_input();
            input.events = vec![
                egui::Event::PointerMoved(center),
                egui::Event::PointerButton {
                    pos: center,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            let _ = run_frame(&context, input, |ui| {
                actions.extend(render(ui, &frame));
            });
        }
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, UiAction::StepSequence(1))),
            "clicking the strip step must request the next page"
        );
    }

    #[test]
    fn dock_side_headings_follow_the_selected_language() {
        assert_eq!(Language::English.text(crate::locale::tr!("TOOLS")), "TOOLS");
        assert_eq!(
            Language::English.text(crate::locale::tr!("IMAGE INFORMATION")),
            "IMAGE INFORMATION"
        );
        assert_eq!(
            Language::Spanish.text(crate::locale::tr!("TOOLS")),
            "HERRAMIENTAS"
        );
        assert_eq!(
            Language::Spanish.text(crate::locale::tr!("IMAGE INFORMATION")),
            "INFORMACIÓN DE LA IMAGEN"
        );
        assert_eq!(Language::French.text(crate::locale::tr!("TOOLS")), "OUTILS");
        assert_eq!(
            Language::French.text(crate::locale::tr!("IMAGE INFORMATION")),
            "INFORMATIONS SUR L’IMAGE"
        );
        assert_eq!(
            Language::German.text(crate::locale::tr!("TOOLS")),
            "WERKZEUGE"
        );
        assert_eq!(
            Language::German.text(crate::locale::tr!("IMAGE INFORMATION")),
            "BILDINFORMATIONEN"
        );
        let pseudo = Language::Pseudo.text(crate::locale::tr!("IMAGE INFORMATION"));
        assert!(pseudo.contains("IMAGE INFORMATION"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
    }

    #[test]
    fn zoom_percent_label_follows_the_selected_language() {
        for language in [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
        ] {
            assert_eq!(super::zoom_percent_label(language, 1.0), "100%");
            assert_eq!(super::zoom_percent_label(language, 64.0), "6400%");
        }
        let pseudo = super::zoom_percent_label(Language::Pseudo, 1.0);
        assert!(pseudo.contains("100%"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{percent}"));
    }

    #[test]
    fn image_zoom_is_localized_and_reachable_in_the_minimum_window() {
        for language in [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
        ] {
            for width in [640.0, 720.0, 1200.0] {
                let context = egui::Context::default();
                context.enable_accesskit();
                let mut frame = accessibility_test_frame();
                frame.language = language;
                frame.pixel_scale = 64.0;
                frame.is_opening = true;
                frame.is_loading = true;
                frame.selected_file_name = Some(format!("{}.png", "x".repeat(92)));
                let label = language.fill(tr!("Image zoom: {value}"), &[("value", "6400%")]);
                let mut update = None;
                for _ in 0..2 {
                    let mut input = accessibility_input();
                    input.screen_rect = Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 480.0),
                    ));
                    let output = run_frame(&context, input, |ui| {
                        let _ = render(ui, &frame);
                    });
                    update = output.platform_output.accesskit_update;
                }
                let update = update.expect("AccessKit update");
                let zoom = update
                    .nodes
                    .iter()
                    .map(|(_, node)| node)
                    .find(|node| node.label() == Some(label.as_str()))
                    .expect("localized zoom button");
                assert_eq!(zoom.role(), egui::accesskit::Role::Button);
                assert!(zoom.supports_action(egui::accesskit::Action::Click));
                assert!(zoom.supports_action(egui::accesskit::Action::Focus));
                for (_, node) in &update.nodes {
                    if node.role() != egui::accesskit::Role::Button {
                        continue;
                    }
                    let Some(bounds) = node.bounds() else {
                        continue;
                    };
                    if bounds.y0 > f64::from(TOP_BAR_HEIGHT) {
                        continue;
                    }
                    assert!(
                        bounds.x0 >= 0.0 && bounds.x1 <= f64::from(width),
                        "top control {:?} escaped {width}: {bounds:?}",
                        node.label()
                    );
                }
            }
        }
    }

    fn click_zoom_test_control(
        context: &egui::Context,
        frame: &UiFrameOwned,
        label: &str,
    ) -> Vec<UiAction> {
        click_test_control_at_size(context, frame, label, egui::vec2(1200.0, 800.0))
    }

    fn click_test_control_at_size(
        context: &egui::Context,
        frame: &UiFrameOwned,
        label: &str,
        size: egui::Vec2,
    ) -> Vec<UiAction> {
        let input = || {
            let mut input = accessibility_input();
            input.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size));
            input
        };
        let mut update = None;
        for _ in 0..2 {
            let output = run_frame(context, input(), |ui| {
                let _ = render(ui, frame);
            });
            update = output.platform_output.accesskit_update;
        }
        let update = update.expect("AccessKit update");
        let bounds = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.label().is_some_and(|text| text.starts_with(label)))
            .and_then(egui::accesskit::Node::bounds)
            .unwrap_or_else(|| panic!("missing {label}"));
        let center = egui::pos2(
            f64::midpoint(bounds.x0, bounds.x1) as f32,
            f64::midpoint(bounds.y0, bounds.y1) as f32,
        );
        let mut actions = Vec::new();
        for pressed in [true, false] {
            let mut input = input();
            input.events = vec![
                egui::Event::PointerMoved(center),
                egui::Event::PointerButton {
                    pos: center,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            let _ = run_frame(context, input, |ui| actions.extend(render(ui, frame)));
        }
        actions
    }

    #[test]
    fn file_menu_exit_is_localized_reachable_and_routes_safe_close() {
        for language in [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
        ] {
            let context = egui::Context::default();
            context.set_fonts(crate::typography::font_definitions());
            context.enable_accesskit();
            let mut frame = accessibility_test_frame();
            frame.language = language;
            let label = if cfg!(target_os = "macos") {
                tr!("Quit viewr")
            } else {
                tr!("Exit")
            };
            assert!(
                click_test_control_at_size(
                    &context,
                    &frame,
                    language.text(tr!("File")),
                    egui::vec2(640.0, 480.0)
                )
                .is_empty()
            );
            assert!(egui::Popup::is_any_open(&context));
            let mut input = accessibility_input();
            input.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 480.0),
            ));
            let output = run_frame(&context, input, |ui| {
                let _ = render(ui, &frame);
            });
            let update = output
                .platform_output
                .accesskit_update
                .expect("menu accessibility");
            let shortcut = format!("{}+Q", super::PRIMARY_MODIFIER);
            let accessible =
                crate::chrome::name_before_shortcut(language, language.text(label), &shortcut);
            if language != Language::English {
                let english = if cfg!(target_os = "macos") {
                    "Quit viewr"
                } else {
                    "Exit"
                };
                assert_ne!(
                    accessible,
                    crate::chrome::name_before_shortcut(Language::English, english, &shortcut)
                );
            }
            let exit = update
                .nodes
                .iter()
                .map(|(_, node)| node)
                .find(|node| node.label() == Some(accessible.as_str()))
                .expect("localized Exit");
            assert_eq!(exit.keyboard_shortcut(), Some(shortcut.as_str()));
            assert!(!exit.is_disabled());
            let bounds = exit.bounds().expect("Exit bounds");
            assert!(
                bounds.y1 <= 480.0 && bounds.x1 <= 640.0,
                "Exit is reachable: {bounds:?}"
            );
            let actions = click_test_control_at_size(
                &context,
                &frame,
                language.text(label),
                egui::vec2(640.0, 480.0),
            );
            assert_eq!(actions.len(), 1);
            assert!(matches!(actions[0], UiAction::Exit));
            assert!(!egui::Popup::is_any_open(&context));
        }
    }

    #[test]
    fn image_zoom_popup_routes_every_choice_and_closes_after_selection() {
        for (index, label) in ["Fit Image to View", "Actual Size", "Zoom In", "Zoom Out"]
            .into_iter()
            .enumerate()
        {
            let context = egui::Context::default();
            context.enable_accesskit();
            let frame = accessibility_test_frame();
            assert!(click_zoom_test_control(&context, &frame, "Image zoom: 100%").is_empty());
            assert!(egui::Popup::is_any_open(&context));
            let actions = click_zoom_test_control(&context, &frame, label);
            assert_eq!(actions.len(), 1, "one action for {label}");
            assert!(
                matches!(
                    (index, &actions[0]),
                    (0, UiAction::FitToView)
                        | (1, UiAction::ActualSize)
                        | (2, UiAction::ZoomIn)
                        | (3, UiAction::ZoomOut)
                ),
                "unexpected action for {label}"
            );
            assert!(
                !egui::Popup::is_any_open(&context),
                "selection closes zoom menu"
            );
        }
    }

    #[test]
    fn image_zoom_popup_routes_the_session_fit_cap() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let frame = accessibility_test_frame();
        assert!(click_zoom_test_control(&context, &frame, "Image zoom: 100%").is_empty());
        let actions = click_zoom_test_control(&context, &frame, "Cap Fit at actual size");
        assert!(
            matches!(actions.as_slice(), [UiAction::ToggleCapFitAtActualSize]),
            "the session Fit cap must be its own action"
        );
        assert!(!egui::Popup::is_any_open(&context));
    }

    #[test]
    fn image_zoom_popup_opens_and_closes_from_the_keyboard() {
        let context = egui::Context::default();
        let frame = accessibility_test_frame();
        let mut focus = true;
        for key in [None, Some(egui::Key::Enter), None, Some(egui::Key::Escape)] {
            let mut input = accessibility_input();
            if let Some(key) = key {
                input.events.push(egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let _ = run_frame(&context, input, |ui| {
                let mut actions = Vec::new();
                let response = super::render_image_zoom(
                    ui,
                    &mut actions,
                    &frame,
                    frame.chrome_view_model(),
                    super::chrome_colors(ui),
                );
                if focus {
                    response.request_focus();
                }
                assert!(actions.is_empty());
            });
            focus = false;
            if key == Some(egui::Key::Enter) {
                assert!(egui::Popup::is_any_open(&context));
            }
        }
        assert!(!egui::Popup::is_any_open(&context));
    }

    /// Text the pseudo language cannot mark because it is data rather than
    /// copy: numbers with universal units, fixture filenames, native language
    /// names, the product and license names, and platform commands. Every
    /// entry here is a deliberate exception that LOCALIZATION.md permits.
    fn is_uncataloged_data(text: &str) -> bool {
        const NAMES: [&str; 8] = [
            "current.png",
            "viewr",
            "Esc",
            "Apache-2.0",
            "English",
            "Español",
            "Français",
            "Deutsch",
        ];
        const UNITS: [&str; 2] = ["px", "MP"];
        NAMES.contains(&text)
            || text.starts_with(std::env::consts::OS)
            || text.starts_with("xdg-mime ")
            || text.split_whitespace().all(|token| {
                UNITS.contains(&token)
                    || !token
                        .chars()
                        .any(|character| character.is_ascii_alphabetic())
            })
    }

    fn untranslated_texts(frame: &UiFrameOwned) -> Vec<String> {
        let (open, _) = crate::locale::PSEUDO_MARKS;
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut update = None;
        for _ in 0..2 {
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, frame);
            });
            update = output.platform_output.accesskit_update;
        }
        let update = update.expect("AccessKit update");
        let mut offenders: Vec<String> = update
            .nodes
            .iter()
            // A text run is one wrapped line of its labelled parent, which is
            // checked whole.
            .filter(|(_, node)| node.role() != egui::accesskit::Role::TextRun)
            .flat_map(|(_, node)| [node.label(), node.value()])
            .flatten()
            .filter(|text| !text.contains(open) && !is_uncataloged_data(text))
            .map(str::to_owned)
            .collect();
        offenders.sort();
        offenders.dedup();
        offenders
    }

    fn pseudo_page_frame(frame: &mut UiFrameOwned) {
        frame.dock.show_tools = true;
        frame.dock.show_filmstrip = true;
        frame.dock.show_image_info = true;
        frame.decode_proof = Some(crate::decode::DecodeProof {
            duration: std::time::Duration::from_micros(6_940),
            route: crate::decode::DecodeRoute::InProcess,
        });
        let position = Language::Pseudo
            .fill(
                tr!("Page {index} of {count}"),
                &[("index", "2"), ("count", "3")],
            )
            .into_string();
        frame.pages = Some(PageUiInfo {
            index: 1,
            count: 3,
            noun: "Page",
            can_previous: true,
            can_next: true,
            accessibility_label: Language::Pseudo
                .fill(
                    tr!("{position}, {width} by {height}"),
                    &[("position", &position), ("width", "800"), ("height", "600")],
                )
                .into_string(),
            visible_label: position,
        });
    }

    fn pseudo_folder_open_failure(frame: &mut UiFrameOwned) {
        frame.dock.has_image = false;
        frame.load_retry_allowed = false;
        frame.selected_file_name = Some("DSC_0001.ARW".to_owned());
        frame.playlist_pos = Some((2, 43));
        frame.load_error = Some(
            frame
                .language
                .text(tr!("viewr does not open camera RAW files yet."))
                .to_owned(),
        );
    }

    fn pseudo_resize_frame(frame: &mut UiFrameOwned) {
        frame.resize = Some(super::ResizeUiState {
            source_size: (1920, 1080),
            width_text: "960".to_owned(),
            height_text: "540".to_owned(),
            lock_aspect: true,
            filter: crate::edit::ResizeFilter::Lanczos3,
            validation_error: None,
            busy: false,
        });
    }

    fn pseudo_print_preview_frame(frame: &mut UiFrameOwned) {
        let stock = crate::print_layout::PaperStock::Photo4x6In;
        let orientation = crate::print_layout::PageOrientation::Landscape;
        let page = stock.page_size(orientation);
        let printable = stock.default_printable_rect(orientation);
        let plan = crate::print_layout::plan_single_photo(
            (1920, 1080),
            page,
            printable,
            orientation,
            crate::print_layout::PrintSizingMode::ExactSize {
                width_pt: 1.8 * crate::print_layout::POINTS_PER_INCH,
                height_pt: 1.8 * crate::print_layout::POINTS_PER_INCH,
                lock_aspect: false,
                offset_x: 0.0,
                offset_y: 0.0,
            },
        );
        frame.print = Some(super::PrintUiState {
            multi_photo: false,
            stock,
            custom_width_text: "4.0".to_owned(),
            custom_height_text: "6.0".to_owned(),
            orientation,
            sizing: super::PrintSizingChoice::ExactSize,
            unit: crate::print_layout::MeasurementUnit::Inches,
            width_text: "1.8".to_owned(),
            height_text: "1.8".to_owned(),
            lock_aspect: false,
            gap_text: "0.1".to_owned(),
            trim_marks: false,
            slots: vec![super::PrintSlotUi {
                name: "current.png".to_owned(),
                source_size: (1920, 1080),
                offset_x: 0.0,
                offset_y: 0.0,
                texture: None,
            }],
            selected_slot: 0,
            can_add_folder_photo: true,
            plan,
            numeric_input_invalid: false,
            notice: None,
            busy: false,
            soft_proof_label: Some("Grayscale (2.2) (Gray)".to_owned()),
            soft_proof_grayscale: true,
            soft_proof_intent: crate::color::SoftProofIntent::RelativeColorimetric,
            soft_proof_gamut_warning: true,
            soft_proof_out_of_gamut_percent: Some(12.5),
        });
    }

    #[test]
    fn print_crop_controls_follow_only_the_visible_photo_and_movable_axis() {
        use super::PrintCropAxis;
        use crate::print_layout::{PrintSizingMode, plan_single_photo};
        let mut frame = accessibility_test_frame();
        pseudo_print_preview_frame(&mut frame);
        let print = frame.print.as_mut().expect("print preview");
        print.slots.push(print.slots[0].clone());
        print.selected_slot = 1;
        assert_eq!(print.crop_control(), Some((0, PrintCropAxis::Horizontal)));

        print.slots[0].source_size = (1080, 1920);
        let page = print.stock.page_size(print.orientation);
        let area = print.stock.default_printable_rect(print.orientation);
        let layout = |mode| plan_single_photo((1080, 1920), page, area, print.orientation, mode);
        print.plan = layout(PrintSizingMode::FillCrop {
            offset_x: 0.0,
            offset_y: 0.0,
        });
        assert_eq!(print.crop_control(), Some((0, PrintCropAxis::Vertical)));
        print.plan = layout(PrintSizingMode::Fit);
        assert_eq!(print.crop_control(), None);
        print.plan = layout(PrintSizingMode::ExactSize {
            width_pt: 100.0,
            height_pt: 100.0,
            lock_aspect: true,
            offset_x: 0.0,
            offset_y: 0.0,
        });
        assert_eq!(print.crop_control(), None);
        print.plan = Err(crate::print_layout::PrintValidationError::InvalidExactDimensions);
        assert_eq!(print.crop_control(), None);
    }

    /// Every interface state the pseudo-language test renders, by name.
    fn pseudo_language_scenarios() -> Vec<(&'static str, UiFrameOwned)> {
        fn variant(mutate: impl FnOnce(&mut UiFrameOwned)) -> UiFrameOwned {
            let mut frame = accessibility_test_frame();
            frame.language = Language::Pseudo;
            mutate(&mut frame);
            frame
        }
        fn without_image(frame: &mut UiFrameOwned) {
            frame.dock.has_image = false;
            frame.file_path = None;
            frame.playlist_pos = None;
        }
        let at_least_four =
            crate::ratings::RatingFilter::AtLeast(crate::ratings::Rating::new(4).expect("rating"));
        vec![
            ("image with panels", variant(pseudo_page_frame)),
            ("empty state", variant(without_image)),
            ("about", variant(|frame| frame.show_about = true)),
            ("update", variant(|frame| frame.show_update = true)),
            (
                "preferences",
                variant(|frame| frame.show_preferences = true),
            ),
            (
                "default viewer",
                variant(|frame| frame.show_file_associations = true),
            ),
            (
                "save overwrite",
                variant(|frame| frame.save_overwrite_pending = true),
            ),
            (
                "rating disclosure",
                variant(|frame| {
                    frame.rating.pending_disclosure = Some(crate::ratings::RatingAssignment::Set(
                        crate::ratings::Rating::new(4).expect("rating"),
                    ));
                }),
            ),
            (
                "filtered empty",
                variant(|frame| {
                    without_image(frame);
                    frame.rating.filter = at_least_four;
                    frame.rating.match_count = 0;
                    frame.rating.visible_position = None;
                    frame.rating.folder_count = 12;
                    frame.filmstrip.clear();
                }),
            ),
            (
                "spot heal",
                variant(|frame| {
                    frame.dock.heal_active = true;
                    frame.heal_supported = true;
                }),
            ),
            (
                "crop",
                variant(|frame| {
                    frame.is_cropping = true;
                    frame.crop_screen = Some([200.0, 150.0, 800.0, 600.0]);
                    frame.crop_uv = Some([0.1, 0.1, 0.9, 0.9]);
                }),
            ),
            (
                "load failure",
                variant(|frame| frame.load_error = Some("truncated".to_owned())),
            ),
            ("folder open failure", variant(pseudo_folder_open_failure)),
            (
                "quick tools",
                variant(|frame| frame.context_menu_pos = Some([80.0, 80.0])),
            ),
            (
                "animation",
                variant(|frame| {
                    frame.animation = Some(super::AnimationUiInfo {
                        frame_index: 1,
                        frame_count: 3,
                        is_playing: false,
                        can_previous: true,
                        can_next: true,
                    });
                }),
            ),
            (
                "external edit reminder",
                variant(|frame| frame.external_edit_pending = true),
            ),
            (
                "external edit during failed open",
                variant(|frame| {
                    frame.external_edit_pending = true;
                    frame.selected_file_name = Some("target.png".to_owned());
                    frame.load_error = Some("truncated".to_owned());
                }),
            ),
            ("print preview", variant(pseudo_print_preview_frame)),
            ("resize image", variant(pseudo_resize_frame)),
        ]
    }

    #[test]
    fn the_image_canvas_is_an_image_node_named_by_the_presented_file() {
        let frame = accessibility_test_frame();
        let nodes = accesskit_nodes(&frame);
        let images: Vec<_> = nodes
            .iter()
            .filter(|node| node.role() == egui::accesskit::Role::Image)
            .collect();
        assert_eq!(images.len(), 1, "exactly one image node");
        let image = images[0];
        assert_eq!(
            image.label(),
            Some("current.png"),
            "basename only, never a path"
        );
        assert_eq!(image.description(), Some("1920 × 1080"));
        let bounds = image.bounds().expect("image bounds");
        assert!(bounds.width() > 0.0 && bounds.height() > 0.0);
        assert!(
            !image.supports_action(egui::accesskit::Action::Click)
                && !image.supports_action(egui::accesskit::Action::Focus),
            "the canvas keeps pointer and keyboard input"
        );

        let mut empty = accessibility_test_frame();
        empty.dock.has_image = false;
        empty.file_path = None;
        assert!(
            accesskit_nodes(&empty)
                .iter()
                .all(|node| node.role() != egui::accesskit::Role::Image),
            "no image node without an image"
        );
    }

    fn accesskit_update(frame: &UiFrameOwned) -> egui::accesskit::TreeUpdate {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut update = None;
        for _ in 0..2 {
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, frame);
            });
            update = output.platform_output.accesskit_update;
        }
        update.expect("AccessKit update")
    }

    fn accesskit_nodes(frame: &UiFrameOwned) -> Vec<egui::accesskit::Node> {
        accesskit_update(frame)
            .nodes
            .into_iter()
            .map(|(_, node)| node)
            .collect()
    }

    /// True when a descendant named `label` has bounds inside the dialog.
    fn descendant_fits_dialog(
        nodes: &[(egui::accesskit::NodeId, egui::accesskit::Node)],
        root: egui::accesskit::NodeId,
        label: &str,
    ) -> bool {
        let Some(outer) = nodes
            .iter()
            .find(|(id, _)| *id == root)
            .and_then(|(_, node)| node.bounds())
        else {
            return false;
        };
        if outer.x1 <= outer.x0 || outer.y1 <= outer.y0 {
            return false;
        }
        let mut pending = nodes
            .iter()
            .find(|(id, _)| *id == root)
            .map_or_default(|(_, node)| node.children().to_vec());
        let mut seen = Vec::new();
        while let Some(id) = pending.pop() {
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            let Some((_, node)) = nodes.iter().find(|(node_id, _)| *node_id == id) else {
                continue;
            };
            if node.label() == Some(label) || node.value() == Some(label) {
                let Some(inner) = node.bounds() else {
                    return false;
                };
                return inner.x0 >= outer.x0
                    && inner.y0 >= outer.y0
                    && inner.x1 <= outer.x1
                    && inner.y1 <= outer.y1;
            }
            pending.extend(node.children().iter().copied());
        }
        false
    }

    #[test]
    fn zoom_shortcuts_rescale_the_image_not_the_interface() {
        let context = egui::Context::default();
        let mut input = accessibility_input();
        input.events = vec![egui::Event::Key {
            key: egui::Key::Plus,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }];
        let frame = accessibility_test_frame();
        for _ in 0..3 {
            let _ = run_frame(&context, input.clone(), |ui| {
                let _ = render(ui, &frame);
            });
        }
        assert!(!context.options(|options| options.zoom_with_keyboard));
        assert!(
            (context.zoom_factor() - 1.0).abs() < f32::EPSILON,
            "the interface kept its operating-system scale"
        );
    }

    fn canvas_cursor_at(frame: &UiFrameOwned, pointer: egui::Pos2) -> egui::CursorIcon {
        let context = egui::Context::default();
        let mut cursor = egui::CursorIcon::Default;
        for _ in 0..3 {
            let mut input = accessibility_input();
            input.events.push(egui::Event::PointerMoved(pointer));
            cursor = run_frame(&context, input, |ui| {
                let _ = render(ui, frame);
            })
            .platform_output
            .cursor_icon;
        }
        cursor
    }

    #[test]
    fn canvas_hand_and_edit_cursors_follow_the_active_tool() {
        use egui::CursorIcon::{Crosshair, Default, Grab, Grabbing};
        let mut frame = accessibility_test_frame();
        let canvas = egui::pos2(600.0, 400.0);
        assert_eq!(canvas_cursor_at(&frame, canvas), Grab);
        frame.is_panning = true;
        assert_eq!(canvas_cursor_at(&frame, canvas), Grabbing);
        frame.is_panning = false;
        for healing in [false, true] {
            frame.is_cropping = !healing;
            frame.dock.heal_active = healing;
            assert_eq!(canvas_cursor_at(&frame, canvas), Crosshair);
            frame.space_held = true;
            assert_eq!(canvas_cursor_at(&frame, canvas), Grab);
            frame.is_panning = true;
            assert_eq!(canvas_cursor_at(&frame, canvas), Grabbing);
            frame.is_panning = false;
            frame.space_held = false;
            assert_eq!(canvas_cursor_at(&frame, canvas), Crosshair);
        }
        frame.is_cropping = false;
        frame.dock.heal_active = false;
        assert_eq!(canvas_cursor_at(&frame, egui::pos2(20.0, 20.0)), Default);
        frame.show_about = true;
        assert_eq!(canvas_cursor_at(&frame, canvas), Default);
        frame.show_about = false;
        frame.dock.has_image = false;
        assert!(
            !matches!(canvas_cursor_at(&frame, canvas), Grab | Grabbing),
            "the empty-state card keeps its own pointer behavior"
        );
    }

    #[test]
    fn docked_chrome_leaves_canvas_pointer_input_for_the_viewer() {
        let frame = accessibility_test_frame();
        let context = egui::Context::default();
        for _ in 0..3 {
            let mut input = accessibility_input();
            input
                .events
                .push(egui::Event::PointerMoved(egui::pos2(600.0, 400.0)));
            let _ = run_frame(&context, input, |ui| {
                let _ = render(ui, &frame);
            });
        }
        assert!(
            !context.is_pointer_over_egui(),
            "the pointer is over the photo"
        );
        assert!(
            !context.egui_wants_pointer_input(),
            "pan and zoom reach the viewer"
        );
    }

    #[test]
    fn space_pan_owns_crop_interior_and_handles_without_editing_the_selection() {
        for pointer in [egui::pos2(600.0, 400.0), egui::pos2(200.0, 150.0)] {
            let mut frame = accessibility_test_frame();
            frame.dock.show_tools = false;
            frame.dock.show_image_info = false;
            frame.dock.show_filmstrip = false;
            frame.is_cropping = true;
            frame.space_held = true;
            frame.crop_screen = Some([200.0, 150.0, 800.0, 600.0]);
            frame.crop_uv = Some([0.1, 0.1, 0.9, 0.9]);
            assert_eq!(canvas_cursor_at(&frame, pointer), egui::CursorIcon::Grab);
            let context = egui::Context::default();
            let mut actions = Vec::new();
            for (point, pressed) in [
                (pointer, Some(true)),
                (pointer + egui::vec2(30.0, 20.0), None),
                (pointer, Some(false)),
            ] {
                let mut input = accessibility_input();
                input.events.push(egui::Event::PointerMoved(point));
                if let Some(pressed) = pressed {
                    input.events.push(egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                let _ = run_frame(&context, input, |ui| actions.extend(render(ui, &frame)));
            }
            assert!(
                !actions.iter().any(|action| matches!(
                    action,
                    UiAction::MoveCrop { .. } | UiAction::ResizeCrop { .. }
                )),
                "temporary pan must not move or resize the crop"
            );
        }
    }

    #[test]
    fn crop_interior_and_resize_handles_keep_their_own_cursors() {
        let mut frame = accessibility_test_frame();
        frame.dock.show_tools = false;
        frame.dock.show_image_info = false;
        frame.dock.show_filmstrip = false;
        frame.is_cropping = true;
        frame.crop_screen = Some([200.0, 150.0, 800.0, 600.0]);
        frame.crop_uv = Some([0.1, 0.1, 0.9, 0.9]);
        assert_eq!(
            canvas_cursor_at(&frame, egui::pos2(600.0, 400.0)),
            egui::CursorIcon::Grab
        );
        assert_eq!(
            canvas_cursor_at(&frame, egui::pos2(200.0, 150.0)),
            egui::CursorIcon::ResizeNwSe
        );
        assert_eq!(
            canvas_cursor_at(&frame, egui::pos2(850.0, 650.0)),
            egui::CursorIcon::Crosshair
        );
    }

    #[test]
    fn modal_focus_is_claimed_once_and_returned_where_the_user_was() {
        use super::{ModalKind, claim_initial_modal_focus, sync_modal_focus};
        let context = egui::Context::default();
        let before = egui::Id::unique("control before the modal");
        let _ = run_frame(&context, accessibility_input(), |ui| {
            let _ = ui.push_id(before, |ui| ui.button("Before"));
            ui.interact(
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(8.0)),
                before,
                egui::Sense::click(),
            );
        });
        context.memory_mut(|memory| memory.request_focus(before));

        sync_modal_focus(&context, Some(ModalKind::About));
        assert!(claim_initial_modal_focus(&context));
        assert!(!claim_initial_modal_focus(&context), "claimed exactly once");

        sync_modal_focus(&context, Some(ModalKind::Update));
        assert!(
            claim_initial_modal_focus(&context),
            "a replacing modal takes focus for its own default control"
        );
        context.memory_mut(|memory| memory.request_focus(egui::Id::unique("inside")));

        sync_modal_focus(&context, None);
        assert_eq!(
            context.memory(egui::Memory::focused),
            Some(before),
            "focus returns to where it was before the first modal opened"
        );
        assert!(!claim_initial_modal_focus(&context));
    }

    /// Closing a modal opened from a menu item must not leave focus on the
    /// closed item: AccessKit adapters reject focus on a node that is not in
    /// the tree, and on Windows that rejection crashed viewr under a screen
    /// reader.
    #[test]
    fn closing_a_modal_opened_from_a_menu_never_focuses_a_missing_node() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        let focus_is_in_tree = |update: &egui::accesskit::TreeUpdate| {
            update.nodes.iter().any(|(id, _)| *id == update.focus)
        };
        let opener = run_frame(&context, accessibility_input(), |ui| {
            let response = ui.button("Preferences...");
            response.request_focus();
            let _ = render(ui, &frame);
        });
        assert!(focus_is_in_tree(
            &opener
                .platform_output
                .accesskit_update
                .expect("AccessKit update")
        ));
        frame.show_preferences = true;
        for show_file_associations in [false, true, false] {
            frame.show_file_associations = show_file_associations;
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, &frame);
            });
            assert!(focus_is_in_tree(
                &output
                    .platform_output
                    .accesskit_update
                    .expect("AccessKit update")
            ));
        }
        frame.show_preferences = false;
        for _ in 0..2 {
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, &frame);
            });
            let update = output
                .platform_output
                .accesskit_update
                .expect("AccessKit update");
            assert!(
                focus_is_in_tree(&update),
                "focus returned to the closed menu item"
            );
        }
    }

    #[test]
    fn accessibility_focus_on_a_missing_node_falls_back_to_the_root() {
        use egui::accesskit::{Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
        let root = NodeId(1);
        let mut update = TreeUpdate {
            nodes: vec![
                (root, Node::new(Role::Window)),
                (NodeId(2), Node::new(Role::Button)),
            ],
            tree: Some(TreeInfo::new(root)),
            tree_id: TreeId::ROOT,
            focus: NodeId(99),
        };
        super::settle_accessibility_focus(&mut update);
        assert_eq!(update.focus, root);

        update.focus = NodeId(2);
        super::settle_accessibility_focus(&mut update);
        assert_eq!(update.focus, NodeId(2), "focus on a present node is kept");

        update.tree = None;
        update.focus = NodeId(99);
        super::settle_accessibility_focus(&mut update);
        assert_eq!(
            update.focus,
            NodeId(99),
            "an incremental update is judged against a tree it does not carry"
        );
    }

    #[test]
    fn every_modal_is_a_modal_dialog_and_about_focuses_close() {
        let mut scenarios = pseudo_language_scenarios();
        let mut shortcuts = accessibility_test_frame();
        shortcuts.language = Language::Pseudo;
        shortcuts.show_keyboard_shortcuts = true;
        scenarios.push(("keyboard shortcuts", shortcuts));
        scenarios.retain(|(name, _)| {
            matches!(
                *name,
                "about"
                    | "keyboard shortcuts"
                    | "update"
                    | "preferences"
                    | "default viewer"
                    | "save overwrite"
                    | "rating disclosure"
            )
        });
        assert_eq!(scenarios.len(), 7);
        for (name, mut frame) in scenarios {
            frame.language = Language::English;
            let update = accesskit_update(&frame);
            let dialogs: Vec<_> = update
                .nodes
                .iter()
                .filter(|(_, node)| node.role() == egui::accesskit::Role::Dialog)
                .collect();
            assert_eq!(dialogs.len(), 1, "{name} should expose one dialog");
            let (dialog_id, dialog) = dialogs[0];
            assert!(dialog.is_modal(), "{name} dialog is not modal");
            assert!(
                !dialog.children().is_empty(),
                "{name} dialog has no controls"
            );
            assert!(
                descendant_fits_dialog(&update.nodes, *dialog_id, "Close")
                    || descendant_fits_dialog(&update.nodes, *dialog_id, "Cancel"),
                "{name} dialog does not cover Close or Cancel"
            );
        }

        let mut frame = accessibility_test_frame();
        frame.show_about = true;
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut update = None;
        for _ in 0..2 {
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, &frame);
            });
            update = output.platform_output.accesskit_update;
        }
        let update = update.expect("AccessKit update");
        let focused = update
            .nodes
            .iter()
            .find(|(id, _)| *id == update.focus)
            .map(|(_, node)| node);
        assert_eq!(focused.and_then(|node| node.label()), Some("Close"));
    }

    #[test]
    fn crop_handles_are_pointer_only_and_hidden_from_assistive_technology() {
        let mut frame = accessibility_test_frame();
        frame.is_cropping = true;
        frame.crop_screen = Some([200.0, 150.0, 800.0, 600.0]);
        frame.crop_uv = Some([0.1, 0.1, 0.9, 0.9]);
        let nodes = accesskit_nodes(&frame);
        let handles: Vec<_> = nodes
            .iter()
            .filter(|node| {
                node.label()
                    .is_some_and(|label| label.starts_with("Resize crop from"))
            })
            .collect();
        assert_eq!(handles.len(), 8);
        assert!(handles.iter().all(|node| node.is_hidden()));
        assert!(
            nodes.iter().any(|node| node
                .label()
                .is_some_and(|label| label.starts_with("Crop selection:"))),
            "the keyboard crop pane still names its move and resize keys"
        );
    }

    #[test]
    fn spot_heal_repair_is_announced_as_busy_status() {
        let mut frame = accessibility_test_frame();
        frame.dock.heal_active = true;
        frame.heal_busy = true;
        let nodes = accesskit_nodes(&frame);
        let status = nodes
            .iter()
            .find(|node| {
                node.role() == egui::accesskit::Role::Label
                    && node.value() == Some("Repairing in memory...")
            })
            .expect("repair status node");
        assert!(status.is_busy());
        assert_eq!(status.live(), Some(egui::accesskit::Live::Polite));
    }

    #[test]
    fn every_rendered_text_and_accessible_name_comes_from_the_catalog() {
        let mut scenarios = pseudo_language_scenarios();
        let mut shortcuts = accessibility_test_frame();
        shortcuts.language = Language::Pseudo;
        shortcuts.show_keyboard_shortcuts = true;
        scenarios.push(("keyboard shortcuts", shortcuts));
        let mut failures = Vec::new();
        for (name, frame) in &scenarios {
            let offenders = untranslated_texts(frame);
            if !offenders.is_empty() {
                failures.push(format!("{name}: {offenders:?}"));
            }
        }
        assert!(
            failures.is_empty(),
            "visible text or accessible names bypassed the catalog:\n{}",
            failures.join("\n")
        );
    }

    #[test]
    fn read_only_format_does_not_add_a_rating_scope_badge_to_the_viewer() {
        for language in [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
        ] {
            let context = egui::Context::default();
            context.enable_accesskit();
            let mut frame = accessibility_test_frame();
            frame.language = language;
            frame.rating.capability = crate::ratings::RatingWriteCapability::ReadOnlyFormat;
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, &frame);
            });
            let update = output.platform_output.accesskit_update.unwrap();
            let badge = language.text(tr!("Rating: JPEG only"));
            assert!(
                !update
                    .nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some(badge) || node.value() == Some(badge))
            );
            assert!(
                update
                    .nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some(language.text(tr!("File"))))
            );
        }
    }

    #[test]
    fn top_rating_position_outside_filter_follows_the_selected_language() {
        use crate::ratings::{Rating, RatingFilter};

        let mut frame = accessibility_test_frame();
        frame.rating.visible_position = None;
        frame.rating.match_count = 3;
        frame.rating.folder_count = 12;
        frame.rating.filter = RatingFilter::AtLeast(Rating::new(4).expect("valid test rating"));
        assert_eq!(
            super::top_rating_position_label(&frame).as_deref(),
            Some("3 matching · 12 total")
        );
        frame.rating.filter = RatingFilter::Unrated;
        assert_eq!(
            super::top_rating_position_label(&frame).as_deref(),
            Some("3 matching · 12 total")
        );
        frame.rating.filter = RatingFilter::All;
        assert_eq!(
            super::top_rating_position_label(&frame).as_deref(),
            Some("1 / 2")
        );
        frame.playlist_pos = None;
        assert_eq!(super::top_rating_position_label(&frame), None);
        frame.rating.filter = RatingFilter::Unrated;
        frame.rating.match_count = 0;
        assert_eq!(super::top_rating_position_label(&frame), None);

        let braced = Language::English.fill(
            tr!("{matching} matching · {total} total"),
            &[("matching", "keep {brace}"), ("total", "12")],
        );
        assert!(braced.as_str().contains("keep {brace}"));
        assert!(!braced.as_str().contains("{matching}"));
        assert!(!braced.as_str().contains("{total}"));

        frame.rating.match_count = 3;
        for language in [Language::Spanish, Language::French, Language::German] {
            frame.language = language;
            let composed = super::top_rating_position_label(&frame).expect("filtered count");
            let expected = language.fill(
                tr!("{matching} matching · {total} total"),
                &[("matching", "3"), ("total", "12")],
            );
            assert_eq!(composed, expected.as_str());
            assert_ne!(composed, "3 matching · 12 total");
            assert!(!composed.contains("{matching}"));
            assert!(!composed.contains("{total}"));
        }
        let pseudo = Language::Pseudo.fill(
            tr!("{matching} matching · {total} total"),
            &[("matching", "keep {brace}"), ("total", "12")],
        );
        assert!(pseudo.as_str().contains("keep {brace}"));
        assert!(pseudo.as_str().contains(crate::locale::PSEUDO_MARKS.0));
    }

    #[test]
    fn folder_position_follows_the_selected_language() {
        for language in [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
        ] {
            assert_eq!(super::known_folder_position(language, 1, 2), "1 / 2");
            assert_eq!(super::scanning_folder_position(language, 1), "1 / ...");
        }
        let pseudo = super::known_folder_position(Language::Pseudo, 1, 2);
        assert!(pseudo.contains("1 / 2"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{index}"));
        assert!(!pseudo.contains("{total}"));
        let scanning = super::scanning_folder_position(Language::Pseudo, 1);
        assert!(scanning.contains("1 / ..."));
        assert!(scanning.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!scanning.contains("{index}"));

        let braced = Language::English.fill(
            tr!("{index} / {total}"),
            &[("index", "keep {brace}"), ("total", "2")],
        );
        assert!(braced.as_str().contains("keep {brace}"));
        assert!(!braced.as_str().contains("{index}"));
        assert!(!braced.as_str().contains("{total}"));

        let mut frame = accessibility_test_frame();
        frame.rating.filter = crate::ratings::RatingFilter::All;
        assert_eq!(
            super::top_rating_position_label(&frame).as_deref(),
            Some("1 / 2")
        );
        frame.language = Language::Pseudo;
        let marked = super::top_rating_position_label(&frame).expect("folder position");
        assert!(marked.contains("1 / 2"));
        assert!(marked.contains(crate::locale::PSEUDO_MARKS.0));
        frame.language = Language::English;
        frame.folder_scan_busy = true;
        frame.playlist_pos = Some((1, 1));
        assert_eq!(
            super::top_rating_position_label(&frame).as_deref(),
            Some("1 / ...")
        );
        frame.playlist_pos = Some((1, 4));
        assert_eq!(
            super::top_rating_position_label(&frame).as_deref(),
            Some("1 / 4")
        );
    }

    #[test]
    fn format_and_size_follows_the_selected_language() {
        let both = crate::image_info::ImageDetails {
            format: Some("JPEG".to_owned()),
            file_bytes: Some(1024),
            ..crate::image_info::ImageDetails::default()
        };
        assert_eq!(
            super::format_and_size(&both, Language::English).as_deref(),
            Some("JPEG · 1.0 KiB")
        );
        for language in [Language::Spanish, Language::French, Language::German] {
            assert_eq!(
                super::format_and_size(&both, language).as_deref(),
                Some("JPEG · 1,0 KiB")
            );
        }
        let pseudo = super::format_and_size(&both, Language::Pseudo).expect("format and size");
        let (open, close) = crate::locale::PSEUDO_MARKS;
        // The file size is already one catalog frame, so its marks stay inside
        // the joined sentence instead of being flattened.
        assert!(pseudo.contains("JPEG"));
        assert!(pseudo.contains(&format!("{open}1.0 KiB{close}")));
        assert!(pseudo.contains(open));
        assert!(!pseudo.contains("{format}"));
        assert!(!pseudo.contains("{size}"));

        let braced = crate::image_info::ImageDetails {
            format: Some("keep {brace}".to_owned()),
            file_bytes: Some(1024),
            ..crate::image_info::ImageDetails::default()
        };
        let shown = super::format_and_size(&braced, Language::English).expect("braced format");
        assert!(shown.contains("keep {brace}"));
        assert!(!shown.contains("{format}"));
        assert!(shown.contains("1.0 KiB"));

        let format_only = crate::image_info::ImageDetails {
            format: Some("PNG".to_owned()),
            ..crate::image_info::ImageDetails::default()
        };
        assert_eq!(
            super::format_and_size(&format_only, Language::English).as_deref(),
            Some("PNG")
        );
        let size_only = crate::image_info::ImageDetails {
            file_bytes: Some(999),
            ..crate::image_info::ImageDetails::default()
        };
        assert_eq!(
            super::format_and_size(&size_only, Language::Spanish).as_deref(),
            Some("999 B")
        );
        assert_eq!(
            super::format_and_size(
                &crate::image_info::ImageDetails::default(),
                Language::English
            ),
            None
        );
    }

    #[test]
    fn top_status_names_the_embedded_rating_and_filtered_position() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.rating.state = crate::ratings::RatingState::Rated(
            crate::ratings::Rating::new(4).expect("valid test rating"),
        );
        frame.rating.filter = crate::ratings::RatingFilter::AtLeast(
            crate::ratings::Rating::new(4).expect("valid test rating"),
        );
        frame.rating.visible_position = Some((3, 3));
        frame.rating.match_count = 3;
        frame.rating.folder_count = 12;
        frame.rating.rated_count = 4;
        let mut input = accessibility_input();
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1_200.0, 800.0),
        ));
        let output = run_frame(&context, input, |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("top-status AccessKit update should be generated");
        let values = update
            .nodes
            .iter()
            .filter_map(|(_, node)| node.value())
            .collect::<Vec<_>>();
        for expected in ["3 / 3 rated 4+ · 4 of 12 rated", "Rating: 4 of 5"] {
            assert!(
                values.contains(&expected),
                "missing rating status: {expected}; values: {values:?}"
            );
        }
    }

    #[test]
    fn about_surface_is_present_in_the_accessibility_tree() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.show_about = true;
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let exposed = update
            .nodes
            .iter()
            .flat_map(|(_, node)| [node.label(), node.value()])
            .flatten()
            .collect::<Vec<_>>();
        for expected in [
            "About viewr",
            "A private, local-first image viewer",
            "No network access",
            "No telemetry, accounts, cloud sync, or background indexing.",
            "Photos and edits stay local unless you explicitly save a copy.",
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_LICENSE"),
            "Close",
            "[ / ]  Previous / next page or frame",
            "F5  Reload file",
            "T G I  Panels",
            "Space  Fit; hold to pan",
            "Drag to pan",
            "Wheel or trackpad to zoom",
            "Double-click for Fit / Actual Size",
            "Back / Forward buttons browse images",
            "U  Undo Trash",
        ] {
            assert!(
                exposed.iter().any(|text| text.contains(expected)),
                "missing About node: {expected}; exposed: {exposed:?}"
            );
        }
        let platform = format!("{} / {}", std::env::consts::OS, std::env::consts::ARCH);
        assert!(
            exposed.iter().any(|text| text.contains(&platform)),
            "missing About platform: {platform}; exposed: {exposed:?}"
        );
        assert!(
            exposed
                .iter()
                .all(|text| !text.contains("A / D") && !text.contains("`A`/`D`")),
            "About listed a navigation shortcut the event loop does not own: {exposed:?}"
        );

        let filtered = actions_owned_by_modal(
            vec![UiAction::Open, UiAction::CloseAbout, UiAction::Trash],
            &frame,
        );
        assert_eq!(filtered.len(), 1);
        assert!(matches!(filtered[0], UiAction::CloseAbout));

        let mut escape_input = accessibility_input();
        escape_input.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut escape_actions = Vec::new();
        let _ = run_frame(&context, escape_input, |ui| {
            escape_actions = render(ui, &frame);
        });
        assert!(
            escape_actions
                .iter()
                .any(|action| matches!(action, UiAction::CloseAbout)),
            "Escape did not close About"
        );
    }

    #[test]
    fn keyboard_shortcuts_surface_is_a_named_dialog() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.show_keyboard_shortcuts = true;
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let (dialog_id, dialog) = update
            .nodes
            .iter()
            .find(|(_, node)| {
                node.role() == egui::accesskit::Role::Dialog
                    && node.label() == Some("Keyboard shortcuts")
            })
            .expect("shortcut panel dialog");
        assert!(dialog.is_modal());
        assert!(
            !dialog.children().is_empty(),
            "the shortcut dialog should own its controls"
        );
        assert!(
            descendant_fits_dialog(&update.nodes, *dialog_id, "Close"),
            "Close should sit inside the shortcut dialog bounds"
        );
        assert_eq!(
            update
                .nodes
                .iter()
                .filter(|(_, node)| node.role() == egui::accesskit::Role::Dialog)
                .count(),
            1,
            "a modal should expose one dialog"
        );
        let exposed = update
            .nodes
            .iter()
            .flat_map(|(_, node)| [node.label(), node.value()])
            .flatten()
            .collect::<Vec<_>>();
        for expected in [
            "Keyboard shortcuts",
            "F1 / ?  Keyboard shortcuts",
            "Close",
            "U  Undo Trash",
        ] {
            assert!(
                exposed.iter().any(|text| text.contains(expected)),
                "missing shortcut panel node: {expected}; exposed: {exposed:?}"
            );
        }
        let filtered = actions_owned_by_modal(
            vec![
                UiAction::Open,
                UiAction::CloseKeyboardShortcuts,
                UiAction::Trash,
            ],
            &frame,
        );
        assert_eq!(filtered.len(), 1);
        assert!(matches!(filtered[0], UiAction::CloseKeyboardShortcuts));

        let mut escape_input = accessibility_input();
        escape_input.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut escape_actions = Vec::new();
        let _ = run_frame(&context, escape_input, |ui| {
            escape_actions = render(ui, &frame);
        });
        assert!(
            escape_actions
                .iter()
                .any(|action| matches!(action, UiAction::CloseKeyboardShortcuts)),
            "Escape did not close the shortcut panel"
        );
    }

    #[test]
    fn about_close_stays_inside_the_minimum_window() {
        let screen_rect =
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(640.0, 480.0));
        for language in [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
        ] {
            let context = egui::Context::default();
            context.enable_accesskit();
            let mut frame = accessibility_test_frame();
            frame.show_about = true;
            frame.language = language;
            for _ in 0..2 {
                let mut input = accessibility_input();
                input.screen_rect = Some(screen_rect);
                let output = run_frame(&context, input, |ui| {
                    let _ = render(ui, &frame);
                });
                let update = output
                    .platform_output
                    .accesskit_update
                    .expect("AccessKit update should be generated");
                let close = update
                    .nodes
                    .iter()
                    .map(|(_, node)| node)
                    .find(|node| node.label() == Some(language.text(tr!("Close"))))
                    .expect("About Close button");
                let bounds = close.bounds().expect("About Close bounds");
                assert!(
                    bounds.x0 >= f64::from(screen_rect.left())
                        && bounds.x1 <= f64::from(screen_rect.right())
                        && bounds.y0 >= f64::from(screen_rect.top())
                        && bounds.y1 <= f64::from(screen_rect.bottom()),
                    "About Close escaped the minimum window in {language:?}: {bounds:?}"
                );
            }
        }
    }

    #[test]
    fn empty_state_bounds_long_decoder_errors() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.dock.has_image = false;
        frame.file_path = None;
        frame.playlist_pos = None;
        frame.filmstrip.clear();
        frame.selected_file_name = Some("night.png".to_owned());
        let long_error = format!("{}\nsecond line", "é".repeat(200));
        frame.load_error = Some(long_error.clone());
        let output = run_settled_frame(&context, accessibility_input, |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("empty-state AccessKit update should be generated");
        let values = update
            .nodes
            .iter()
            .filter_map(|(_, node)| node.value())
            .collect::<Vec<_>>();
        let bounded = crate::shortcuts::bound_user_error(&long_error);
        assert!(
            values.contains(&bounded.as_str()),
            "missing bounded empty-state error {bounded}; values: {values:?}"
        );
        assert!(
            values
                .iter()
                .all(|value| *value != long_error && !value.contains('\n')),
            "empty-state published an overflowing decoder error: {values:?}"
        );
    }

    #[test]
    fn current_version_line_follows_the_selected_language() {
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(
            super::current_version_line(Language::English, version),
            concat!("Current version: ", env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(
            super::current_version_line(Language::Spanish, version),
            format!("Versión actual: {version}")
        );
        assert_eq!(
            super::current_version_line(Language::French, version),
            format!("Version actuelle : {version}")
        );
        assert_eq!(
            super::current_version_line(Language::German, version),
            format!("Aktuelle Version: {version}")
        );
        let braced = super::current_version_line(Language::English, "keep {brace}");
        assert!(braced.contains("keep {brace}"));
        assert!(!braced.contains("{version}"));
        let pseudo = super::current_version_line(Language::Pseudo, version);
        assert!(pseudo.contains(version));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{version}"));
    }

    #[test]
    fn platform_identity_fills_each_half_once() {
        for language in [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
        ] {
            assert_eq!(
                super::platform_identity(language, "linux", "x86_64"),
                "linux / x86_64"
            );
        }
        assert_eq!(
            super::platform_identity(Language::English, "keep {arch}", "keep {os}"),
            "keep {arch} / keep {os}"
        );
        let pseudo = super::platform_identity(Language::Pseudo, "linux", "x86_64");
        assert!(pseudo.contains("linux"));
        assert!(pseudo.contains("x86_64"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{os}"));
        assert!(!pseudo.contains("{arch}"));
    }

    #[test]
    fn fixed_ratio_label_fills_each_half_once() {
        for language in [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
        ] {
            assert_eq!(super::fixed_ratio_label(language, "3", "2"), "3:2");
        }
        assert_eq!(
            super::fixed_ratio_label(Language::English, "keep {height}", "2"),
            "keep {height}:2"
        );
        let pseudo = super::fixed_ratio_label(Language::Pseudo, "3", "2");
        assert!(pseudo.contains('3'));
        assert!(pseudo.contains('2'));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{width}"));
        assert!(!pseudo.contains("{height}"));

        let mut frame = accessibility_test_frame();
        frame.crop_ratio = crate::crop::CropRatio::fixed(3, 2);
        frame.language = Language::English;
        assert_eq!(super::crop_ratio_menu_label(&frame), "Aspect: 3:2");
        frame.language = Language::Spanish;
        assert_eq!(super::crop_ratio_menu_label(&frame), "Proporción: 3:2");
        frame.language = Language::French;
        assert_eq!(super::crop_ratio_menu_label(&frame), "Format : 3:2");
        frame.language = Language::German;
        assert_eq!(
            super::crop_ratio_menu_label(&frame),
            "Seitenverhältnis: 3:2"
        );
    }

    #[test]
    fn custom_ratio_marks_follow_the_language() {
        assert_eq!(super::custom_ratio_width_mark(Language::English), "W");
        assert_eq!(super::custom_ratio_width_mark(Language::Spanish), "An");
        assert_eq!(super::custom_ratio_width_mark(Language::French), "L");
        assert_eq!(super::custom_ratio_width_mark(Language::German), "B");
        assert_eq!(super::custom_ratio_height_mark(Language::English), ":  H");
        assert_eq!(super::custom_ratio_height_mark(Language::Spanish), ":  Al");
        assert_eq!(super::custom_ratio_height_mark(Language::French), " :  H");
        assert_eq!(super::custom_ratio_height_mark(Language::German), ":  H");
        let width = super::custom_ratio_width_mark(Language::Pseudo);
        let height = super::custom_ratio_height_mark(Language::Pseudo);
        assert!(width.contains('W'));
        assert!(width.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(height.contains('H'));
        assert!(height.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!height.contains("Al"));
    }

    #[test]
    fn catalog_ratio_choices_use_the_shared_frame() {
        let landscape_expected = ["3:2", "4:3", "5:4", "5:3", "16:9"];
        let portrait_expected = ["2:3", "3:4", "4:5", "3:5", "9:16"];
        for language in [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
        ] {
            let landscape: Vec<_> = super::landscape_ratio_choices(language)
                .into_iter()
                .map(|(_, label)| label)
                .collect();
            let portrait: Vec<_> = super::portrait_ratio_choices(language)
                .into_iter()
                .map(|(_, label)| label)
                .collect();
            assert_eq!(landscape.as_slice(), landscape_expected.as_slice());
            assert_eq!(portrait.as_slice(), portrait_expected.as_slice());
        }
        let pseudo: Vec<_> = super::landscape_ratio_choices(Language::Pseudo)
            .into_iter()
            .map(|(_, label)| label)
            .collect();
        assert!(pseudo.iter().all(|label| {
            label.contains(crate::locale::PSEUDO_MARKS.0)
                && !label.contains("{width}")
                && !label.contains("{height}")
        }));
        assert!(
            pseudo
                .iter()
                .any(|label| label.contains("16") && label.contains('9'))
        );
    }

    #[test]
    fn update_surface_is_present_and_truthful_in_the_accessibility_tree() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.show_update = true;
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let exposed = update
            .nodes
            .iter()
            .flat_map(|(_, node)| [node.label(), node.value()])
            .flatten()
            .collect::<Vec<_>>();
        for expected in [
            "Update viewr",
            concat!("Current version: ", env!("CARGO_PKG_VERSION")),
            "viewr never checks for or downloads updates by itself.",
            "Get latest release",
            "review its version and checksums",
            "hands off only the release URL",
            "Close",
        ] {
            assert!(
                exposed.iter().any(|text| text.contains(expected)),
                "missing update guidance: {expected}; exposed text: {exposed:?}"
            );
        }
        for forbidden in ["git pull", "latest version", "Download now"] {
            assert!(
                exposed.iter().all(|text| !text.contains(forbidden)),
                "update surface made an unsupported claim: {forbidden}; exposed text: {exposed:?}"
            );
        }

        let filtered = actions_owned_by_modal(
            vec![UiAction::Open, UiAction::CloseUpdate, UiAction::SaveAs],
            &frame,
        );
        assert_eq!(filtered.len(), 1);
        assert!(matches!(filtered[0], UiAction::CloseUpdate));
    }

    #[test]
    fn update_close_stays_inside_the_minimum_window() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.show_update = true;
        let screen_rect =
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(640.0, 480.0));
        let mut input = accessibility_input();
        input.screen_rect = Some(screen_rect);
        let output = run_frame(&context, input, |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let close = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.label() == Some("Close"))
            .expect("Update Close button");
        let bounds = close.bounds().expect("Update Close bounds");
        assert!(
            bounds.x0 >= f64::from(screen_rect.left())
                && bounds.x1 <= f64::from(screen_rect.right())
                && bounds.y0 >= f64::from(screen_rect.top())
                && bounds.y1 <= f64::from(screen_rect.bottom()),
            "Update Close escaped the minimum window: {bounds:?}"
        );
    }

    #[test]
    fn preferences_surface_exposes_persistent_sort_and_opt_in_associations() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.show_preferences = true;
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("preferences AccessKit update should be generated");
        let exposed = update
            .nodes
            .iter()
            .flat_map(|(_, node)| [node.label(), node.value()])
            .flatten()
            .collect::<Vec<_>>();
        for expected in [
            "Preferences",
            "Language",
            "System",
            "English",
            "Español",
            "Français",
            "Deutsch",
            "Default folder sort",
            "Latest First",
            "Name",
            "future folders",
            "File associations remain opt in",
            "Open Default Image Viewer Guide",
            "Close",
        ] {
            assert!(
                exposed.iter().any(|text| text.contains(expected)),
                "missing preferences guidance: {expected}; exposed text: {exposed:?}"
            );
        }

        let filtered = actions_owned_by_modal(
            vec![
                UiAction::Open,
                UiAction::SetLanguage(crate::locale::Preference::French),
                UiAction::SetFolderSort(crate::fs::FolderSort::Name),
                UiAction::ClosePreferences,
                UiAction::Trash,
            ],
            &frame,
        );
        assert_eq!(filtered.len(), 3);
        assert!(matches!(
            filtered[0],
            UiAction::SetLanguage(crate::locale::Preference::French)
        ));
        assert!(matches!(
            filtered[1],
            UiAction::SetFolderSort(crate::fs::FolderSort::Name)
        ));
        assert!(matches!(filtered[2], UiAction::ClosePreferences));
    }

    #[test]
    fn spanish_preferences_publish_translated_visible_and_accessible_names() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.show_preferences = true;
        frame.language_preference = crate::locale::Preference::Spanish;
        frame.language = crate::locale::Language::Spanish;
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("preferences AccessKit update should be generated");
        let exposed = update
            .nodes
            .iter()
            .flat_map(|(_, node)| [node.label(), node.value()])
            .flatten()
            .collect::<Vec<_>>();
        for expected in [
            "Preferencias",
            "Idioma",
            "Sistema",
            "Orden predeterminado de carpetas",
            "Visor de imágenes predeterminado",
            "Cerrar",
        ] {
            assert!(
                exposed.iter().any(|text| text.contains(expected)),
                "missing Spanish preferences copy: {expected}; exposed text: {exposed:?}"
            );
        }
    }

    #[test]
    fn file_association_surface_is_opt_in_and_platform_specific() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.show_file_associations = true;
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("file-association AccessKit update should be generated");
        let exposed = update
            .nodes
            .iter()
            .flat_map(|(_, node)| [node.label(), node.value()])
            .flatten()
            .collect::<Vec<_>>();
        for expected in [
            "Default image viewer",
            "never changes file associations",
            "Start with PNG and JPEG",
            "not the file manager's current folder sort",
            "Close",
        ] {
            assert!(
                exposed.iter().any(|text| text.contains(expected)),
                "missing file-association guidance: {expected}; exposed text: {exposed:?}"
            );
        }
        #[cfg(target_os = "windows")]
        assert!(
            exposed
                .iter()
                .any(|text| text.contains("Open Windows Default Apps"))
        );
        #[cfg(target_os = "linux")]
        assert!(
            exposed
                .iter()
                .any(|text| text.contains("Copy PNG/JPEG commands"))
        );
        #[cfg(target_os = "macos")]
        assert!(exposed.iter().any(|text| text.contains("File > Get Info")));

        let filtered = actions_owned_by_modal(
            vec![
                UiAction::Open,
                UiAction::CloseFileAssociations,
                UiAction::Trash,
            ],
            &frame,
        );
        assert_eq!(filtered.len(), 1);
        assert!(matches!(filtered[0], UiAction::CloseFileAssociations));
    }

    #[test]
    fn spot_heal_refinements_publish_named_controls() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.dock.heal_active = true;
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update should be generated");
        let labels = update
            .nodes
            .iter()
            .filter_map(|(_, node)| node.label())
            .collect::<Vec<_>>();
        for expected in ["Brush radius", "Feather", "Source 1 of 4", "Done"] {
            assert!(
                labels.iter().any(|label| label.starts_with(expected)),
                "missing Spot Heal node: {expected}; labels: {labels:?}"
            );
        }
    }

    #[test]
    fn spot_heal_refresh_requires_a_distinct_alternate_source() {
        let mut frame = accessibility_test_frame();
        frame.dock.heal_active = true;
        frame.heal_source = None;
        assert!(!control_enabled(&frame, ChromeControl::HealRefreshSource));

        frame.heal_source = Some((0, 1));
        assert!(!control_enabled(&frame, ChromeControl::HealRefreshSource));

        frame.heal_source = Some((0, 2));
        assert!(control_enabled(&frame, ChromeControl::HealRefreshSource));
    }

    #[test]
    fn every_appearance_mode_renders_the_complete_chrome() {
        for mode in [
            crate::theme::Mode::Light,
            crate::theme::Mode::Dark,
            crate::theme::Mode::Console,
        ] {
            let context = egui::Context::default();
            let mut frame = accessibility_test_frame();
            frame.theme_mode = mode;
            let output = run_frame(&context, accessibility_input(), |ui| {
                let _ = render(ui, &frame);
            });
            assert_ne!(output.shapes, [] as [egui::epaint::ClippedShape; 0]);
        }
    }

    #[test]
    fn appearance_menu_exposes_scope_and_descriptive_radio_names() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let output = run_frame(&context, accessibility_input(), |ui| {
            let mut actions = Vec::new();
            appearance_menu(
                ui,
                &mut actions,
                Language::English,
                crate::theme::Preference::System,
                crate::theme::Mode::Dark,
            );
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("Appearance AccessKit update should be generated");
        let nodes = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .collect::<Vec<_>>();
        assert!(nodes.iter().any(|node| {
            node.role() == egui::accesskit::Role::Label
                && node.value() == Some(APPEARANCE_SCOPE_HELP)
        }));
        for (expected, selected) in [
            (
                "System: Follows your operating system. Currently Dark.",
                true,
            ),
            (
                "Light: Bright neutral chrome, light window frame, soft-white canvas.",
                false,
            ),
            (
                "Dark: Low-glare charcoal chrome, dark window frame, deep-ink canvas.",
                false,
            ),
            (
                "Console: Green-screen look, near-black canvas, phosphor-green chrome, monospaced type.",
                false,
            ),
        ] {
            let node = nodes
                .iter()
                .find(|node| node.label() == Some(expected))
                .unwrap_or_else(|| panic!("missing Appearance radio: {expected}"));
            assert_eq!(node.role(), egui::accesskit::Role::RadioButton);
            assert_eq!(
                node.toggled(),
                Some(if selected {
                    egui::accesskit::Toggled::True
                } else {
                    egui::accesskit::Toggled::False
                })
            );
        }
    }

    #[test]
    fn appearance_recovery_toast_is_exposed_as_semantic_status_text() {
        const NOTICE: &str = "Could not restore saved appearance. Using System.";
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.toast = Some(visual_toast(NOTICE));
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output
            .platform_output
            .accesskit_update
            .expect("toast AccessKit update should be generated");
        assert!(update.nodes.iter().any(|(_, node)| {
            node.role() == egui::accesskit::Role::Label
                && (node.label() == Some(NOTICE) || node.value() == Some(NOTICE))
        }));
    }

    #[test]
    fn crop_selection_publishes_exact_accessible_bounds() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.is_cropping = true;
        frame.crop_screen = Some([160.0, 120.0, 720.0, 560.0]);
        frame.crop_uv = Some([0.1, 0.2, 0.7, 0.8]);
        let crop_output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let crop_update = crop_output
            .platform_output
            .accesskit_update
            .expect("crop AccessKit update should be generated");
        assert!(crop_update.nodes.iter().any(|(_, node)| {
            node.label()
                == Some(
                    "Crop selection: 1152 by 649 output pixels, source starts at x 192, y 216. \
                     Drag inside to move. Arrow keys move; Shift plus Arrow keys resize.",
                )
        }));
    }

    #[test]
    fn tiny_crop_selection_keeps_exact_accessible_bounds_without_an_inner_drag_area() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.is_cropping = true;
        frame.crop_screen = Some([300.0, 240.0, 312.0, 252.0]);
        frame.crop_uv = Some([0.5, 0.5, 0.505, 0.505]);
        let (pixel_x, pixel_y, pixel_width, pixel_height) = crop_pixel_bounds(
            frame.img_size.unwrap(),
            frame.crop_uv.unwrap(),
            false,
            crate::crop::CropRatio::Free,
            0.0,
        )
        .unwrap();
        let expected = format!(
            "Crop selection: {pixel_width} by {pixel_height} output pixels, source starts at x \
             {pixel_x}, y {pixel_y}. Arrow keys move; Shift plus Arrow keys resize."
        );
        let crop_output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let crop_update = crop_output
            .platform_output
            .accesskit_update
            .expect("tiny crop AccessKit update should be generated");
        assert!(
            crop_update
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some(expected.as_str()))
        );
    }

    #[test]
    fn crop_dimension_label_follows_the_selected_language() {
        for language in [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
        ] {
            assert_eq!(
                super::crop_dimension_label(language, 1_152, 649),
                "1152 × 649 px"
            );
        }
        let pseudo = super::crop_dimension_label(Language::Pseudo, 1_152, 649);
        assert!(pseudo.contains("1152 × 649 px"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{width}"));
        assert!(!pseudo.contains("{height}"));
    }

    #[test]
    fn crop_dimensions_follow_the_visible_export_orientation() {
        assert_eq!(
            crop_pixel_bounds(
                (1_920, 1_080),
                [0.1, 0.2, 0.7, 0.8],
                false,
                crate::crop::CropRatio::Free,
                0.0,
            ),
            Some((192, 216, 1_152, 649))
        );
        assert_eq!(
            crop_pixel_bounds(
                (1_920, 1_080),
                [0.1, 0.2, 0.7, 0.8],
                true,
                crate::crop::CropRatio::Free,
                0.0,
            ),
            Some((192, 216, 649, 1_152))
        );
        assert_eq!(
            crop_pixel_bounds(
                (101, 101),
                [0.8, 0.8, 1.0, 1.0],
                false,
                crate::crop::CropRatio::Free,
                0.0,
            ),
            Some((80, 80, 21, 21))
        );
        assert_eq!(
            crop_pixel_bounds(
                (101, 101),
                [0.0, 0.0, 1.0, 1.0],
                false,
                crate::crop::CropRatio::SIXTEEN_NINE,
                0.0,
            ),
            Some((3, 24, 96, 54))
        );
        let straightened_uv =
            crate::crop::inscribed_crop_rect((400, 300), 15.0, crate::crop::CropRatio::Free);
        let straight_bounds = crop_pixel_bounds(
            (400, 300),
            straightened_uv,
            false,
            crate::crop::CropRatio::Free,
            15.0,
        )
        .unwrap();
        let expected = crate::crop::crop_pixel_rect_for_straighten(
            straightened_uv,
            400,
            300,
            crate::crop::CropRatio::Free,
            15.0,
        )
        .unwrap();
        assert_eq!(
            straight_bounds,
            (expected.x, expected.y, expected.width, expected.height)
        );
    }

    #[test]
    fn collage_focus_stays_synced_to_selection_and_respects_modals() {
        // Collage keeps AccessKit/keyboard focus synchronized with the active
        // selection (preventing destructive Delete split-brain) while yielding
        // focus cleanly whenever a modal opens.
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.dock.immersive = true;
        frame.mosaic = Some(MosaicUiState {
            cells: vec![
                MosaicCell {
                    catalog_index: 1,
                    projection_position: 1,
                    projection_total: 2,
                    rect: [10.0, 10.0, 300.0, 220.0],
                    selected: true,
                },
                MosaicCell {
                    catalog_index: 2,
                    projection_position: 2,
                    projection_total: 2,
                    rect: [310.0, 10.0, 600.0, 220.0],
                    selected: false,
                },
            ],
            ready: 2,
            target: 2,
            state: MosaicLoadState::Ready,
        });
        let _ = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let cell1_id = egui::Id::unique(("full_image_mosaic", 1_usize));
        let cell2_id = egui::Id::unique(("full_image_mosaic", 2_usize));
        assert_eq!(context.memory(egui::Memory::focused), Some(cell1_id));

        // If stray Tab focus lands on an unselected cell, Collage restores focus
        // to the active selection so Delete/Enter and screen readers always agree.
        context.memory_mut(|m| m.request_focus(cell2_id));
        let _ = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        assert_eq!(
            context.memory(egui::Memory::focused),
            Some(cell1_id),
            "Collage must keep keyboard focus synchronized with the selected photo"
        );

        // Opening a modal yields focus to the modal and restores Collage focus on close.
        frame.show_keyboard_shortcuts = true;
        let _ = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        assert_ne!(
            context.memory(egui::Memory::focused),
            Some(cell1_id),
            "Collage must not steal focus from an open modal"
        );
        frame.show_keyboard_shortcuts = false;
        let _ = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        assert_eq!(context.memory(egui::Memory::focused), Some(cell1_id));
    }

    #[test]
    fn compare_focus_stays_synced_to_selection_and_respects_modals() {
        let compare_ctx = egui::Context::default();
        compare_ctx.enable_accesskit();
        let mut compare_frame = accessibility_test_frame();
        compare_frame.dock.immersive = true;
        compare_frame.compare = Some(CompareUiState {
            panes: vec![
                ComparePaneUi {
                    side: crate::compare::CompareSide::Left,
                    photo_key: crate::prefetch::ui_path_key(std::path::Path::new("left.jpg")),
                    projection_position: 1,
                    projection_total: 2,
                    file_name: "left.jpg".to_owned(),
                    rating: crate::ratings::RatingState::Unrated,
                    rating_applicable: true,
                    rect: [0.0, 0.0, 318.0, 480.0],
                    selected: true,
                },
                ComparePaneUi {
                    side: crate::compare::CompareSide::Right,
                    photo_key: crate::prefetch::ui_path_key(std::path::Path::new("right.jpg")),
                    projection_position: 2,
                    projection_total: 2,
                    file_name: "right.jpg".to_owned(),
                    rating: crate::ratings::RatingState::Unrated,
                    rating_applicable: true,
                    rect: [322.0, 0.0, 640.0, 480.0],
                    selected: false,
                },
            ],
            ready: 2,
            state: crate::compare::CompareLoadState::Ready,
            zoom_percent: 100,
            alignment: crate::compare::AlignmentMode::PixelAligned,
            is_panning: false,
        });
        let _ = run_frame(&compare_ctx, accessibility_input(), |ui| {
            let _ = render(ui, &compare_frame);
        });
        let panes = &compare_frame.compare.as_ref().unwrap().panes;
        let left_id = egui::Id::unique(("two_up_compare_pane", 0_usize, panes[0].photo_key));
        let right_id = egui::Id::unique(("two_up_compare_pane", 1_usize, panes[1].photo_key));
        assert_eq!(compare_ctx.memory(egui::Memory::focused), Some(left_id));

        compare_ctx.memory_mut(|m| m.request_focus(right_id));
        let _ = run_frame(&compare_ctx, accessibility_input(), |ui| {
            let _ = render(ui, &compare_frame);
        });
        assert_eq!(
            compare_ctx.memory(egui::Memory::focused),
            Some(left_id),
            "Compare must keep keyboard focus synchronized with the selected pane"
        );

        compare_frame.show_keyboard_shortcuts = true;
        let _ = run_frame(&compare_ctx, accessibility_input(), |ui| {
            let _ = render(ui, &compare_frame);
        });
        assert_ne!(
            compare_ctx.memory(egui::Memory::focused),
            Some(left_id),
            "Compare must not steal focus from an open modal"
        );
        compare_frame.show_keyboard_shortcuts = false;
        let _ = run_frame(&compare_ctx, accessibility_input(), |ui| {
            let _ = render(ui, &compare_frame);
        });
        assert_eq!(compare_ctx.memory(egui::Memory::focused), Some(left_id));
    }

    #[test]
    fn collage_filmstrip_and_top_page_chip_publish_accessible_lists_and_labels() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.dock.immersive = true;
        frame.mosaic = Some(MosaicUiState {
            cells: vec![MosaicCell {
                catalog_index: 0,
                projection_position: 1,
                projection_total: 2,
                rect: [10.0, 10.0, 300.0, 220.0],
                selected: true,
            }],
            ready: 1,
            target: 2,
            state: MosaicLoadState::Ready,
        });
        let output = run_frame(&context, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output.platform_output.accesskit_update.unwrap();
        assert!(
            update.nodes.iter().any(|(_, node)| {
                node.role() == egui::accesskit::Role::List
                    && node.label() == Some("Full-image collage photos")
            }),
            "Collage list items must be enclosed in an accessible Role::List"
        );

        let filmstrip_ctx = egui::Context::default();
        filmstrip_ctx.enable_accesskit();
        let mut filmstrip_frame = accessibility_test_frame();
        filmstrip_frame.filmstrip = vec![FilmstripItem {
            index: 0,
            position: 1,
            name: "photo.png".to_owned(),
            texture: None,
        }];
        filmstrip_frame.pages = Some(PageUiInfo {
            index: 0,
            count: 3,
            noun: "Icon",
            can_previous: false,
            can_next: true,
            visible_label: "Icon 1 / 3 · 64×64".to_owned(),
            accessibility_label: "Icon 1 of 3, 64 by 64 pixels".to_owned(),
        });
        let output = run_frame(&filmstrip_ctx, accessibility_input(), |ui| {
            let _ = render(ui, &filmstrip_frame);
        });
        let update = output.platform_output.accesskit_update.unwrap();
        assert!(
            update.nodes.iter().any(|(_, node)| {
                node.role() == egui::accesskit::Role::List
                    && node.label() == Some("Folder previews")
            }),
            "Filmstrip items must be enclosed in an accessible Role::List"
        );
        assert!(
            update
                .nodes
                .iter()
                .any(|(_, node)| node.value() == Some("Icon 1 of 3, 64 by 64 pixels")),
            "Top-bar page chip must expose its descriptive accessibility_label"
        );
    }

    #[test]
    fn collage_and_compare_status_pluralize_cleanly_across_languages() {
        let compare_zero = CompareUiState {
            panes: Vec::new(),
            ready: 0,
            state: crate::compare::CompareLoadState::Loading,
            zoom_percent: 100,
            alignment: crate::compare::AlignmentMode::PixelAligned,
            is_panning: false,
        };
        let compare_one = CompareUiState {
            ready: 1,
            ..compare_zero.clone()
        };
        let compare_mem = CompareUiState {
            ready: 1,
            state: crate::compare::CompareLoadState::MemoryLimited,
            ..compare_zero.clone()
        };
        assert_eq!(
            compare_status(Language::French, &compare_zero).0,
            "Comparaison côte à côte  0 photo prête sur 2"
        );
        assert_eq!(
            compare_status(Language::French, &compare_one).0,
            "Comparaison côte à côte  1 photo prête sur 2"
        );
        assert!(
            compare_status(Language::French, &compare_mem)
                .0
                .contains("640 MiB"),
            "French compare status must use MiB consistently"
        );
        assert_eq!(
            compare_status(Language::Spanish, &compare_one).0,
            "Comparación en paralelo  1 de 2 fotos lista"
        );

        let mosaic_one = MosaicUiState {
            cells: Vec::new(),
            ready: 1,
            target: 4,
            state: MosaicLoadState::MemoryLimited,
        };
        let fr_mosaic = mosaic_status(Language::French, &mosaic_one).0;
        assert!(fr_mosaic.contains("1 photo sur 4"), "{fr_mosaic}");
        assert!(fr_mosaic.contains("640 MiB"), "{fr_mosaic}");
    }

    #[test]
    fn minimum_window_modals_stay_contained_across_all_languages() {
        let languages = [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
            Language::Pseudo,
        ];
        let screen_rect =
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(640.0, 480.0));

        for language in languages {
            let close_label = language.text(tr!("Close"));
            let cancel_label = language.text(tr!("Cancel"));
            for modal_case in 0..9 {
                let context = egui::Context::default();
                context.enable_accesskit();
                let mut frame = accessibility_test_frame();
                frame.language = language;
                let expected_button = match modal_case {
                    0 => {
                        frame.show_about = true;
                        close_label
                    }
                    1 => {
                        frame.show_keyboard_shortcuts = true;
                        close_label
                    }
                    2 => {
                        frame.show_update = true;
                        close_label
                    }
                    3 => {
                        frame.show_preferences = true;
                        close_label
                    }
                    4 => {
                        frame.show_file_associations = true;
                        close_label
                    }
                    5 => {
                        frame.save_overwrite_pending = true;
                        cancel_label
                    }
                    6 => {
                        frame.rating.pending_disclosure =
                            Some(crate::ratings::RatingAssignment::Set(
                                crate::ratings::Rating::new(4).unwrap(),
                            ));
                        frame.pending_rating_disclosure_name = Some("photo.jpg".to_owned());
                        cancel_label
                    }
                    7 => {
                        pseudo_print_preview_frame(&mut frame);
                        cancel_label
                    }
                    8 => {
                        pseudo_resize_frame(&mut frame);
                        cancel_label
                    }
                    _ => unreachable!(),
                };
                let mut input = accessibility_input();
                input.screen_rect = Some(screen_rect);
                let output = run_frame(&context, input, |ui| {
                    let _ = render(ui, &frame);
                });
                let update = output.platform_output.accesskit_update.unwrap();
                let button = update
                    .nodes
                    .iter()
                    .map(|(_, node)| node)
                    .find(|node| {
                        node.role() == egui::accesskit::Role::Button
                            && node.label() == Some(expected_button)
                    })
                    .unwrap_or_else(|| {
                        panic!(
                            "missing modal button {expected_button:?} for {language:?} modal {modal_case}"
                        )
                    });
                let bounds = button.bounds().expect("modal button bounds");
                assert!(
                    bounds.x0 >= 0.0
                        && bounds.x1 <= 640.0
                        && bounds.y0 >= 0.0
                        && bounds.y1 <= 480.0,
                    "modal {modal_case} button escaped 640x480 for {language:?}: {bounds:?}"
                );
            }
        }
    }

    #[test]
    fn minimum_window_panels_and_empty_state_stay_contained_across_all_languages() {
        let languages = [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
            Language::Pseudo,
        ];
        let screen_rect =
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(640.0, 480.0));

        for language in languages {
            let empty_ctx = egui::Context::default();
            empty_ctx.enable_accesskit();
            let mut empty_frame = accessibility_test_frame();
            empty_frame.language = language;
            empty_frame.dock.has_image = false;
            empty_frame.dock.has_multiple_images = false;
            empty_frame.file_path = None;
            empty_frame.img_size = None;
            empty_frame.playlist_pos = None;
            empty_frame.rating.folder_count = 0;
            empty_frame.load_error = Some("failed".to_owned());
            empty_frame.load_retry_allowed = true;
            empty_frame.selected_file_name = Some("sample.jpg".to_owned());
            let mut input = accessibility_input();
            input.screen_rect = Some(screen_rect);
            let output = run_frame(&empty_ctx, input, |ui| {
                let _ = render(ui, &empty_frame);
            });
            let update = output.platform_output.accesskit_update.unwrap();
            for label in [
                language.text(tr!("Open File")),
                language.text(tr!("Open Folder")),
            ] {
                let button = update
                    .nodes
                    .iter()
                    .map(|(_, node)| node)
                    .find(|node| node.label() == Some(label))
                    .unwrap_or_else(|| panic!("missing empty button {label:?} for {language:?}"));
                let bounds = button.bounds().expect("empty button bounds");
                assert!(
                    bounds.x0 >= 0.0 && bounds.x1 <= 640.0 && bounds.y1 <= 480.0,
                    "empty button {label:?} clipped in 640x480 for {language:?}: {bounds:?}"
                );
            }

            let panels_ctx = egui::Context::default();
            panels_ctx.enable_accesskit();
            let mut panels_frame = accessibility_test_frame();
            panels_frame.language = language;
            panels_frame.dock.heal_active = true;
            panels_frame.dock.show_image_info = true;
            panels_frame.animation = Some(super::AnimationUiInfo {
                frame_index: 1,
                frame_count: 12,
                is_playing: false,
                can_previous: true,
                can_next: true,
            });
            let mut input = accessibility_input();
            input.screen_rect = Some(screen_rect);
            let output = run_frame(&panels_ctx, input, |ui| {
                let _ = render(ui, &panels_frame);
            });
            let update = output.platform_output.accesskit_update.unwrap();
            for label in [language.text(tr!("Done")), language.text(tr!("Play"))] {
                let button = update
                    .nodes
                    .iter()
                    .map(|(_, node)| node)
                    .find(|node| {
                        node.role() == egui::accesskit::Role::Button
                            && node.label().is_some_and(|found| found.starts_with(label))
                    })
                    .unwrap_or_else(|| panic!("missing panel button {label:?} for {language:?}"));
                let bounds = button.bounds().expect("panel button bounds");
                assert!(
                    bounds.x0 >= 0.0 && bounds.x1 <= 640.0 && bounds.y1 <= 480.0,
                    "panel button {label:?} escaped 640x480 for {language:?}: {bounds:?}"
                );
            }
            let done_button = update
                .nodes
                .iter()
                .map(|(_, node)| node)
                .find(|node| {
                    node.role() == egui::accesskit::Role::Button
                        && node
                            .label()
                            .is_some_and(|found| found.starts_with(language.text(tr!("Done"))))
                })
                .expect("Spot Heal Done button");
            assert_eq!(done_button.keyboard_shortcut(), Some("Esc"));
        }
    }

    #[test]
    fn modal_disables_background_overlays_compare_collage_and_crop_toolbar() {
        let mut empty = accessibility_test_frame();
        empty.dock.has_image = false;
        empty.show_about = true;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let output = run_frame(&ctx, accessibility_input(), |ui| {
            let _ = render(ui, &empty);
        });
        let update = output.platform_output.accesskit_update.unwrap();
        for label in [
            "Open File",
            "Open Folder",
            "Paste Path",
            "Image or folder path",
        ] {
            let node = update
                .nodes
                .iter()
                .map(|(_, node)| node)
                .find(|node| node.label() == Some(label))
                .unwrap_or_else(|| panic!("missing background node {label}"));
            assert!(
                node.is_disabled(),
                "background control {label:?} must be disabled behind modal"
            );
        }

        let mut filtered = accessibility_test_frame();
        filtered.dock.has_image = false;
        filtered.rating.filter = crate::ratings::RatingFilter::Unrated;
        filtered.rating.folder_count = 3;
        filtered.rating.match_count = 0;
        filtered.rating.outside_filter = false;
        filtered.show_about = true;
        let filtered_ctx = egui::Context::default();
        filtered_ctx.enable_accesskit();
        let filtered_output = run_frame(&filtered_ctx, accessibility_input(), |ui| {
            let _ = render(ui, &filtered);
        });
        let filtered_update = filtered_output.platform_output.accesskit_update.unwrap();
        let show_all = filtered_update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.label() == Some("Show all images"))
            .expect("Show all images button");
        assert!(show_all.is_disabled());

        let mut crop = accessibility_test_frame();
        crop.is_cropping = true;
        crop.crop_uv = Some([0.1, 0.1, 0.9, 0.9]);
        crop.context_menu_pos = Some([120.0, 120.0]);
        crop.show_about = true;
        let crop_ctx = egui::Context::default();
        crop_ctx.enable_accesskit();
        let crop_output = run_frame(&crop_ctx, accessibility_input(), |ui| {
            let _ = render(ui, &crop);
        });
        let crop_update = crop_output.platform_output.accesskit_update.unwrap();
        for label in ["Apply", "Cancel", "Copy", "Open With..."] {
            let node = crop_update
                .nodes
                .iter()
                .map(|(_, node)| node)
                .find(|node| node.label() == Some(label))
                .unwrap_or_else(|| panic!("missing crop/context node {label}"));
            assert!(
                node.is_disabled(),
                "crop/context control {label:?} must be disabled behind modal"
            );
        }

        let mut compare = compare_accessibility_frame();
        compare.show_about = true;
        let compare_ctx = egui::Context::default();
        compare_ctx.enable_accesskit();
        let compare_output = run_frame(&compare_ctx, accessibility_input(), |ui| {
            let _ = render(ui, &compare);
        });
        let compare_update = compare_output.platform_output.accesskit_update.unwrap();
        let left_pane = compare_update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.role() == egui::accesskit::Role::ListItem)
            .expect("compare pane list item");
        assert!(left_pane.is_disabled());
    }

    #[test]
    fn two_up_compare_reports_each_jpeg_rating_state_in_the_selected_language() {
        use crate::ratings::RatingState;
        for language in [
            Language::English,
            Language::French,
            Language::Spanish,
            Language::German,
        ] {
            for state in [
                RatingState::Loading,
                RatingState::Rejected,
                RatingState::Conflict,
                RatingState::Unsupported,
                RatingState::Unreadable,
            ] {
                assert_eq!(
                    super::compare_pane_rating_description(state, true, language),
                    Some(crate::chrome::rating_status_label(language, state)),
                );
                assert_eq!(
                    super::compare_pane_rating_description(state, false, language),
                    None,
                );
            }
        }
    }

    #[test]
    fn narrow_compare_preserves_rating_and_full_accessible_filename() {
        assert_narrow_compare_status(
            crate::ratings::RatingState::Conflict,
            tr!("Rating: Conflict"),
            2,
        );
        assert_narrow_compare_status(
            crate::ratings::RatingState::Unsupported,
            tr!("Rating: Unsupported"),
            50_000,
        );
    }

    fn assert_narrow_compare_status(
        state: crate::ratings::RatingState,
        message: &'static str,
        total: usize,
    ) {
        let context = egui::Context::default();
        context.enable_accesskit();
        context.set_fonts(crate::typography::font_definitions());
        let mut frame = compare_accessibility_frame();
        frame.language = Language::German;
        let compare = frame.compare.as_mut().unwrap();
        compare.panes[0].rect = [0.0, 0.0, 320.0, 480.0];
        compare.panes[0].selected = false;
        let right = &mut compare.panes[1];
        right.rect = [320.0, 0.0, 640.0, 480.0];
        right.selected = true;
        right.file_name = format!("{}.jpg", "sunset-".repeat(20));
        right.rating = state;
        right.projection_position = total;
        right.projection_total = total;
        let label = super::compare_pane_accessible_label(right, Language::German);
        let description = Language::German.text(message);
        let mut input = accessibility_input();
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(640.0, 480.0),
        ));
        let output = run_frame(&context, input, |ui| {
            let _ = render(ui, &frame);
        });
        let update = output.platform_output.accesskit_update.unwrap();
        let (id, node) = update
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label.as_str()))
            .expect("full name on the right pane");
        assert_eq!(*id, update.focus);
        assert_eq!(node.description(), Some(description));
        assert!(
            output.shapes.iter().any(|shape| {
                let egui::epaint::Shape::Text(text) = &shape.shape else {
                    return false;
                };
                !text.galley.elided
                    && text.galley.job.text.ends_with(description)
                    && text.pos.x >= 320.0
                    && text.pos.x + text.galley.size().x <= 640.0
            }),
            "long filename hid the rating on the right pane"
        );
    }

    #[test]
    fn two_up_compare_omits_unrated_on_read_only_non_jpeg_panes() {
        assert_eq!(
            super::compare_pane_rating_description(
                crate::ratings::RatingState::Unrated,
                false,
                Language::English,
            ),
            None
        );
        assert_eq!(
            super::compare_pane_rating_description(
                crate::ratings::RatingState::Unrated,
                true,
                Language::English,
            )
            .as_deref(),
            Some("Unrated")
        );
        assert_eq!(
            super::compare_pane_rating_description(
                crate::ratings::RatingState::Rated(crate::ratings::Rating::new(4).expect("rating")),
                false,
                Language::English,
            )
            .as_deref(),
            Some("4 of 5")
        );

        let mut frame = compare_accessibility_frame();
        let compare = frame.compare.as_mut().expect("compare state");
        compare.panes[1].file_name = "diagram.png".to_owned();
        compare.panes[1].rating = crate::ratings::RatingState::Unrated;
        compare.panes[1].rating_applicable = false;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let output = run_frame(&ctx, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output.platform_output.accesskit_update.unwrap();
        let right = update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| {
                node.label()
                    .is_some_and(|label| label.contains("diagram.png"))
            })
            .expect("right PNG compare pane");
        assert_eq!(right.description(), None);
    }

    #[test]
    fn image_info_header_close_stays_inside_panel_and_exposes_shortcut() {
        for language in [Language::French, Language::Spanish] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let mut frame = accessibility_test_frame();
            frame.language = language;
            frame.theme_mode = crate::theme::Mode::Console;
            frame.dock.show_image_info = true;
            let mut input = accessibility_input();
            input.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(640.0, 480.0),
            ));
            let output = run_frame(&ctx, input, |ui| {
                let _ = render(ui, &frame);
            });
            let update = output.platform_output.accesskit_update.unwrap();
            let close = update
                .nodes
                .iter()
                .map(|(_, node)| node)
                .find(|node| {
                    node.role() == egui::accesskit::Role::Button
                        && node.label() == Some(language.text(tr!("Close")))
                })
                .expect("Image Info Close button");
            let bounds = close.bounds().expect("Close bounds");
            assert!(
                bounds.x0 >= 0.0 && bounds.x1 <= 640.0 && bounds.y1 <= 120.0,
                "Image Info Close escaped header for {language:?}: {bounds:?}"
            );
            assert_eq!(close.keyboard_shortcut(), Some("I"));
        }
    }

    #[test]
    fn rating_filter_counters_and_raw_format_follow_selected_language_grammar() {
        let mut frame = accessibility_test_frame();
        frame.playlist_pos = None;
        frame.rating.filter = crate::ratings::RatingFilter::Unrated;
        frame.rating.folder_count = 10;
        frame.rating.match_count = 1;
        frame.language = Language::Spanish;
        assert_eq!(
            super::top_rating_position_label(&frame).as_deref(),
            Some("1 coincide · 10 en total")
        );
        frame.language = Language::French;
        assert_eq!(
            super::top_rating_position_label(&frame).as_deref(),
            Some("1 correspondante · 10 au total")
        );

        frame.rating.visible_position = Some((1, 1));
        frame.rating.rated_count = 1;
        frame.language = Language::French;
        assert_eq!(
            super::top_rating_position_label(&frame).as_deref(),
            Some("1 / 1 non notée · 1 sur 10 notée")
        );
        frame.rating.rated_count = 0;
        assert_eq!(
            super::top_rating_position_label(&frame).as_deref(),
            Some("1 / 1 non notée · 0 sur 10 notée")
        );
        frame.language = Language::Spanish;
        frame.rating.rated_count = 1;
        assert_eq!(
            super::top_rating_position_label(&frame).as_deref(),
            Some("1 / 1 sin valorar · 1 de 10 valorada")
        );

        let mut details = crate::image_info::ImageDetails {
            format: Some("Camera RAW".to_owned()),
            file_bytes: Some(1024),
            ..Default::default()
        };
        let fr_raw = super::format_and_size(&details, Language::French).unwrap();
        assert!(fr_raw.starts_with("RAW d’appareil photo"), "{fr_raw}");
        details.format = Some("DNG".to_owned());
        let fr_dng = super::format_and_size(&details, Language::French).unwrap();
        assert!(fr_dng.starts_with("DNG"), "{fr_dng}");
    }

    #[test]
    fn tools_panel_and_crop_toolbar_publish_keyboard_shortcuts() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.is_cropping = true;
        frame.crop_uv = Some([0.1, 0.1, 0.9, 0.9]);
        let output = run_frame(&ctx, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let update = output.platform_output.accesskit_update.unwrap();
        for (label, shortcut) in [
            ("Rotate clockwise (R)", "R"),
            ("Cancel Crop (Esc)", "Esc"),
            ("Spot Heal (J)", "J"),
            ("Apply", "Enter"),
            ("Cancel", "Esc"),
        ] {
            let node = update
                .nodes
                .iter()
                .map(|(_, node)| node)
                .find(|node| node.label() == Some(label))
                .unwrap_or_else(|| panic!("missing node {label}"));
            assert_eq!(
                node.keyboard_shortcut(),
                Some(shortcut),
                "unexpected shortcut on {label}"
            );
        }
    }

    #[test]
    fn image_information_displays_histogram_before_decode_proof() {
        let mut frame = accessibility_test_frame();
        let rgba = [
            0, 0, 0, 255, //
            255, 255, 255, 255, //
            128, 128, 128, 255, //
            64, 192, 128, 255, //
        ];
        frame.histogram =
            crate::inspect::ImageHistogram::from_rgba8(2, 2, &rgba).map(std::sync::Arc::new);
        frame.decode_proof = Some(crate::decode::DecodeProof {
            duration: std::time::Duration::from_micros(4_200),
            route: crate::decode::DecodeRoute::SandboxedWorker,
        });
        let placed = placed_texts(&frame);
        let hist_row = placed
            .iter()
            .find(|row| !row.text_run && row.text == "Histogram")
            .unwrap_or_else(|| panic!("missing Histogram heading: {placed:?}"));
        let summary_row = placed
            .iter()
            .find(|row| !row.text_run && row.text == "Shadows 25.0% · Highlights 25.0%")
            .unwrap_or_else(|| panic!("missing clipping summary: {placed:?}"));
        let proof_row = placed
            .iter()
            .find(|row| {
                !row.text_run
                    && row.text == "Decoded locally in 4.2 ms, in the sandboxed worker. No network."
            })
            .expect("missing decode proof");
        assert!(summary_row.y0 > hist_row.y0);
        assert!(proof_row.y0 > summary_row.y0);
    }

    #[test]
    fn view_menu_exposes_clipping_and_focus_peaking_toggles() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.clipping_zebras = true;
        frame.focus_peaking = false;
        let mut actions = Vec::new();
        let output = run_frame(&ctx, accessibility_input(), |ui| {
            super::view_inspection_menu_items(ui, &mut actions, &frame);
        });
        assert!(actions.is_empty());
        let nodes = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update expected")
            .nodes;
        let clipping = nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.label() == Some("Exposure Clipping"))
            .expect("Exposure Clipping node");
        assert_eq!(clipping.keyboard_shortcut(), Some("E"));
        assert_eq!(clipping.toggled(), Some(egui::accesskit::Toggled::True));
        let peaking = nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.label() == Some("Focus Peaking"))
            .expect("Focus Peaking node");
        assert_eq!(peaking.keyboard_shortcut(), Some("P"));
        assert_eq!(peaking.toggled(), Some(egui::accesskit::Toggled::False));

        // Exercise loupe pill render when loupe_active is set.
        frame.loupe_active = true;
        let loupe_ctx = egui::Context::default();
        loupe_ctx.enable_accesskit();
        let loupe_output = run_frame(&loupe_ctx, accessibility_input(), |ui| {
            let _ = render(ui, &frame);
        });
        let texts: Vec<_> = loupe_output
            .platform_output
            .accesskit_update
            .expect("AccessKit update")
            .nodes
            .into_iter()
            .flat_map(|(_, node)| {
                [
                    node.label().map(str::to_owned),
                    node.value().map(str::to_owned),
                ]
            })
            .flatten()
            .collect();
        assert!(
            texts.iter().any(|text| text == "Loupe 100%"),
            "missing Loupe 100% pill: {texts:?}"
        );
    }

    #[test]
    fn crop_toolbar_exposes_horizon_straighten_slider_and_reset_contained_in_640x480() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut frame = accessibility_test_frame();
        frame.dock.show_tools = false;
        frame.dock.show_filmstrip = false;
        frame.dock.show_image_info = false;
        frame.image_viewport = Some([0.0, TOP_BAR_HEIGHT, 640.0, 480.0]);
        frame.is_cropping = true;
        frame.crop_uv = Some([0.15, 0.15, 0.85, 0.85]);
        frame.crop_screen = Some([96.0, 100.0, 544.0, 410.0]);
        frame.crop_straighten_degrees = 4.5;

        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(640.0, 480.0));
        let mut input = accessibility_input();
        input.screen_rect = Some(screen);
        let output = run_frame(&ctx, input, |ui| {
            let _ = render(ui, &frame);
        });
        let nodes = output
            .platform_output
            .accesskit_update
            .expect("AccessKit update")
            .nodes;
        let slider = nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.label() == Some("Horizon straighten"))
            .expect("Horizon straighten slider node");
        assert_eq!(slider.role(), egui::accesskit::Role::Slider);
        let sbounds = slider.bounds().expect("slider bounds");
        assert!(sbounds.x0 >= 0.0 && sbounds.x1 <= 640.0 && sbounds.y1 <= 480.0);

        let reset = nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.label() == Some("Reset"))
            .expect("Reset straighten button");
        assert!(!reset.is_disabled());
        let rbounds = reset.bounds().expect("reset bounds");
        assert!(rbounds.x0 >= 0.0 && rbounds.x1 <= 640.0 && rbounds.y1 <= 480.0);
    }
}
