//! Pure entry and folder-scan disposition policy.
//!
//! The event loop owns dialogs, scan workers, playlist mutation, and image loads.
//! This module owns only whether a completed scan still applies and which
//! visible playlist outcome follows from purpose plus scan facts.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::playlist::ScanPurpose;

/// Outcome of a finished folder scan for one entry request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FolderScanDisposition {
    /// Scan no longer matches the selected file or was cancelled; drop it.
    Discard,
    /// Build the playlist from scan entries and select the matched index.
    InstallScanAt(usize),
    /// Keep only the selected file as a one-item playlist.
    InstallSelectedOnly,
    /// Missing selection has surviving siblings; install them and open the first.
    InstallScanFirstAfterSelectedMissing,
    /// Missing selection has no surviving supported sibling.
    SelectedMissing,
    /// Missing-selection recovery hit a hard folder safety limit.
    SelectedMissingLimitExceeded,
    /// Missing-selection recovery could not read the folder.
    SelectedMissingScanFailed,
    /// Same as selected-only after a hard folder size or path budget limit.
    InstallSelectedOnlyLimitExceeded,
    /// Same as selected-only after a non-cancel scan failure.
    InstallSelectedOnlyScanFailed,
    /// Open-folder scan found no supported images.
    OpenFolderEmpty,
    /// Open-folder scan found images; install scan and load the first entry.
    OpenFolderFirst,
    /// Open-folder hit a hard safety limit.
    OpenFolderLimitExceeded,
    /// Open-folder failed for a non-cancel reason.
    OpenFolderFailed,
}

/// Successful scan facts already resolved against the active purpose.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FolderScanSuccess {
    /// Selected-file scan still current; index is `Some` when the path matched,
    /// and `count` records the complete bounded scan size.
    Selected {
        matched_index: Option<usize>,
        count: usize,
    },
    /// Open-folder scan completed with `count` supported images.
    OpenFolder { count: usize },
}

/// Failure class for a completed scan worker.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FolderScanFailure {
    Cancelled,
    LimitExceeded,
    Other,
}

/// What one path handed to viewr from outside the window asks for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PathEntry {
    /// Present this file and browse the folder that contains it.
    Image,
    /// Browse this folder and present the first photo viewr can show in the session sort.
    Folder,
}

/// Classify one path that arrived from outside the window.
///
/// The command line, a desktop Open With, a drop on the window, and the macOS
/// open-file event all deliver a bare path, and `viewr help` documents that a
/// folder opens the most recently modified photo viewr can show. A directory
/// therefore starts the same browse the Open Folder button starts, rather than
/// reaching a decoder that can only report that the source is not a regular file.
///
/// A path that does not exist stays an image request. The decode error then
/// names the missing file, which is the honest report; treating it as a folder
/// would replace that with a scan failure for a folder the user never named.
#[must_use]
pub(crate) fn path_entry(path: &Path, is_directory: impl Fn(&Path) -> bool) -> PathEntry {
    if is_directory(path) {
        PathEntry::Folder
    } else {
        PathEntry::Image
    }
}

/// Result of evaluating clipboard text as an image or folder path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ClipboardPathResult {
    /// No text or only whitespace in the clipboard.
    Empty,
    /// A candidate path was extracted from the clipboard.
    Path(PathBuf),
}

/// Extract a path candidate from raw clipboard text.
///
/// Strips leading and trailing whitespace, surrounding single or double quotes,
/// and file:// URI schemes.
#[must_use]
pub(crate) fn parse_clipboard_path(raw: &str) -> ClipboardPathResult {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ClipboardPathResult::Empty;
    }
    let stripped_quotes =
        if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
        {
            &trimmed[1..trimmed.len() - 1]
        } else {
            trimmed
        };
    let unquoted = stripped_quotes.trim();
    if unquoted.is_empty() {
        return ClipboardPathResult::Empty;
    }
    if unquoted.len() >= 7 && unquoted[..7].eq_ignore_ascii_case("file://") {
        return match parse_file_url_path(unquoted, cfg!(target_os = "windows")) {
            Some(path) => ClipboardPathResult::Path(path),
            None => ClipboardPathResult::Empty,
        };
    }
    ClipboardPathResult::Path(PathBuf::from(unquoted))
}

fn parse_file_url_path(unquoted: &str, is_windows: bool) -> Option<PathBuf> {
    let prefix = unquoted.get(..7)?;
    if !prefix.eq_ignore_ascii_case("file://") {
        return None;
    }
    let rest = &unquoted[7..];
    let after_host = if rest.len() >= 10
        && rest.is_char_boundary(9)
        && rest[..9].eq_ignore_ascii_case("localhost")
        && rest.as_bytes()[9] == b'/'
    {
        &rest[9..]
    } else {
        rest
    };
    let decoded = if is_windows {
        if let Some(unc_rest) = after_host.strip_prefix("//") {
            let decoded_unc = percent_decode_file_url(unc_rest.trim_start_matches('/'));
            if decoded_unc.is_empty() {
                String::new()
            } else {
                format!("\\\\{}", decoded_unc.replace('/', "\\"))
            }
        } else if let Some(win_rest) = after_host.strip_prefix('/') {
            percent_decode_file_url(win_rest)
        } else {
            let decoded_rest = percent_decode_file_url(after_host);
            let bytes = decoded_rest.as_bytes();
            let looks_like_drive =
                bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
            if !decoded_rest.is_empty() && !looks_like_drive {
                let unc = decoded_rest.replace('/', "\\");
                format!("\\\\{unc}")
            } else {
                decoded_rest
            }
        }
    } else {
        percent_decode_file_url(after_host)
    };
    if decoded.is_empty() {
        None
    } else {
        Some(PathBuf::from(decoded))
    }
}

/// Decode `%HH` bytes in a `file://` path. A literal pasted path is not decoded.
fn percent_decode_file_url(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && let Some(decoded_byte) = percent_byte(bytes.get(index + 1), bytes.get(index + 2))
        {
            decoded.push(decoded_byte);
            index += 3;
            continue;
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(decoded).unwrap_or_else(|_| value.to_owned())
}

fn percent_byte(high: Option<&u8>, low: Option<&u8>) -> Option<u8> {
    Some((hex_nibble(*high?)? << 4) | hex_nibble(*low?)?)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[must_use]
pub(crate) fn selected_scan_is_current(current: Option<&Path>, selected: &Path) -> bool {
    current == Some(selected)
}

/// Exclusive scans install the first catalog. A membership refresh of an
/// already-open folder must not freeze Trash, navigation, or current-image tools.
#[must_use]
pub(crate) const fn folder_scan_blocks_interaction(purpose: Option<&ScanPurpose>) -> bool {
    matches!(
        purpose,
        Some(
            ScanPurpose::OpenFolder
                | ScanPurpose::SelectedFile {
                    missing_recovery: true,
                    ..
                }
        )
    )
}

/// A sibling scan still belongs to this browse session.
///
/// Optimistic Trash can clear the selection and empty a one-item catalog while
/// the parent folder is still being enumerated. That scan must still apply.
#[must_use]
pub(crate) const fn sibling_scan_still_applies(
    has_selected_path: bool,
    has_playlist: bool,
) -> bool {
    has_selected_path || has_playlist
}

/// An unmatched sibling scan should update an existing catalog, including an
/// empty one left by optimistic Trash, instead of collapsing to one file.
#[must_use]
pub(crate) const fn unmatched_sibling_scan_adopts_catalog(
    has_playlist: bool,
    remaining_entries: usize,
) -> bool {
    has_playlist && remaining_entries > 0
}

/// Whether a later folder listing may still name this path.
///
/// In-flight Trash must not reinstall the file. A completed Trash receipt must
/// not reinstall it either, unless Undo already put it back in the catalog.
#[must_use]
pub(crate) fn committed_scan_path_is_admissible(
    in_flight_removal: bool,
    unrestored_trash: bool,
    still_in_catalog: bool,
) -> bool {
    if in_flight_removal {
        return false;
    }
    if unrestored_trash && !still_in_catalog {
        return false;
    }
    true
}

/// Whether a later folder listing may still name this path.
///
/// A Windows capitalization difference is the same file. Exact equality is the
/// fast path. The catalog is scanned only after an unrestored Trash path
/// matches, so a full listing does not compare every file with every other file.
#[must_use]
pub(crate) fn committed_scan_entry_is_admissible(
    path: &Path,
    in_flight: &HashSet<PathBuf>,
    unrestored: &HashSet<PathBuf>,
    catalog: &HashSet<PathBuf>,
) -> bool {
    let in_flight_removal = catalog_path_set_contains(in_flight, path);
    let unrestored_trash = catalog_path_set_contains(unrestored, path);
    let still_in_catalog = unrestored_trash && catalog_path_set_contains(catalog, path);
    committed_scan_path_is_admissible(in_flight_removal, unrestored_trash, still_in_catalog)
}

/// Exact hit, or the same Windows path with different capitalization.
#[must_use]
pub(crate) fn catalog_path_set_contains(paths: &HashSet<PathBuf>, path: &Path) -> bool {
    paths.contains(path)
        || paths
            .iter()
            .any(|stored| crate::fs::catalog_paths_match(stored, path))
}

/// Whether `path` is one of the paths just removed, including Windows case.
#[must_use]
pub(crate) fn removal_names_path(removed: &[PathBuf], path: &Path) -> bool {
    removed
        .iter()
        .any(|candidate| crate::fs::catalog_paths_match(candidate, path))
}

#[must_use]
pub(crate) fn selected_file_index_by<T>(
    files: &[T],
    selected: &Path,
    path: impl Fn(&T) -> &Path + Copy,
) -> Option<usize> {
    files
        .iter()
        .position(|entry| crate::fs::catalog_paths_match(path(entry), selected))
        .or_else(|| {
            let selected_name = selected.file_name()?;
            files.iter().position(|entry| {
                path(entry).file_name().is_some_and(|name| {
                    crate::fs::catalog_paths_match(Path::new(name), Path::new(selected_name))
                })
            })
        })
}

/// How a selected path relates to the spelling stored in the catalog.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CatalogSpelling {
    /// The paths are equal, including case.
    Same,
    /// Windows accepts the case difference, so the session should store the catalog spelling.
    Adopt,
    /// The paths name different files.
    Different,
}

/// Compare a session path with the path a folder listing stored.
#[must_use]
pub(crate) fn catalog_spelling(selected: &Path, catalog: &Path) -> CatalogSpelling {
    if selected == catalog {
        CatalogSpelling::Same
    } else if crate::fs::catalog_paths_match(selected, catalog) {
        CatalogSpelling::Adopt
    } else {
        CatalogSpelling::Different
    }
}

#[must_use]
pub(crate) const fn folder_scan_failure_class(
    cancelled: bool,
    limit_exceeded: bool,
) -> FolderScanFailure {
    if cancelled {
        FolderScanFailure::Cancelled
    } else if limit_exceeded {
        FolderScanFailure::LimitExceeded
    } else {
        FolderScanFailure::Other
    }
}

/// Purpose-aware disposition for a completed folder scan.
#[must_use]
pub(crate) fn folder_scan_disposition(
    open_folder: bool,
    selected_is_current: bool,
    selected_missing: bool,
    result: Result<FolderScanSuccess, FolderScanFailure>,
) -> FolderScanDisposition {
    if !open_folder && !selected_is_current {
        return FolderScanDisposition::Discard;
    }
    match result {
        Ok(FolderScanSuccess::Selected {
            matched_index: Some(index),
            ..
        }) => FolderScanDisposition::InstallScanAt(index),
        Ok(FolderScanSuccess::Selected {
            matched_index: None,
            count,
        }) if selected_missing && count > 0 => {
            FolderScanDisposition::InstallScanFirstAfterSelectedMissing
        }
        Ok(FolderScanSuccess::Selected {
            matched_index: None,
            ..
        }) if selected_missing => FolderScanDisposition::SelectedMissing,
        Ok(FolderScanSuccess::Selected {
            matched_index: None,
            ..
        }) => FolderScanDisposition::InstallSelectedOnly,
        Ok(FolderScanSuccess::OpenFolder { count: 0 }) => FolderScanDisposition::OpenFolderEmpty,
        Ok(FolderScanSuccess::OpenFolder { .. }) => FolderScanDisposition::OpenFolderFirst,
        Err(FolderScanFailure::Cancelled) => FolderScanDisposition::Discard,
        Err(FolderScanFailure::LimitExceeded) if open_folder => {
            FolderScanDisposition::OpenFolderLimitExceeded
        }
        Err(FolderScanFailure::LimitExceeded) if selected_missing => {
            FolderScanDisposition::SelectedMissingLimitExceeded
        }
        Err(FolderScanFailure::LimitExceeded) => {
            FolderScanDisposition::InstallSelectedOnlyLimitExceeded
        }
        Err(FolderScanFailure::Other) if open_folder => FolderScanDisposition::OpenFolderFailed,
        Err(FolderScanFailure::Other) if selected_missing => {
            FolderScanDisposition::SelectedMissingScanFailed
        }
        Err(FolderScanFailure::Other) => FolderScanDisposition::InstallSelectedOnlyScanFailed,
    }
}

#[must_use]
pub(crate) const fn folder_scan_user_message(
    disposition: FolderScanDisposition,
) -> Option<&'static str> {
    match disposition {
        FolderScanDisposition::InstallSelectedOnlyLimitExceeded => Some(
            "Folder is too large for safe automatic browsing. Browsing only this file. Use Open Folder to browse the rest.",
        ),
        FolderScanDisposition::InstallSelectedOnlyScanFailed => Some(
            "Folder browsing is unavailable. Browsing only this file. Use Open Folder to browse the rest.",
        ),
        FolderScanDisposition::SelectedMissing => Some(
            "The selected image is no longer available, and the folder contains no other supported images.",
        ),
        FolderScanDisposition::SelectedMissingLimitExceeded => Some(
            "The selected image is no longer available. The folder is too large to choose another image safely.",
        ),
        FolderScanDisposition::SelectedMissingScanFailed => Some(
            "The selected image is no longer available. Could not read the folder to choose another image.",
        ),
        FolderScanDisposition::OpenFolderEmpty => {
            Some("The selected folder contains no supported images")
        }
        FolderScanDisposition::OpenFolderLimitExceeded => {
            Some("The selected folder exceeds safe browsing limits")
        }
        FolderScanDisposition::OpenFolderFailed => {
            Some("Could not read the selected folder. Try Open Folder again.")
        }
        FolderScanDisposition::Discard
        | FolderScanDisposition::InstallScanAt(_)
        | FolderScanDisposition::InstallSelectedOnly
        | FolderScanDisposition::InstallScanFirstAfterSelectedMissing
        | FolderScanDisposition::OpenFolderFirst => None,
    }
}

/// Recovery copy after the selected file disappeared and another catalog entry remains.
///
/// `showable` means that replacement is not a deferred camera RAW photo.
#[must_use]
pub(crate) const fn missing_selection_recovery_message(showable: bool) -> &'static str {
    if showable {
        "The selected image is no longer available. Opening the first photo viewr can show."
    } else {
        "The selected image is no longer available. The other photos cannot be shown yet."
    }
}

/// What to say before opening the replacement chosen after a selection vanished.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MissingSelectionNotice {
    /// The replacement is an ordinary photo.
    Showable,
    /// The replacement is deferred RAW that this build does not preview.
    /// Replacement is unshowable without an embedded preview path.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "retained for any deferred camera format without embedded preview support"
        )
    )]
    Unshowable,
    /// A camera RAW file may contain an embedded preview. Wait for that decode.
    WaitForPreview,
}

/// Choose the notice for a missing-selection replacement.
///
/// Embedded preview candidates wait because whether a preview exists is known
/// only after decode. Saying that it cannot be shown, then displaying the
/// preview, would be false.
#[must_use]
pub(crate) fn missing_selection_notice(path: &Path) -> MissingSelectionNotice {
    if !crate::fs::is_deferred_camera_raw(path) {
        MissingSelectionNotice::Showable
    } else if crate::fs::is_embedded_preview_candidate(path) {
        MissingSelectionNotice::WaitForPreview
    } else {
        MissingSelectionNotice::Unshowable
    }
}

/// Sentence for a notice that can be shown before the replacement opens.
#[must_use]
pub(crate) const fn missing_selection_notice_text(
    notice: MissingSelectionNotice,
) -> Option<&'static str> {
    match notice {
        MissingSelectionNotice::Showable => Some(missing_selection_recovery_message(true)),
        MissingSelectionNotice::Unshowable => Some(missing_selection_recovery_message(false)),
        MissingSelectionNotice::WaitForPreview => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::path::PathBuf;

    #[test]
    fn membership_refresh_does_not_lock_an_open_folder() {
        let selected = ScanPurpose::SelectedFile {
            path: PathBuf::from("photo.png"),
            missing_recovery: false,
        };
        let missing = ScanPurpose::SelectedFile {
            path: PathBuf::from("photo.png"),
            missing_recovery: true,
        };
        assert!(folder_scan_blocks_interaction(Some(
            &ScanPurpose::OpenFolder
        )));
        assert!(!folder_scan_blocks_interaction(Some(&selected)));
        assert!(folder_scan_blocks_interaction(Some(&missing)));
        assert!(!folder_scan_blocks_interaction(None));
    }

    #[test]
    fn sibling_scan_survives_an_empty_catalog_after_trash() {
        assert!(sibling_scan_still_applies(true, true));
        assert!(sibling_scan_still_applies(true, false));
        assert!(sibling_scan_still_applies(false, true));
        assert!(!sibling_scan_still_applies(false, false));
    }

    #[test]
    fn unmatched_sibling_scan_adopts_an_empty_existing_catalog() {
        assert!(unmatched_sibling_scan_adopts_catalog(true, 3));
        assert!(unmatched_sibling_scan_adopts_catalog(true, 1));
        assert!(!unmatched_sibling_scan_adopts_catalog(true, 0));
        assert!(!unmatched_sibling_scan_adopts_catalog(false, 3));
    }

    #[test]
    fn completed_trash_does_not_rejoin_the_catalog_until_undo() {
        assert!(committed_scan_path_is_admissible(false, false, false));
        assert!(committed_scan_path_is_admissible(false, false, true));
        assert!(!committed_scan_path_is_admissible(true, false, false));
        assert!(!committed_scan_path_is_admissible(true, false, true));
        assert!(!committed_scan_path_is_admissible(false, true, false));
        assert!(committed_scan_path_is_admissible(false, true, true));
    }

    #[test]
    fn a_case_variant_of_trash_does_not_rejoin_the_listing() {
        let stored = PathBuf::from(r"C:\Album\Photo.JPG");
        let listed = PathBuf::from(r"c:\album\photo.jpg");
        let mut in_flight = HashSet::new();
        in_flight.insert(stored.clone());
        let empty = HashSet::new();
        let during_trash = committed_scan_entry_is_admissible(&listed, &in_flight, &empty, &empty);
        let mut unrestored = HashSet::new();
        unrestored.insert(stored);
        let after_trash = committed_scan_entry_is_admissible(&listed, &empty, &unrestored, &empty);
        let mut catalog = HashSet::new();
        catalog.insert(listed.clone());
        let undone = committed_scan_entry_is_admissible(&listed, &empty, &unrestored, &catalog);
        if cfg!(windows) {
            assert!(!during_trash);
            assert!(!after_trash);
            assert!(undone);
            assert!(removal_names_path(&[stored_photo()], &listed));
        } else {
            assert!(during_trash);
            assert!(after_trash);
            assert!(undone);
            assert!(!removal_names_path(&[stored_photo()], &listed));
        }
        let other = PathBuf::from(r"C:\Album\other.png");
        assert!(committed_scan_entry_is_admissible(
            &other, &in_flight, &empty, &empty
        ));
    }

    fn stored_photo() -> PathBuf {
        PathBuf::from(r"C:\Album\Photo.JPG")
    }

    #[test]
    fn a_folder_from_outside_the_window_browses_and_everything_else_decodes() {
        let folder = Path::new("album");
        let is_folder = |candidate: &Path| candidate == folder;

        assert_eq!(path_entry(folder, is_folder), PathEntry::Folder);
        assert_eq!(
            path_entry(Path::new("album/photo.png"), is_folder),
            PathEntry::Image
        );
        // A missing path stays an image so the error names the file the user
        // typed instead of reporting a folder they never asked for.
        assert_eq!(
            path_entry(Path::new("photo.jpg"), |_| false),
            PathEntry::Image
        );
    }

    #[test]
    fn selected_scan_currency_is_exact_path_identity() {
        let selected = Path::new("album/photo.png");
        assert!(selected_scan_is_current(Some(selected), selected));
        assert!(!selected_scan_is_current(None, selected));
        assert!(!selected_scan_is_current(
            Some(Path::new("album/other.png")),
            selected
        ));
    }

    #[test]
    fn selected_file_index_prefers_full_path_then_basename() {
        let files = [
            PathBuf::from("a/img1.png"),
            PathBuf::from("b/img2.png"),
            PathBuf::from("c/img3.png"),
        ];
        assert_eq!(
            selected_file_index_by(&files, Path::new("b/img2.png"), PathBuf::as_path),
            Some(1)
        );
        assert_eq!(
            selected_file_index_by(&files, Path::new("missing.png"), PathBuf::as_path),
            None
        );
        assert_eq!(
            selected_file_index_by(&files, Path::new("elsewhere/img2.png"), PathBuf::as_path),
            Some(1)
        );
    }

    #[cfg(windows)]
    #[test]
    fn selected_file_index_matches_windows_path_casing() {
        let files = [PathBuf::from(r"c:\album\photo.jpg")];
        assert_eq!(
            selected_file_index_by(&files, Path::new(r"C:\Album\Photo.JPG"), PathBuf::as_path),
            Some(0)
        );
        assert_eq!(
            catalog_spelling(
                Path::new(r"C:\Album\Photo.JPG"),
                Path::new(r"c:\album\photo.jpg")
            ),
            CatalogSpelling::Adopt
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn catalog_spelling_stays_case_sensitive_off_windows() {
        assert_eq!(
            catalog_spelling(Path::new("a/B.png"), Path::new("a/b.png")),
            CatalogSpelling::Different
        );
        assert_eq!(
            catalog_spelling(Path::new("a/b.png"), Path::new("a/b.png")),
            CatalogSpelling::Same
        );
    }

    #[test]
    fn selected_file_scan_outcomes_cover_success_and_limits() {
        assert_eq!(
            folder_scan_disposition(
                false,
                true,
                false,
                Ok(FolderScanSuccess::Selected {
                    matched_index: Some(1),
                    count: 3,
                })
            ),
            FolderScanDisposition::InstallScanAt(1)
        );
        assert_eq!(
            folder_scan_disposition(
                false,
                true,
                false,
                Ok(FolderScanSuccess::Selected {
                    matched_index: None,
                    count: 3,
                })
            ),
            FolderScanDisposition::InstallSelectedOnly
        );
        assert_eq!(
            folder_scan_disposition(
                false,
                false,
                false,
                Ok(FolderScanSuccess::Selected {
                    matched_index: Some(0),
                    count: 1,
                })
            ),
            FolderScanDisposition::Discard
        );
        assert_eq!(
            folder_scan_disposition(false, true, false, Err(FolderScanFailure::LimitExceeded)),
            FolderScanDisposition::InstallSelectedOnlyLimitExceeded
        );
        assert_eq!(
            folder_scan_disposition(false, true, false, Err(FolderScanFailure::Cancelled)),
            FolderScanDisposition::Discard
        );
        assert_eq!(
            folder_scan_disposition(false, true, false, Err(FolderScanFailure::Other)),
            FolderScanDisposition::InstallSelectedOnlyScanFailed
        );
    }

    #[test]
    fn missing_selection_scan_recovers_or_preserves_an_actionable_failure() {
        assert_eq!(
            folder_scan_disposition(
                false,
                true,
                true,
                Ok(FolderScanSuccess::Selected {
                    matched_index: Some(1),
                    count: 2,
                })
            ),
            FolderScanDisposition::InstallScanAt(1)
        );
        assert_eq!(
            folder_scan_disposition(
                false,
                true,
                true,
                Ok(FolderScanSuccess::Selected {
                    matched_index: None,
                    count: 2,
                })
            ),
            FolderScanDisposition::InstallScanFirstAfterSelectedMissing
        );
        assert_eq!(
            folder_scan_disposition(
                false,
                true,
                true,
                Ok(FolderScanSuccess::Selected {
                    matched_index: None,
                    count: 0,
                })
            ),
            FolderScanDisposition::SelectedMissing
        );
        assert_eq!(
            folder_scan_disposition(false, true, true, Err(FolderScanFailure::LimitExceeded)),
            FolderScanDisposition::SelectedMissingLimitExceeded
        );
        assert_eq!(
            folder_scan_disposition(false, true, true, Err(FolderScanFailure::Other)),
            FolderScanDisposition::SelectedMissingScanFailed
        );
        assert_eq!(
            folder_scan_disposition(false, true, true, Err(FolderScanFailure::Cancelled)),
            FolderScanDisposition::Discard
        );
    }

    #[test]
    fn open_folder_scan_outcomes_cover_empty_first_limits_and_failure() {
        assert_eq!(
            folder_scan_disposition(
                true,
                true,
                false,
                Ok(FolderScanSuccess::OpenFolder { count: 0 })
            ),
            FolderScanDisposition::OpenFolderEmpty
        );
        assert_eq!(
            folder_scan_disposition(
                true,
                true,
                false,
                Ok(FolderScanSuccess::OpenFolder { count: 3 })
            ),
            FolderScanDisposition::OpenFolderFirst
        );
        assert_eq!(
            folder_scan_disposition(true, true, false, Err(FolderScanFailure::LimitExceeded)),
            FolderScanDisposition::OpenFolderLimitExceeded
        );
        assert_eq!(
            folder_scan_disposition(true, true, false, Err(FolderScanFailure::Cancelled)),
            FolderScanDisposition::Discard
        );
        assert_eq!(
            folder_scan_disposition(true, true, false, Err(FolderScanFailure::Other)),
            FolderScanDisposition::OpenFolderFailed
        );
    }

    #[test]
    fn failure_class_mapping_is_exhaustive() {
        assert_eq!(
            folder_scan_failure_class(true, false),
            FolderScanFailure::Cancelled
        );
        assert_eq!(
            folder_scan_failure_class(false, true),
            FolderScanFailure::LimitExceeded
        );
        assert_eq!(
            folder_scan_failure_class(false, false),
            FolderScanFailure::Other
        );
        assert_eq!(
            folder_scan_failure_class(true, true),
            FolderScanFailure::Cancelled
        );
    }

    #[test]
    fn user_messages_are_truthful_and_path_free() {
        assert_eq!(
            folder_scan_user_message(FolderScanDisposition::InstallSelectedOnlyLimitExceeded),
            Some(
                "Folder is too large for safe automatic browsing. Browsing only this file. Use Open Folder to browse the rest.",
            )
        );
        assert_eq!(
            folder_scan_user_message(FolderScanDisposition::InstallSelectedOnlyScanFailed),
            Some(
                "Folder browsing is unavailable. Browsing only this file. Use Open Folder to browse the rest.",
            )
        );
        assert_eq!(
            folder_scan_user_message(FolderScanDisposition::OpenFolderFailed),
            Some("Could not read the selected folder. Try Open Folder again.")
        );
        assert_eq!(
            folder_scan_user_message(FolderScanDisposition::OpenFolderEmpty),
            Some("The selected folder contains no supported images")
        );
        assert_eq!(
            folder_scan_user_message(FolderScanDisposition::InstallScanAt(0)),
            None
        );
        assert_eq!(
            folder_scan_user_message(FolderScanDisposition::InstallScanFirstAfterSelectedMissing),
            None
        );
        assert_eq!(
            missing_selection_recovery_message(true),
            "The selected image is no longer available. Opening the first photo viewr can show."
        );
        assert_eq!(
            missing_selection_recovery_message(false),
            "The selected image is no longer available. The other photos cannot be shown yet."
        );
        assert_eq!(
            missing_selection_notice(&PathBuf::from("keep.jpg")),
            MissingSelectionNotice::Showable
        );
        for raw in [
            "frame.dng",
            "frame.ARW",
            "frame.cr2",
            "frame.CR3",
            "frame.NEF",
            "frame.raf",
            "frame.orf",
            "frame.rw2",
        ] {
            assert_eq!(
                missing_selection_notice(&PathBuf::from(raw)),
                MissingSelectionNotice::WaitForPreview,
                "{raw}"
            );
        }
        assert_eq!(
            missing_selection_notice_text(MissingSelectionNotice::WaitForPreview),
            None
        );
        assert_eq!(
            missing_selection_notice_text(MissingSelectionNotice::Unshowable),
            Some(missing_selection_recovery_message(false))
        );
        for message in [
            folder_scan_user_message(FolderScanDisposition::InstallSelectedOnlyScanFailed),
            folder_scan_user_message(FolderScanDisposition::OpenFolderFailed),
            folder_scan_user_message(FolderScanDisposition::OpenFolderLimitExceeded),
        ]
        .into_iter()
        .flatten()
        {
            assert!(!message.contains('\\'));
            assert!(!message.contains('/'));
        }
    }

    #[test]
    fn parse_clipboard_path_extracts_paths_and_ignores_empty() {
        assert_eq!(parse_clipboard_path(""), ClipboardPathResult::Empty);
        assert_eq!(
            parse_clipboard_path("   \n\t  "),
            ClipboardPathResult::Empty
        );
        assert_eq!(parse_clipboard_path("\"\""), ClipboardPathResult::Empty);
        assert_eq!(parse_clipboard_path("''"), ClipboardPathResult::Empty);

        assert_eq!(
            parse_clipboard_path("  photos/cat.png  "),
            ClipboardPathResult::Path(PathBuf::from("photos/cat.png"))
        );
        assert_eq!(
            parse_clipboard_path("\"/tmp/photos/sunset.jpg\""),
            ClipboardPathResult::Path(PathBuf::from("/tmp/photos/sunset.jpg"))
        );
        assert_eq!(
            parse_clipboard_path("'C:\\Pictures\\vacation'"),
            ClipboardPathResult::Path(PathBuf::from("C:\\Pictures\\vacation"))
        );
        #[cfg(target_os = "windows")]
        assert_eq!(
            parse_clipboard_path("file:///C:/Users/test/img.png"),
            ClipboardPathResult::Path(PathBuf::from("C:/Users/test/img.png"))
        );
        #[cfg(not(target_os = "windows"))]
        assert_eq!(
            parse_clipboard_path("file:///home/user/img.png"),
            ClipboardPathResult::Path(PathBuf::from("/home/user/img.png"))
        );
        #[cfg(not(target_os = "windows"))]
        assert_eq!(
            parse_clipboard_path("file:///home/user/My%20Photos/img.png"),
            ClipboardPathResult::Path(PathBuf::from("/home/user/My Photos/img.png"))
        );
        #[cfg(not(target_os = "windows"))]
        assert_eq!(
            parse_clipboard_path("file://localhost/home/user/My%20Photos/img.png"),
            ClipboardPathResult::Path(PathBuf::from("/home/user/My Photos/img.png"))
        );
        assert_eq!(
            parse_clipboard_path("photos/My%20cat.png"),
            ClipboardPathResult::Path(PathBuf::from("photos/My%20cat.png"))
        );
    }

    #[test]
    fn parse_file_url_handles_case_localhost_and_windows_unc() {
        assert_eq!(
            parse_file_url_path("FILE:///C:/Users/My%20Photos/a.jpg", true),
            Some(PathBuf::from("C:/Users/My Photos/a.jpg"))
        );
        assert_eq!(
            parse_file_url_path("file://localhost/C:/Users/My%20Photos/a.jpg", true),
            Some(PathBuf::from("C:/Users/My Photos/a.jpg"))
        );
        assert_eq!(
            parse_file_url_path("FILE://LOCALHOST/C:/Users/a.jpg", true),
            Some(PathBuf::from("C:/Users/a.jpg"))
        );
        assert_eq!(
            parse_file_url_path("file://fileserver/photos/My%20Trip/a.jpg", true),
            Some(PathBuf::from("\\\\fileserver\\photos\\My Trip\\a.jpg"))
        );
        assert_eq!(
            parse_file_url_path("file:////fileserver/photos/My%20Trip/a.jpg", true),
            Some(PathBuf::from("\\\\fileserver\\photos\\My Trip\\a.jpg"))
        );
        assert_eq!(parse_file_url_path("file://", true), None);
        assert_eq!(parse_file_url_path("file:///", true), None);
        assert_eq!(parse_file_url_path("file://", false), None);
        assert_eq!(parse_clipboard_path("file://"), ClipboardPathResult::Empty);
        assert_eq!(
            parse_file_url_path("file://C:/Users/a.jpg", true),
            Some(PathBuf::from("C:/Users/a.jpg"))
        );
        assert_eq!(
            parse_file_url_path("FILE://localhost/home/user/My%20Photos/a.jpg", false),
            Some(PathBuf::from("/home/user/My Photos/a.jpg"))
        );
        assert_eq!(
            parse_file_url_path("FILE:///home/user/a.jpg", false),
            Some(PathBuf::from("/home/user/a.jpg"))
        );
        assert_eq!(parse_file_url_path("https://example.com/a.jpg", true), None);
    }
}
