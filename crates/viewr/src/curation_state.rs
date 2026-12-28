//! Pure lifecycle policy for source-removing curation operations.
//!
//! The event loop owns workers, paths, playlist state, and recovery application.
//! This module owns queue policy, recovery priority, close decisions, and
//! user-facing status derived from immutable facts.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::curate::{GuardedActionError, TrashFailure, TrashRestoreError};
use crate::locale::{Language, Localized, tr};

/// Catalog keys for the copy this seam composes.
///
/// Every entry is an English source string in `locale`, proven by
/// `every_curation_message_is_cataloged`. Counts, file names, and platform
/// error text are substituted after translation so each language decides where
/// they belong in the sentence.
mod key {
    pub(super) const TRASH_RECOVERY: &str = "Move to Trash stopped unexpectedly. The file may have moved. Review the folder and system Trash, then close and reopen viewr before trying another destructive action.";
    pub(super) const PERMANENT_DELETE_RECOVERY: &str = "Permanent delete stopped unexpectedly. The file may have been deleted. Review the folder, then close and reopen viewr before trying another destructive action.";
    pub(super) const RESTORE_RECOVERY: &str = "Trash restore stopped unexpectedly. Some files may have restored. Undo receipts were kept; review the folder and system Trash, then retry U before moving more files to Trash.";

    pub(super) const ONE_FILE: &str = "{count} file";
    pub(super) const MANY_FILES: &str = "{count} files";

    pub(super) const MOVING_TO_TRASH: &str = "Moving {files} to Trash...";
    pub(super) const FINISHING_TRASH: &str =
        "Finishing move to Trash for {files} before closing...";
    pub(super) const DELETING: &str = "Permanently deleting {files}...";
    pub(super) const FINISHING_DELETE: &str =
        "Finishing permanent delete for {files} before closing...";
    pub(super) const RESTORING: &str = "Restoring {files} from Trash...";
    pub(super) const FINISHING_RESTORE: &str =
        "Finishing Trash restore for {files} before closing...";

    pub(super) const TRASH_CHANGED: &str = "This file changed after it was displayed. Reload it before moving it to Trash. Nothing was moved.";
    pub(super) const DELETE_CHANGED: &str = "This file changed after it was displayed. Reload it before deleting it. Nothing was deleted.";
    pub(super) const TRASH_MISSING: &str = "This file is no longer available. Nothing was moved.";
    pub(super) const DELETE_MISSING: &str =
        "This file is no longer available. Nothing was deleted.";
    pub(super) const TRASH_UNSUPPORTED: &str = "This filesystem entry cannot be safely moved from the displayed source. Nothing was moved.";
    pub(super) const DELETE_UNSUPPORTED: &str = "This filesystem entry cannot be safely deleted from the displayed source. Nothing was deleted.";
    pub(super) const TRASH_UNAVAILABLE: &str =
        "Safe file identity could not be verified. Nothing was moved.";
    pub(super) const DELETE_UNAVAILABLE: &str =
        "Safe file identity could not be verified. Nothing was deleted.";
    pub(super) const TRASH_VOLUME: &str = "Trash is unavailable on this volume. Check the volume in your file manager. Nothing was moved.";
    pub(super) const TRASH_DENIED: &str =
        "Check write access to the folder and Trash, then try again. Nothing was moved.";
    pub(super) const TRASH_BUSY: &str =
        "The file is busy. Close it in other apps and try again. Nothing was moved.";
    pub(super) const TRASH_SOURCE_MISSING: &str =
        "The file is missing. Reopen the folder to check its contents. Nothing was moved.";
    pub(super) const TRASH_FAILED: &str = "Trash failed: {error}. Nothing was moved.";
    pub(super) const DELETE_FAILED: &str = "Delete failed: {error}. Nothing was deleted.";

    pub(super) const TRASHED_WITH_UNDO: &str = "Moved to Trash. Undo with U.";
    pub(super) const TRASHED_PRIOR_UNDO_KEPT: &str = "Moved to Trash, but U is unavailable for this move. Use the system Trash; U still restores the previous Trash action.";
    pub(super) const TRASHED_WITHOUT_UNDO: &str =
        "Moved to Trash, but U is unavailable for this move. Use the system Trash for recovery.";

    pub(super) const DELETE_PERMANENTLY: &str = "Delete permanently";
    pub(super) const MOSAIC_TRASH_UNREADY: &str =
        "Wait for this photo to finish opening before moving it to Trash";
    pub(super) const MOSAIC_DELETE_UNREADY: &str =
        "Wait for this photo to finish opening before permanently deleting it";
    pub(super) const LOAD_FAILED_TRASH_UNREADY: &str =
        "Reload or open another image before moving it to Trash";
    pub(super) const LOAD_FAILED_DELETE_UNREADY: &str =
        "Reload or open another image before permanently deleting it";
    pub(super) const SELECTED_TRASH_UNREADY: &str =
        "Wait for the selected image to finish opening before moving it to Trash";
    pub(super) const SELECTED_DELETE_UNREADY: &str =
        "Wait for the selected image to finish opening before permanently deleting it";
    pub(super) const DELETE_CONFIRMATION: &str = "Delete \"{name}\" forever?\n\nThis skips the system Trash and cannot be undone from viewr.";
    pub(super) const DELETED_PRIOR_UNDO_KEPT: &str = "Permanently deleted \"{name}\". This cannot be undone; U still restores the previous Trash action.";
    pub(super) const DELETED: &str = "Permanently deleted \"{name}\". This cannot be undone.";

    pub(super) const RESTORE_OCCUPIED: &str = "Restore blocked: The original folder already contains an item with that name. Move or rename it, then retry with U.";
    pub(super) const RESTORE_DENIED: &str =
        "Restore blocked: Access was denied. Check permissions, then retry with U.";
    pub(super) const RESTORE_FAILED: &str =
        "Restore failed: The operating system could not restore the file. Retry with U.";
    pub(super) const RESTORE_GONE: &str =
        "The exact item is no longer in the system Trash. No retry remains in viewr.";
    pub(super) const RESTORE_AMBIGUOUS: &str =
        "The exact Trash receipt is ambiguous. Use the system Trash; no retry remains in viewr.";
    pub(super) const RESTORE_UNSUPPORTED: &str = "In-app restore is unsupported on this platform. Use the system Trash; no retry remains in viewr.";
    pub(super) const RESTORE_INVALID_RECEIPT: &str =
        "The exact Trash receipt is unavailable. Use the system Trash; no retry remains in viewr.";
    pub(super) const RESTORE_FAILED_TERMINAL: &str = "Restore failed. No retry remains in viewr.";

    pub(super) const RESTORED_FILES: &str = "Restored {files}";
    pub(super) const NOTHING_RESTORED: &str = "Nothing restored";
    pub(super) const REOPEN_FOLDER: &str = "reopen the source folder to refresh its view";
    pub(super) const RESTORED_OUTSIDE_VIEW: &str = "{restored}; {reopen}";
    pub(super) const RESTORE_CLAUSE_SEPARATOR: &str = "; ";
    pub(super) const CAN_RETRY: &str = "{files} can retry with U";
    pub(super) const NEEDS_RESOLUTION_ONE: &str =
        "{files} needs the blocking condition resolved, then U can retry";
    pub(super) const NEEDS_RESOLUTION_MANY: &str =
        "{files} need the blocking condition resolved, then U can retry";
    pub(super) const NEEDS_REVIEW_ONE: &str = "{files} requires system Trash review";
    pub(super) const NEEDS_REVIEW_MANY: &str = "{files} require system Trash review";
    pub(super) const TERMINAL_ONE: &str = "{files} is no longer available for in-app restore";
    pub(super) const TERMINAL_MANY: &str = "{files} are no longer available for in-app restore";

    /// Complete copy surface, for the catalog coverage test.
    #[cfg(test)]
    pub(super) const ALL: &[&str] = &[
        TRASH_RECOVERY,
        PERMANENT_DELETE_RECOVERY,
        RESTORE_RECOVERY,
        ONE_FILE,
        MANY_FILES,
        MOVING_TO_TRASH,
        FINISHING_TRASH,
        DELETING,
        FINISHING_DELETE,
        RESTORING,
        FINISHING_RESTORE,
        TRASH_CHANGED,
        DELETE_CHANGED,
        TRASH_MISSING,
        DELETE_MISSING,
        TRASH_UNSUPPORTED,
        DELETE_UNSUPPORTED,
        TRASH_UNAVAILABLE,
        DELETE_UNAVAILABLE,
        TRASH_VOLUME,
        TRASH_DENIED,
        TRASH_BUSY,
        TRASH_SOURCE_MISSING,
        TRASH_FAILED,
        DELETE_FAILED,
        TRASHED_WITH_UNDO,
        TRASHED_PRIOR_UNDO_KEPT,
        TRASHED_WITHOUT_UNDO,
        DELETE_PERMANENTLY,
        MOSAIC_TRASH_UNREADY,
        MOSAIC_DELETE_UNREADY,
        LOAD_FAILED_TRASH_UNREADY,
        LOAD_FAILED_DELETE_UNREADY,
        SELECTED_TRASH_UNREADY,
        SELECTED_DELETE_UNREADY,
        DELETE_CONFIRMATION,
        DELETED_PRIOR_UNDO_KEPT,
        DELETED,
        RESTORE_OCCUPIED,
        RESTORE_DENIED,
        RESTORE_FAILED,
        RESTORE_GONE,
        RESTORE_AMBIGUOUS,
        RESTORE_UNSUPPORTED,
        RESTORE_INVALID_RECEIPT,
        RESTORE_FAILED_TERMINAL,
        RESTORED_FILES,
        NOTHING_RESTORED,
        REOPEN_FOLDER,
        RESTORED_OUTSIDE_VIEW,
        RESTORE_CLAUSE_SEPARATOR,
        CAN_RETRY,
        NEEDS_RESOLUTION_ONE,
        NEEDS_RESOLUTION_MANY,
        NEEDS_REVIEW_ONE,
        NEEDS_REVIEW_MANY,
        TERMINAL_ONE,
        TERMINAL_MANY,
    ];
}

const RECOVERY_PRIORITY: [CurationKind; 3] = [
    CurationKind::PermanentDelete,
    CurationKind::Trash,
    CurationKind::Restore,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CurationKind {
    Trash,
    PermanentDelete,
    Restore,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct CurationRecovery {
    /// A pending review also retains the number of abandoned moves, since
    /// the durable warning takes priority over transient notifications.
    trash_abandoned: Option<usize>,
    permanent_delete: bool,
    restore: bool,
}

impl CurationRecovery {
    pub(crate) fn record(&mut self, kind: CurationKind, abandoned: usize) {
        match kind {
            CurationKind::Trash => self.trash_abandoned = Some(abandoned),
            CurationKind::PermanentDelete => self.permanent_delete = true,
            CurationKind::Restore => self.restore = true,
        }
    }

    /// A provider may lose contact after accepting a move. A folder scan
    /// can repair membership but cannot prove the fate of the Trash item.
    #[must_use]
    pub(crate) fn record_trash_failure(
        &mut self,
        error: &GuardedActionError,
        abandoned: usize,
    ) -> TrashDrain {
        if matches!(error, GuardedActionError::Trash(TrashFailure::Uncertain)) {
            self.record(CurationKind::Trash, abandoned);
            TrashDrain::Unknown
        } else {
            TrashDrain::MoveFailed
        }
    }

    pub(crate) fn clear(&mut self, kind: CurationKind) {
        match kind {
            CurationKind::Trash => self.trash_abandoned = None,
            CurationKind::PermanentDelete => self.permanent_delete = false,
            CurationKind::Restore => self.restore = false,
        }
    }

    #[must_use]
    pub(crate) const fn contains(self, kind: CurationKind) -> bool {
        match kind {
            CurationKind::Trash => self.trash_abandoned.is_some(),
            CurationKind::PermanentDelete => self.permanent_delete,
            CurationKind::Restore => self.restore,
        }
    }

    #[must_use]
    pub(crate) fn source_removal_preflight(self, language: Language) -> Option<&'static str> {
        self.highest_risk()
            .map(|kind| curation_recovery_message(language, kind))
    }

    #[must_use]
    pub(crate) fn status(self, language: Language) -> Option<String> {
        let kind = self.highest_risk()?;
        let failure = Localized::from_translated_seam(curation_recovery_message(language, kind));
        let abandoned = if kind == CurationKind::Trash {
            self.trash_abandoned.unwrap_or_default()
        } else {
            0
        };
        Some(queued_trash_abandoned_message(language, failure, abandoned).into_string())
    }

    fn highest_risk(self) -> Option<CurationKind> {
        RECOVERY_PRIORITY
            .into_iter()
            .find(|kind| self.contains(*kind))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CurationTerminalState {
    Succeeded,
    NeedsAttention,
}

/// Local, opt-in measurement independent of worker settlement. A newer load
/// invalidates both samples, even when it revisits the same photo.
pub(crate) struct TrashFrameTiming {
    started: Instant,
    generation: u64,
    first: Option<Duration>,
    peak_bytes: usize,
}

impl TrashFrameTiming {
    pub(crate) fn start(started: Instant, generation: u64, retained_bytes: usize) -> Self {
        Self {
            started,
            generation,
            first: None,
            peak_bytes: retained_bytes,
        }
    }

    /// A winning prefetch cancels the foreground decode for this same
    /// successor. Follow that one generation change, never an intervening load.
    pub(crate) fn selected_prefetch_won(&mut self, foreground_generation: u64) {
        if self.generation == foreground_generation {
            self.generation = foreground_generation.wrapping_add(1);
        }
    }

    /// A missing sample is a retained old frame or a blank canvas. A false
    /// sample is the successor at reduced IDCT resolution.
    pub(crate) fn observe(
        active: &mut Option<Self>,
        generation: u64,
        presented_full: Option<bool>,
        retained_bytes: usize,
        now: Instant,
    ) -> Option<String> {
        let timing = active.as_mut()?;
        if generation != timing.generation {
            *active = None;
            return None;
        }
        timing.peak_bytes = timing.peak_bytes.max(retained_bytes);
        let full = presented_full?;
        let elapsed = now.saturating_duration_since(timing.started);
        let first = *timing.first.get_or_insert(elapsed);
        if !full {
            return None;
        }
        let report = format!(
            "trash frame: first_us={}, full_us={}, peak_rgba_bytes={}",
            first.as_micros(),
            elapsed.as_micros(),
            timing.peak_bytes
        );
        *active = None;
        Some(report)
    }
}

/// One contiguous run of accepted Trash moves. No file or receipt identity.
pub(crate) struct TrashTiming {
    first: Instant,
    accepted: usize,
    peak_pending: usize,
    moved: usize,
    max_wait: Duration,
}

/// The last move can fail before submission, return an error, or lose its
/// result. Only the second case is a confirmed negative worker result.
#[derive(Clone, Copy)]
pub(crate) enum TrashDrain {
    Complete,
    SpawnFailed,
    MoveFailed,
    Unknown,
}

impl TrashTiming {
    pub(crate) fn start(now: Instant) -> Self {
        Self {
            first: now,
            accepted: 1,
            peak_pending: 0,
            moved: 0,
            max_wait: Duration::ZERO,
        }
    }

    pub(crate) fn queued(&mut self, pending: usize) {
        self.accepted = self.accepted.saturating_add(1);
        self.peak_pending = self.peak_pending.max(pending);
    }

    pub(crate) fn waited(&mut self, since: Instant, now: Instant) {
        self.max_wait = self.max_wait.max(now.saturating_duration_since(since));
    }

    pub(crate) fn moved(&mut self) {
        self.moved = self.moved.saturating_add(1);
    }

    pub(crate) fn report(self, end: TrashDrain, now: Instant) -> String {
        let failed = usize::from(matches!(end, TrashDrain::MoveFailed));
        let unknown = usize::from(matches!(end, TrashDrain::Unknown));
        let spawn_failed = usize::from(matches!(end, TrashDrain::SpawnFailed));
        let abandoned = self
            .accepted
            .saturating_sub(self.moved)
            .saturating_sub(failed + unknown + spawn_failed);
        format!(
            "trash drain: accepted={}, queued={}, peak_pending={}, moved={}, failed={failed}, spawn_failed={spawn_failed}, unknown={unknown}, abandoned={abandoned}, max_wait_ms={}, total_ms={}",
            self.accepted,
            self.accepted.saturating_sub(1),
            self.peak_pending,
            self.moved,
            self.max_wait.as_millis(),
            now.saturating_duration_since(self.first).as_millis()
        )
    }
}

/// Bounds path and source-handle retention while still allowing sustained
/// keyboard curation well ahead of a slow platform Trash implementation.
const MAX_PENDING_TRASH: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrashAdmission {
    Start,
    Queue,
    Full,
    Busy(CurationKind),
}

#[must_use]
pub(crate) const fn trash_admission(
    active: Option<CurationKind>,
    pending: usize,
) -> TrashAdmission {
    match active {
        None => TrashAdmission::Start,
        Some(CurationKind::Trash) if pending < MAX_PENDING_TRASH => TrashAdmission::Queue,
        Some(CurationKind::Trash) => TrashAdmission::Full,
        Some(kind) => TrashAdmission::Busy(kind),
    }
}

/// Only consume the oldest request after the worker accepts it. A failed
/// submission stays in the queue for the same rollback as the untried tail.
#[must_use]
pub(crate) fn submit_next_trash<T>(
    queue: &mut VecDeque<T>,
    submit: impl FnOnce(&T) -> bool,
) -> TrashQueueProgress {
    let Some(next) = queue.front() else {
        return TrashQueueProgress::Finished;
    };
    if !submit(next) {
        return TrashQueueProgress::Failed;
    }
    let _ = queue.pop_front();
    TrashQueueProgress::Running
}

/// Indices were captured as the catalog shrank. Reinsert in reverse order.
#[must_use]
pub(crate) fn rollback_trash_queue<T>(queue: VecDeque<T>, mut revert: impl FnMut(T)) -> usize {
    let count = queue.len();
    for pending in queue.into_iter().rev() {
        revert(pending);
    }
    count
}

#[must_use]
pub(crate) fn queued_trash_spawn_failure(language: Language, not_moved: usize) -> Localized {
    if not_moved == 1 {
        language.localize(tr!(
            "Could not continue moving files to Trash. 1 queued file was not moved."
        ))
    } else {
        language.fill(
            tr!("Could not continue moving files to Trash. {count} queued files were not moved."),
            &[("count", &not_moved.to_string())],
        )
    }
}

/// A queued submission can fail to start after the preceding move succeeded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TrashQueueProgress {
    Finished,
    Running,
    Failed,
}

impl TrashQueueProgress {
    #[must_use]
    pub(crate) const fn terminal_after(
        self,
        previous: CurationTerminalState,
    ) -> Option<CurationTerminalState> {
        match self {
            Self::Running => None,
            Self::Finished => Some(previous),
            Self::Failed => Some(CurationTerminalState::NeedsAttention),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CurationCloseDisposition {
    StayOpen,
    Exit,
    WaitForSave,
    CancelDeferredClose,
}

#[must_use]
pub(crate) const fn curation_close_disposition(
    close_requested: bool,
    terminal: CurationTerminalState,
    save_active: bool,
) -> CurationCloseDisposition {
    if !close_requested {
        CurationCloseDisposition::StayOpen
    } else if !matches!(terminal, CurationTerminalState::Succeeded) {
        CurationCloseDisposition::CancelDeferredClose
    } else if save_active {
        CurationCloseDisposition::WaitForSave
    } else {
        CurationCloseDisposition::Exit
    }
}

#[must_use]
pub(crate) fn curation_recovery_message(language: Language, kind: CurationKind) -> &'static str {
    language.text(match kind {
        CurationKind::Trash => key::TRASH_RECOVERY,
        CurationKind::PermanentDelete => key::PERMANENT_DELETE_RECOVERY,
        CurationKind::Restore => key::RESTORE_RECOVERY,
    })
}

#[must_use]
pub(crate) fn curation_status(
    language: Language,
    kind: CurationKind,
    submitted: usize,
    closing: bool,
) -> String {
    let source = match (kind, closing) {
        (CurationKind::Trash, false) => key::MOVING_TO_TRASH,
        (CurationKind::Trash, true) => key::FINISHING_TRASH,
        (CurationKind::PermanentDelete, false) => key::DELETING,
        (CurationKind::PermanentDelete, true) => key::FINISHING_DELETE,
        (CurationKind::Restore, false) => key::RESTORING,
        (CurationKind::Restore, true) => key::FINISHING_RESTORE,
    };
    with_files(language, source, submitted)
}

#[must_use]
pub(crate) fn file_count(language: Language, count: usize) -> String {
    const _: () = crate::locale::assert_cataloged(key::ONE_FILE);
    const _: () = crate::locale::assert_cataloged(key::MANY_FILES);
    let shown = count.to_string();
    let template = if count == 1 {
        key::ONE_FILE
    } else {
        key::MANY_FILES
    };
    language
        .fill(template, &[("count", shown.as_str())])
        .into_string()
}

/// Fill one curation sentence with an already translated count phrase.
fn files_sentence(language: Language, source: &'static str, files: &str) -> String {
    language.fill(source, &[("files", files)]).into_string()
}

/// Substitute a translated count phrase into a translated sentence.
fn with_files(language: Language, source: &'static str, count: usize) -> String {
    files_sentence(language, source, &file_count(language, count))
}

/// Join a restored-count clause to the reopen reminder once.
///
/// Each language owns the punctuation between the two already translated
/// halves. Inserted text is not scanned again.
fn restored_outside_view(language: Language, restored: &str, reopen: &str) -> String {
    const _: () = crate::locale::assert_cataloged(key::RESTORED_OUTSIDE_VIEW);
    language
        .fill(
            key::RESTORED_OUTSIDE_VIEW,
            &[("restored", restored), ("reopen", reopen)],
        )
        .into_string()
}

/// Join mixed restore clauses with the catalog separator and a final period.
///
/// The period stays here. None of the four languages puts a space before it.
/// Clause text is not scanned again.
fn join_restore_clauses(language: Language, clauses: &[String]) -> String {
    const _: () = crate::locale::assert_cataloged(key::RESTORE_CLAUSE_SEPARATOR);
    format!(
        "{}.",
        clauses.join(language.text(key::RESTORE_CLAUSE_SEPARATOR))
    )
}

/// Append how many queued Trash moves were abandoned to an already localized
/// failure, with singular and plural sentences owned by each language.
pub(crate) fn queued_trash_abandoned_message(
    language: Language,
    failure: Localized,
    abandoned: usize,
) -> Localized {
    if abandoned == 0 {
        failure
    } else if abandoned == 1 {
        language.fill(
            tr!("{failure} 1 queued file was not sent to Trash."),
            &[("failure", failure.as_str())],
        )
    } else {
        language.fill(
            tr!("{failure} {count} queued files were not sent to Trash."),
            &[
                ("failure", failure.as_str()),
                ("count", &abandoned.to_string()),
            ],
        )
    }
}

/// Source-bound destructive action that failed before or during mutation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GuardedSourceAction {
    Trash,
    PermanentDelete,
}

/// Fill one operation-failure sentence once. A brace inside the platform text stays literal.
fn failure_with_error(language: Language, template: &'static str, platform: &str) -> String {
    language
        .fill(template, &[("error", platform)])
        .into_string()
}

/// Path-free failure copy for Trash and permanent delete preflight rejections.
#[must_use]
pub(crate) fn guarded_source_action_failure_message(
    language: Language,
    action: GuardedSourceAction,
    error: &GuardedActionError,
) -> String {
    const _: () = crate::locale::assert_cataloged(key::TRASH_FAILED);
    const _: () = crate::locale::assert_cataloged(key::DELETE_FAILED);
    let source = match (action, error) {
        (GuardedSourceAction::Trash, GuardedActionError::Changed) => key::TRASH_CHANGED,
        (GuardedSourceAction::PermanentDelete, GuardedActionError::Changed) => key::DELETE_CHANGED,
        (GuardedSourceAction::Trash, GuardedActionError::Missing) => key::TRASH_MISSING,
        (GuardedSourceAction::PermanentDelete, GuardedActionError::Missing) => key::DELETE_MISSING,
        (GuardedSourceAction::Trash, GuardedActionError::Unsupported) => key::TRASH_UNSUPPORTED,
        (GuardedSourceAction::PermanentDelete, GuardedActionError::Unsupported) => {
            key::DELETE_UNSUPPORTED
        }
        (GuardedSourceAction::Trash, GuardedActionError::Unavailable) => key::TRASH_UNAVAILABLE,
        (GuardedSourceAction::PermanentDelete, GuardedActionError::Unavailable) => {
            key::DELETE_UNAVAILABLE
        }
        (_, GuardedActionError::Trash(failure)) => match failure {
            TrashFailure::Unavailable => key::TRASH_VOLUME,
            TrashFailure::Denied => key::TRASH_DENIED,
            TrashFailure::Busy => key::TRASH_BUSY,
            TrashFailure::Missing => key::TRASH_SOURCE_MISSING,
            TrashFailure::Uncertain => key::TRASH_RECOVERY,
        },
        (GuardedSourceAction::Trash, GuardedActionError::OperationFailed(platform)) => {
            return failure_with_error(language, key::TRASH_FAILED, platform);
        }
        (GuardedSourceAction::PermanentDelete, GuardedActionError::OperationFailed(platform)) => {
            return failure_with_error(language, key::DELETE_FAILED, platform);
        }
    };
    language.text(source).to_owned()
}

/// Path-free success copy after a single move to Trash.
#[must_use]
pub(crate) fn single_trash_result_message(
    language: Language,
    has_receipt: bool,
    previous_undo_preserved: bool,
) -> &'static str {
    language.text(if has_receipt {
        key::TRASHED_WITH_UNDO
    } else if previous_undo_preserved {
        key::TRASHED_PRIOR_UNDO_KEPT
    } else {
        key::TRASHED_WITHOUT_UNDO
    })
}

/// Exact confirmation button label for permanent delete dialogs.
///
/// The dialog shows this label, so the confirmation check compares against the
/// same language rather than an English string the user never saw.
#[must_use]
pub(crate) fn permanent_delete_action(language: Language) -> &'static str {
    language.text(key::DELETE_PERMANENTLY)
}

/// Fill one permanent-delete sentence once. A brace inside the file name stays literal.
fn sentence_with_name(language: Language, template: &'static str, safe_name: &str) -> String {
    language
        .fill(template, &[("name", safe_name)])
        .into_string()
}

/// Path-free permanent-delete confirmation body. `safe_name` must already be
/// privacy-safe and quote-sanitized by the caller.
#[must_use]
pub(crate) fn permanent_delete_description(language: Language, safe_name: &str) -> String {
    const _: () = crate::locale::assert_cataloged(key::DELETE_CONFIRMATION);
    sentence_with_name(language, key::DELETE_CONFIRMATION, safe_name)
}

/// True only when the user chose the explicit permanent-delete action label.
#[must_use]
pub(crate) fn permanent_delete_confirmed(language: Language, custom_label: Option<&str>) -> bool {
    matches!(custom_label, Some(label) if label == permanent_delete_action(language))
}

/// Wait copy when Trash or permanent delete has no ready source.
///
/// A missing selection with no collage focus is a quiet no-op: there is no
/// destructive target to name.
#[must_use]
pub(crate) fn removal_unready_message(
    language: Language,
    action: GuardedSourceAction,
    mosaic: bool,
    has_selection: bool,
    load_failed: bool,
) -> Option<&'static str> {
    if mosaic {
        return Some(language.text(match action {
            GuardedSourceAction::Trash => key::MOSAIC_TRASH_UNREADY,
            GuardedSourceAction::PermanentDelete => key::MOSAIC_DELETE_UNREADY,
        }));
    }
    if !has_selection {
        return None;
    }
    Some(language.text(if load_failed {
        match action {
            GuardedSourceAction::Trash => key::LOAD_FAILED_TRASH_UNREADY,
            GuardedSourceAction::PermanentDelete => key::LOAD_FAILED_DELETE_UNREADY,
        }
    } else {
        match action {
            GuardedSourceAction::Trash => key::SELECTED_TRASH_UNREADY,
            GuardedSourceAction::PermanentDelete => key::SELECTED_DELETE_UNREADY,
        }
    }))
}

/// Path-free success copy after permanent delete. `safe_name` must already be
/// privacy-safe and quote-sanitized by the caller.
#[must_use]
pub(crate) fn permanent_delete_success_message(
    language: Language,
    safe_name: &str,
    previous_trash_undo: bool,
) -> String {
    const _: () = crate::locale::assert_cataloged(key::DELETED_PRIOR_UNDO_KEPT);
    const _: () = crate::locale::assert_cataloged(key::DELETED);
    let source = if previous_trash_undo {
        key::DELETED_PRIOR_UNDO_KEPT
    } else {
        key::DELETED
    };
    sentence_with_name(language, source, safe_name)
}

/// Path-free single-file restore failure copy.
#[must_use]
pub(crate) fn single_restore_failure_message(
    language: Language,
    error: TrashRestoreError,
) -> String {
    language
        .text(match error {
            TrashRestoreError::DestinationOccupied => key::RESTORE_OCCUPIED,
            TrashRestoreError::AccessDenied => key::RESTORE_DENIED,
            TrashRestoreError::OperationFailed => key::RESTORE_FAILED,
            TrashRestoreError::MissingFromTrash => key::RESTORE_GONE,
            TrashRestoreError::AmbiguousReceipt => key::RESTORE_AMBIGUOUS,
            TrashRestoreError::Unsupported => key::RESTORE_UNSUPPORTED,
            TrashRestoreError::InvalidReceipt => key::RESTORE_INVALID_RECEIPT,
        })
        .to_owned()
}

/// Counted result of one restore batch, grouped so the summary reads from one
/// immutable fact set rather than a long positional argument list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RestoreOutcomeCounts {
    /// Files the platform restored.
    pub restored: usize,
    /// Failures that `U` can retry immediately.
    pub retry_now: usize,
    /// Failures that need a blocking condition resolved first.
    pub resolve_then_retry: usize,
    /// Failures that need system Trash review.
    pub manual_review: usize,
    /// Failures with no in-app retry left.
    pub terminal: usize,
    /// First failure, used when a single failure can speak for itself.
    pub first_failure: Option<TrashRestoreError>,
    /// Whether the restored files belong to the folder currently in view.
    pub active_playlist: bool,
}

/// Path-free restore summary across mixed outcomes.
#[must_use]
pub(crate) fn restore_result_message(language: Language, counts: RestoreOutcomeCounts) -> String {
    let RestoreOutcomeCounts {
        restored,
        retry_now,
        resolve_then_retry,
        manual_review,
        terminal,
        first_failure,
        active_playlist,
    } = counts;
    let failure_total = retry_now + resolve_then_retry + manual_review + terminal;
    if failure_total == 0 {
        let restored_clause = with_files(language, key::RESTORED_FILES, restored);
        if active_playlist {
            return restored_clause;
        }
        return restored_outside_view(
            language,
            &restored_clause,
            language.text(key::REOPEN_FOLDER),
        );
    }
    if restored == 0 && failure_total == 1 {
        return first_failure.map_or_else(
            || language.text(key::RESTORE_FAILED_TERMINAL).to_owned(),
            |error| single_restore_failure_message(language, error),
        );
    }

    let mut clauses = if restored == 0 {
        vec![language.text(key::NOTHING_RESTORED).to_owned()]
    } else {
        vec![with_files(language, key::RESTORED_FILES, restored)]
    };
    if retry_now > 0 {
        clauses.push(with_files(language, key::CAN_RETRY, retry_now));
    }
    if resolve_then_retry > 0 {
        let source = if resolve_then_retry == 1 {
            key::NEEDS_RESOLUTION_ONE
        } else {
            key::NEEDS_RESOLUTION_MANY
        };
        clauses.push(with_files(language, source, resolve_then_retry));
    }
    if manual_review > 0 {
        let source = if manual_review == 1 {
            key::NEEDS_REVIEW_ONE
        } else {
            key::NEEDS_REVIEW_MANY
        };
        clauses.push(with_files(language, source, manual_review));
    }
    if terminal > 0 {
        let source = if terminal == 1 {
            key::TERMINAL_ONE
        } else {
            key::TERMINAL_MANY
        };
        clauses.push(with_files(language, source, terminal));
    }
    if !active_playlist && restored > 0 {
        clauses.push(language.text(key::REOPEN_FOLDER).to_owned());
    }
    join_restore_clauses(language, &clauses)
}

#[cfg(test)]
mod tests {
    #[test]
    fn trash_frame_waits_for_the_successor_and_reports_only_once() {
        let start = Instant::now();
        let mut active = Some(TrashFrameTiming::start(start, 7, 64));
        let mut sample = |generation, full, bytes, us| {
            TrashFrameTiming::observe(
                &mut active,
                generation,
                full,
                bytes,
                start + Duration::from_micros(us),
            )
        };
        assert_eq!(sample(7, None, 100, 1), None);
        assert_eq!(sample(7, Some(false), 32, 12), None);
        assert_eq!(sample(7, Some(false), 48, 15), None);
        assert_eq!(
            sample(7, Some(true), 80, 98).as_deref(),
            Some("trash frame: first_us=12, full_us=98, peak_rgba_bytes=100")
        );
        assert_eq!(sample(7, Some(true), 128, 101), None);
    }

    #[test]
    fn winning_prefetch_keeps_only_the_matching_successor_timer() {
        let start = Instant::now();
        let mut active = Some(TrashFrameTiming::start(start, u64::MAX, 64));
        assert!(TrashFrameTiming::observe(&mut active, u64::MAX, Some(false), 80, start).is_none());
        active.as_mut().unwrap().selected_prefetch_won(u64::MAX);
        let later = start + Duration::from_micros(15);
        assert_eq!(
            TrashFrameTiming::observe(&mut active, 0, Some(true), 48, later).as_deref(),
            Some("trash frame: first_us=0, full_us=15, peak_rgba_bytes=80")
        );

        active = Some(TrashFrameTiming::start(start, 7, 64));
        active.as_mut().unwrap().selected_prefetch_won(8);
        assert!(TrashFrameTiming::observe(&mut active, 9, Some(true), 48, later).is_none());
        assert!(active.is_none());
    }

    #[test]
    fn trash_frame_distinguishes_direct_full_loads_and_superseded_previews() {
        let now = Instant::now();
        let mut active = Some(TrashFrameTiming::start(now, 3, 64));
        assert_eq!(
            TrashFrameTiming::observe(&mut active, 3, Some(true), 24, now).as_deref(),
            Some("trash frame: first_us=0, full_us=0, peak_rgba_bytes=64")
        );
        active = Some(TrashFrameTiming::start(now, 4, 8));
        assert!(TrashFrameTiming::observe(&mut active, 4, Some(false), 12, now).is_none());
        assert!(TrashFrameTiming::observe(&mut active, 5, Some(true), 64, now).is_none());
        assert!(active.is_none());
    }

    use super::*;
    use crate::locale::is_cataloged;

    #[test]
    fn repeated_trash_admission_is_bounded_and_excludes_other_curation() {
        assert_eq!(trash_admission(None, 0), TrashAdmission::Start);
        assert_eq!(
            trash_admission(Some(CurationKind::Trash), 0),
            TrashAdmission::Queue
        );
        assert_eq!(
            trash_admission(Some(CurationKind::Trash), MAX_PENDING_TRASH - 1),
            TrashAdmission::Queue
        );
        assert_eq!(
            trash_admission(Some(CurationKind::Trash), MAX_PENDING_TRASH),
            TrashAdmission::Full
        );
        assert_eq!(
            trash_admission(Some(CurationKind::Restore), 0),
            TrashAdmission::Busy(CurationKind::Restore)
        );
        assert_eq!(
            trash_admission(Some(CurationKind::PermanentDelete), 0),
            TrashAdmission::Busy(CurationKind::PermanentDelete)
        );
    }

    #[test]
    fn successful_submission_consumes_only_the_oldest_request() {
        let mut queue = VecDeque::from([1, 2]);
        for expected in [1, 2] {
            assert_eq!(
                submit_next_trash(&mut queue, |next| *next == expected),
                TrashQueueProgress::Running
            );
        }
        assert_eq!(
            submit_next_trash(&mut queue, |_| panic!("empty queue")),
            TrashQueueProgress::Finished
        );
    }

    #[test]
    fn rejected_submission_restores_every_unmoved_photo_and_reports_the_whole_queue() {
        use crate::playlist::Playlist;
        use crate::ratings::{Rating, RatingState};
        use std::path::PathBuf;

        for depth in [1, 2, MAX_PENDING_TRASH] {
            let files: Vec<_> = (0..depth + 2)
                .map(|n| PathBuf::from(format!("{n}.jpg")))
                .collect();
            let mut playlist = Playlist::new(files.clone(), 0);
            let rating = |i: usize| RatingState::Rated(Rating::ALL[i % Rating::ALL.len()]);
            for (i, path) in files.iter().enumerate() {
                assert!(playlist.set_rating(path, rating(i)));
            }
            let now = Instant::now();
            let mut timing = TrashTiming::start(now);
            playlist.remove_paths(&files[..1], 0);
            let mut queue = VecDeque::new();
            for path in &files[1..=depth] {
                assert_eq!(
                    trash_admission(Some(CurationKind::Trash), queue.len()),
                    TrashAdmission::Queue
                );
                queue.push_back((path.clone(), playlist.rating_at(0)));
                timing.queued(queue.len());
                playlist.remove_paths(std::slice::from_ref(path), 0);
            }
            if depth == MAX_PENDING_TRASH {
                assert_eq!(
                    trash_admission(Some(CurationKind::Trash), queue.len()),
                    TrashAdmission::Full
                );
            }
            timing.moved();
            let mut attempts = Vec::new();
            assert_eq!(
                submit_next_trash(&mut queue, |(path, _)| {
                    attempts.push(path.clone());
                    false
                }),
                TrashQueueProgress::Failed
            );
            let not_moved = rollback_trash_queue(queue, |(path, state)| {
                playlist.insert_path(0, path, state, None);
            });
            assert_eq!(attempts, files[1..2]);
            assert_eq!(playlist.files, files[1..]);
            assert_eq!(playlist.files[playlist.index], files[depth + 1]);
            for index in 0..=depth {
                assert_eq!(playlist.rating_at(index), rating(index + 1));
            }
            assert_eq!(not_moved, depth);
            let message = queued_trash_spawn_failure(EN, not_moved);
            let suffix = if depth == 1 {
                "1 queued file was not moved.".to_owned()
            } else {
                format!("{depth} queued files were not moved.")
            };
            assert!(message.as_str().ends_with(&suffix));
            assert!(
                timing
                    .report(TrashDrain::SpawnFailed, now)
                    .contains(&format!(
                        "moved=1, failed=0, spawn_failed=1, unknown=0, abandoned={},",
                        depth - 1
                    ))
            );
        }
    }

    #[test]
    fn trash_timing_counts_only_reconciled_moves_and_tracks_longest_wait() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut timing = TrashTiming::start(start);
        timing.queued(1);
        timing.queued(2);
        timing.moved();
        timing.waited(at(5), at(30));
        timing.queued(2);
        timing.moved();
        timing.waited(at(6), at(80));
        timing.moved();
        timing.waited(at(70), at(90));
        timing.moved();
        assert_eq!(
            timing.report(TrashDrain::Complete, at(120)),
            "trash drain: accepted=4, queued=3, peak_pending=2, moved=4, failed=0, spawn_failed=0, unknown=0, abandoned=0, max_wait_ms=74, total_ms=120"
        );
    }

    #[test]
    fn trash_drain_keeps_unknown_outcomes_distinct_from_rejected_work() {
        let start = Instant::now();
        for (end, expected) in [
            (
                TrashDrain::MoveFailed,
                "failed=1, spawn_failed=0, unknown=0",
            ),
            (
                TrashDrain::SpawnFailed,
                "failed=0, spawn_failed=1, unknown=0",
            ),
            (TrashDrain::Unknown, "failed=0, spawn_failed=0, unknown=1"),
        ] {
            let mut timing = TrashTiming::start(start);
            timing.queued(1);
            timing.queued(2);
            timing.moved();
            timing.waited(start, start + Duration::from_millis(30));
            let report = timing.report(end, start + Duration::from_millis(40));
            assert_eq!(
                report,
                format!(
                    "trash drain: accepted=3, queued=2, peak_pending=2, moved=1, {expected}, abandoned=1, max_wait_ms=30, total_ms=40"
                )
            );
        }
        assert_eq!(
            TrashTiming::start(start).report(TrashDrain::SpawnFailed, start),
            "trash drain: accepted=1, queued=0, peak_pending=0, moved=0, failed=0, spawn_failed=1, unknown=0, abandoned=0, max_wait_ms=0, total_ms=0"
        );
    }

    #[test]
    fn queued_spawn_failure_overrides_success_and_prevents_a_clean_close() {
        use crate::save_state::WindowLossResult;

        let terminal = TrashQueueProgress::Failed
            .terminal_after(CurationTerminalState::Succeeded)
            .unwrap();
        assert_eq!(terminal, CurationTerminalState::NeedsAttention);
        for save_active in [false, true] {
            assert_eq!(
                curation_close_disposition(true, terminal, save_active),
                CurationCloseDisposition::CancelDeferredClose,
            );
        }
        assert_eq!(
            WindowLossResult::Clean.observe(false, terminal == CurationTerminalState::Succeeded),
            WindowLossResult::FileWorkFailed,
        );
        for previous in [
            CurationTerminalState::Succeeded,
            CurationTerminalState::NeedsAttention,
        ] {
            assert_eq!(TrashQueueProgress::Running.terminal_after(previous), None);
            assert_eq!(
                TrashQueueProgress::Finished.terminal_after(previous),
                Some(previous)
            );
            assert_eq!(
                TrashQueueProgress::Failed.terminal_after(previous),
                Some(CurationTerminalState::NeedsAttention)
            );
        }
    }

    /// Assertions below state the English copy, so the seam is called with it.
    const EN: Language = Language::English;
    const TRANSLATED: [Language; 3] = [Language::Spanish, Language::French, Language::German];

    const RESTORE_ERRORS: [TrashRestoreError; 7] = [
        TrashRestoreError::DestinationOccupied,
        TrashRestoreError::AccessDenied,
        TrashRestoreError::OperationFailed,
        TrashRestoreError::MissingFromTrash,
        TrashRestoreError::AmbiguousReceipt,
        TrashRestoreError::Unsupported,
        TrashRestoreError::InvalidReceipt,
    ];

    const KINDS: [CurationKind; 3] = [
        CurationKind::Trash,
        CurationKind::PermanentDelete,
        CurationKind::Restore,
    ];

    #[test]
    fn recovery_flags_exhaust_every_combination_in_fixed_risk_order() {
        let cases = [
            (0_u8, None),
            (1, Some(CurationKind::Trash)),
            (2, Some(CurationKind::PermanentDelete)),
            (3, Some(CurationKind::PermanentDelete)),
            (4, Some(CurationKind::Restore)),
            (5, Some(CurationKind::Trash)),
            (6, Some(CurationKind::PermanentDelete)),
            (7, Some(CurationKind::PermanentDelete)),
        ];

        for (mask, expected) in cases {
            let mut recovery = CurationRecovery::default();
            for (bit, kind) in KINDS.into_iter().enumerate() {
                if mask & (1 << bit) != 0 {
                    recovery.record(kind, 0);
                }
            }

            assert_eq!(recovery.highest_risk(), expected);
            assert_eq!(
                recovery.source_removal_preflight(EN),
                expected.map(|kind| curation_recovery_message(EN, kind))
            );
            assert_eq!(
                recovery.status(EN).as_deref(),
                expected.map(|kind| curation_recovery_message(EN, kind))
            );
            for (bit, kind) in KINDS.into_iter().enumerate() {
                assert_eq!(recovery.contains(kind), mask & (1 << bit) != 0);
                recovery.clear(kind);
            }
            assert_eq!(recovery, CurationRecovery::default());
        }
    }

    /// Every source string this seam composes has all four languages.
    #[test]
    fn every_curation_message_is_cataloged() {
        let missing: Vec<_> = key::ALL
            .iter()
            .copied()
            .filter(|source| !is_cataloged(source))
            .collect();
        assert!(missing.is_empty(), "uncataloged curation copy: {missing:?}");
    }

    fn collect_source_action_failures(language: Language, produced: &mut Vec<String>) {
        for action in [
            GuardedSourceAction::Trash,
            GuardedSourceAction::PermanentDelete,
        ] {
            for error in [
                GuardedActionError::Changed,
                GuardedActionError::Missing,
                GuardedActionError::Unsupported,
                GuardedActionError::Unavailable,
                GuardedActionError::Trash(TrashFailure::Unavailable),
                GuardedActionError::Trash(TrashFailure::Denied),
                GuardedActionError::Trash(TrashFailure::Busy),
                GuardedActionError::Trash(TrashFailure::Missing),
                GuardedActionError::Trash(TrashFailure::Uncertain),
                GuardedActionError::OperationFailed("access denied".to_owned()),
            ] {
                produced.push(guarded_source_action_failure_message(
                    language, action, &error,
                ));
            }
        }
        for abandoned in [1, 2] {
            let failure = Localized::from_translated_seam(curation_recovery_message(
                language,
                CurationKind::Trash,
            ));
            produced
                .push(queued_trash_abandoned_message(language, failure, abandoned).into_string());
        }
    }

    /// Destructive-action copy is translated, and every placeholder is filled.
    ///
    /// The catalog falls back to English silently, so comparing against the
    /// English output is what proves a translation is actually present. The
    /// placeholder check catches a translation that dropped or misspelled
    /// `{count}`, `{files}`, `{name}`, or `{error}`, which would otherwise show
    /// a user a brace instead of their file name.
    /// Every message this seam can compose, in one language.
    fn every_composed_message(language: Language) -> Vec<String> {
        let mut produced = Vec::new();
        for kind in KINDS {
            produced.push(curation_recovery_message(language, kind).to_owned());
            for count in [0_usize, 1, 2] {
                for closing in [false, true] {
                    produced.push(curation_status(language, kind, count, closing));
                }
            }
        }
        for count in [0_usize, 1, 2] {
            produced.push(file_count(language, count));
        }
        collect_source_action_failures(language, &mut produced);
        for has_receipt in [false, true] {
            for preserved in [false, true] {
                produced
                    .push(single_trash_result_message(language, has_receipt, preserved).to_owned());
            }
        }
        produced.push(permanent_delete_action(language).to_owned());
        for action in [
            GuardedSourceAction::Trash,
            GuardedSourceAction::PermanentDelete,
        ] {
            produced.push(
                removal_unready_message(language, action, true, false, false)
                    .expect("collage wait copy")
                    .to_owned(),
            );
            produced.push(
                removal_unready_message(language, action, false, true, true)
                    .expect("failed-load wait copy")
                    .to_owned(),
            );
            produced.push(
                removal_unready_message(language, action, false, true, false)
                    .expect("selected wait copy")
                    .to_owned(),
            );
        }
        produced.push(permanent_delete_description(language, "night.png"));
        for previous in [false, true] {
            produced.push(permanent_delete_success_message(
                language,
                "night.png",
                previous,
            ));
        }
        for error in RESTORE_ERRORS {
            produced.push(single_restore_failure_message(language, error));
        }
        for restored in [0_usize, 1, 2] {
            for failures in [0_usize, 1, 2] {
                for active in [false, true] {
                    produced.push(restore_result_message(
                        language,
                        RestoreOutcomeCounts {
                            restored,
                            retry_now: failures,
                            resolve_then_retry: failures,
                            manual_review: failures,
                            terminal: failures,
                            first_failure: Some(TrashRestoreError::AccessDenied),
                            active_playlist: active,
                        },
                    ));
                    produced.push(restore_result_message(
                        language,
                        RestoreOutcomeCounts {
                            restored,
                            retry_now: failures,
                            resolve_then_retry: 0,
                            manual_review: 0,
                            terminal: 0,
                            first_failure: None,
                            active_playlist: active,
                        },
                    ));
                }
            }
        }

        produced
    }

    #[test]
    fn composed_copy_is_translated_and_fully_substituted() {
        let english = every_composed_message(EN);
        for language in TRANSLATED {
            let produced = every_composed_message(language);
            assert_eq!(produced.len(), english.len());
            for (source, translated) in english.iter().zip(&produced) {
                assert!(
                    !translated.contains('{') && !translated.contains('}'),
                    "unsubstituted placeholder in {language:?}: {translated}"
                );
                assert_ne!(
                    source, translated,
                    "{language:?} fell back to the English source: {source}"
                );
            }
        }
        for message in &english {
            assert!(
                !message.contains('{') && !message.contains('}'),
                "unsubstituted placeholder in English: {message}"
            );
        }
    }

    #[test]
    fn recovery_guidance_is_exact_and_operation_specific() {
        assert_eq!(
            curation_recovery_message(EN, CurationKind::Trash),
            "Move to Trash stopped unexpectedly. The file may have moved. Review the folder and system Trash, then close and reopen viewr before trying another destructive action."
        );
        assert_eq!(
            curation_recovery_message(EN, CurationKind::PermanentDelete),
            "Permanent delete stopped unexpectedly. The file may have been deleted. Review the folder, then close and reopen viewr before trying another destructive action."
        );
        assert_eq!(
            curation_recovery_message(EN, CurationKind::Restore),
            "Trash restore stopped unexpectedly. Some files may have restored. Undo receipts were kept; review the folder and system Trash, then retry U before moving more files to Trash."
        );
    }

    #[test]
    fn close_disposition_exhausts_request_terminal_and_save_state() {
        let cases = [
            (
                false,
                CurationTerminalState::Succeeded,
                false,
                CurationCloseDisposition::StayOpen,
            ),
            (
                false,
                CurationTerminalState::Succeeded,
                true,
                CurationCloseDisposition::StayOpen,
            ),
            (
                false,
                CurationTerminalState::NeedsAttention,
                false,
                CurationCloseDisposition::StayOpen,
            ),
            (
                false,
                CurationTerminalState::NeedsAttention,
                true,
                CurationCloseDisposition::StayOpen,
            ),
            (
                true,
                CurationTerminalState::Succeeded,
                false,
                CurationCloseDisposition::Exit,
            ),
            (
                true,
                CurationTerminalState::Succeeded,
                true,
                CurationCloseDisposition::WaitForSave,
            ),
            (
                true,
                CurationTerminalState::NeedsAttention,
                false,
                CurationCloseDisposition::CancelDeferredClose,
            ),
            (
                true,
                CurationTerminalState::NeedsAttention,
                true,
                CurationCloseDisposition::CancelDeferredClose,
            ),
        ];

        for (close_requested, terminal, save_active, expected) in cases {
            assert_eq!(
                curation_close_disposition(close_requested, terminal, save_active),
                expected
            );
        }
    }

    #[test]
    fn status_copy_covers_every_operation_phase_and_count_grammar() {
        let cases = [
            (CurationKind::Trash, 1, false, "Moving 1 file to Trash..."),
            (CurationKind::Trash, 2, false, "Moving 2 files to Trash..."),
            (
                CurationKind::Trash,
                1,
                true,
                "Finishing move to Trash for 1 file before closing...",
            ),
            (
                CurationKind::Trash,
                2,
                true,
                "Finishing move to Trash for 2 files before closing...",
            ),
            (
                CurationKind::PermanentDelete,
                1,
                false,
                "Permanently deleting 1 file...",
            ),
            (
                CurationKind::PermanentDelete,
                2,
                false,
                "Permanently deleting 2 files...",
            ),
            (
                CurationKind::PermanentDelete,
                1,
                true,
                "Finishing permanent delete for 1 file before closing...",
            ),
            (
                CurationKind::PermanentDelete,
                2,
                true,
                "Finishing permanent delete for 2 files before closing...",
            ),
            (
                CurationKind::Restore,
                1,
                false,
                "Restoring 1 file from Trash...",
            ),
            (
                CurationKind::Restore,
                2,
                false,
                "Restoring 2 files from Trash...",
            ),
            (
                CurationKind::Restore,
                1,
                true,
                "Finishing Trash restore for 1 file before closing...",
            ),
            (
                CurationKind::Restore,
                2,
                true,
                "Finishing Trash restore for 2 files before closing...",
            ),
        ];

        for (kind, submitted, closing, expected) in cases {
            assert_eq!(curation_status(EN, kind, submitted, closing), expected);
        }
        assert_eq!(file_count(EN, 0), "0 files");
        assert_eq!(file_count(EN, usize::MAX), format!("{} files", usize::MAX));
    }

    #[test]
    fn file_count_follows_the_selected_language() {
        assert_eq!(file_count(EN, 1), "1 file");
        assert_eq!(file_count(EN, 2), "2 files");
        assert_eq!(file_count(Language::Spanish, 1), "1 archivo");
        assert_eq!(file_count(Language::Spanish, 2), "2 archivos");
        assert_eq!(file_count(Language::French, 1), "1 fichier");
        assert_eq!(file_count(Language::French, 2), "2 fichiers");
        assert_eq!(file_count(Language::German, 1), "1 Datei");
        assert_eq!(file_count(Language::German, 2), "2 Dateien");
        assert_eq!(
            curation_status(Language::Spanish, CurationKind::Trash, 1, false),
            "Moviendo 1 archivo a la papelera..."
        );
        assert_eq!(
            curation_status(Language::French, CurationKind::Trash, 1, false),
            "Mise à la corbeille de 1 fichier..."
        );
        assert_eq!(
            curation_status(Language::German, CurationKind::Trash, 1, false),
            "Verschieben von 1 Datei in den Papierkorb..."
        );
        assert_eq!(
            super::files_sentence(EN, key::MOVING_TO_TRASH, "keep {files}"),
            "Moving keep {files} to Trash..."
        );
        let pseudo = file_count(Language::Pseudo, 2);
        assert!(pseudo.contains('2'));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{count}"));
    }

    #[test]
    fn operation_failure_fills_the_platform_text_once() {
        let denied = GuardedActionError::OperationFailed("access denied".to_owned());
        assert_eq!(
            guarded_source_action_failure_message(EN, GuardedSourceAction::Trash, &denied),
            "Trash failed: access denied. Nothing was moved."
        );
        assert_eq!(
            guarded_source_action_failure_message(
                Language::Spanish,
                GuardedSourceAction::Trash,
                &denied
            ),
            "Error al mover a la papelera: access denied. No se movió nada."
        );
        assert_eq!(
            guarded_source_action_failure_message(
                Language::French,
                GuardedSourceAction::Trash,
                &denied
            ),
            "Échec de la mise à la corbeille : access denied. Rien n\u{2019}a été déplacé."
        );
        assert_eq!(
            guarded_source_action_failure_message(
                Language::German,
                GuardedSourceAction::PermanentDelete,
                &denied
            ),
            "Löschen fehlgeschlagen: access denied. Es wurde nichts gelöscht."
        );
        let braced = GuardedActionError::OperationFailed("keep {error}".to_owned());
        assert_eq!(
            guarded_source_action_failure_message(EN, GuardedSourceAction::Trash, &braced),
            "Trash failed: keep {error}. Nothing was moved."
        );
        let pseudo = failure_with_error(Language::Pseudo, key::TRASH_FAILED, "access denied");
        assert!(pseudo.contains("access denied"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{error}"));
    }

    #[test]
    fn persistent_warning_distinguishes_uncertain_move_from_unsubmitted_queue() {
        let mut recovery = CurationRecovery::default();
        let error = GuardedActionError::Trash(TrashFailure::Uncertain);
        for (count, suffix) in [
            (1, " 1 queued file was not sent to Trash."),
            (2, " 2 queued files were not sent to Trash."),
        ] {
            assert!(matches!(
                recovery.record_trash_failure(&error, count),
                TrashDrain::Unknown
            ));
            let expected = format!("{}{suffix}", key::TRASH_RECOVERY);
            assert_eq!(recovery.status(EN), Some(expected));
            for (language, singular) in [
                (Language::Spanish, "Un archivo en cola"),
                (Language::French, "Un fichier en attente"),
                (Language::German, "Eine Datei in der Warteschlange"),
            ] {
                let translated = recovery.status(language).unwrap();
                assert!(
                    translated
                        .starts_with(curation_recovery_message(language, CurationKind::Trash))
                );
                assert!(translated.contains(if count == 1 { singular } else { "2 " }));
                assert!(!translated.contains('{'));
                assert!(!translated.contains(suffix));
            }
            recovery.clear(CurationKind::Trash);
            assert_eq!(recovery.status(EN), None);
        }
    }

    #[test]
    fn definite_trash_failures_allow_retry_but_uncertain_moves_require_review() {
        let mut recovery = CurationRecovery::default();
        for (cause, expected) in [
            (
                TrashFailure::Unavailable,
                "Trash is unavailable on this volume. Check the volume in your file manager. Nothing was moved.",
            ),
            (
                TrashFailure::Denied,
                "Check write access to the folder and Trash, then try again. Nothing was moved.",
            ),
            (
                TrashFailure::Busy,
                "The file is busy. Close it in other apps and try again. Nothing was moved.",
            ),
            (
                TrashFailure::Missing,
                "The file is missing. Reopen the folder to check its contents. Nothing was moved.",
            ),
        ] {
            let error = GuardedActionError::Trash(cause);
            assert_eq!(
                guarded_source_action_failure_message(EN, GuardedSourceAction::Trash, &error),
                expected
            );
            assert!(matches!(
                recovery.record_trash_failure(&error, 0),
                TrashDrain::MoveFailed
            ));
            assert_eq!(recovery.source_removal_preflight(EN), None);
        }

        let error = GuardedActionError::Trash(TrashFailure::Uncertain);
        assert!(matches!(
            recovery.record_trash_failure(&error, 0),
            TrashDrain::Unknown
        ));
        // A successful Undo for an earlier move must not dismiss this warning.
        recovery.clear(CurationKind::Restore);
        let message = guarded_source_action_failure_message(EN, GuardedSourceAction::Trash, &error);
        assert_eq!(message, key::TRASH_RECOVERY);
        assert!(!message.contains("Nothing was moved"));
        assert_eq!(
            recovery.source_removal_preflight(EN),
            Some(message.as_str())
        );
        assert_eq!(recovery.status(EN), Some(message));
    }

    #[test]
    fn source_bound_destructive_copy_is_exhaustive_and_path_free() {
        let trash_cases = [
            (
                GuardedActionError::Changed,
                "This file changed after it was displayed. Reload it before moving it to Trash. Nothing was moved.",
            ),
            (
                GuardedActionError::Missing,
                "This file is no longer available. Nothing was moved.",
            ),
            (
                GuardedActionError::Unsupported,
                "This filesystem entry cannot be safely moved from the displayed source. Nothing was moved.",
            ),
            (
                GuardedActionError::Unavailable,
                "Safe file identity could not be verified. Nothing was moved.",
            ),
            (
                GuardedActionError::OperationFailed("access denied".to_owned()),
                "Trash failed: access denied. Nothing was moved.",
            ),
        ];
        for (error, expected) in trash_cases {
            let message =
                guarded_source_action_failure_message(EN, GuardedSourceAction::Trash, &error);
            assert_eq!(message, expected);
            assert!(!message.contains("private"));
            assert!(!message.contains("album"));
        }

        let permanent_delete_cases = [
            (
                GuardedActionError::Changed,
                "This file changed after it was displayed. Reload it before deleting it. Nothing was deleted.",
            ),
            (
                GuardedActionError::Missing,
                "This file is no longer available. Nothing was deleted.",
            ),
            (
                GuardedActionError::Unsupported,
                "This filesystem entry cannot be safely deleted from the displayed source. Nothing was deleted.",
            ),
            (
                GuardedActionError::Unavailable,
                "Safe file identity could not be verified. Nothing was deleted.",
            ),
            (
                GuardedActionError::OperationFailed("access denied".to_owned()),
                "Delete failed: access denied. Nothing was deleted.",
            ),
        ];
        for (error, expected) in permanent_delete_cases {
            let message = guarded_source_action_failure_message(
                EN,
                GuardedSourceAction::PermanentDelete,
                &error,
            );
            assert_eq!(message, expected);
            assert!(!message.contains("private"));
            assert!(!message.contains("album"));
        }
    }

    #[test]
    fn single_trash_copy_routes_every_move_to_a_real_recovery_path() {
        assert_eq!(
            single_trash_result_message(EN, true, false),
            "Moved to Trash. Undo with U."
        );
        assert_eq!(
            single_trash_result_message(EN, false, true),
            "Moved to Trash, but U is unavailable for this move. Use the system Trash; U still restores the previous Trash action."
        );
        assert_eq!(
            single_trash_result_message(EN, false, false),
            "Moved to Trash, but U is unavailable for this move. Use the system Trash for recovery."
        );
    }

    #[test]
    fn permanent_delete_name_fills_once() {
        assert_eq!(
            permanent_delete_description(EN, "bad???gpj"),
            "Delete \"bad???gpj\" forever?\n\nThis skips the system Trash and cannot be undone from viewr."
        );
        assert_eq!(
            permanent_delete_description(Language::Spanish, "bad???gpj"),
            "\u{00BF}Eliminar \"bad???gpj\" para siempre?\n\nEsto omite la papelera del sistema y no se puede deshacer desde viewr."
        );
        assert_eq!(
            permanent_delete_success_message(Language::French, "bad???gpj", true),
            "\u{00AB} bad???gpj \u{00BB} a \u{00E9}t\u{00E9} supprim\u{00E9} d\u{00E9}finitivement. Cette action est irr\u{00E9}versible ; U restaure encore l\u{2019}action pr\u{00E9}c\u{00E9}dente de la corbeille."
        );
        assert_eq!(
            permanent_delete_success_message(Language::German, "bad???gpj", false),
            "\u{201E}bad???gpj\u{201C} wurde endg\u{00FC}ltig gel\u{00F6}scht. Dies kann nicht r\u{00FC}ckg\u{00E4}ngig gemacht werden."
        );
        assert_eq!(
            permanent_delete_description(EN, "keep {name}"),
            "Delete \"keep {name}\" forever?\n\nThis skips the system Trash and cannot be undone from viewr."
        );
        let pseudo = sentence_with_name(Language::Pseudo, key::DELETED, "bad???gpj");
        assert!(pseudo.contains("bad???gpj"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{name}"));
    }

    #[test]
    fn permanent_delete_success_copy_disambiguates_prior_trash_undo() {
        assert_eq!(
            permanent_delete_success_message(EN, "bad???gpj", true),
            "Permanently deleted \"bad???gpj\". This cannot be undone; U still restores the previous Trash action."
        );
        assert_eq!(
            permanent_delete_success_message(EN, "bad???gpj", false),
            "Permanently deleted \"bad???gpj\". This cannot be undone."
        );
    }

    #[test]
    fn permanent_delete_confirmation_is_bounded_and_label_exact() {
        let description = permanent_delete_description(EN, "bad???gpj");
        assert!(description.starts_with("Delete \"bad???gpj\" forever?"));
        assert_eq!(description.matches('\n').count(), 2);
        assert!(description.contains("system Trash"));
        assert!(!description.contains('\\'));
        assert!(!description.contains('/'));

        assert!(permanent_delete_confirmed(
            EN,
            Some(permanent_delete_action(EN))
        ));
        assert!(!permanent_delete_confirmed(EN, Some("Cancel")));
        assert!(!permanent_delete_confirmed(EN, None));
        assert!(!permanent_delete_confirmed(EN, Some("Ok")));
    }

    #[test]
    fn removal_unready_copy_names_the_wait_without_a_silent_no_op() {
        assert_eq!(
            removal_unready_message(EN, GuardedSourceAction::Trash, true, false, false),
            Some("Wait for this photo to finish opening before moving it to Trash")
        );
        assert_eq!(
            removal_unready_message(EN, GuardedSourceAction::PermanentDelete, true, true, false),
            Some("Wait for this photo to finish opening before permanently deleting it")
        );
        assert_eq!(
            removal_unready_message(EN, GuardedSourceAction::Trash, false, true, true),
            Some("Reload or open another image before moving it to Trash")
        );
        assert_eq!(
            removal_unready_message(EN, GuardedSourceAction::PermanentDelete, false, true, false),
            Some("Wait for the selected image to finish opening before permanently deleting it")
        );
        assert_eq!(
            removal_unready_message(
                EN,
                GuardedSourceAction::PermanentDelete,
                false,
                false,
                false
            ),
            None
        );
    }

    #[test]
    fn restore_outside_view_fills_each_half_once() {
        let counts = RestoreOutcomeCounts {
            restored: 2,
            retry_now: 0,
            resolve_then_retry: 0,
            manual_review: 0,
            terminal: 0,
            first_failure: None,
            active_playlist: false,
        };
        assert_eq!(
            restore_result_message(EN, counts),
            "Restored 2 files; reopen the source folder to refresh its view"
        );
        assert_eq!(
            restore_result_message(Language::Spanish, counts),
            "Restaurado: 2 archivos; vuelva a abrir la carpeta de origen para actualizar su vista"
        );
        assert_eq!(
            restore_result_message(Language::French, counts),
            "Restauré : 2 fichiers ; rouvrez le dossier source pour actualiser son affichage"
        );
        assert_eq!(
            restore_result_message(Language::German, counts),
            "2 Dateien wiederhergestellt; öffnen Sie den Quellordner erneut, um die Ansicht zu aktualisieren"
        );
        assert_eq!(
            restored_outside_view(EN, "keep {reopen}", "keep {restored}"),
            "keep {reopen}; keep {restored}"
        );
        let pseudo = restore_result_message(Language::Pseudo, counts);
        assert!(pseudo.contains('2'));
        assert!(pseudo.contains("reopen the source folder to refresh its view"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{restored}"));
        assert!(!pseudo.contains("{reopen}"));
    }

    #[test]
    fn restore_clauses_join_with_the_catalog_separator() {
        let counts = RestoreOutcomeCounts {
            restored: 0,
            retry_now: 0,
            resolve_then_retry: 0,
            manual_review: 1,
            terminal: 1,
            first_failure: Some(TrashRestoreError::AmbiguousReceipt),
            active_playlist: true,
        };
        assert_eq!(
            restore_result_message(EN, counts),
            "Nothing restored; 1 file requires system Trash review; 1 file is no longer available for in-app restore."
        );
        assert_eq!(
            restore_result_message(Language::Spanish, counts),
            "No se restauró nada; 1 archivo requiere revisión en la papelera del sistema; 1 archivo ya no está disponible para restaurar dentro de la aplicación."
        );
        assert_eq!(
            restore_result_message(Language::French, counts),
            "Rien n\u{2019}a été restauré ; 1 fichier nécessite une vérification dans la corbeille du système ; 1 fichier n\u{2019}est plus disponible pour une restauration dans l\u{2019}application."
        );
        assert_eq!(
            restore_result_message(Language::German, counts),
            "Nichts wiederhergestellt; 1 Datei erfordert eine Prüfung im Papierkorb des Systems; 1 Datei steht für die Wiederherstellung in der App nicht mehr zur Verfügung."
        );
        assert_eq!(
            join_restore_clauses(EN, &["keep {left}".to_owned(), "keep ; ".to_owned()]),
            "keep {left}; keep ; ."
        );
        let pseudo = restore_result_message(Language::Pseudo, counts);
        let (open, close) = crate::locale::PSEUDO_MARKS;
        assert!(pseudo.contains(&format!("{open}; {close}")));
        assert!(pseudo.contains('1'));
        assert!(pseudo.ends_with('.'));
        assert!(!pseudo.contains("{files}"));
    }

    #[test]
    fn restore_copy_exposes_only_valid_retry_routes() {
        let cases = [
            (
                TrashRestoreError::DestinationOccupied,
                "Restore blocked: The original folder already contains an item with that name. Move or rename it, then retry with U.",
            ),
            (
                TrashRestoreError::AccessDenied,
                "Restore blocked: Access was denied. Check permissions, then retry with U.",
            ),
            (
                TrashRestoreError::OperationFailed,
                "Restore failed: The operating system could not restore the file. Retry with U.",
            ),
            (
                TrashRestoreError::MissingFromTrash,
                "The exact item is no longer in the system Trash. No retry remains in viewr.",
            ),
            (
                TrashRestoreError::AmbiguousReceipt,
                "The exact Trash receipt is ambiguous. Use the system Trash; no retry remains in viewr.",
            ),
            (
                TrashRestoreError::Unsupported,
                "In-app restore is unsupported on this platform. Use the system Trash; no retry remains in viewr.",
            ),
            (
                TrashRestoreError::InvalidReceipt,
                "The exact Trash receipt is unavailable. Use the system Trash; no retry remains in viewr.",
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(single_restore_failure_message(EN, error), expected);
        }

        assert_eq!(
            restore_result_message(
                EN,
                RestoreOutcomeCounts {
                    restored: 1,
                    retry_now: 0,
                    resolve_then_retry: 0,
                    manual_review: 0,
                    terminal: 0,
                    first_failure: None,
                    active_playlist: true,
                },
            ),
            "Restored 1 file"
        );
        assert_eq!(
            restore_result_message(
                EN,
                RestoreOutcomeCounts {
                    restored: 2,
                    retry_now: 0,
                    resolve_then_retry: 0,
                    manual_review: 0,
                    terminal: 0,
                    first_failure: None,
                    active_playlist: false,
                },
            ),
            "Restored 2 files; reopen the source folder to refresh its view"
        );
        assert_eq!(
            restore_result_message(
                EN,
                RestoreOutcomeCounts {
                    restored: 1,
                    retry_now: 1,
                    resolve_then_retry: 1,
                    manual_review: 1,
                    terminal: 1,
                    first_failure: Some(TrashRestoreError::OperationFailed),
                    active_playlist: true,
                },
            ),
            "Restored 1 file; 1 file can retry with U; 1 file needs the blocking condition resolved, then U can retry; 1 file requires system Trash review; 1 file is no longer available for in-app restore."
        );
        let manual_only = restore_result_message(
            EN,
            RestoreOutcomeCounts {
                restored: 0,
                retry_now: 0,
                resolve_then_retry: 0,
                manual_review: 1,
                terminal: 1,
                first_failure: Some(TrashRestoreError::AmbiguousReceipt),
                active_playlist: true,
            },
        );
        assert_eq!(
            manual_only,
            "Nothing restored; 1 file requires system Trash review; 1 file is no longer available for in-app restore."
        );
        assert!(!manual_only.contains('U'));
    }
}
