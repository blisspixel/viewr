//! Pure lifecycle policy for displayed and persisted image ratings.
//!
//! The event loop owns workers, accepted sources, paths, playlist mutation,
//! disclosure, and UI dispatch. This module owns only deterministic transitions
//! and terminal dispositions derived from immutable facts.

use crate::chrome::RATING_RECOVERY_STATUS;
use crate::locale::{Language, Localized, tr};
use crate::ratings::{
    RatingFilter, RatingObservation, RatingState, RatingWriteCapability, RatingWriteError,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PresentedRatingTransition {
    Retain,
    Replace(RatingState),
    Clear,
}

#[must_use]
pub(crate) const fn next_presented_rating(
    current: RatingState,
    transition: PresentedRatingTransition,
) -> RatingState {
    match transition {
        PresentedRatingTransition::Retain => current,
        PresentedRatingTransition::Replace(rating) => rating,
        PresentedRatingTransition::Clear => RatingState::Loading,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RatingRecoveryTransition {
    Retain,
    MarkUnsettled,
    AcceptSource,
}

#[must_use]
pub(crate) const fn next_rating_recovery_state(
    current: bool,
    transition: RatingRecoveryTransition,
) -> bool {
    match transition {
        RatingRecoveryTransition::Retain => current,
        RatingRecoveryTransition::MarkUnsettled => true,
        RatingRecoveryTransition::AcceptSource => false,
    }
}

#[must_use]
pub(crate) const fn rating_recovery_after_presentation(
    loaded_frame: bool,
    accepted_source: bool,
) -> RatingRecoveryTransition {
    if loaded_frame && accepted_source {
        RatingRecoveryTransition::AcceptSource
    } else {
        RatingRecoveryTransition::Retain
    }
}

#[must_use]
pub(crate) const fn rating_recovery_blocker(unsettled: bool) -> Option<&'static str> {
    if unsettled {
        Some(RATING_RECOVERY_STATUS)
    } else {
        None
    }
}

/// Why a rating key must not write yet.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RatingKeyRefusal {
    /// The selection is still opening, or the image on screen has no source.
    WaitForLoad,
    /// The selection already failed. The image on screen is a different file.
    SelectedFailed,
}

/// Whether the auxiliary job is still computing the presented photo's rating.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RatingObservationStatus {
    Ready,
    Pending,
}

/// Refuse a rating key while the selection is not the presented, source-ready
/// photo or while its initial rating observation is still running. A failed
/// open is not a load still in progress, so it must not reuse the wait sentence
/// or write the photo that stayed on screen.
#[must_use]
pub(crate) const fn rating_key_refusal(
    selected_is_presented: bool,
    presented_source_ready: bool,
    selected_load_failed: bool,
    observation_status: RatingObservationStatus,
) -> Option<RatingKeyRefusal> {
    if !selected_is_presented && selected_load_failed {
        Some(RatingKeyRefusal::SelectedFailed)
    } else if !selected_is_presented
        || !presented_source_ready
        || matches!(observation_status, RatingObservationStatus::Pending)
    {
        Some(RatingKeyRefusal::WaitForLoad)
    } else {
        None
    }
}

/// Catalog sentence for a refused rating key. The failed-open sentence names
/// the file that could not be opened. The name is inserted once.
#[must_use]
pub(crate) fn rating_key_refusal_message(
    language: Language,
    refusal: RatingKeyRefusal,
    selected_name: &str,
) -> Localized {
    match refusal {
        RatingKeyRefusal::WaitForLoad => language.localize(WAIT_FOR_SELECTED_LOAD),
        RatingKeyRefusal::SelectedFailed => {
            language.fill(FAILED_OPEN_RATING, &[("name", selected_name)])
        }
    }
}

const WAIT_FOR_SELECTED_LOAD: &str = "Wait for the selected image to finish loading";
const FAILED_OPEN_RATING: &str = "{name} could not be opened. Move to a photo to rate it.";
const FAILED_OPEN_RATING_SHORT: &str = tr!("Move to a photo to rate it.");

/// Shorter failed-open rating notice. The open status already names the file,
/// so this sentence is only the instruction. The strip uses it when the full
/// sentence does not fit in two lines. The full sentence stays the tooltip
/// and the accessible value.
#[must_use]
pub(crate) fn failed_open_rating_short_message(language: Language) -> Localized {
    language.localize(FAILED_OPEN_RATING_SHORT)
}

/// A disclosed write remains valid only while both the requested selection and
/// the last presented frame still identify its captured path.
#[must_use]
pub(crate) const fn rating_write_target_is_current(
    selected_matches: bool,
    presented_matches: bool,
) -> bool {
    selected_matches && presented_matches
}

/// What a settled rating write does to the view. Browsing may have moved on
/// while the write ran, so the written file can be on screen, selected, both,
/// or neither.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SettledWriteView {
    /// The written file is on screen and selected: adopt the settled source and
    /// reload its details.
    AdoptPresented,
    /// The written file stays on screen while another image loads: adopt the
    /// settled source and leave details to the incoming image.
    AdoptBehindIncoming,
    /// The written file was selected again while its write ran, and that load
    /// began from the file or cache before the write settled. It restarts from
    /// the settled file.
    ReloadSelected,
    /// Browsing moved on: only the folder's record of the file changes.
    FolderOnly,
}

#[must_use]
pub(crate) const fn settled_write_view(
    presented_is_written: bool,
    selected_is_written: bool,
    selected_load_pending: bool,
) -> SettledWriteView {
    if selected_is_written && selected_load_pending {
        SettledWriteView::ReloadSelected
    } else if presented_is_written && selected_is_written {
        SettledWriteView::AdoptPresented
    } else if presented_is_written {
        SettledWriteView::AdoptBehindIncoming
    } else {
        SettledWriteView::FolderOnly
    }
}

/// The next catalog index after an accepted rating, without wrapping.
///
/// A photo that remains in the projection steps to the following entry. A
/// photo that just left the projection steps to the next entry that remains.
/// The last photo, and a photo with nothing after it, stay put.
#[must_use]
pub(crate) fn catalog_index_after_accepted_rating(
    projection: &[usize],
    current: usize,
) -> Option<usize> {
    match projection.binary_search(&current) {
        Ok(position) => projection.get(position.saturating_add(1)).copied(),
        Err(insertion) => projection.get(insertion).copied(),
    }
}

/// Advance only from an accepted write of the photo that is still selected.
/// The first-rating disclosure never reaches this gate, and a collage keeps
/// its own navigation.
#[must_use]
pub(crate) const fn should_advance_after_rating(
    enabled: bool,
    written_file_still_selected: bool,
    collage_active: bool,
) -> bool {
    enabled && written_file_still_selected && !collage_active
}

/// Catalog index to open after an accepted write, or none when advance is off.
#[must_use]
pub(crate) fn next_index_after_accepted_rating(
    enabled: bool,
    written_file_still_selected: bool,
    collage_active: bool,
    projection: &[usize],
    current: Option<usize>,
) -> Option<usize> {
    if !should_advance_after_rating(enabled, written_file_still_selected, collage_active) {
        return None;
    }
    catalog_index_after_accepted_rating(projection, current?)
}

/// A successful rating sentence names the written file. Show it while that
/// file is still on screen or is the file being reloaded. A view that has
/// already moved on keeps the folder record and does not borrow the sentence.
#[must_use]
pub(crate) const fn show_settled_rating_outcome(view: SettledWriteView) -> bool {
    !matches!(view, SettledWriteView::FolderOnly)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RatingDiscoveryTransition {
    Apply,
    Start,
    KeepRunning,
    CancelAndApply,
}

#[must_use]
pub(crate) const fn rating_discovery_transition(
    filter: RatingFilter,
    worker_active: bool,
    has_loading_ratings: bool,
) -> RatingDiscoveryTransition {
    if matches!(filter, RatingFilter::All) || !has_loading_ratings {
        if worker_active {
            RatingDiscoveryTransition::CancelAndApply
        } else {
            RatingDiscoveryTransition::Apply
        }
    } else if worker_active {
        RatingDiscoveryTransition::KeepRunning
    } else {
        RatingDiscoveryTransition::Start
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum RatingWriteTerminal<T> {
    Completed(Result<T, RatingWriteError>),
    Disconnected,
}

pub(crate) fn reconcile_rating_write<T>(
    terminal: RatingWriteTerminal<T>,
    worker_panicked: bool,
) -> Result<T, RatingWriteError> {
    if worker_panicked {
        return Err(RatingWriteError::RecoveryFailed);
    }
    match terminal {
        RatingWriteTerminal::Completed(result) => result,
        RatingWriteTerminal::Disconnected => Err(RatingWriteError::RecoveryFailed),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RatingCloseDisposition {
    StayOpen,
    Exit,
}

#[must_use]
pub(crate) const fn rating_close_disposition(
    close_requested: bool,
    terminal_error: Option<RatingWriteError>,
) -> RatingCloseDisposition {
    if close_requested && !matches!(terminal_error, Some(RatingWriteError::RecoveryFailed)) {
        RatingCloseDisposition::Exit
    } else {
        RatingCloseDisposition::StayOpen
    }
}

/// Path-free guidance after the auxiliary details worker endpoint is lost.
#[must_use]
pub(crate) fn auxiliary_disconnect_message(language: Language) -> &'static str {
    language.text(AUXILIARY_DISCONNECT)
}

/// Catalog keys for rating copy. `every_rating_message_is_cataloged` holds them.
const AUXILIARY_DISCONNECT: &str = "Image details, animation, and rating reading stopped unexpectedly. Close and reopen viewr before continuing.";
const READ_ONLY_FORMAT: &str =
    "This image's rating is read-only in viewr. The file was not changed.";
const UNSUPPORTED_METADATA: &str =
    "This image has unsupported rating metadata. The file was not changed.";
const UNREADABLE_METADATA: &str =
    "viewr could not read this image's rating safely. The file was not changed.";
const SOURCE_CHANGED: &str = "The image changed on disk before the rating could be saved. Press F5 to reload, then try again.";
const PERMISSION_DENIED: &str = "Could not save the rating because the image or its folder is read-only. The previous rating is unchanged.";
const WRITE_FAILED: &str = "Could not save the rating safely. The previous rating is unchanged.";
const VERIFICATION_RESTORED: &str =
    "The rating update could not be verified. The original image was restored.";
const RECOVERY_FAILED: &str = "The rating update could not be verified or restored. Stop editing this image and restore it from a trusted backup.";

/// Rating observation forced after auxiliary endpoint loss.
#[must_use]
pub(crate) const fn rating_after_auxiliary_disconnect() -> RatingObservation {
    RatingObservation {
        state: RatingState::Unreadable,
        capability: RatingWriteCapability::ObservationFailed,
    }
}

/// Path-free user message for a terminal rating write failure.
#[must_use]
pub(crate) fn rating_write_failure_message(
    language: Language,
    error: RatingWriteError,
) -> &'static str {
    language.text(write_failure_source(error))
}

const fn write_failure_source(error: RatingWriteError) -> &'static str {
    match error {
        RatingWriteError::ReadOnlyFormat => READ_ONLY_FORMAT,
        RatingWriteError::UnsupportedMetadata => UNSUPPORTED_METADATA,
        RatingWriteError::UnreadableMetadata => UNREADABLE_METADATA,
        RatingWriteError::SourceChanged => SOURCE_CHANGED,
        RatingWriteError::PermissionDenied => PERMISSION_DENIED,
        RatingWriteError::WriteFailed => WRITE_FAILED,
        RatingWriteError::VerificationRestored => VERIFICATION_RESTORED,
        RatingWriteError::RecoveryFailed => RECOVERY_FAILED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locale::is_cataloged;
    use crate::ratings::Rating;

    /// Assertions state the English copy, so the seam is called with it.
    const EN: Language = Language::English;
    const TRANSLATED: [Language; 3] = [Language::Spanish, Language::French, Language::German];

    /// Every rating message this seam owns has all four languages.
    ///
    /// The two shared status strings come from `chrome` and are cataloged
    /// with that seam.
    #[test]
    fn every_rating_message_is_cataloged() {
        let mut sources = vec![
            AUXILIARY_DISCONNECT,
            WAIT_FOR_SELECTED_LOAD,
            FAILED_OPEN_RATING,
            FAILED_OPEN_RATING_SHORT,
        ];
        sources.extend(WRITE_ERRORS.map(write_failure_source));
        let missing: Vec<_> = sources
            .into_iter()
            .filter(|source| !is_cataloged(source))
            .collect();
        assert!(missing.is_empty(), "uncataloged rating copy: {missing:?}");
    }

    /// A rating failure says whether the file changed, in the user's language.
    #[test]
    fn rating_failure_copy_is_translated() {
        for language in TRANSLATED {
            assert_ne!(
                auxiliary_disconnect_message(language),
                auxiliary_disconnect_message(EN)
            );
            for error in WRITE_ERRORS {
                assert_ne!(
                    rating_write_failure_message(language, error),
                    rating_write_failure_message(EN, error),
                    "{language:?} fell back to English for {error:?}"
                );
            }
        }
    }

    const WRITE_ERRORS: [RatingWriteError; 8] = [
        RatingWriteError::ReadOnlyFormat,
        RatingWriteError::UnsupportedMetadata,
        RatingWriteError::UnreadableMetadata,
        RatingWriteError::SourceChanged,
        RatingWriteError::PermissionDenied,
        RatingWriteError::WriteFailed,
        RatingWriteError::VerificationRestored,
        RatingWriteError::RecoveryFailed,
    ];

    #[test]
    fn rating_key_names_a_failed_open_and_waits_only_while_loading() {
        use super::RatingObservationStatus::{Pending, Ready};

        let name = "b_raw.dng";
        assert_eq!(
            rating_key_refusal(true, true, true, Ready),
            None,
            "a presented photo with a source can still be rated"
        );
        assert_eq!(
            rating_key_refusal(true, true, false, Pending),
            Some(RatingKeyRefusal::WaitForLoad),
            "pending auxiliary rating observation must wait instead of reporting unsafe source"
        );
        assert_eq!(
            rating_key_refusal(true, false, false, Ready),
            Some(RatingKeyRefusal::WaitForLoad)
        );
        assert_eq!(
            rating_key_refusal(false, true, false, Ready),
            Some(RatingKeyRefusal::WaitForLoad)
        );
        assert_eq!(
            rating_key_refusal(false, true, true, Ready),
            Some(RatingKeyRefusal::SelectedFailed)
        );
        assert_eq!(
            rating_key_refusal(false, false, true, Ready),
            Some(RatingKeyRefusal::SelectedFailed)
        );
        assert_eq!(
            rating_key_refusal(false, true, true, Pending),
            Some(RatingKeyRefusal::SelectedFailed)
        );

        let waiting = rating_key_refusal_message(EN, RatingKeyRefusal::WaitForLoad, name);
        assert_eq!(
            waiting.as_str(),
            "Wait for the selected image to finish loading"
        );
        assert!(!waiting.as_str().contains(name));

        let failed = rating_key_refusal_message(EN, RatingKeyRefusal::SelectedFailed, name);
        assert_eq!(
            failed.as_str(),
            "b_raw.dng could not be opened. Move to a photo to rate it."
        );
        let braces = rating_key_refusal_message(EN, RatingKeyRefusal::SelectedFailed, "{name}");
        assert_eq!(
            braces.as_str(),
            "{name} could not be opened. Move to a photo to rate it."
        );

        for language in TRANSLATED {
            let text = rating_key_refusal_message(language, RatingKeyRefusal::SelectedFailed, name);
            assert_ne!(text.as_str(), failed.as_str());
            assert!(text.as_str().contains(name), "{language:?}: {text:?}");
            assert!(
                !text.as_str().contains("{name}"),
                "{language:?} left a placeholder: {text:?}"
            );
        }

        let pseudo =
            rating_key_refusal_message(Language::Pseudo, RatingKeyRefusal::SelectedFailed, name);
        let (open, close) = crate::locale::PSEUDO_MARKS;
        assert!(pseudo.as_str().contains(name));
        assert!(pseudo.as_str().contains(open));
        assert!(pseudo.as_str().contains(close));
        assert!(!pseudo.as_str().contains("{name}"));

        let short = failed_open_rating_short_message(EN);
        assert_eq!(short.as_str(), "Move to a photo to rate it.");
        assert!(!short.as_str().contains(name));
        assert!(!short.as_str().contains("{name}"));
        for language in TRANSLATED {
            let text = failed_open_rating_short_message(language);
            assert_ne!(text.as_str(), short.as_str());
            assert!(!text.as_str().contains(name), "{language:?}: {text:?}");
            assert!(
                !text.as_str().contains("{name}"),
                "{language:?} left a placeholder: {text:?}"
            );
        }
        let pseudo_short = failed_open_rating_short_message(Language::Pseudo);
        assert!(pseudo_short.as_str().contains(open));
        assert!(pseudo_short.as_str().contains(close));
        assert!(!pseudo_short.as_str().contains(name));
        assert!(!pseudo_short.as_str().contains("{name}"));
    }

    #[test]
    fn presented_rating_transitions_preserve_last_good_state_until_replacement() {
        let current = RatingState::Rated(Rating::new(4).unwrap());

        assert_eq!(
            next_presented_rating(current, PresentedRatingTransition::Retain),
            current
        );
        assert_eq!(
            next_presented_rating(current, PresentedRatingTransition::Clear),
            RatingState::Loading
        );
        assert_eq!(
            next_presented_rating(
                current,
                PresentedRatingTransition::Replace(RatingState::Unrated)
            ),
            RatingState::Unrated
        );
    }

    #[test]
    fn recovery_transition_exhausts_current_and_requested_states() {
        let cases = [
            (false, RatingRecoveryTransition::Retain, false),
            (true, RatingRecoveryTransition::Retain, true),
            (false, RatingRecoveryTransition::MarkUnsettled, true),
            (true, RatingRecoveryTransition::MarkUnsettled, true),
            (false, RatingRecoveryTransition::AcceptSource, false),
            (true, RatingRecoveryTransition::AcceptSource, false),
        ];

        for (current, transition, expected) in cases {
            assert_eq!(next_rating_recovery_state(current, transition), expected);
        }
    }

    #[test]
    fn rating_write_target_requires_selected_and_presented_path_matches() {
        let cases = [
            (false, false, false),
            (false, true, false),
            (true, false, false),
            (true, true, true),
        ];

        for (selected_matches, presented_matches, expected) in cases {
            assert_eq!(
                rating_write_target_is_current(selected_matches, presented_matches),
                expected
            );
        }
    }

    #[test]
    fn only_a_loaded_frame_with_an_accepted_source_clears_recovery() {
        let cases = [
            (false, false, RatingRecoveryTransition::Retain),
            (false, true, RatingRecoveryTransition::Retain),
            (true, false, RatingRecoveryTransition::Retain),
            (true, true, RatingRecoveryTransition::AcceptSource),
        ];

        for (loaded_frame, accepted_source, expected) in cases {
            assert_eq!(
                rating_recovery_after_presentation(loaded_frame, accepted_source),
                expected
            );
        }
    }

    #[test]
    fn recovery_blocker_uses_the_canonical_exact_guidance() {
        assert_eq!(rating_recovery_blocker(false), None);
        assert_eq!(rating_recovery_blocker(true), Some(RATING_RECOVERY_STATUS));
        assert_eq!(
            RATING_RECOVERY_STATUS,
            "Rating update is not settled. Restore this image from a trusted backup, then press F5 to reload."
        );
    }

    #[test]
    fn auxiliary_disconnect_copy_requires_a_restart_without_promising_success() {
        let message = auxiliary_disconnect_message(EN);
        assert!(message.contains("Close and reopen viewr"));
        assert!(message.contains("rating"));
        assert!(!message.contains("recover"));
        assert_eq!(
            rating_after_auxiliary_disconnect(),
            RatingObservation {
                state: RatingState::Unreadable,
                capability: RatingWriteCapability::ObservationFailed,
            }
        );
    }

    #[test]
    fn rating_write_failure_copy_is_exhaustive_and_path_free() {
        for error in WRITE_ERRORS {
            let message = rating_write_failure_message(EN, error);
            assert_ne!(message, "");
            assert!(!message.contains('\\'));
            assert!(!message.contains('/'));
            assert!(!message.contains('\n'));
        }
        assert_eq!(
            rating_write_failure_message(EN, RatingWriteError::WriteFailed),
            "Could not save the rating safely. The previous rating is unchanged."
        );
    }

    #[test]
    fn discovery_transition_exhausts_filter_worker_and_loading_state() {
        let all_cases = [
            (false, false, RatingDiscoveryTransition::Apply),
            (true, false, RatingDiscoveryTransition::CancelAndApply),
            (false, true, RatingDiscoveryTransition::Apply),
            (true, true, RatingDiscoveryTransition::CancelAndApply),
        ];
        for (worker_active, has_loading_ratings, expected) in all_cases {
            assert_eq!(
                rating_discovery_transition(RatingFilter::All, worker_active, has_loading_ratings),
                expected
            );
        }

        let threshold_cases = [
            (false, false, RatingDiscoveryTransition::Apply),
            (true, false, RatingDiscoveryTransition::CancelAndApply),
            (false, true, RatingDiscoveryTransition::Start),
            (true, true, RatingDiscoveryTransition::KeepRunning),
        ];
        for value in 1..=5 {
            let filter = RatingFilter::AtLeast(Rating::new(value).unwrap());
            for (worker_active, has_loading_ratings, expected) in threshold_cases {
                assert_eq!(
                    rating_discovery_transition(filter, worker_active, has_loading_ratings),
                    expected
                );
            }
        }
        assert_eq!(
            rating_discovery_transition(RatingFilter::Unrated, false, true),
            RatingDiscoveryTransition::Start
        );
    }

    #[test]
    fn accepted_rating_advances_inside_the_projection_and_does_not_wrap() {
        let projection = [0, 2, 4];
        assert_eq!(catalog_index_after_accepted_rating(&projection, 0), Some(2));
        assert_eq!(catalog_index_after_accepted_rating(&projection, 2), Some(4));
        assert_eq!(catalog_index_after_accepted_rating(&projection, 4), None);
        assert_eq!(catalog_index_after_accepted_rating(&projection, 1), Some(2));
        assert_eq!(catalog_index_after_accepted_rating(&projection, 5), None);
        assert_eq!(catalog_index_after_accepted_rating(&[], 0), None);
        assert!(should_advance_after_rating(true, true, false));
        assert!(!should_advance_after_rating(false, true, false));
        assert!(!should_advance_after_rating(true, false, false));
        assert!(!should_advance_after_rating(true, true, true));
        assert_eq!(
            next_index_after_accepted_rating(true, true, false, &projection, Some(2)),
            Some(4)
        );
        assert_eq!(
            next_index_after_accepted_rating(true, true, false, &projection, Some(4)),
            None
        );
        assert_eq!(
            next_index_after_accepted_rating(false, true, false, &projection, Some(0)),
            None
        );
        assert_eq!(
            next_index_after_accepted_rating(true, false, false, &projection, Some(0)),
            None
        );
        assert_eq!(
            next_index_after_accepted_rating(true, true, true, &projection, Some(0)),
            None
        );
        assert_eq!(
            next_index_after_accepted_rating(true, true, false, &projection, None),
            None
        );
    }

    #[test]
    fn terminal_writer_reconciliation_preserves_proven_results_only() {
        assert_eq!(
            reconcile_rating_write(RatingWriteTerminal::Completed(Ok(7_u8)), false),
            Ok(7)
        );
        for error in WRITE_ERRORS {
            assert_eq!(
                reconcile_rating_write::<u8>(RatingWriteTerminal::Completed(Err(error)), false),
                Err(error)
            );
        }
        assert_eq!(
            reconcile_rating_write(RatingWriteTerminal::Completed(Ok(7_u8)), true),
            Err(RatingWriteError::RecoveryFailed)
        );
        assert_eq!(
            reconcile_rating_write::<u8>(
                RatingWriteTerminal::Completed(Err(RatingWriteError::WriteFailed)),
                true
            ),
            Err(RatingWriteError::RecoveryFailed)
        );
        for worker_panicked in [false, true] {
            assert_eq!(
                reconcile_rating_write::<u8>(RatingWriteTerminal::Disconnected, worker_panicked),
                Err(RatingWriteError::RecoveryFailed)
            );
        }
    }

    #[test]
    fn close_disposition_exhausts_requests_and_terminal_results() {
        assert_eq!(
            rating_close_disposition(false, None),
            RatingCloseDisposition::StayOpen
        );
        assert_eq!(
            rating_close_disposition(true, None),
            RatingCloseDisposition::Exit
        );

        let requested_cases = [
            (
                RatingWriteError::ReadOnlyFormat,
                RatingCloseDisposition::Exit,
            ),
            (
                RatingWriteError::UnsupportedMetadata,
                RatingCloseDisposition::Exit,
            ),
            (
                RatingWriteError::UnreadableMetadata,
                RatingCloseDisposition::Exit,
            ),
            (
                RatingWriteError::SourceChanged,
                RatingCloseDisposition::Exit,
            ),
            (
                RatingWriteError::PermissionDenied,
                RatingCloseDisposition::Exit,
            ),
            (RatingWriteError::WriteFailed, RatingCloseDisposition::Exit),
            (
                RatingWriteError::VerificationRestored,
                RatingCloseDisposition::Exit,
            ),
            (
                RatingWriteError::RecoveryFailed,
                RatingCloseDisposition::StayOpen,
            ),
        ];
        for (error, expected) in requested_cases {
            assert_eq!(rating_close_disposition(true, Some(error)), expected);
        }
        for error in WRITE_ERRORS {
            assert_eq!(
                rating_close_disposition(false, Some(error)),
                RatingCloseDisposition::StayOpen
            );
        }
    }

    #[test]
    fn a_settled_write_never_leaves_a_pre_write_load_of_its_file_running() {
        use super::{SettledWriteView, settled_write_view};
        // Selected again while the write ran, with or without the old frame
        // still on screen: the load may hold the pre-write source.
        for presented in [false, true] {
            assert_eq!(
                settled_write_view(presented, true, true),
                SettledWriteView::ReloadSelected
            );
        }
        assert_eq!(
            settled_write_view(true, true, false),
            SettledWriteView::AdoptPresented
        );
        assert_eq!(
            settled_write_view(true, false, true),
            SettledWriteView::AdoptBehindIncoming
        );
        assert_eq!(
            settled_write_view(true, false, false),
            SettledWriteView::AdoptBehindIncoming
        );
        for pending in [false, true] {
            assert_eq!(
                settled_write_view(false, false, pending),
                SettledWriteView::FolderOnly
            );
        }
        assert_eq!(
            settled_write_view(false, true, false),
            SettledWriteView::FolderOnly,
            "a settled presentation of the written file already verified its source"
        );
    }

    #[test]
    fn a_rating_outcome_stays_with_the_written_file() {
        use super::{SettledWriteView, show_settled_rating_outcome};

        assert!(show_settled_rating_outcome(
            SettledWriteView::AdoptPresented
        ));
        assert!(show_settled_rating_outcome(
            SettledWriteView::AdoptBehindIncoming
        ));
        assert!(show_settled_rating_outcome(
            SettledWriteView::ReloadSelected
        ));
        assert!(!show_settled_rating_outcome(SettledWriteView::FolderOnly));
    }
}
