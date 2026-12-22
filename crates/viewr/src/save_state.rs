//! Pure lifecycle policy for Save As readiness and deferred close.
//!
//! The event loop owns destinations, workers, image buffers, and dialog timing.
//! This module owns only deterministic start blockers, terminal dispositions, and
//! close coordination derived from immutable facts.

use std::path::{Path, PathBuf};

use crate::chrome::SAVE_RECOVERY_STATUS;
use crate::edit::MetadataDisposition;
use crate::locale::Language;
use crate::playlist::ScanPurpose;

const WAIT_FOLDER_OPEN: &str =
    "Wait for the selected folder to finish opening before saving a copy";
const WAIT_RATING_WRITE: &str = "Wait for the rating update to finish before saving a copy";
const WAIT_IMAGE_LOAD: &str = "Wait for the image to finish opening before saving a copy";
const WAIT_PREVIEW: &str = "Wait for the image preview to finish before saving";
const WAIT_SPOT_HEAL: &str = "Wait for spot heal to finish before saving";
const WAIT_CROP: &str = "Wait for the crop to finish before saving";
const WAIT_RESIZE: &str = "Wait for the image resize to finish before saving";
const WAIT_CROP_SELECTION: &str = "Apply or cancel the crop before saving a copy";
const SAVE_ALREADY: &str = "A copy is already being saved";
const SAVED_COPY: &str = "Saved copy";
const SAVED_EDITED_COPY: &str = "Saved edited copy";
const EXIF_RETAINED: &str = "EXIF retained";
const NO_EXIF_FOUND: &str = "no EXIF found";
const METADATA_STRIPPED: &str = "metadata stripped";
const LOSSLESS_METADATA_STRIPPED: &str = "losslessly stripped";
const SAVED_WITH_DETAIL: &str = "{saved} · {detail}";

/// Default Save As name beside the open file.
///
/// The native chooser and File > Save Path start from this JPEG name. A typed
/// destination may replace it before any file is written.
#[must_use]
pub(crate) fn suggested_save_path(source: &Path) -> Option<PathBuf> {
    let file_name = source.file_name()?;
    let suggested = Path::new(file_name).with_extension("jpg");
    let name = suggested.file_name()?;
    Some(match source.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(name),
        _ => PathBuf::from(name),
    })
}

#[cfg(test)]
const ALL_COPY: &[&str] = &[
    WAIT_FOLDER_OPEN,
    WAIT_RATING_WRITE,
    WAIT_IMAGE_LOAD,
    WAIT_PREVIEW,
    WAIT_SPOT_HEAL,
    WAIT_CROP,
    WAIT_RESIZE,
    WAIT_CROP_SELECTION,
    SAVE_ALREADY,
    SAVE_RECOVERY_STATUS,
    SAVED_COPY,
    SAVED_EDITED_COPY,
    EXIF_RETAINED,
    NO_EXIF_FOUND,
    METADATA_STRIPPED,
    LOSSLESS_METADATA_STRIPPED,
    SAVED_WITH_DETAIL,
];

/// Accepted file work still needs an observable terminal result when its
/// native window has already disappeared. A later success cannot hide failure.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum WindowLossResult {
    #[default]
    Clean,
    FileWorkFailed,
}

impl WindowLossResult {
    #[must_use]
    pub(crate) const fn observe(self, window_present: bool, succeeded: bool) -> Self {
        if !window_present && !succeeded {
            Self::FileWorkFailed
        } else {
            self
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CloseDisposition {
    Exit,
    WaitForSave,
    WaitForCuration,
    WaitForSaveAndCuration,
}

#[must_use]
pub(crate) const fn close_disposition(
    save_active: bool,
    curation_active: bool,
) -> CloseDisposition {
    match (save_active, curation_active) {
        (false, false) => CloseDisposition::Exit,
        (true, false) => CloseDisposition::WaitForSave,
        (false, true) => CloseDisposition::WaitForCuration,
        (true, true) => CloseDisposition::WaitForSaveAndCuration,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SaveTerminalState {
    Succeeded,
    Failed,
    Disconnected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SaveCloseDisposition {
    StayOpen,
    Exit,
    WaitForCuration,
    CancelDeferredClose,
}

#[must_use]
pub(crate) const fn save_close_disposition(
    close_requested: bool,
    terminal: SaveTerminalState,
    curation_active: bool,
) -> SaveCloseDisposition {
    if !close_requested {
        SaveCloseDisposition::StayOpen
    } else if !matches!(terminal, SaveTerminalState::Succeeded) {
        SaveCloseDisposition::CancelDeferredClose
    } else if curation_active {
        SaveCloseDisposition::WaitForCuration
    } else {
        SaveCloseDisposition::Exit
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SaveStartBlocker {
    Recovery,
    FolderOpen,
    RatingWrite,
    ImageLoad,
    Preview,
    SpotHeal,
    Crop,
    Resize,
    CropSelection,
    Save,
}

#[must_use]
pub(crate) fn save_start_blocker<const N: usize>(
    blockers: [Option<SaveStartBlocker>; N],
) -> Option<SaveStartBlocker> {
    blockers.into_iter().flatten().next()
}

#[must_use]
pub(crate) fn save_start_blocker_message(
    language: Language,
    blocker: SaveStartBlocker,
) -> &'static str {
    language.text(match blocker {
        SaveStartBlocker::Recovery => SAVE_RECOVERY_STATUS,
        SaveStartBlocker::FolderOpen => WAIT_FOLDER_OPEN,
        SaveStartBlocker::RatingWrite => WAIT_RATING_WRITE,
        SaveStartBlocker::ImageLoad => WAIT_IMAGE_LOAD,
        SaveStartBlocker::Preview => WAIT_PREVIEW,
        SaveStartBlocker::SpotHeal => WAIT_SPOT_HEAL,
        SaveStartBlocker::Crop => WAIT_CROP,
        SaveStartBlocker::Resize => WAIT_RESIZE,
        SaveStartBlocker::CropSelection => WAIT_CROP_SELECTION,
        SaveStartBlocker::Save => SAVE_ALREADY,
    })
}

/// Join the already translated save phrase to its metadata result.
///
/// Each language owns the frame. Both phrases are inserted once.
#[must_use]
pub(crate) fn save_success_message(
    language: Language,
    metadata: MetadataDisposition,
    includes_pixel_edits: bool,
) -> crate::locale::Localized {
    const _: () = crate::locale::assert_cataloged(SAVED_WITH_DETAIL);
    let saved = language.text(if includes_pixel_edits {
        SAVED_EDITED_COPY
    } else {
        SAVED_COPY
    });
    let detail = language.text(match metadata {
        MetadataDisposition::Retained => EXIF_RETAINED,
        MetadataDisposition::NotPresent => NO_EXIF_FOUND,
        MetadataDisposition::Stripped => METADATA_STRIPPED,
        MetadataDisposition::LosslessStripped => LOSSLESS_METADATA_STRIPPED,
    });
    language.fill(SAVED_WITH_DETAIL, &[("saved", saved), ("detail", detail)])
}

#[must_use]
pub(crate) const fn folder_scan_blocks_save(purpose: Option<&ScanPurpose>) -> bool {
    matches!(purpose, Some(ScanPurpose::OpenFolder))
}

#[cfg(test)]
mod tests {
    #[test]
    fn window_loss_retains_failed_work_without_reclassifying_visible_errors() {
        use super::WindowLossResult::{Clean, FileWorkFailed};
        assert_eq!(Clean.observe(true, false), Clean);
        assert_eq!(Clean.observe(false, true), Clean);
        let failed = Clean.observe(false, false);
        assert_eq!(failed, FileWorkFailed);
        assert_eq!(failed.observe(false, true), FileWorkFailed);
        assert_eq!(failed.observe(true, true), FileWorkFailed);
    }
    use super::*;
    use crate::locale::{Language, is_cataloged};
    use crate::playlist::ScanPurpose;
    use std::path::PathBuf;

    #[test]
    fn every_save_message_is_cataloged() {
        let missing: Vec<_> = ALL_COPY
            .iter()
            .copied()
            .filter(|source| !is_cataloged(source))
            .collect();
        assert!(missing.is_empty(), "uncataloged save copy: {missing:?}");
    }

    #[test]
    fn save_success_copy_follows_the_selected_language() {
        use crate::edit::MetadataDisposition::{LosslessStripped, NotPresent, Retained, Stripped};
        let english = [
            (false, Retained, "Saved copy · EXIF retained"),
            (false, NotPresent, "Saved copy · no EXIF found"),
            (false, Stripped, "Saved copy · metadata stripped"),
            (false, LosslessStripped, "Saved copy · losslessly stripped"),
            (true, Retained, "Saved edited copy · EXIF retained"),
            (true, NotPresent, "Saved edited copy · no EXIF found"),
            (true, Stripped, "Saved edited copy · metadata stripped"),
            (
                true,
                LosslessStripped,
                "Saved edited copy · losslessly stripped",
            ),
        ];
        for (edited, metadata, expected) in english {
            assert_eq!(
                save_success_message(Language::English, metadata, edited).as_str(),
                expected
            );
        }
        let braced = Language::English.fill(
            super::SAVED_WITH_DETAIL,
            &[("saved", "keep {brace}"), ("detail", "EXIF retained")],
        );
        assert!(braced.as_str().contains("keep {brace}"));
        assert!(!braced.as_str().contains("{saved}"));
        assert!(!braced.as_str().contains("{detail}"));
        for language in [Language::Spanish, Language::French, Language::German] {
            for (edited, metadata, english_text) in english {
                let composed = save_success_message(language, metadata, edited);
                assert_ne!(composed.as_str(), english_text);
                assert!(!composed.as_str().contains("{saved}"));
                assert!(!composed.as_str().contains("{detail}"));
                let saved = language.text(if edited {
                    super::SAVED_EDITED_COPY
                } else {
                    super::SAVED_COPY
                });
                let detail = language.text(match metadata {
                    Retained => super::EXIF_RETAINED,
                    NotPresent => super::NO_EXIF_FOUND,
                    Stripped => super::METADATA_STRIPPED,
                    LosslessStripped => super::LOSSLESS_METADATA_STRIPPED,
                });
                assert!(composed.as_str().contains(saved), "{}", composed.as_str());
                assert!(composed.as_str().contains(detail), "{}", composed.as_str());
            }
        }
        assert_eq!(
            save_success_message(Language::French, NotPresent, false).as_str(),
            "Copie enregistrée · aucune donnée EXIF"
        );
        let pseudo = Language::Pseudo.fill(
            super::SAVED_WITH_DETAIL,
            &[("saved", "keep {brace}"), ("detail", "EXIF retained")],
        );
        assert!(pseudo.as_str().contains("keep {brace}"));
        assert!(pseudo.as_str().contains(crate::locale::PSEUDO_MARKS.0));
    }

    #[test]
    fn save_blocker_copy_is_translated() {
        for language in [Language::Spanish, Language::French, Language::German] {
            for blocker in [SaveStartBlocker::FolderOpen, SaveStartBlocker::Resize] {
                assert_ne!(
                    save_start_blocker_message(language, blocker),
                    save_start_blocker_message(Language::English, blocker)
                );
            }
        }
    }

    #[test]
    fn close_disposition_exhausts_save_and_curation_activity() {
        assert_eq!(close_disposition(false, false), CloseDisposition::Exit);
        assert_eq!(
            close_disposition(true, false),
            CloseDisposition::WaitForSave
        );
        assert_eq!(
            close_disposition(false, true),
            CloseDisposition::WaitForCuration
        );
        assert_eq!(
            close_disposition(true, true),
            CloseDisposition::WaitForSaveAndCuration
        );
    }

    #[test]
    fn deferred_close_requires_a_successful_save_terminal_state() {
        assert_eq!(
            save_close_disposition(false, SaveTerminalState::Succeeded, false),
            SaveCloseDisposition::StayOpen
        );
        assert_eq!(
            save_close_disposition(true, SaveTerminalState::Succeeded, false),
            SaveCloseDisposition::Exit
        );
        assert_eq!(
            save_close_disposition(true, SaveTerminalState::Succeeded, true),
            SaveCloseDisposition::WaitForCuration
        );
        for terminal in [SaveTerminalState::Failed, SaveTerminalState::Disconnected] {
            assert_eq!(
                save_close_disposition(true, terminal, false),
                SaveCloseDisposition::CancelDeferredClose
            );
            assert_eq!(
                save_close_disposition(true, terminal, true),
                SaveCloseDisposition::CancelDeferredClose
            );
        }
        for terminal in [
            SaveTerminalState::Succeeded,
            SaveTerminalState::Failed,
            SaveTerminalState::Disconnected,
        ] {
            assert_eq!(
                save_close_disposition(false, terminal, true),
                SaveCloseDisposition::StayOpen
            );
        }
    }

    #[test]
    fn save_start_preflight_excludes_source_changes_writes_and_unsettled_recovery() {
        use SaveStartBlocker::{
            Crop, CropSelection, FolderOpen, Preview, RatingWrite, Recovery, Save, SpotHeal,
        };

        let cases = [
            (
                [
                    Some(Recovery),
                    Some(FolderOpen),
                    Some(RatingWrite),
                    Some(Preview),
                    Some(SpotHeal),
                    Some(Crop),
                    Some(CropSelection),
                    Some(Save),
                ],
                Some(Recovery),
            ),
            (
                [None, Some(FolderOpen), None, None, None, None, None, None],
                Some(FolderOpen),
            ),
            (
                [None, None, Some(RatingWrite), None, None, None, None, None],
                Some(RatingWrite),
            ),
            (
                [
                    None,
                    None,
                    None,
                    Some(Preview),
                    Some(SpotHeal),
                    Some(Crop),
                    Some(CropSelection),
                    Some(Save),
                ],
                Some(Preview),
            ),
            (
                [
                    None,
                    None,
                    None,
                    None,
                    Some(SpotHeal),
                    Some(Crop),
                    Some(CropSelection),
                    Some(Save),
                ],
                Some(SpotHeal),
            ),
            (
                [
                    None,
                    None,
                    None,
                    None,
                    None,
                    Some(Crop),
                    Some(CropSelection),
                    Some(Save),
                ],
                Some(Crop),
            ),
            (
                [
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    Some(CropSelection),
                    Some(Save),
                ],
                Some(CropSelection),
            ),
            (
                [None, None, None, None, None, None, None, Some(Save)],
                Some(Save),
            ),
            ([None; 8], None),
        ];
        for (blockers, expected) in cases {
            assert_eq!(save_start_blocker(blockers), expected);
        }
    }

    #[test]
    fn save_start_blocker_copy_names_the_required_recovery() {
        use SaveStartBlocker::{
            Crop, CropSelection, FolderOpen, Preview, RatingWrite, Recovery, Save, SpotHeal,
        };

        let en = crate::locale::Language::English;
        assert_eq!(
            save_start_blocker_message(en, FolderOpen),
            "Wait for the selected folder to finish opening before saving a copy"
        );
        assert_eq!(
            save_start_blocker_message(en, RatingWrite),
            "Wait for the rating update to finish before saving a copy"
        );
        assert_eq!(
            save_start_blocker_message(en, SaveStartBlocker::ImageLoad),
            "Wait for the image to finish opening before saving a copy"
        );
        assert_eq!(
            save_start_blocker_message(en, Preview),
            "Wait for the image preview to finish before saving"
        );
        assert_eq!(
            save_start_blocker_message(en, SpotHeal),
            "Wait for spot heal to finish before saving"
        );
        assert_eq!(
            save_start_blocker_message(en, Crop),
            "Wait for the crop to finish before saving"
        );
        assert_eq!(
            save_start_blocker_message(en, CropSelection),
            "Apply or cancel the crop before saving a copy"
        );
        assert_eq!(
            save_start_blocker_message(en, Save),
            "A copy is already being saved"
        );
        assert_eq!(
            save_start_blocker_message(en, Recovery),
            SAVE_RECOVERY_STATUS
        );
        assert_eq!(
            SAVE_RECOVERY_STATUS,
            "Save As stopped unexpectedly. Close and reopen viewr before saving again."
        );
    }

    #[test]
    fn only_an_explicit_open_folder_scan_blocks_save_preflight() {
        let selected = ScanPurpose::SelectedFile {
            path: PathBuf::from("image.png"),
            missing_recovery: false,
        };
        assert!(folder_scan_blocks_save(Some(&ScanPurpose::OpenFolder)));
        assert!(!folder_scan_blocks_save(Some(&selected)));
        assert!(!folder_scan_blocks_save(None));
    }

    #[test]
    fn suggested_save_path_uses_a_jpeg_name_beside_the_source() {
        assert_eq!(
            suggested_save_path(Path::new("photos/cat.png")).as_deref(),
            Some(Path::new("photos/cat.jpg"))
        );
        assert_eq!(
            suggested_save_path(Path::new("photos/cat.jpg")).as_deref(),
            Some(Path::new("photos/cat.jpg"))
        );
        assert_eq!(
            suggested_save_path(Path::new("cat.png")).as_deref(),
            Some(Path::new("cat.jpg"))
        );
        assert_eq!(suggested_save_path(Path::new("")), None);
    }
}
