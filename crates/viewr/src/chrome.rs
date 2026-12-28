//! Pure dock layout and menu presentation policy.
//!
//! The event loop owns every mutable fact. This module projects those facts into
//! immutable control state so egui and native accessibility remain thin adapters.

use crate::locale::{Language, tr};
/// Logical height reserved for the persistent menu and image status bar.
pub const TOP_BAR_HEIGHT: f32 = 40.0;
/// Logical width of the collapsed tools rail.
pub const TOOLS_RAIL_WIDTH: f32 = 44.0;
/// Logical width of the expanded tools panel.
pub const TOOLS_PANEL_WIDTH: f32 = 64.0;
/// Logical width of the temporary spot-heal inspector.
pub const HEAL_PANEL_WIDTH: f32 = 248.0;
/// Logical height of the collapsed folder-preview rail.
pub const FILMSTRIP_RAIL_HEIGHT: f32 = 44.0;
/// Logical height of the expanded folder-preview panel.
pub const FILMSTRIP_PANEL_HEIGHT: f32 = 112.0;
/// Logical width of the Image Information panel.
pub const IMAGE_INFO_PANEL_WIDTH: f32 = 304.0;
pub(crate) const RATING_RECOVERY_STATUS: &str = "Rating update is not settled. Restore this image from a trusted backup, then press F5 to reload.";
pub(crate) const SAVE_RECOVERY_STATUS: &str =
    "Save As stopped unexpectedly. Close and reopen viewr before saving again.";

// Catalog keys for the copy this projection owns. The view model translates
// them here so no render site has to remember to, and
// `every_chrome_string_is_cataloged` keeps the set complete.
const COLLAPSE_TOOLS: &str = "Collapse tools panel";
const EXPAND_TOOLS: &str = "Expand tools panel";
const COLLAPSE_FOLDER: &str = "Collapse folder previews";
const EXPAND_FOLDER: &str = "Expand folder previews";
const COPY_TOOLS: &str = "Tools";
const COPY_TOOLS_HEADING: &str = "TOOLS";
const COPY_SPOT_HEAL_HEADING: &str = "SPOT HEAL";
const COPY_FOLDER_PREVIEWS_HEADING: &str = "FOLDER PREVIEWS";
const COPY_IMAGE_INFORMATION: &str = "Image Information";
const COPY_LEFT: &str = "Left";
const COPY_RIGHT: &str = "Right";
const COPY_PANEL_SIDE: &str = "{panel}: {side}";
const COPY_THEME_DEFAULT: &str = "Theme Default";
const COPY_BLACK: &str = "Black";
const COPY_NEUTRAL_GRAY: &str = "Neutral Gray";
const COPY_WHITE: &str = "White";
const COPY_CHECKERBOARD: &str = "Checkerboard";
const COPY_UNDO_TRASH: &str = "Undo Trash";
const COPY_UNDO_TRASH_WITH_HELP: &str = "{label}. {help}";
const COPY_RESTORE_UNSETTLED: &str = "Trash restore state is not settled. Follow the current status or recovery guidance before using Undo Trash.";
const COPY_UNDO_TRASH_AVAILABLE: &str =
    "Restores the latest safely recoverable Trash action. It may belong to another folder.";
const COPY_UNDO_TRASH_NONE: &str = "No safely recoverable Trash action is available.";
const COPY_RATING_LOADING_IMAGE: &str = "Rating: Loading image";
const COPY_RATING_IMAGE_UNAVAILABLE: &str = "Rating: Image unavailable";
const COPY_RATING_OPEN_AN_IMAGE: &str = "Rating: Open an image";
const COPY_RATING_READING: &str = "Rating: Reading...";
const COPY_RATING_UNRATED: &str = "Rating: Unrated";
const COPY_RATING_JPEG_ONLY_STATUS: &str = "Rating: JPEG only";
const COPY_RATING_REJECTED: &str = "Rating: Rejected";
const COPY_RATING_CONFLICT: &str = "Rating: Conflict";
const COPY_RATING_UNSUPPORTED_STATUS: &str = "Rating: Unsupported";
const COPY_RATING_UNREADABLE_STATUS: &str = "Rating: Unreadable";
const COPY_RATING_VALUE_STATUS: &str = "Rating: {rating} of 5";
const COPY_RATING_VALUE: &str = "{rating} of 5";
const COPY_UNRATED: &str = "Unrated";
const COPY_CROP: &str = "Crop";
const COPY_CANCEL_CROP: &str = "Cancel Crop";
const COPY_SPOT_HEAL: &str = "Spot Heal";
const COPY_FINISH_SPOT_HEAL: &str = "Finish Spot Heal";
const COPY_FINISHING_SPOT_HEAL: &str = "Finishing Spot Heal...";
const COPY_NAME_WITH_SHORTCUT: &str = "{name} ({shortcut})";
const COPY_NAME_BEFORE_SHORTCUT: &str = "{name} {shortcut}";
const COPY_LABEL_WITH_ALIGNED_SHORTCUT: &str = "{label}    {shortcut}";
const COPY_RATING_CHOICE_NAME: &str = "Rating {label}, shortcut {shortcut}";
const COPY_FILTER_ALL: &str = "All images";
const COPY_FILTER_UNRATED_STATUS: &str = "Rating Filter: Unrated";
const COPY_FILTER_AT_LEAST: &str = "At least {rating}";
const COPY_RATED_PROGRESS_ZERO: &str = "0 of {total} rated";
const COPY_RATED_PROGRESS_ONE: &str = "1 of {total} rated";
const COPY_RATED_PROGRESS: &str = "{rated} of {total} rated";
const COPY_FILTER_CHOICE_NAME: &str = "Rating filter: {label}";
const COPY_RATING_FILTER_READING: &str = "Rating Filter: Reading folder...";
const COPY_RATING_FILTER_OPEN_FOLDER: &str = "Rating Filter: Open a folder";
const COPY_FILTER_ALL_STATUS: &str = "Rating Filter: All images";
const COPY_FILTER_AT_LEAST_STATUS: &str = "Rating Filter: At least {rating}";
const COPY_RATING_WAIT_FOR_LOAD: &str = "Wait for the selected image to finish loading.";
const COPY_RATING_RELOAD_FIRST: &str = "Reload or open another image before assigning a rating.";
const COPY_RATING_OPEN_TO_ASSIGN: &str = "Open an image to assign a rating.";
const COPY_RATING_NOT_READY: &str = "Rating is not ready yet.";
const COPY_RATING_READ_ONLY: &str = "This image's rating is read-only in viewr.";
const COPY_RATING_UNSAFE_SOURCE: &str = "Safe source identity is unavailable for rating writes.";
const COPY_RATING_UNREADABLE: &str =
    "Rating could not be read. Close and reopen viewr before changing it.";
const COPY_RATING_UNSUPPORTED: &str = "This image has unsupported rating metadata.";

/// Complete copy surface owned by this projection, for the coverage test.
#[cfg(test)]
const CHROME_COPY: &[&str] = &[
    RATING_RECOVERY_STATUS,
    SAVE_RECOVERY_STATUS,
    COLLAPSE_TOOLS,
    EXPAND_TOOLS,
    COLLAPSE_FOLDER,
    EXPAND_FOLDER,
    COPY_TOOLS,
    COPY_TOOLS_HEADING,
    COPY_SPOT_HEAL_HEADING,
    COPY_FOLDER_PREVIEWS_HEADING,
    COPY_IMAGE_INFORMATION,
    COPY_LEFT,
    COPY_RIGHT,
    COPY_PANEL_SIDE,
    COPY_THEME_DEFAULT,
    COPY_BLACK,
    COPY_NEUTRAL_GRAY,
    COPY_WHITE,
    COPY_CHECKERBOARD,
    COPY_UNDO_TRASH,
    COPY_UNDO_TRASH_WITH_HELP,
    COPY_RESTORE_UNSETTLED,
    COPY_UNDO_TRASH_AVAILABLE,
    COPY_UNDO_TRASH_NONE,
    COPY_RATING_LOADING_IMAGE,
    COPY_RATING_IMAGE_UNAVAILABLE,
    COPY_RATING_OPEN_AN_IMAGE,
    COPY_RATING_READING,
    COPY_RATING_UNRATED,
    COPY_RATING_JPEG_ONLY_STATUS,
    COPY_RATING_REJECTED,
    COPY_RATING_CONFLICT,
    COPY_RATING_UNSUPPORTED_STATUS,
    COPY_RATING_UNREADABLE_STATUS,
    COPY_RATING_VALUE_STATUS,
    COPY_RATING_VALUE,
    COPY_UNRATED,
    COPY_CROP,
    COPY_CANCEL_CROP,
    COPY_SPOT_HEAL,
    COPY_FINISH_SPOT_HEAL,
    COPY_FINISHING_SPOT_HEAL,
    COPY_NAME_WITH_SHORTCUT,
    COPY_NAME_BEFORE_SHORTCUT,
    COPY_LABEL_WITH_ALIGNED_SHORTCUT,
    COPY_RATING_CHOICE_NAME,
    COPY_FILTER_ALL,
    COPY_FILTER_UNRATED_STATUS,
    COPY_FILTER_AT_LEAST,
    COPY_RATED_PROGRESS_ZERO,
    COPY_RATED_PROGRESS_ONE,
    COPY_RATED_PROGRESS,
    COPY_FILTER_CHOICE_NAME,
    COPY_RATING_FILTER_READING,
    COPY_RATING_FILTER_OPEN_FOLDER,
    COPY_FILTER_ALL_STATUS,
    COPY_FILTER_AT_LEAST_STATUS,
    COPY_RATING_WAIT_FOR_LOAD,
    COPY_RATING_RELOAD_FIRST,
    COPY_RATING_OPEN_TO_ASSIGN,
    COPY_RATING_NOT_READY,
    COPY_RATING_READ_ONLY,
    COPY_RATING_UNSAFE_SOURCE,
    COPY_RATING_UNREADABLE,
    COPY_RATING_UNSUPPORTED,
];

/// Dock section label. The catalog owns the display case.
pub(crate) fn tools_panel_heading(language: Language) -> &'static str {
    const _: () = crate::locale::assert_cataloged(COPY_TOOLS_HEADING);
    language.text(COPY_TOOLS_HEADING)
}

/// Dock section label. The catalog owns the display case.
pub(crate) fn spot_heal_panel_heading(language: Language) -> &'static str {
    const _: () = crate::locale::assert_cataloged(COPY_SPOT_HEAL_HEADING);
    language.text(COPY_SPOT_HEAL_HEADING)
}

/// Dock section label. The catalog owns the display case.
pub(crate) fn folder_previews_heading(language: Language) -> &'static str {
    const _: () = crate::locale::assert_cataloged(COPY_FOLDER_PREVIEWS_HEADING);
    language.text(COPY_FOLDER_PREVIEWS_HEADING)
}

fn panel_side_label(language: Language, panel: &str, side: &'static str) -> String {
    const _: () = crate::locale::assert_cataloged(COPY_PANEL_SIDE);
    language
        .fill(
            COPY_PANEL_SIDE,
            &[("panel", panel), ("side", language.text(side))],
        )
        .into_string()
}

/// Fill the Undo Trash accessible name once. A brace inside either half stays literal.
fn undo_trash_accessible_name(language: Language, label: &str, help: &str) -> String {
    const _: () = crate::locale::assert_cataloged(COPY_UNDO_TRASH_WITH_HELP);
    language
        .fill(
            COPY_UNDO_TRASH_WITH_HELP,
            &[("label", label), ("help", help)],
        )
        .into_string()
}

/// Horizontal edge used by a docked side panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockSide {
    /// Dock against the left edge of the available window.
    Left,
    /// Dock against the right edge of the available window.
    Right,
}

/// Space reservation state for a docked panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockState {
    /// The panel is not applicable to the current content.
    Hidden,
    /// Only the panel's narrow disclosure rail is visible.
    Collapsed,
    /// The panel and its controls are visible.
    Expanded,
}

/// Persistent chrome layout used to derive the image-safe viewport.
#[derive(Clone, Copy, Debug)]
pub struct ChromeLayout {
    /// Tools rail or expanded tools panel.
    pub tools: DockState,
    /// Edge used by the tools rail or panel.
    pub tools_side: DockSide,
    /// Whether the temporary spot-heal inspector is visible beside Tools.
    pub heal: bool,
    /// Folder-preview rail or expanded preview panel.
    pub filmstrip: DockState,
    /// Edge used by Image Information when the panel is visible.
    pub image_info: Option<DockSide>,
    /// Physical pixels per logical UI point.
    pub scale_factor: f64,
    /// Fullscreen hides persistent chrome so the photo uses the whole window.
    pub immersive: bool,
}

/// Convert persistent panel state into physical-pixel image insets.
#[must_use]
pub fn viewport_insets(layout: ChromeLayout) -> crate::view::ViewportInsets {
    let scale = layout.scale_factor.max(0.0) as f32;
    let tools_width = match layout.tools {
        DockState::Hidden => 0.0,
        DockState::Collapsed => TOOLS_RAIL_WIDTH,
        DockState::Expanded => TOOLS_PANEL_WIDTH,
    };
    let edit_width = if layout.heal { HEAL_PANEL_WIDTH } else { 0.0 };
    let left = if layout.tools_side == DockSide::Left {
        tools_width + edit_width
    } else {
        0.0
    } + if layout.image_info == Some(DockSide::Left) {
        IMAGE_INFO_PANEL_WIDTH
    } else {
        0.0
    };
    let right = if layout.tools_side == DockSide::Right {
        tools_width + edit_width
    } else {
        0.0
    } + if layout.image_info == Some(DockSide::Right) {
        IMAGE_INFO_PANEL_WIDTH
    } else {
        0.0
    };
    crate::view::ViewportInsets {
        left: left * scale,
        right: right * scale,
        top: if layout.immersive {
            0.0
        } else {
            TOP_BAR_HEIGHT * scale
        },
        bottom: match layout.filmstrip {
            DockState::Hidden => 0.0,
            DockState::Collapsed => FILMSTRIP_RAIL_HEIGHT,
            DockState::Expanded => FILMSTRIP_PANEL_HEIGHT,
        } * scale,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // independent dock facts projected from the event loop
pub(crate) struct DockInput {
    pub has_image: bool,
    pub has_multiple_images: bool,
    pub show_tools: bool,
    pub tools_expanded: bool,
    pub tools_side: DockSide,
    pub show_filmstrip: bool,
    pub filmstrip_expanded: bool,
    pub show_image_info: bool,
    pub image_info_side: DockSide,
    pub heal_active: bool,
    /// Fullscreen viewing: persistent chrome hides without changing stored panel flags.
    pub immersive: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelKind {
    Tools,
    Filmstrip,
    ImageInfo,
}

impl PanelKind {
    #[cfg(test)]
    pub const ALL: [Self; 3] = [Self::Tools, Self::Filmstrip, Self::ImageInfo];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PanelToggleView {
    pub kind: PanelKind,
    pub label: &'static str,
    pub shortcut: &'static str,
    pub enabled: bool,
    pub selected: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DisclosureDirection {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DisclosureView {
    pub direction: DisclosureDirection,
    pub label: &'static str,
    pub expanded: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SideDockView {
    pub state: DockState,
    pub side: DockSide,
}

impl SideDockView {
    pub fn disclosure(self, language: Language) -> Option<DisclosureView> {
        match (self.side, self.state) {
            (_, DockState::Hidden) => None,
            (DockSide::Left, DockState::Expanded) => Some(DisclosureView {
                direction: DisclosureDirection::Left,
                label: language.text(COLLAPSE_TOOLS),
                expanded: true,
            }),
            (DockSide::Left, DockState::Collapsed) => Some(DisclosureView {
                direction: DisclosureDirection::Right,
                label: language.text(EXPAND_TOOLS),
                expanded: false,
            }),
            (DockSide::Right, DockState::Expanded) => Some(DisclosureView {
                direction: DisclosureDirection::Right,
                label: language.text(COLLAPSE_TOOLS),
                expanded: true,
            }),
            (DockSide::Right, DockState::Collapsed) => Some(DisclosureView {
                direction: DisclosureDirection::Left,
                label: language.text(EXPAND_TOOLS),
                expanded: false,
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BottomDockView {
    pub state: DockState,
}

impl BottomDockView {
    pub fn disclosure(self, language: Language) -> Option<DisclosureView> {
        match self.state {
            DockState::Hidden => None,
            DockState::Collapsed => Some(DisclosureView {
                direction: DisclosureDirection::Up,
                label: language.text(EXPAND_FOLDER),
                expanded: false,
            }),
            DockState::Expanded => Some(DisclosureView {
                direction: DisclosureDirection::Down,
                label: language.text(COLLAPSE_FOLDER),
                expanded: true,
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DockViewModel {
    pub tools: SideDockView,
    pub filmstrip: BottomDockView,
    pub image_info: Option<DockSide>,
    pub image_info_side: DockSide,
    pub heal: bool,
    pub immersive: bool,
    panels: [PanelToggleView; 3],
}

impl DockViewModel {
    #[must_use]
    pub fn new(input: DockInput) -> Self {
        let show_tools = if input.immersive {
            input.heal_active
        } else {
            input.show_tools
        };
        let tools_expanded = input.tools_expanded || (input.immersive && input.heal_active);
        let tools_state = panel_state(input.has_image, show_tools, tools_expanded);
        let filmstrip_state = panel_state(
            input.has_image && input.has_multiple_images,
            input.show_filmstrip && !input.immersive,
            input.filmstrip_expanded,
        );
        Self {
            tools: SideDockView {
                state: tools_state,
                side: input.tools_side,
            },
            filmstrip: BottomDockView {
                state: filmstrip_state,
            },
            image_info: (input.has_image && input.show_image_info && !input.immersive)
                .then_some(input.image_info_side),
            image_info_side: input.image_info_side,
            heal: input.has_image && input.heal_active,
            immersive: input.immersive,
            panels: [
                PanelToggleView {
                    kind: PanelKind::Tools,
                    label: "Tools",
                    shortcut: "T",
                    enabled: input.has_image,
                    selected: input.show_tools,
                },
                PanelToggleView {
                    kind: PanelKind::Filmstrip,
                    label: "Folder Previews",
                    shortcut: "G",
                    enabled: input.has_image && input.has_multiple_images,
                    selected: input.show_filmstrip,
                },
                PanelToggleView {
                    kind: PanelKind::ImageInfo,
                    label: "Image Information",
                    shortcut: "I",
                    enabled: input.has_image,
                    selected: input.show_image_info,
                },
            ],
        }
    }

    pub const fn panel_toggles(&self) -> &[PanelToggleView; 3] {
        &self.panels
    }

    #[must_use]
    pub const fn layout(self, scale_factor: f64) -> ChromeLayout {
        ChromeLayout {
            tools: self.tools.state,
            tools_side: self.tools.side,
            heal: self.heal,
            filmstrip: self.filmstrip.state,
            image_info: self.image_info,
            scale_factor,
            immersive: self.immersive,
        }
    }
}

const fn panel_state(applicable: bool, visible: bool, expanded: bool) -> DockState {
    if !applicable || !visible {
        DockState::Hidden
    } else if expanded {
        DockState::Expanded
    } else {
        DockState::Collapsed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PositionedPanel {
    Tools,
    ImageInfo,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DockSideChoice {
    pub side: DockSide,
    pub label: &'static str,
    pub selected: bool,
    pub accessibility_label: String,
}

pub(crate) fn dock_side_choices(
    language: Language,
    panel: PositionedPanel,
    current: DockSide,
) -> [DockSideChoice; 2] {
    let panel_name = language.text(match panel {
        PositionedPanel::Tools => COPY_TOOLS,
        PositionedPanel::ImageInfo => COPY_IMAGE_INFORMATION,
    });
    [
        DockSideChoice {
            side: DockSide::Left,
            label: language.text(COPY_LEFT),
            selected: current == DockSide::Left,
            accessibility_label: panel_side_label(language, panel_name, COPY_LEFT),
        },
        DockSideChoice {
            side: DockSide::Right,
            label: language.text(COPY_RIGHT),
            selected: current == DockSide::Right,
            accessibility_label: panel_side_label(language, panel_name, COPY_RIGHT),
        },
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // independent event-loop facts, not derived policy
pub(crate) struct ChromeInput {
    /// Interface language, so copy is translated here rather than at each
    /// render site that would have to remember.
    pub language: Language,
    pub dock: DockInput,
    pub is_loading: bool,
    pub is_opening: bool,
    pub load_failed: bool,
    pub save_busy: bool,
    pub print_busy: bool,
    pub resize_busy: bool,
    /// A clipboard copy is running, so animation playback stays with frame step.
    pub copy_busy: bool,
    pub crop_busy: bool,
    pub heal_busy: bool,
    pub heal_painting: bool,
    pub curation_busy: bool,
    /// The active curation owner is the serialized move-to-Trash queue.
    pub trash_move_busy: bool,
    pub source_verification_busy: bool,
    pub folder_scan_busy: bool,
    pub is_cropping: bool,
    pub heal_supported: bool,
    pub has_alternate_heal_source: bool,
    pub has_undo_edit: bool,
    pub has_redo_edit: bool,
    pub has_unsaved_pixel_edits: bool,
    pub has_undo_trash: bool,
    pub restore_recovery_unsettled: bool,
    pub removal_recovery_unsettled: bool,
    pub save_recovery_unsettled: bool,
    pub crop_recovery_unsettled: bool,
    pub preview_recovery_unsettled: bool,
    pub preview_retry_blocked: bool,
    pub rating_state: crate::ratings::RatingState,
    pub rating_capability: crate::ratings::RatingWriteCapability,
    pub rating_filter: crate::ratings::RatingFilter,
    pub rating_write_busy: bool,
    pub rating_discovery_busy: bool,
    pub rating_recovery_unsettled: bool,
    pub rating_folder_count: usize,
    /// Numeric 1-to-5 ratings already read in the folder.
    pub rating_rated_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChromeControl {
    OpenSource,
    Reload,
    OpenWith,
    SaveAs,
    Print,
    Resize,
    MoveToTrash,
    PermanentDelete,
    UndoTrash,
    Crop,
    ApplyCrop,
    HealToggle,
    HealAdjust,
    HealRefreshSource,
    EditTransform,
    ViewImage,
    CopyImage,
    UndoEdit,
    RedoEdit,
    RetryLoad,
    NavigateFilmstrip,
    RatingMenu,
    RatingChoice,
    RatingFilterMenu,
}

impl ChromeControl {
    #[cfg(test)]
    pub const ALL: &'static [Self] = &[
        Self::OpenSource,
        Self::Reload,
        Self::OpenWith,
        Self::SaveAs,
        Self::Print,
        Self::Resize,
        Self::MoveToTrash,
        Self::PermanentDelete,
        Self::UndoTrash,
        Self::Crop,
        Self::ApplyCrop,
        Self::HealToggle,
        Self::HealAdjust,
        Self::HealRefreshSource,
        Self::EditTransform,
        Self::ViewImage,
        Self::CopyImage,
        Self::UndoEdit,
        Self::RedoEdit,
        Self::RetryLoad,
        Self::NavigateFilmstrip,
        Self::RatingMenu,
        Self::RatingChoice,
        Self::RatingFilterMenu,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ToolControlView {
    pub label: &'static str,
    pub shortcut: &'static str,
    pub enabled: bool,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UndoTrashView {
    pub enabled: bool,
    pub label: &'static str,
    pub shortcut: &'static str,
    pub help: &'static str,
    pub accessibility_label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RatingChoiceView {
    pub assignment: crate::ratings::RatingAssignment,
    pub label: String,
    pub shortcut: &'static str,
    /// Visible radio text. The accessible name stays `accessibility_label`.
    pub visible: String,
    pub enabled: bool,
    pub selected: bool,
    pub accessibility_label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RatingFilterChoiceView {
    pub filter: crate::ratings::RatingFilter,
    pub label: String,
    pub selected: bool,
    pub accessibility_label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BackgroundChoiceView {
    pub label: &'static str,
    pub value: crate::theme::ImageBackground,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AppearanceChoiceView {
    pub preference: crate::theme::Preference,
    pub label: &'static str,
    pub description: String,
    pub selected: bool,
    pub accessibility_label: String,
}

/// Join an already translated control name to its shortcut.
///
/// Each language owns the frame. The shortcut is inserted once and is not
/// translated again.
#[must_use]
pub(crate) fn name_with_shortcut(language: Language, name: &str, shortcut: &str) -> String {
    const _: () = crate::locale::assert_cataloged(COPY_NAME_WITH_SHORTCUT);
    language
        .fill(
            COPY_NAME_WITH_SHORTCUT,
            &[("name", name), ("shortcut", shortcut)],
        )
        .into_string()
}

/// Join an already translated command name to its accelerator.
///
/// Each language owns the frame. The accelerator is inserted once and is not
/// translated again. The name stays first so a screen reader hears the command
/// before the keys.
#[must_use]
pub(crate) fn name_before_shortcut(language: Language, name: &str, shortcut: &str) -> String {
    const _: () = crate::locale::assert_cataloged(COPY_NAME_BEFORE_SHORTCUT);
    language
        .fill(
            COPY_NAME_BEFORE_SHORTCUT,
            &[("name", name), ("shortcut", shortcut)],
        )
        .into_string()
}

/// Join an already translated rating label to its digit shortcut.
///
/// Each language owns the frame. Four spaces keep the shortcut in a column.
/// The shortcut is inserted once and is not translated again.
#[must_use]
pub(crate) fn label_with_aligned_shortcut(
    language: Language,
    label: &str,
    shortcut: &str,
) -> String {
    const _: () = crate::locale::assert_cataloged(COPY_LABEL_WITH_ALIGNED_SHORTCUT);
    language
        .fill(
            COPY_LABEL_WITH_ALIGNED_SHORTCUT,
            &[("label", label), ("shortcut", shortcut)],
        )
        .into_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ChromeViewModel {
    input: ChromeInput,
    pub dock: DockViewModel,
}

impl ChromeViewModel {
    /// Interface language the projection was built for.
    #[must_use]
    pub(crate) const fn language(self) -> Language {
        self.input.language
    }

    #[must_use]
    pub fn new(input: ChromeInput) -> Self {
        Self {
            dock: DockViewModel::new(input.dock),
            input,
        }
    }

    #[must_use]
    pub fn is_enabled(self, control: ChromeControl) -> bool {
        let current = self.current_selection_ready();
        match control {
            ChromeControl::OpenSource => {
                !self.input.curation_busy
                    && !self.input.rating_write_busy
                    && !self.input.save_busy
                    && !self.input.crop_busy
                    && !self.input.resize_busy
                    && !self.input.is_cropping
                    && !self.input.heal_busy
                    && !self.input.heal_painting
                    && !self.input.dock.heal_active
            }
            ChromeControl::NavigateFilmstrip => self.browse_action_ready(),
            ChromeControl::Reload => {
                current && !self.input.heal_painting && !self.input.rating_discovery_busy
            }
            ChromeControl::PermanentDelete => {
                self.exclusive_current_action_ready() && !self.input.removal_recovery_unsettled
            }
            ChromeControl::Resize => self.exclusive_current_action_ready(),
            ChromeControl::EditTransform => self.transform_action_ready(),
            ChromeControl::OpenWith => {
                self.exclusive_current_action_ready()
                    && matches!(
                        crate::file_coherence::open_with_availability(),
                        crate::file_coherence::OpenWithAvailability::NativeChooser
                    )
            }
            ChromeControl::SaveAs => {
                current
                    && !self.input.heal_painting
                    && !self.input.is_cropping
                    && !self.input.save_recovery_unsettled
            }
            ChromeControl::Print => {
                current
                    && !self.input.print_busy
                    && !self.input.dock.heal_active
                    && !self.input.heal_painting
                    && !self.input.is_cropping
            }
            ChromeControl::MoveToTrash => {
                self.trash_submission_ready()
                    && !self.input.restore_recovery_unsettled
                    && !self.input.removal_recovery_unsettled
            }
            ChromeControl::UndoTrash => {
                self.input.has_undo_trash
                    && !self.input.heal_painting
                    && self.curation_action_ready()
            }
            ChromeControl::Crop => self.crop_toggle_ready(),
            ChromeControl::ApplyCrop => self.crop_apply_ready(),
            ChromeControl::HealToggle => self.heal_toggle_ready(),
            ChromeControl::HealAdjust => {
                self.input.dock.has_image
                    && !self.input.heal_busy
                    && !self.input.heal_painting
                    && !self.input.curation_busy
            }
            ChromeControl::HealRefreshSource => {
                current && self.input.has_alternate_heal_source && self.edit_history_action_ready()
            }
            ChromeControl::UndoEdit => self.input.has_undo_edit && self.edit_history_action_ready(),
            ChromeControl::RedoEdit => self.input.has_redo_edit && self.edit_history_action_ready(),
            ChromeControl::RetryLoad => !self.input.preview_retry_blocked,
            ChromeControl::ViewImage => self.input.dock.has_image,
            ChromeControl::CopyImage => {
                self.input.dock.has_image
                    && !self.input.heal_busy
                    && !self.input.heal_painting
                    && !self.input.crop_busy
                    && !self.input.resize_busy
                    && !self.input.crop_recovery_unsettled
            }
            ChromeControl::RatingMenu => !self.input.rating_write_busy,
            ChromeControl::RatingChoice => {
                self.exclusive_current_action_ready()
                    && !self.input.rating_recovery_unsettled
                    && self.input.rating_capability
                        == crate::ratings::RatingWriteCapability::WritableJpeg
            }
            ChromeControl::RatingFilterMenu => {
                self.input.rating_folder_count > 0 && self.exclusive_work_clear()
            }
        }
    }

    /// Folder sort reordering is safe only when no scan or exclusive work owns
    /// the active playlist or current selection.
    #[must_use]
    pub fn can_change_folder_sort(self) -> bool {
        self.exclusive_work_clear()
    }

    /// Animation playback requires no active edit session, edit history,
    /// clipboard copy, or exclusive background work.
    #[must_use]
    pub fn can_control_sequence(self) -> bool {
        self.exclusive_work_clear()
            && !self.input.has_undo_edit
            && !self.input.has_redo_edit
            && !self.input.has_unsaved_pixel_edits
            && !self.input.copy_busy
    }

    #[must_use]
    pub fn crop_control(self) -> ToolControlView {
        ToolControlView {
            label: self.input.language.text(if self.input.is_cropping {
                COPY_CANCEL_CROP
            } else {
                COPY_CROP
            }),
            shortcut: if self.input.is_cropping { "Esc" } else { "C" },
            enabled: self.is_enabled(ChromeControl::Crop),
            selected: self.input.is_cropping,
        }
    }

    #[must_use]
    pub fn heal_control(self) -> ToolControlView {
        ToolControlView {
            label: self.input.language.text(if self.input.dock.heal_active {
                COPY_FINISH_SPOT_HEAL
            } else if self.input.heal_busy {
                COPY_FINISHING_SPOT_HEAL
            } else {
                COPY_SPOT_HEAL
            }),
            shortcut: if self.input.dock.heal_active {
                "Esc"
            } else {
                "J"
            },
            enabled: self.is_enabled(ChromeControl::HealToggle),
            selected: self.input.dock.heal_active,
        }
    }

    #[must_use]
    pub fn undo_trash(self) -> UndoTrashView {
        let unsettled = self.input.curation_busy || self.input.restore_recovery_unsettled;
        let language = self.input.language;
        let help = language.text(if unsettled {
            COPY_RESTORE_UNSETTLED
        } else if self.input.has_undo_trash {
            COPY_UNDO_TRASH_AVAILABLE
        } else {
            COPY_UNDO_TRASH_NONE
        });
        let label = language.text(COPY_UNDO_TRASH);
        let accessibility_label = if !self.input.has_undo_trash && !unsettled {
            label.to_owned()
        } else {
            undo_trash_accessible_name(language, label, help)
        };
        UndoTrashView {
            enabled: self.is_enabled(ChromeControl::UndoTrash),
            label,
            shortcut: "U",
            help,
            accessibility_label,
        }
    }

    /// The viewing strip shows rating state only when there is rating data or
    /// an actionable JPEG rating state. Loading and load-failure states already
    /// appear in the top-strip open status, while format scope belongs in the
    /// menu.
    #[must_use]
    pub(crate) fn rating_strip_label(self) -> Option<String> {
        if !self.input.dock.has_image
            || self.input.is_opening
            || self.input.load_failed
            || (self.input.rating_state == crate::ratings::RatingState::Unrated
                && self.input.rating_capability
                    == crate::ratings::RatingWriteCapability::ReadOnlyFormat)
        {
            None
        } else {
            Some(self.rating_menu_label())
        }
    }

    #[must_use]
    pub fn rating_menu_label(self) -> String {
        let language = self.input.language;
        if self.input.is_opening {
            return language.text(COPY_RATING_LOADING_IMAGE).to_owned();
        }
        if self.input.load_failed {
            return language.text(COPY_RATING_IMAGE_UNAVAILABLE).to_owned();
        }
        if self.input.dock.has_image {
            // A format with no rating reader or writer has nothing to show as
            // Unrated. Name the supported scope instead of a dead-end state.
            if self.input.rating_state == crate::ratings::RatingState::Unrated
                && self.input.rating_capability
                    == crate::ratings::RatingWriteCapability::ReadOnlyFormat
            {
                return language.text(COPY_RATING_JPEG_ONLY_STATUS).to_owned();
            }
            return rating_status_label(language, self.input.rating_state);
        }
        language.text(COPY_RATING_OPEN_AN_IMAGE).to_owned()
    }

    #[must_use]
    pub fn rating_filter_menu_label(self) -> String {
        let language = self.input.language;
        if self.input.folder_scan_busy {
            language.text(COPY_RATING_FILTER_READING).to_owned()
        } else if self.input.rating_folder_count == 0 {
            language.text(COPY_RATING_FILTER_OPEN_FOLDER).to_owned()
        } else {
            rating_filter_label(language, self.input.rating_filter)
        }
    }

    /// Quiet rated-progress line while a filter is active.
    #[must_use]
    pub fn rated_progress_text(self) -> Option<String> {
        if matches!(self.input.rating_filter, crate::ratings::RatingFilter::All)
            || self.input.rating_folder_count == 0
        {
            return None;
        }
        Some(rated_progress_label(
            self.input.language,
            self.input.rating_rated_count,
            self.input.rating_folder_count,
        ))
    }

    #[must_use]
    pub fn rating_unavailable_text(self) -> &'static str {
        self.input.language.text(self.rating_unavailable_source())
    }

    const fn rating_unavailable_source(self) -> &'static str {
        if self.input.rating_recovery_unsettled {
            return RATING_RECOVERY_STATUS;
        }
        if self.input.is_opening {
            return COPY_RATING_WAIT_FOR_LOAD;
        }
        if self.input.load_failed {
            return COPY_RATING_RELOAD_FIRST;
        }
        if !self.input.dock.has_image {
            return COPY_RATING_OPEN_TO_ASSIGN;
        }
        match self.input.rating_capability {
            crate::ratings::RatingWriteCapability::WritableJpeg => COPY_RATING_NOT_READY,
            crate::ratings::RatingWriteCapability::ReadOnlyFormat => COPY_RATING_READ_ONLY,
            crate::ratings::RatingWriteCapability::UnsafeSource => COPY_RATING_UNSAFE_SOURCE,
            crate::ratings::RatingWriteCapability::ObservationFailed => COPY_RATING_UNREADABLE,
            crate::ratings::RatingWriteCapability::UnsupportedMetadata => COPY_RATING_UNSUPPORTED,
        }
    }

    #[must_use]
    pub fn rating_choices(self) -> Vec<RatingChoiceView> {
        let enabled = self.is_enabled(ChromeControl::RatingChoice);
        let language = self.input.language;
        std::iter::once((
            crate::ratings::RatingAssignment::Clear,
            language.text(COPY_UNRATED).to_owned(),
            "0",
            self.input.rating_state == crate::ratings::RatingState::Unrated,
        ))
        .chain(crate::ratings::Rating::ALL.into_iter().map(|rating| {
            (
                crate::ratings::RatingAssignment::Set(rating),
                rating_value_label(language, rating),
                rating_value_shortcut(rating),
                self.input.rating_state == crate::ratings::RatingState::Rated(rating),
            )
        }))
        .map(|(assignment, label, shortcut, selected)| RatingChoiceView {
            assignment,
            accessibility_label: rating_choice_accessible_name(language, &label, shortcut),
            visible: label_with_aligned_shortcut(language, &label, shortcut),
            label,
            shortcut,
            enabled,
            selected: selected
                && self.input.dock.has_image
                && !self.input.is_opening
                && !self.input.load_failed
                && self.input.rating_capability
                    != crate::ratings::RatingWriteCapability::ReadOnlyFormat,
        })
        .collect()
    }

    #[must_use]
    pub fn rating_filter_choices(self) -> Vec<RatingFilterChoiceView> {
        let language = self.input.language;
        let all = language.text(COPY_FILTER_ALL).to_owned();
        let unrated = language.filter_unrated_label().to_owned();
        let unrated_name = filter_choice_accessible_name(language, &unrated);
        // "All images" already reads as a complete name, so it keeps the
        // unprefixed accessible name it has always had.
        std::iter::once((crate::ratings::RatingFilter::All, all.clone(), all))
            .chain(std::iter::once((
                crate::ratings::RatingFilter::Unrated,
                unrated,
                unrated_name,
            )))
            .chain(crate::ratings::Rating::ALL.into_iter().map(|rating| {
                let label = at_least_filter_label(language, &rating.get().to_string());
                (
                    crate::ratings::RatingFilter::AtLeast(rating),
                    label.clone(),
                    filter_choice_accessible_name(language, &label),
                )
            }))
            .map(
                |(filter, label, accessibility_label)| RatingFilterChoiceView {
                    filter,
                    label,
                    selected: self.input.rating_filter == filter,
                    accessibility_label,
                },
            )
            .collect()
    }

    const fn current_selection_ready(self) -> bool {
        self.stable_selection_ready() && !self.input.heal_busy
    }

    const fn browse_action_ready(self) -> bool {
        !self.input.crop_busy
            && !self.input.resize_busy
            && !self.input.save_busy
            && !self.input.heal_busy
            && !self.input.heal_painting
            && !self.input.curation_busy
            && !self.input.folder_scan_busy
            && !self.input.is_cropping
            && !self.input.dock.heal_active
            && !self.input.rating_write_busy
    }

    const fn crop_toggle_ready(self) -> bool {
        self.input.is_cropping
            || (self.current_selection_ready()
                && !self.input.crop_recovery_unsettled
                && !self.input.preview_recovery_unsettled
                && !self.input.heal_painting
                && !self.input.source_verification_busy
                && !self.input.folder_scan_busy)
    }

    const fn crop_apply_ready(self) -> bool {
        self.input.is_cropping
            && self.current_selection_ready()
            && !self.input.crop_recovery_unsettled
            && !self.input.preview_recovery_unsettled
            && !self.input.heal_painting
            && !self.input.source_verification_busy
            && !self.input.folder_scan_busy
    }

    const fn exclusive_current_action_ready(self) -> bool {
        self.current_selection_ready() && self.exclusive_work_clear()
    }

    const fn trash_submission_ready(self) -> bool {
        self.input.dock.has_image
            && !self.input.is_loading
            && !self.input.load_failed
            && !self.input.crop_busy
            && !self.input.resize_busy
            && !self.input.save_busy
            && !self.input.heal_busy
            && !self.input.heal_painting
            && (!self.input.curation_busy || self.input.trash_move_busy)
            && !self.input.source_verification_busy
            && !self.input.folder_scan_busy
            && !self.input.is_cropping
            && !self.input.dock.heal_active
            && !self.input.rating_write_busy
    }

    const fn transform_action_ready(self) -> bool {
        self.current_selection_ready()
            && !self.input.heal_painting
            && !self.input.source_verification_busy
            && !self.input.folder_scan_busy
            && !self.input.dock.heal_active
    }

    const fn exclusive_work_clear(self) -> bool {
        !self.input.is_loading
            && !self.input.crop_busy
            && !self.input.resize_busy
            && !self.input.save_busy
            && !self.input.print_busy
            && !self.input.heal_busy
            && !self.input.heal_painting
            && !self.input.curation_busy
            && !self.input.source_verification_busy
            && !self.input.folder_scan_busy
            && !self.input.is_cropping
            && !self.input.dock.heal_active
            && !self.input.rating_write_busy
    }

    const fn heal_toggle_ready(self) -> bool {
        if self.input.dock.heal_active {
            true
        } else {
            self.stable_selection_ready()
                && self.input.heal_supported
                && !self.input.heal_busy
                && !self.input.source_verification_busy
                && !self.input.folder_scan_busy
        }
    }

    const fn stable_selection_ready(self) -> bool {
        self.input.dock.has_image
            && !self.input.is_loading
            && !self.input.load_failed
            && !self.input.crop_busy
            && !self.input.resize_busy
            && !self.input.save_busy
            && !self.input.print_busy
            && !self.input.curation_busy
            && !self.input.rating_write_busy
    }

    const fn curation_action_ready(self) -> bool {
        !self.input.is_loading
            && !self.input.crop_busy
            && !self.input.resize_busy
            && !self.input.save_busy
            && !self.input.print_busy
            && !self.input.heal_busy
            && !self.input.is_cropping
            && !self.input.dock.heal_active
            && !self.input.folder_scan_busy
            && !self.input.curation_busy
            && !self.input.source_verification_busy
            && !self.input.rating_write_busy
    }

    const fn edit_history_action_ready(self) -> bool {
        !self.input.is_loading
            && !self.input.heal_busy
            && !self.input.heal_painting
            && !self.input.crop_busy
            && !self.input.resize_busy
            && !self.input.save_busy
            && !self.input.print_busy
            && !self.input.curation_busy
            && !self.input.source_verification_busy
            && !self.input.folder_scan_busy
            && !self.input.is_cropping
            && !self.input.rating_write_busy
    }
}

pub(crate) fn rating_status_label(
    language: Language,
    state: crate::ratings::RatingState,
) -> String {
    let source = match state {
        crate::ratings::RatingState::Loading => COPY_RATING_READING,
        crate::ratings::RatingState::Unrated => COPY_RATING_UNRATED,
        crate::ratings::RatingState::Rated(rating) => {
            return rated_status_label(language, &rating.get().to_string());
        }
        crate::ratings::RatingState::Rejected => COPY_RATING_REJECTED,
        crate::ratings::RatingState::Conflict => COPY_RATING_CONFLICT,
        crate::ratings::RatingState::Unsupported => COPY_RATING_UNSUPPORTED_STATUS,
        crate::ratings::RatingState::Unreadable => COPY_RATING_UNREADABLE_STATUS,
    };
    language.text(source).to_owned()
}

/// Fill the rated status once. A brace inside the rating stays literal.
fn rated_status_label(language: Language, rating: &str) -> String {
    const _: () = crate::locale::assert_cataloged(COPY_RATING_VALUE_STATUS);
    language
        .fill(COPY_RATING_VALUE_STATUS, &[("rating", rating)])
        .into_string()
}

/// Fill the "at least" filter label once. A brace inside the rating stays literal.
fn at_least_filter_label(language: Language, rating: &str) -> String {
    const _: () = crate::locale::assert_cataloged(COPY_FILTER_AT_LEAST);
    language
        .fill(COPY_FILTER_AT_LEAST, &[("rating", rating)])
        .into_string()
}

/// Fill a rating-filter choice name once. A brace inside the label stays literal.
fn filter_choice_accessible_name(language: Language, label: &str) -> String {
    const _: () = crate::locale::assert_cataloged(COPY_FILTER_CHOICE_NAME);
    language
        .fill(COPY_FILTER_CHOICE_NAME, &[("label", label)])
        .into_string()
}

fn rating_value_label(language: Language, rating: crate::ratings::Rating) -> String {
    rating_of_five(language, &rating.get().to_string())
}

/// Fill the rating value once. A brace inside the rating stays literal.
fn rating_of_five(language: Language, rating: &str) -> String {
    const _: () = crate::locale::assert_cataloged(COPY_RATING_VALUE);
    language
        .fill(COPY_RATING_VALUE, &[("rating", rating)])
        .into_string()
}

/// Fill a rating choice name once. A brace inside either half stays literal.
fn rating_choice_accessible_name(language: Language, label: &str, shortcut: &str) -> String {
    const _: () = crate::locale::assert_cataloged(COPY_RATING_CHOICE_NAME);
    language
        .fill(
            COPY_RATING_CHOICE_NAME,
            &[("label", label), ("shortcut", shortcut)],
        )
        .into_string()
}

const fn rating_value_shortcut(rating: crate::ratings::Rating) -> &'static str {
    match rating.get() {
        1 => "1",
        2 => "2",
        3 => "3",
        4 => "4",
        5 => "5",
        _ => "",
    }
}

/// Fill the rating-filter status once. A brace inside the rating stays literal.
fn at_least_filter_status(language: Language, rating: &str) -> String {
    const _: () = crate::locale::assert_cataloged(COPY_FILTER_AT_LEAST_STATUS);
    language
        .fill(COPY_FILTER_AT_LEAST_STATUS, &[("rating", rating)])
        .into_string()
}

pub(crate) fn rating_filter_label(
    language: Language,
    filter: crate::ratings::RatingFilter,
) -> String {
    match filter {
        crate::ratings::RatingFilter::All => language.text(COPY_FILTER_ALL_STATUS).to_owned(),
        crate::ratings::RatingFilter::Unrated => {
            language.text(COPY_FILTER_UNRATED_STATUS).to_owned()
        }
        crate::ratings::RatingFilter::AtLeast(rating) => {
            at_least_filter_status(language, &rating.get().to_string())
        }
    }
}

pub(crate) fn rated_progress_label(language: Language, rated: usize, total: usize) -> String {
    let total_text = total.to_string();
    match rated {
        0 => language
            .fill(COPY_RATED_PROGRESS_ZERO, &[("total", &total_text)])
            .into_string(),
        1 => language
            .fill(COPY_RATED_PROGRESS_ONE, &[("total", &total_text)])
            .into_string(),
        _ => language
            .fill(
                COPY_RATED_PROGRESS,
                &[("rated", &rated.to_string()), ("total", &total_text)],
            )
            .into_string(),
    }
}

pub(crate) fn appearance_menu_label(
    language: Language,
    preference: crate::theme::Preference,
) -> String {
    language
        .fill(
            tr!("Appearance: {name}"),
            &[("name", language.text(preference.name()))],
        )
        .into_string()
}

/// Translated chooser description. The English source copy lives in `theme`,
/// whose public API stays language-neutral.
fn appearance_description(
    language: Language,
    preference: crate::theme::Preference,
    current_system_mode: Option<crate::theme::Mode>,
) -> String {
    use crate::theme::{Mode, Preference};
    match (preference, current_system_mode) {
        (
            Preference::System,
            Some(
                mode
                @ (Mode::Light | Mode::Dark | Mode::HighContrastDark | Mode::HighContrastLight),
            ),
        ) => language
            .fill(
                tr!("Follows your operating system. Currently {mode}."),
                &[("mode", language.text(mode.name()))],
            )
            .into_string(),
        (Preference::System, Some(Mode::Console) | None) => language
            .text(tr!(
                "Follows your operating system's Light or Dark setting."
            ))
            .to_owned(),
        (Preference::Light, _) => language
            .text(tr!(
                "Bright neutral chrome, light window frame, soft-white canvas."
            ))
            .to_owned(),
        (Preference::Dark, _) => language
            .text(tr!(
                "Low-glare charcoal chrome, dark window frame, deep-ink canvas."
            ))
            .to_owned(),
        (Preference::Console, _) => language
            .text(tr!(
                "Green-screen look, near-black canvas, phosphor-green chrome, monospaced type."
            ))
            .to_owned(),
    }
}

pub(crate) fn appearance_choices(
    language: Language,
    current: crate::theme::Preference,
    resolved: crate::theme::Mode,
) -> Vec<AppearanceChoiceView> {
    let current_system_mode = (current == crate::theme::Preference::System).then_some(resolved);
    crate::theme::Preference::ALL
        .into_iter()
        .map(|preference| {
            let label = language.text(preference.name());
            let description = appearance_description(language, preference, current_system_mode);
            let accessibility_label = language
                .fill(
                    tr!("{label}: {value}"),
                    &[("label", label), ("value", &description)],
                )
                .into_string();
            AppearanceChoiceView {
                preference,
                label,
                description,
                selected: current == preference,
                accessibility_label,
            }
        })
        .collect()
}

pub(crate) fn background_choices(
    language: Language,
    current: crate::theme::ImageBackground,
) -> [BackgroundChoiceView; 5] {
    crate::theme::ImageBackground::ALL.map(|value| BackgroundChoiceView {
        label: language.text(background_label(value)),
        value,
        selected: current == value,
    })
}

fn background_label(value: crate::theme::ImageBackground) -> &'static str {
    match value {
        crate::theme::ImageBackground::ThemeDefault => COPY_THEME_DEFAULT,
        crate::theme::ImageBackground::Black => COPY_BLACK,
        crate::theme::ImageBackground::NeutralGray => COPY_NEUTRAL_GRAY,
        crate::theme::ImageBackground::White => COPY_WHITE,
        crate::theme::ImageBackground::Checkerboard => COPY_CHECKERBOARD,
    }
}

#[cfg(test)]
mod tests {
    use crate::locale::Language;
    use crate::locale::is_cataloged;

    /// Assertions state the English copy, so the projection is built with it.
    const EN: Language = Language::English;
    const TRANSLATED: [Language; 3] = [Language::Spanish, Language::French, Language::German];

    #[test]
    fn dock_panel_headings_follow_the_selected_language() {
        assert_eq!(super::tools_panel_heading(EN), "TOOLS");
        assert_eq!(super::spot_heal_panel_heading(EN), "SPOT HEAL");
        assert_eq!(super::folder_previews_heading(EN), "FOLDER PREVIEWS");
        assert_eq!(
            super::tools_panel_heading(Language::Spanish),
            "HERRAMIENTAS"
        );
        assert_eq!(
            super::spot_heal_panel_heading(Language::Spanish),
            "CORRECCIÓN PUNTUAL"
        );
        assert_eq!(
            super::folder_previews_heading(Language::Spanish),
            "VISTAS PREVIAS DE CARPETA"
        );
        assert_eq!(super::tools_panel_heading(Language::French), "OUTILS");
        assert_eq!(
            super::spot_heal_panel_heading(Language::French),
            "CORRECTION PONCTUELLE"
        );
        assert_eq!(
            super::folder_previews_heading(Language::French),
            "APERÇUS DU DOSSIER"
        );
        assert_eq!(super::tools_panel_heading(Language::German), "WERKZEUGE");
        assert_eq!(
            super::spot_heal_panel_heading(Language::German),
            "BEREICHSREPARATUR"
        );
        assert_eq!(
            super::folder_previews_heading(Language::German),
            "ORDNERVORSCHAUEN"
        );
        let pseudo = super::folder_previews_heading(Language::Pseudo);
        assert!(pseudo.contains("FOLDER PREVIEWS"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
    }

    /// Every string this projection can show has all four languages.
    #[test]
    fn every_chrome_string_is_cataloged() {
        let missing: Vec<_> = super::CHROME_COPY
            .iter()
            .copied()
            .filter(|source| !is_cataloged(source))
            .collect();
        assert!(missing.is_empty(), "uncataloged chrome copy: {missing:?}");
    }

    /// Chrome copy is translated, and every placeholder is filled.
    #[test]
    fn chrome_copy_is_translated_and_fully_substituted() {
        for language in TRANSLATED {
            for source in super::CHROME_COPY.iter().copied() {
                // A frame made only of placeholders and punctuation can be the
                // same in two languages, so it cannot prove a translation ran.
                // It is named here rather than skipped by a pattern, and it is
                // still required to be in the catalog above.
                if source == super::COPY_PANEL_SIDE
                    || source == super::COPY_UNDO_TRASH_WITH_HELP
                    || source == super::COPY_NAME_WITH_SHORTCUT
                    || source == super::COPY_NAME_BEFORE_SHORTCUT
                    || source == super::COPY_LABEL_WITH_ALIGNED_SHORTCUT
                {
                    continue;
                }
                assert_ne!(
                    language.text(source),
                    source,
                    "{language:?} fell back to English: {source}"
                );
            }
            let mut input = ready_input();
            input.language = language;
            let model = ChromeViewModel::new(input);
            let mut shown = vec![
                model.rating_menu_label(),
                model.rating_filter_menu_label(),
                model.rating_unavailable_text().to_owned(),
                model.undo_trash().accessibility_label,
            ];
            shown.extend(
                model
                    .rating_choices()
                    .into_iter()
                    .flat_map(|choice| [choice.label, choice.accessibility_label]),
            );
            shown.extend(
                model
                    .rating_filter_choices()
                    .into_iter()
                    .flat_map(|choice| [choice.label, choice.accessibility_label]),
            );
            shown.extend(
                dock_side_choices(language, PositionedPanel::Tools, DockSide::Left)
                    .into_iter()
                    .map(|choice| choice.accessibility_label),
            );
            for message in shown {
                assert!(
                    !message.contains('{') && !message.contains('}'),
                    "unsubstituted placeholder in {language:?}: {message}"
                );
            }
        }
    }

    #[test]
    fn name_with_shortcut_follows_the_selected_language() {
        let braced = "keep {brace}";
        assert_eq!(super::name_with_shortcut(EN, "Crop", "C"), "Crop (C)");
        let preserved = super::name_with_shortcut(EN, braced, "C");
        assert!(preserved.contains(braced));
        assert!(!preserved.contains("{name}"));
        assert!(!preserved.contains("{shortcut}"));
        for language in TRANSLATED {
            let name = language.text(super::COPY_CROP);
            let composed = super::name_with_shortcut(language, name, "C");
            assert_ne!(composed, super::name_with_shortcut(EN, "Crop", "C"));
            assert!(composed.contains(name));
            assert!(composed.contains('C'));
            assert!(!composed.contains("{name}"));
            assert!(!composed.contains("{shortcut}"));
        }
        let pseudo = super::name_with_shortcut(Language::Pseudo, braced, "C");
        assert!(pseudo.contains(braced));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
    }

    #[test]
    fn name_before_shortcut_follows_the_selected_language() {
        let braced = "keep {brace}";
        assert_eq!(
            super::name_before_shortcut(EN, "Exit", "Ctrl+Q"),
            "Exit Ctrl+Q"
        );
        assert_eq!(
            super::name_before_shortcut(EN, "Quit viewr", "Cmd+Q"),
            "Quit viewr Cmd+Q"
        );
        let preserved = super::name_before_shortcut(EN, braced, "Ctrl+Q");
        assert!(preserved.contains(braced));
        assert!(!preserved.contains("{name}"));
        assert!(!preserved.contains("{shortcut}"));
        for language in TRANSLATED {
            let exit_name = language.text(crate::locale::tr!("Exit"));
            let exit = super::name_before_shortcut(language, exit_name, "Ctrl+Q");
            assert_ne!(exit, "Exit Ctrl+Q");
            assert!(exit.starts_with(exit_name));
            assert!(exit.contains("Ctrl+Q"));
            assert!(!exit.contains("{name}"));
            assert!(!exit.contains("{shortcut}"));
            let quit_name = language.text(crate::locale::tr!("Quit viewr"));
            let quit = super::name_before_shortcut(language, quit_name, "Cmd+Q");
            assert_ne!(quit, "Quit viewr Cmd+Q");
            assert!(quit.starts_with(quit_name));
            assert!(quit.contains("Cmd+Q"));
        }
        let pseudo = super::name_before_shortcut(Language::Pseudo, braced, "Ctrl+Q");
        assert!(pseudo.contains(braced));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
    }

    #[test]
    fn label_with_aligned_shortcut_follows_the_selected_language() {
        let mut input = ready_input();
        let english = ChromeViewModel::new(input).rating_choices();
        let expected = [
            ("Unrated    0", "Rating Unrated, shortcut 0"),
            ("1 of 5    1", "Rating 1 of 5, shortcut 1"),
            ("2 of 5    2", "Rating 2 of 5, shortcut 2"),
            ("3 of 5    3", "Rating 3 of 5, shortcut 3"),
            ("4 of 5    4", "Rating 4 of 5, shortcut 4"),
            ("5 of 5    5", "Rating 5 of 5, shortcut 5"),
        ];
        assert_eq!(english.len(), expected.len());
        for (choice, (visible, accessible)) in english.iter().zip(expected) {
            assert_eq!(choice.visible, visible);
            assert_eq!(choice.accessibility_label, accessible);
        }
        let braced = super::label_with_aligned_shortcut(EN, "keep {brace}", "0");
        assert!(braced.contains("keep {brace}"));
        assert!(!braced.contains("{label}"));
        assert!(!braced.contains("{shortcut}"));
        for language in TRANSLATED {
            assert!(
                language
                    .text(super::COPY_LABEL_WITH_ALIGNED_SHORTCUT)
                    .contains("    ")
            );
            input.language = language;
            let translated = ChromeViewModel::new(input).rating_choices();
            for (choice, english_choice) in translated.iter().zip(english.iter()) {
                assert_ne!(choice.visible, english_choice.visible);
                assert_ne!(
                    choice.accessibility_label,
                    english_choice.accessibility_label
                );
                assert_eq!(choice.shortcut, english_choice.shortcut);
                assert!(choice.visible.contains(&choice.label));
                assert!(choice.visible.contains(&format!("    {}", choice.shortcut)));
                assert!(!choice.visible.contains("{label}"));
                assert!(!choice.visible.contains("{shortcut}"));
            }
        }
        let pseudo = super::label_with_aligned_shortcut(Language::Pseudo, "keep {brace}", "0");
        assert!(pseudo.contains("keep {brace}"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
    }

    #[test]
    fn rating_choice_accessible_name_fills_each_half_once() {
        let mut input = ready_input();
        let english = ChromeViewModel::new(input).rating_choices();
        assert_eq!(english[0].accessibility_label, "Rating Unrated, shortcut 0");
        assert_eq!(english[5].accessibility_label, "Rating 5 of 5, shortcut 5");
        input.language = Language::Spanish;
        assert_eq!(
            ChromeViewModel::new(input).rating_choices()[5].accessibility_label,
            "Valoración 5 de 5, atajo 5"
        );
        input.language = Language::French;
        assert_eq!(
            ChromeViewModel::new(input).rating_choices()[5].accessibility_label,
            "Note 5 sur 5, raccourci 5"
        );
        input.language = Language::German;
        assert_eq!(
            ChromeViewModel::new(input).rating_choices()[5].accessibility_label,
            "Bewertung 5 von 5, Tastenkürzel 5"
        );
        assert_eq!(
            super::rating_choice_accessible_name(EN, "keep {shortcut}", "5"),
            "Rating keep {shortcut}, shortcut 5"
        );
        assert_eq!(
            super::rating_choice_accessible_name(EN, "5 of 5", "keep {label}"),
            "Rating 5 of 5, shortcut keep {label}"
        );
        let pseudo = super::rating_choice_accessible_name(Language::Pseudo, "5 of 5", "5");
        assert!(pseudo.contains("5 of 5"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{label}"));
        assert!(!pseudo.contains("{shortcut}"));
    }

    use super::{
        ChromeControl, ChromeInput, ChromeLayout, ChromeViewModel, DisclosureDirection, DockInput,
        DockSide, DockState, DockViewModel, FILMSTRIP_PANEL_HEIGHT, FILMSTRIP_RAIL_HEIGHT,
        HEAL_PANEL_WIDTH, IMAGE_INFO_PANEL_WIDTH, PanelKind, PositionedPanel, TOOLS_PANEL_WIDTH,
        TOOLS_RAIL_WIDTH, TOP_BAR_HEIGHT, appearance_choices, background_choices,
        dock_side_choices, viewport_insets,
    };

    fn ready_input() -> ChromeInput {
        ChromeInput {
            language: EN,
            dock: DockInput {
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
            },
            is_loading: false,
            is_opening: false,
            load_failed: false,
            save_busy: false,
            print_busy: false,
            resize_busy: false,
            copy_busy: false,
            crop_busy: false,
            heal_busy: false,
            heal_painting: false,
            curation_busy: false,
            trash_move_busy: false,
            source_verification_busy: false,
            folder_scan_busy: false,
            is_cropping: false,
            heal_supported: true,
            has_alternate_heal_source: true,
            has_undo_edit: true,
            has_redo_edit: true,
            has_unsaved_pixel_edits: false,
            has_undo_trash: true,
            restore_recovery_unsettled: false,
            removal_recovery_unsettled: false,
            save_recovery_unsettled: false,
            crop_recovery_unsettled: false,
            preview_recovery_unsettled: false,
            preview_retry_blocked: false,
            rating_state: crate::ratings::RatingState::Unrated,
            rating_capability: crate::ratings::RatingWriteCapability::WritableJpeg,
            rating_filter: crate::ratings::RatingFilter::All,
            rating_write_busy: false,
            rating_discovery_busy: false,
            rating_recovery_unsettled: false,
            rating_folder_count: 2,
            rating_rated_count: 0,
        }
    }

    #[test]
    fn ready_state_defines_every_control_without_windowing() {
        let model = ChromeViewModel::new(ready_input());
        assert_eq!(ChromeControl::ALL.len(), 24);
        for &control in ChromeControl::ALL {
            let expected = control != ChromeControl::ApplyCrop;
            assert_eq!(model.is_enabled(control), expected, "{control:?}");
        }
    }

    #[test]
    fn copy_image_follows_the_visible_frame() {
        assert!(ChromeViewModel::new(ready_input()).is_enabled(ChromeControl::CopyImage));

        let mut missing = ready_input();
        missing.dock.has_image = false;
        assert!(!ChromeViewModel::new(missing).is_enabled(ChromeControl::CopyImage));

        let mut healing = ready_input();
        healing.heal_busy = true;
        assert!(!ChromeViewModel::new(healing).is_enabled(ChromeControl::CopyImage));

        let mut painting = ready_input();
        painting.heal_painting = true;
        assert!(!ChromeViewModel::new(painting).is_enabled(ChromeControl::CopyImage));

        let mut cropping = ready_input();
        cropping.crop_busy = true;
        assert!(!ChromeViewModel::new(cropping).is_enabled(ChromeControl::CopyImage));

        let mut unsettled = ready_input();
        unsettled.crop_recovery_unsettled = true;
        assert!(!ChromeViewModel::new(unsettled).is_enabled(ChromeControl::CopyImage));

        let mut loading = ready_input();
        loading.is_loading = true;
        assert!(ChromeViewModel::new(loading).is_enabled(ChromeControl::CopyImage));
    }

    #[test]
    fn every_current_selection_blocker_disables_the_same_commands() {
        for blocker in 0..7 {
            let mut input = ready_input();
            match blocker {
                0 => input.dock.has_image = false,
                1 => input.is_loading = true,
                2 => input.load_failed = true,
                3 => input.crop_busy = true,
                4 => input.save_busy = true,
                5 => input.heal_busy = true,
                6 => input.rating_write_busy = true,
                _ => unreachable!(),
            }
            let model = ChromeViewModel::new(input);
            for control in [
                ChromeControl::Reload,
                ChromeControl::OpenWith,
                ChromeControl::SaveAs,
                ChromeControl::Print,
                ChromeControl::Resize,
                ChromeControl::MoveToTrash,
                ChromeControl::PermanentDelete,
                ChromeControl::Crop,
                ChromeControl::HealToggle,
                ChromeControl::EditTransform,
                ChromeControl::RatingChoice,
            ] {
                assert!(!model.is_enabled(control), "blocker {blocker}: {control:?}");
            }
            assert_eq!(
                model.is_enabled(ChromeControl::ViewImage),
                blocker != 0,
                "view controls must follow presented pixels for blocker {blocker}"
            );
        }
    }

    #[test]
    fn edit_history_stays_available_in_idle_heal_mode_only() {
        let mut input = ready_input();
        input.dock.heal_active = true;
        let model = ChromeViewModel::new(input);
        assert!(model.is_enabled(ChromeControl::UndoEdit));
        assert!(model.is_enabled(ChromeControl::RedoEdit));
        assert!(!model.is_enabled(ChromeControl::Print));

        for blocker in 0..6 {
            let mut input = ready_input();
            input.dock.heal_active = true;
            match blocker {
                0 => input.heal_busy = true,
                1 => input.heal_painting = true,
                2 => input.folder_scan_busy = true,
                3 => input.is_cropping = true,
                4 => input.rating_write_busy = true,
                5 => input.source_verification_busy = true,
                _ => unreachable!(),
            }
            let model = ChromeViewModel::new(input);
            assert!(
                !model.is_enabled(ChromeControl::UndoEdit),
                "blocker {blocker}"
            );
            assert!(
                !model.is_enabled(ChromeControl::RedoEdit),
                "blocker {blocker}"
            );
        }
    }

    #[test]
    fn exclusive_controls_match_every_background_and_edit_owner() {
        for blocker in 0..4 {
            let mut input = ready_input();
            match blocker {
                0 => input.source_verification_busy = true,
                1 => input.folder_scan_busy = true,
                2 => input.is_cropping = true,
                3 => input.dock.heal_active = true,
                _ => unreachable!(),
            }
            let model = ChromeViewModel::new(input);
            for control in [
                ChromeControl::OpenWith,
                ChromeControl::MoveToTrash,
                ChromeControl::PermanentDelete,
                ChromeControl::RatingChoice,
                ChromeControl::RatingFilterMenu,
            ] {
                assert!(!model.is_enabled(control), "blocker {blocker}: {control:?}");
            }
            assert_eq!(
                model.is_enabled(ChromeControl::EditTransform),
                blocker == 2,
                "blocker {blocker}: EditTransform"
            );
            assert!(model.is_enabled(ChromeControl::Reload));
            assert_eq!(
                model.is_enabled(ChromeControl::SaveAs),
                blocker != 2,
                "blocker {blocker}: SaveAs"
            );
            assert!(model.is_enabled(ChromeControl::ViewImage));
        }
    }

    #[test]
    fn reload_and_save_controls_do_not_offer_rejected_edit_states() {
        let mut input = ready_input();
        input.heal_painting = true;
        let model = ChromeViewModel::new(input);
        assert!(!model.is_enabled(ChromeControl::Reload));
        assert!(!model.is_enabled(ChromeControl::SaveAs));

        input = ready_input();
        input.rating_discovery_busy = true;
        let model = ChromeViewModel::new(input);
        assert!(!model.is_enabled(ChromeControl::Reload));
        assert!(model.is_enabled(ChromeControl::SaveAs));

        input = ready_input();
        input.is_cropping = true;
        let model = ChromeViewModel::new(input);
        assert!(model.is_enabled(ChromeControl::Reload));
        assert!(!model.is_enabled(ChromeControl::SaveAs));
    }

    #[test]
    fn filmstrip_navigation_matches_the_browse_preflight() {
        for blocker in 0..9 {
            let mut input = ready_input();
            match blocker {
                0 => input.crop_busy = true,
                1 => input.save_busy = true,
                2 => input.heal_busy = true,
                3 => input.heal_painting = true,
                4 => input.curation_busy = true,
                5 => input.folder_scan_busy = true,
                6 => input.is_cropping = true,
                7 => input.dock.heal_active = true,
                8 => input.rating_write_busy = true,
                _ => unreachable!(),
            }
            assert!(
                !ChromeViewModel::new(input).is_enabled(ChromeControl::NavigateFilmstrip),
                "blocker {blocker}"
            );
        }

        let mut input = ready_input();
        input.is_loading = true;
        assert!(ChromeViewModel::new(input).is_enabled(ChromeControl::NavigateFilmstrip));
        input.is_loading = false;
        input.source_verification_busy = true;
        assert!(ChromeViewModel::new(input).is_enabled(ChromeControl::NavigateFilmstrip));
    }

    #[test]
    fn tool_switches_wait_for_background_owners_but_active_tools_can_exit() {
        for blocker in 0..3 {
            let mut input = ready_input();
            match blocker {
                0 => input.source_verification_busy = true,
                1 => input.folder_scan_busy = true,
                2 => input.heal_painting = true,
                _ => unreachable!(),
            }
            let model = ChromeViewModel::new(input);
            assert!(!model.is_enabled(ChromeControl::Crop), "blocker {blocker}");
            if blocker != 2 {
                assert!(
                    !model.is_enabled(ChromeControl::HealToggle),
                    "blocker {blocker}"
                );
            }
        }

        let mut input = ready_input();
        input.is_cropping = true;
        input.source_verification_busy = true;
        assert!(ChromeViewModel::new(input).is_enabled(ChromeControl::Crop));

        input = ready_input();
        input.dock.heal_active = true;
        input.source_verification_busy = true;
        assert!(ChromeViewModel::new(input).is_enabled(ChromeControl::HealToggle));
        input.curation_busy = true;
        assert!(ChromeViewModel::new(input).is_enabled(ChromeControl::HealToggle));
    }

    #[test]
    fn rating_write_stays_available_while_folder_discovery_runs() {
        let mut input = ready_input();
        input.rating_discovery_busy = true;
        let model = ChromeViewModel::new(input);
        assert!(
            model.is_enabled(ChromeControl::RatingChoice),
            "culling must not wait for folder rating discovery"
        );
        assert!(model.is_enabled(ChromeControl::RatingMenu));
        assert!(model.is_enabled(ChromeControl::RatingFilterMenu));
    }

    #[test]
    fn recovery_blocks_only_actions_that_need_the_unsettled_owner() {
        let mut input = ready_input();
        input.save_recovery_unsettled = true;
        let model = ChromeViewModel::new(input);
        assert!(!model.is_enabled(ChromeControl::SaveAs));
        assert!(model.is_enabled(ChromeControl::Crop));

        input = ready_input();
        input.crop_recovery_unsettled = true;
        let model = ChromeViewModel::new(input);
        assert!(!model.is_enabled(ChromeControl::Crop));
        assert!(model.is_enabled(ChromeControl::SaveAs));
        input.is_cropping = true;
        let model = ChromeViewModel::new(input);
        assert!(model.is_enabled(ChromeControl::Crop));
        assert!(!model.is_enabled(ChromeControl::ApplyCrop));

        input = ready_input();
        input.preview_recovery_unsettled = true;
        let model = ChromeViewModel::new(input);
        assert!(!model.is_enabled(ChromeControl::Crop));
        assert!(model.is_enabled(ChromeControl::SaveAs));

        input = ready_input();
        input.restore_recovery_unsettled = true;
        let model = ChromeViewModel::new(input);
        assert!(!model.is_enabled(ChromeControl::MoveToTrash));
        assert!(model.is_enabled(ChromeControl::PermanentDelete));

        input = ready_input();
        input.preview_retry_blocked = true;
        let model = ChromeViewModel::new(input);
        assert!(!model.is_enabled(ChromeControl::RetryLoad));
        assert!(model.is_enabled(ChromeControl::Reload));
    }

    #[test]
    fn curation_and_history_controls_follow_their_exact_conflicts() {
        for blocker in 0..10 {
            let mut input = ready_input();
            match blocker {
                0 => input.is_loading = true,
                1 => input.crop_busy = true,
                2 => input.save_busy = true,
                3 => input.heal_busy = true,
                4 => input.heal_painting = true,
                5 => input.is_cropping = true,
                6 => input.dock.heal_active = true,
                7 => input.folder_scan_busy = true,
                8 => input.source_verification_busy = true,
                9 => input.rating_write_busy = true,
                _ => unreachable!(),
            }
            let model = ChromeViewModel::new(input);
            assert!(
                !model.is_enabled(ChromeControl::UndoTrash),
                "blocker {blocker}"
            );
        }

        let mut input = ready_input();
        input.curation_busy = true;
        let model = ChromeViewModel::new(input);
        assert!(!model.is_enabled(ChromeControl::OpenSource));
        assert!(!model.is_enabled(ChromeControl::NavigateFilmstrip));
        assert!(!model.is_enabled(ChromeControl::HealToggle));
        assert!(!model.is_enabled(ChromeControl::HealAdjust));
        assert!(!model.is_enabled(ChromeControl::HealRefreshSource));
        assert!(!model.is_enabled(ChromeControl::UndoEdit));
        assert!(!model.is_enabled(ChromeControl::UndoTrash));

        input.trash_move_busy = true;
        let model = ChromeViewModel::new(input);
        assert!(model.is_enabled(ChromeControl::MoveToTrash));
        assert!(!model.is_enabled(ChromeControl::PermanentDelete));

        input = ready_input();
        input.has_undo_edit = false;
        input.has_redo_edit = false;
        input.has_undo_trash = false;
        let model = ChromeViewModel::new(input);
        assert!(!model.is_enabled(ChromeControl::UndoEdit));
        assert!(!model.is_enabled(ChromeControl::RedoEdit));
        assert!(!model.is_enabled(ChromeControl::UndoTrash));
    }

    #[test]
    fn tool_labels_selection_and_surface_enablement_are_exact() {
        let model = ChromeViewModel::new(ready_input());
        assert_eq!(
            model.crop_control(),
            super::ToolControlView {
                label: "Crop",
                shortcut: "C",
                enabled: true,
                selected: false,
            }
        );
        assert_eq!(model.heal_control().label, "Spot Heal");

        let mut input = ready_input();
        input.is_cropping = true;
        let model = ChromeViewModel::new(input);
        let crop = model.crop_control();
        assert_eq!(
            (crop.label, crop.shortcut, crop.selected),
            ("Cancel Crop", "Esc", true)
        );

        input = ready_input();
        input.dock.heal_active = true;
        input.heal_supported = false;
        input.is_loading = true;
        input.load_failed = true;
        input.heal_busy = true;
        input.rating_write_busy = true;
        input.save_busy = true;
        let model = ChromeViewModel::new(input);
        let menu_heal = model.heal_control();
        assert_eq!(
            (
                menu_heal.label,
                menu_heal.shortcut,
                menu_heal.enabled,
                menu_heal.selected
            ),
            ("Finish Spot Heal", "Esc", true, true)
        );
        input = ready_input();
        input.heal_supported = false;
        input.heal_busy = true;
        let model = ChromeViewModel::new(input);
        let heal = model.heal_control();
        assert_eq!(heal.label, "Finishing Spot Heal...");
        assert!(!heal.enabled);
    }

    #[test]
    fn heal_secondary_controls_follow_worker_and_source_ownership() {
        let model = ChromeViewModel::new(ready_input());
        assert!(model.is_enabled(ChromeControl::HealAdjust));
        assert!(model.is_enabled(ChromeControl::HealRefreshSource));

        let mut input = ready_input();
        input.has_alternate_heal_source = false;
        let model = ChromeViewModel::new(input);
        assert!(model.is_enabled(ChromeControl::HealAdjust));
        assert!(!model.is_enabled(ChromeControl::HealRefreshSource));

        input.heal_busy = true;
        let model = ChromeViewModel::new(input);
        assert!(!model.is_enabled(ChromeControl::HealAdjust));
        assert!(!model.is_enabled(ChromeControl::HealRefreshSource));

        input = ready_input();
        input.heal_painting = true;
        let model = ChromeViewModel::new(input);
        assert!(!model.is_enabled(ChromeControl::HealAdjust));
        assert!(!model.is_enabled(ChromeControl::HealRefreshSource));

        for blocker in 0..3 {
            input = ready_input();
            match blocker {
                0 => input.folder_scan_busy = true,
                1 => input.source_verification_busy = true,
                2 => input.is_cropping = true,
                _ => unreachable!(),
            }
            assert!(
                !ChromeViewModel::new(input).is_enabled(ChromeControl::HealRefreshSource),
                "blocker {blocker}"
            );
        }
    }

    #[test]
    fn undo_trash_copy_and_accessibility_state_are_derived_together() {
        let available = ChromeViewModel::new(ready_input()).undo_trash();
        assert!(available.enabled);
        assert_eq!(available.label, "Undo Trash");
        assert_eq!(available.shortcut, "U");
        assert!(available.accessibility_label.contains("another folder"));

        let mut input = ready_input();
        input.has_undo_trash = false;
        let unavailable = ChromeViewModel::new(input).undo_trash();
        assert!(!unavailable.enabled);
        assert_eq!(unavailable.accessibility_label, "Undo Trash");

        input.restore_recovery_unsettled = true;
        let unsettled = ChromeViewModel::new(input).undo_trash();
        assert!(!unsettled.enabled);
        assert!(unsettled.help.contains("not settled"));
        assert!(unsettled.accessibility_label.contains("not settled"));
    }

    #[test]
    fn undo_trash_accessible_name_fills_each_half_once() {
        let mut input = ready_input();
        assert_eq!(
            ChromeViewModel::new(input).undo_trash().accessibility_label,
            "Undo Trash. Restores the latest safely recoverable Trash action. It may belong to another folder."
        );
        input.language = Language::Spanish;
        assert_eq!(
            ChromeViewModel::new(input).undo_trash().accessibility_label,
            "Deshacer envío a la papelera. Restaura la acción de papelera más reciente que se puede recuperar de forma segura. Puede pertenecer a otra carpeta."
        );
        input.language = Language::French;
        assert_eq!(
            ChromeViewModel::new(input).undo_trash().accessibility_label,
            "Annuler la mise à la corbeille. Restaure la dernière action de corbeille récupérable en toute sécurité. Elle peut appartenir à un autre dossier."
        );
        input.language = Language::German;
        assert_eq!(
            ChromeViewModel::new(input).undo_trash().accessibility_label,
            "Verschieben in den Papierkorb rückgängig machen. Stellt die letzte sicher wiederherstellbare Papierkorb-Aktion wieder her. Sie kann zu einem anderen Ordner gehören."
        );
        assert_eq!(
            super::undo_trash_accessible_name(EN, "keep {help}", "before browsing"),
            "keep {help}. before browsing"
        );
        assert_eq!(
            super::undo_trash_accessible_name(EN, "Undo Trash", "keep {label}"),
            "Undo Trash. keep {label}"
        );
        let pseudo = super::undo_trash_accessible_name(
            Language::Pseudo,
            "Undo Trash",
            "It may belong to another folder.",
        );
        assert!(pseudo.contains("Undo Trash"));
        assert!(pseudo.contains("It may belong to another folder."));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{label}"));
        assert!(!pseudo.contains("{help}"));
    }

    #[test]
    fn rating_choices_cover_every_value_and_one_selected_state() {
        for selected in 0..=5 {
            let mut input = ready_input();
            input.rating_state = if selected == 0 {
                crate::ratings::RatingState::Unrated
            } else {
                crate::ratings::RatingState::Rated(
                    crate::ratings::Rating::new(selected).expect("valid rating"),
                )
            };
            let choices = ChromeViewModel::new(input).rating_choices();
            assert_eq!(choices.len(), 6);
            assert_eq!(choices.iter().filter(|choice| choice.selected).count(), 1);
            for (index, choice) in choices.iter().enumerate() {
                assert_eq!(choice.shortcut, index.to_string());
                assert!(choice.enabled);
                assert!(choice.accessibility_label.contains("shortcut"));
            }
        }
    }

    #[test]
    fn rating_labels_and_unavailable_reasons_cover_every_state() {
        let states = [
            (crate::ratings::RatingState::Loading, "Rating: Reading..."),
            (crate::ratings::RatingState::Unrated, "Rating: Unrated"),
            (crate::ratings::RatingState::Rejected, "Rating: Rejected"),
            (crate::ratings::RatingState::Conflict, "Rating: Conflict"),
            (
                crate::ratings::RatingState::Unsupported,
                "Rating: Unsupported",
            ),
            (
                crate::ratings::RatingState::Unreadable,
                "Rating: Unreadable",
            ),
        ];
        for (state, expected) in states {
            let mut input = ready_input();
            input.rating_state = state;
            assert_eq!(ChromeViewModel::new(input).rating_menu_label(), expected);
        }

        let capabilities = [
            (
                crate::ratings::RatingWriteCapability::ReadOnlyFormat,
                "read-only",
            ),
            (
                crate::ratings::RatingWriteCapability::UnsafeSource,
                "identity",
            ),
            (
                crate::ratings::RatingWriteCapability::ObservationFailed,
                "Close and reopen",
            ),
            (
                crate::ratings::RatingWriteCapability::UnsupportedMetadata,
                "unsupported",
            ),
        ];
        for (capability, expected) in capabilities {
            let mut input = ready_input();
            input.rating_capability = capability;
            let model = ChromeViewModel::new(input);
            assert!(!model.is_enabled(ChromeControl::RatingChoice));
            assert!(model.rating_unavailable_text().contains(expected));
        }
    }

    #[test]
    fn rating_strip_retains_jpeg_ratings_failures_and_conflicts() {
        let mut input = ready_input();
        for state in [
            crate::ratings::RatingState::Unrated,
            crate::ratings::RatingState::Rated(crate::ratings::Rating::new(4).unwrap()),
            crate::ratings::RatingState::Unreadable,
            crate::ratings::RatingState::Conflict,
        ] {
            input.rating_state = state;
            let model = ChromeViewModel::new(input);
            assert_eq!(model.rating_strip_label(), Some(model.rating_menu_label()));
        }
        input.dock.has_image = false;
        assert!(ChromeViewModel::new(input).rating_strip_label().is_none());
    }

    #[test]
    fn read_only_format_names_the_jpeg_rating_scope_instead_of_unrated() {
        let mut input = ready_input();
        input.rating_state = crate::ratings::RatingState::Unrated;
        input.rating_capability = crate::ratings::RatingWriteCapability::ReadOnlyFormat;
        assert!(
            ChromeViewModel::new(input)
                .rating_choices()
                .iter()
                .all(|choice| !choice.selected)
        );
        assert_eq!(
            ChromeViewModel::new(input).rating_menu_label(),
            "Rating: JPEG only"
        );
        assert!(ChromeViewModel::new(input).rating_strip_label().is_none());
        input.language = Language::German;
        assert_eq!(
            ChromeViewModel::new(input).rating_menu_label(),
            "Bewertung: nur JPEG"
        );
        assert!(ChromeViewModel::new(input).rating_strip_label().is_none());

        input.language = Language::English;
        input.rating_capability = crate::ratings::RatingWriteCapability::WritableJpeg;
        assert_eq!(
            ChromeViewModel::new(input).rating_menu_label(),
            "Rating: Unrated"
        );

        input.rating_capability = crate::ratings::RatingWriteCapability::ReadOnlyFormat;
        input.dock.has_image = false;
        assert_eq!(
            ChromeViewModel::new(input).rating_menu_label(),
            "Rating: Open an image"
        );
    }

    #[test]
    fn rating_menu_prioritizes_loading_and_load_failure_when_previous_image_stays_visible() {
        let mut input = ready_input();
        input.dock.has_image = true;
        input.rating_state = crate::ratings::RatingState::Rated(
            crate::ratings::Rating::new(5).expect("valid rating"),
        );
        input.rating_capability = crate::ratings::RatingWriteCapability::UnsafeSource;
        input.load_failed = true;
        let failed = ChromeViewModel::new(input);
        assert!(failed.rating_strip_label().is_none());
        assert!(
            failed
                .rating_choices()
                .iter()
                .all(|choice| !choice.selected)
        );
        assert_eq!(failed.rating_menu_label(), "Rating: Image unavailable");
        assert_eq!(
            failed.rating_unavailable_text(),
            super::COPY_RATING_RELOAD_FIRST
        );

        input.load_failed = false;
        input.is_opening = true;
        let opening = ChromeViewModel::new(input);
        assert!(opening.rating_strip_label().is_none());
        assert!(
            opening
                .rating_choices()
                .iter()
                .all(|choice| !choice.selected)
        );
        assert_eq!(opening.rating_menu_label(), "Rating: Loading image");
        assert_eq!(
            opening.rating_unavailable_text(),
            super::COPY_RATING_WAIT_FOR_LOAD
        );
    }

    #[test]
    fn rating_filter_model_has_all_thresholds_and_one_selection() {
        let mut input = ready_input();
        input.rating_filter = crate::ratings::RatingFilter::AtLeast(
            crate::ratings::Rating::new(3).expect("valid rating"),
        );
        let model = ChromeViewModel::new(input);
        assert_eq!(
            model.rating_filter_menu_label(),
            "Rating Filter: At least 3"
        );
        let choices = model.rating_filter_choices();
        assert_eq!(choices.len(), 7);
        assert_eq!(choices.iter().filter(|choice| choice.selected).count(), 1);
        assert!(model.is_enabled(ChromeControl::RatingFilterMenu));
        assert_eq!(choices[1].label, "Unrated");
        assert_eq!(choices[1].accessibility_label, "Rating filter: Unrated");
        assert_eq!(choices[4].accessibility_label, "Rating filter: At least 3");
        assert_eq!(super::rated_progress_label(EN, 4, 12), "4 of 12 rated");

        input.rating_folder_count = 0;
        let model = ChromeViewModel::new(input);
        assert!(!model.is_enabled(ChromeControl::RatingFilterMenu));
        assert_eq!(
            model.rating_filter_menu_label(),
            "Rating Filter: Open a folder"
        );
        input.folder_scan_busy = true;
        assert_eq!(
            ChromeViewModel::new(input).rating_filter_menu_label(),
            "Rating Filter: Reading folder..."
        );
    }

    #[test]
    fn rating_filter_choice_fills_each_half_once() {
        let mut input = ready_input();
        let english = ChromeViewModel::new(input).rating_filter_choices();
        assert_eq!(english[1].accessibility_label, "Rating filter: Unrated");
        assert_eq!(english[4].label, "At least 3");
        assert_eq!(english[4].accessibility_label, "Rating filter: At least 3");
        input.language = Language::Spanish;
        let spanish = ChromeViewModel::new(input).rating_filter_choices();
        assert_eq!(
            spanish[4].accessibility_label,
            "Filtro de valoración: Al menos 3"
        );
        input.language = Language::French;
        let french = ChromeViewModel::new(input).rating_filter_choices();
        assert_eq!(french[1].label, "Non notées");
        assert_eq!(
            french[1].accessibility_label,
            "Filtre de notes : Non notées"
        );
        assert_eq!(
            french[4].accessibility_label,
            "Filtre de notes : Au moins 3"
        );
        input.language = Language::German;
        let german = ChromeViewModel::new(input).rating_filter_choices();
        assert_eq!(
            german[4].accessibility_label,
            "Bewertungsfilter: Mindestens 3"
        );
        assert_eq!(
            super::at_least_filter_label(EN, "keep {label}"),
            "At least keep {label}"
        );
        assert_eq!(
            super::filter_choice_accessible_name(EN, "At least keep {label}"),
            "Rating filter: At least keep {label}"
        );
        let pseudo = super::filter_choice_accessible_name(Language::Pseudo, "At least 3");
        assert!(pseudo.contains("At least 3"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{label}"));
        assert!(!pseudo.contains("{rating}"));
    }

    #[test]
    fn at_least_filter_status_follows_the_selected_language() {
        let filter = crate::ratings::RatingFilter::AtLeast(
            crate::ratings::Rating::new(3).expect("valid rating"),
        );
        assert_eq!(
            super::rating_filter_label(EN, filter),
            "Rating Filter: At least 3"
        );
        assert_eq!(
            super::rating_filter_label(Language::Spanish, filter),
            "Filtro de valoración: al menos 3"
        );
        assert_eq!(
            super::rating_filter_label(Language::French, filter),
            "Filtre de notes : au moins 3"
        );
        assert_eq!(
            super::rating_filter_label(Language::German, filter),
            "Bewertungsfilter: mindestens 3"
        );
        assert_eq!(
            super::at_least_filter_status(EN, "keep {rating}"),
            "Rating Filter: At least keep {rating}"
        );
        let pseudo = super::at_least_filter_status(Language::Pseudo, "3");
        assert!(pseudo.contains('3'));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{rating}"));
    }

    #[test]
    fn rated_status_label_follows_the_selected_language() {
        let state = crate::ratings::RatingState::Rated(
            crate::ratings::Rating::new(4).expect("valid rating"),
        );
        assert_eq!(super::rating_status_label(EN, state), "Rating: 4 of 5");
        assert_eq!(
            super::rating_status_label(Language::Spanish, state),
            "Valoración: 4 de 5"
        );
        assert_eq!(
            super::rating_status_label(Language::French, state),
            "Note : 4 sur 5"
        );
        assert_eq!(
            super::rating_status_label(Language::German, state),
            "Bewertung: 4 von 5"
        );
        assert_eq!(
            super::rated_status_label(EN, "keep {rating}"),
            "Rating: keep {rating} of 5"
        );
        let pseudo = super::rated_status_label(Language::Pseudo, "4");
        assert!(pseudo.contains('4'));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{rating}"));
    }

    #[test]
    fn rating_of_five_follows_the_selected_language() {
        let rating = crate::ratings::Rating::new(5).expect("valid rating");
        assert_eq!(super::rating_value_label(EN, rating), "5 of 5");
        assert_eq!(
            super::rating_value_label(Language::Spanish, rating),
            "5 de 5"
        );
        assert_eq!(
            super::rating_value_label(Language::French, rating),
            "5 sur 5"
        );
        assert_eq!(
            super::rating_value_label(Language::German, rating),
            "5 von 5"
        );
        assert_eq!(
            super::rating_of_five(EN, "keep {rating}"),
            "keep {rating} of 5"
        );
        let pseudo = super::rating_of_five(Language::Pseudo, "5");
        assert!(pseudo.contains('5'));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{rating}"));
    }

    #[test]
    fn dock_model_exhausts_applicability_visibility_and_expansion() {
        for has_image in [false, true] {
            for visible in [false, true] {
                for expanded in [false, true] {
                    let mut input = ready_input().dock;
                    input.has_image = has_image;
                    input.show_tools = visible;
                    input.tools_expanded = expanded;
                    let model = DockViewModel::new(input);
                    let expected = if !has_image || !visible {
                        DockState::Hidden
                    } else if expanded {
                        DockState::Expanded
                    } else {
                        DockState::Collapsed
                    };
                    assert_eq!(model.tools.state, expected);
                }
            }
        }

        for has_multiple in [false, true] {
            for visible in [false, true] {
                for expanded in [false, true] {
                    let mut input = ready_input().dock;
                    input.has_multiple_images = has_multiple;
                    input.show_filmstrip = visible;
                    input.filmstrip_expanded = expanded;
                    let model = DockViewModel::new(input);
                    let expected = if !has_multiple || !visible {
                        DockState::Hidden
                    } else if expanded {
                        DockState::Expanded
                    } else {
                        DockState::Collapsed
                    };
                    assert_eq!(model.filmstrip.state, expected);
                }
            }
        }
    }

    #[test]
    fn panel_toggles_and_disclosures_publish_exact_accessibility_state() {
        let model = DockViewModel::new(ready_input().dock);
        assert_eq!(model.panel_toggles().len(), PanelKind::ALL.len());
        for (toggle, kind, label, shortcut) in [
            (&model.panel_toggles()[0], PanelKind::Tools, "Tools", "T"),
            (
                &model.panel_toggles()[1],
                PanelKind::Filmstrip,
                "Folder Previews",
                "G",
            ),
            (
                &model.panel_toggles()[2],
                PanelKind::ImageInfo,
                "Image Information",
                "I",
            ),
        ] {
            assert_eq!(
                (toggle.kind, toggle.label, toggle.shortcut),
                (kind, label, shortcut)
            );
            assert!(toggle.enabled && toggle.selected);
        }

        let left_expanded = model.tools.disclosure(EN).expect("visible tools");
        assert_eq!(left_expanded.direction, DisclosureDirection::Left);
        assert_eq!(left_expanded.label, "Collapse tools panel");
        assert!(left_expanded.expanded);
        let filmstrip = model.filmstrip.disclosure(EN).expect("visible filmstrip");
        assert_eq!(filmstrip.direction, DisclosureDirection::Down);
        assert_eq!(filmstrip.label, "Collapse folder previews");

        let mut input = ready_input().dock;
        input.tools_side = DockSide::Right;
        input.tools_expanded = false;
        input.filmstrip_expanded = false;
        let model = DockViewModel::new(input);
        assert_eq!(
            model.tools.disclosure(EN).expect("visible tools").direction,
            DisclosureDirection::Left
        );
        assert_eq!(
            model
                .filmstrip
                .disclosure(EN)
                .expect("visible filmstrip")
                .direction,
            DisclosureDirection::Up
        );
    }

    #[test]
    fn dock_side_choices_have_one_selected_accessible_radio() {
        for panel in [PositionedPanel::Tools, PositionedPanel::ImageInfo] {
            for side in [DockSide::Left, DockSide::Right] {
                let choices = dock_side_choices(EN, panel, side);
                assert_eq!(choices.iter().filter(|choice| choice.selected).count(), 1);
                assert_eq!(
                    choices
                        .iter()
                        .find(|choice| choice.selected)
                        .map(|c| c.side),
                    Some(side)
                );
                assert!(
                    choices
                        .iter()
                        .all(|choice| choice.accessibility_label.contains(':'))
                );
            }
        }
    }

    #[test]
    fn panel_side_label_fills_each_half_once() {
        let english = dock_side_choices(EN, PositionedPanel::Tools, DockSide::Left);
        assert_eq!(english[0].accessibility_label, "Tools: Left");
        assert_eq!(english[1].accessibility_label, "Tools: Right");
        let info = dock_side_choices(EN, PositionedPanel::ImageInfo, DockSide::Right);
        assert_eq!(info[0].accessibility_label, "Image Information: Left");
        assert_eq!(info[1].accessibility_label, "Image Information: Right");
        let spanish = dock_side_choices(Language::Spanish, PositionedPanel::Tools, DockSide::Left);
        assert_eq!(spanish[0].accessibility_label, "Herramientas: Izquierda");
        let french =
            dock_side_choices(Language::French, PositionedPanel::ImageInfo, DockSide::Left);
        assert_eq!(
            french[0].accessibility_label,
            "Informations sur l\u{2019}image : Gauche"
        );
        let german = dock_side_choices(Language::German, PositionedPanel::Tools, DockSide::Right);
        assert_eq!(german[1].accessibility_label, "Werkzeuge: Rechts");
        assert_eq!(
            super::panel_side_label(EN, "keep {side}", super::COPY_LEFT),
            "keep {side}: Left"
        );
        assert_eq!(
            super::panel_side_label(EN, "Tools", super::COPY_RIGHT),
            "Tools: Right"
        );
        let pseudo = super::panel_side_label(Language::Pseudo, "Tools", super::COPY_LEFT);
        assert!(pseudo.contains("Tools"));
        assert!(pseudo.contains("Left"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{panel}"));
        assert!(!pseudo.contains("{side}"));
    }

    #[test]
    fn background_and_appearance_choices_have_one_selected_radio() {
        for value in crate::theme::ImageBackground::ALL {
            let choices = background_choices(EN, value);
            assert_eq!(choices.len(), 5);
            assert_eq!(choices.iter().filter(|choice| choice.selected).count(), 1);
            assert_eq!(
                choices
                    .iter()
                    .find(|choice| choice.selected)
                    .map(|choice| choice.value),
                Some(value)
            );
        }
        let english = background_choices(EN, crate::theme::ImageBackground::Checkerboard);
        assert_eq!(
            english.map(|choice| choice.label),
            [
                "Theme Default",
                "Black",
                "Neutral Gray",
                "White",
                "Checkerboard",
            ]
        );
        assert!(english[4].value.is_checkerboard());
        for preference in crate::theme::Preference::ALL {
            let choices = appearance_choices(EN, preference, crate::theme::Mode::Dark);
            assert_eq!(choices.len(), 4);
            assert_eq!(choices.iter().filter(|choice| choice.selected).count(), 1);
            assert!(choices.iter().all(|choice| !choice.description.is_empty()));
            assert!(
                choices
                    .iter()
                    .all(|choice| !choice.accessibility_label.is_empty())
            );
        }
    }

    #[test]
    fn dock_layout_reserves_exact_scaled_physical_pixels() {
        let insets = viewport_insets(ChromeLayout {
            tools: DockState::Expanded,
            tools_side: DockSide::Left,
            heal: false,
            filmstrip: DockState::Expanded,
            image_info: Some(DockSide::Right),
            scale_factor: 1.5,
            immersive: false,
        });
        assert!((insets.left - TOOLS_PANEL_WIDTH * 1.5).abs() < f32::EPSILON);
        assert!((insets.right - IMAGE_INFO_PANEL_WIDTH * 1.5).abs() < f32::EPSILON);
        assert!((insets.top - TOP_BAR_HEIGHT * 1.5).abs() < f32::EPSILON);
        assert!((insets.bottom - FILMSTRIP_PANEL_HEIGHT * 1.5).abs() < f32::EPSILON);

        let insets = viewport_insets(ChromeLayout {
            tools: DockState::Collapsed,
            tools_side: DockSide::Right,
            heal: true,
            filmstrip: DockState::Collapsed,
            image_info: None,
            scale_factor: 1.25,
            immersive: false,
        });
        assert!((insets.right - (TOOLS_RAIL_WIDTH + HEAL_PANEL_WIDTH) * 1.25).abs() < f32::EPSILON);
        assert!((insets.bottom - FILMSTRIP_RAIL_HEIGHT * 1.25).abs() < f32::EPSILON);

        let insets = viewport_insets(ChromeLayout {
            tools: DockState::Expanded,
            tools_side: DockSide::Right,
            heal: false,
            filmstrip: DockState::Hidden,
            image_info: Some(DockSide::Right),
            scale_factor: 1.0,
            immersive: false,
        });
        assert!(insets.left.abs() < f32::EPSILON);
        assert!((insets.right - TOOLS_PANEL_WIDTH - IMAGE_INFO_PANEL_WIDTH).abs() < f32::EPSILON);
        assert!((insets.top - TOP_BAR_HEIGHT).abs() < f32::EPSILON);
        assert!(insets.bottom.abs() < f32::EPSILON);

        let insets = viewport_insets(ChromeLayout {
            tools: DockState::Hidden,
            tools_side: DockSide::Right,
            heal: false,
            filmstrip: DockState::Hidden,
            image_info: None,
            scale_factor: -1.0,
            immersive: false,
        });
        assert!(insets.left.abs() < f32::EPSILON);
        assert!(insets.right.abs() < f32::EPSILON);
        assert!(insets.top.abs() < f32::EPSILON);
        assert!(insets.bottom.abs() < f32::EPSILON);
    }

    #[test]
    fn immersive_fullscreen_hides_persistent_chrome() {
        let mut dock = ready_input().dock;
        dock.immersive = true;
        let layout = DockViewModel::new(dock).layout(1.0);
        assert_eq!(layout.tools, DockState::Hidden);
        assert_eq!(layout.filmstrip, DockState::Hidden);
        assert!(layout.image_info.is_none());
        let insets = viewport_insets(layout);
        assert!(insets.left.abs() < f32::EPSILON);
        assert!(insets.right.abs() < f32::EPSILON);
        assert!(insets.top.abs() < f32::EPSILON);
        assert!(insets.bottom.abs() < f32::EPSILON);

        dock.heal_active = true;
        let layout = DockViewModel::new(dock).layout(1.0);
        assert_eq!(layout.tools, DockState::Expanded);
        assert!(layout.heal);
        assert_eq!(layout.filmstrip, DockState::Hidden);
        let insets = viewport_insets(layout);
        assert!((insets.left - (TOOLS_PANEL_WIDTH + HEAL_PANEL_WIDTH)).abs() < f32::EPSILON);
        assert!(insets.top.abs() < f32::EPSILON);
        assert!(insets.bottom.abs() < f32::EPSILON);
    }

    #[test]
    fn open_source_folder_sort_and_sequence_controls_respect_exclusive_work() {
        assert!(ChromeViewModel::new(ready_input()).is_enabled(ChromeControl::OpenSource));
        assert!(ChromeViewModel::new(ready_input()).can_change_folder_sort());
        assert!(!ChromeViewModel::new(ready_input()).can_control_sequence());

        let mut clean_sequence = ready_input();
        clean_sequence.has_undo_edit = false;
        clean_sequence.has_redo_edit = false;
        assert!(ChromeViewModel::new(clean_sequence).can_control_sequence());
        let mut copying = clean_sequence;
        copying.copy_busy = true;
        assert!(!ChromeViewModel::new(copying).can_control_sequence());

        let mut redo_only = clean_sequence;
        redo_only.has_redo_edit = true;
        assert!(!ChromeViewModel::new(redo_only).can_control_sequence());

        let mut evicted_heal = clean_sequence;
        evicted_heal.has_unsaved_pixel_edits = true;
        assert!(!ChromeViewModel::new(evicted_heal).can_control_sequence());

        let mut loading = clean_sequence;
        loading.is_loading = true;
        assert!(ChromeViewModel::new(loading).is_enabled(ChromeControl::OpenSource));
        assert!(!ChromeViewModel::new(loading).can_change_folder_sort());
        assert!(!ChromeViewModel::new(loading).can_control_sequence());

        for blocker in 0..7 {
            let mut input = clean_sequence;
            match blocker {
                0 => input.curation_busy = true,
                1 => input.rating_write_busy = true,
                2 => input.save_busy = true,
                3 => input.crop_busy = true,
                4 => input.is_cropping = true,
                5 => input.heal_busy = true,
                6 => input.dock.heal_active = true,
                _ => unreachable!(),
            }
            let model = ChromeViewModel::new(input);
            assert!(!model.is_enabled(ChromeControl::OpenSource), "{blocker}");
            assert!(!model.can_change_folder_sort(), "{blocker}");
            assert!(!model.can_control_sequence(), "{blocker}");
        }
    }
}
