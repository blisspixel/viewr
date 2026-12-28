//! Source-bound Trash, permanent delete, and exact-receipt restore.
//!
//! Default deletes use the platform recycle bin with volume guards (never a
//! raw unlink). Permanent delete is opt-in and should only run after an explicit
//! confirmation in the UI.

use std::collections::HashSet;
#[cfg(any(
    test,
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
use std::ffi::OsStr;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[cfg(target_os = "linux")]
mod linux_volume;
#[cfg(target_os = "windows")]
mod windows_volume;

/// Platform errors are never displayed verbatim. A provider can fail even
/// after it has accepted the move, in which case the folder must be reviewed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrashFailure {
    Unavailable,
    Denied,
    Busy,
    Missing,
    Uncertain,
}

impl TrashFailure {
    /// A native error may refer to a missing destination even when it
    /// nominally reports a missing source.
    #[cfg(any(test, target_os = "windows", target_os = "macos"))]
    pub(crate) const fn with_source_present(self) -> Self {
        match self {
            Self::Missing => Self::Unavailable,
            other => other,
        }
    }

    const fn category(self) -> &'static str {
        match self {
            Self::Unavailable => "trash_unavailable",
            Self::Denied => "trash_access_denied",
            Self::Busy => "trash_busy",
            Self::Missing => "trash_source_missing",
            Self::Uncertain => "trash_outcome_unknown",
        }
    }
}

/// Record of a successful trash operation, enough to attempt undo.
#[derive(Debug, Clone)]
pub struct TrashedFile {
    /// Platform receipt identifying the original and trashed locations.
    pub receipt: TrashReceipt,
    /// Playlist index at the time of delete (for restore placement).
    pub playlist_index: usize,
}

/// The durable-in-process information required to undo a trash operation.
#[derive(Clone)]
pub struct TrashReceipt {
    original_path: PathBuf,
    /// macOS does not expose a trash listing API, so preserve the exact URL
    /// returned by `NSFileManager`.
    trashed_path: Option<PathBuf>,
    /// Exact Windows or Freedesktop Trash item identifier captured after moving.
    ///
    /// This remains in process memory and is never logged or persisted. Restore
    /// never falls back to matching only the original pathname.
    platform_id: Option<OsString>,
    /// Live identity handle for the exact object moved to Trash.
    ///
    /// Keeping the handle open prevents identifier reuse while this receipt owns
    /// in-app restore. The handle and its native identity are never exposed.
    restore_source: Option<Arc<crate::fs::ImageSource>>,
    /// Fixed, path-private evidence describing exact-receipt capture.
    capture_status: TrashReceiptCaptureStatus,
}

impl std::fmt::Debug for TrashReceipt {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TrashReceipt")
            .field("has_platform_id", &self.platform_id.is_some())
            .field("has_trashed_path", &self.trashed_path.is_some())
            .field("has_restore_source", &self.restore_source.is_some())
            .field("capture_status", &self.capture_status.category())
            .finish_non_exhaustive()
    }
}

impl TrashReceipt {
    /// Path the item occupied before it was moved to trash.
    #[must_use]
    pub fn original_path(&self) -> &Path {
        &self.original_path
    }

    /// Whether this receipt identifies one exact item for in-app restore.
    #[must_use]
    pub(crate) fn can_restore_in_app(&self) -> bool {
        if self.restore_source.is_none() {
            return false;
        }

        #[cfg(target_os = "macos")]
        {
            self.trashed_path.is_some()
        }

        #[cfg(any(
            target_os = "windows",
            all(
                unix,
                not(target_os = "macos"),
                not(target_os = "ios"),
                not(target_os = "android")
            )
        ))]
        {
            self.platform_id.is_some()
        }

        #[cfg(not(any(
            target_os = "macos",
            target_os = "windows",
            all(
                unix,
                not(target_os = "macos"),
                not(target_os = "ios"),
                not(target_os = "android")
            )
        )))]
        {
            false
        }
    }

    #[must_use]
    pub(crate) const fn capture_status(&self) -> TrashReceiptCaptureStatus {
        self.capture_status
    }

    /// Retained handle for the exact object named by a successful restore
    /// receipt. This handle stays valid across the Trash round trip.
    #[must_use]
    pub(crate) fn restore_source(&self) -> Option<&crate::fs::ImageSource> {
        self.restore_source.as_deref()
    }

    /// Reopen the restored pathname only when it still names the receipt's
    /// exact retained object, refreshing version evidence after the rename.
    pub(crate) fn open_restored_source(&self) -> Option<crate::fs::ImageSource> {
        self.restore_source
            .as_deref()?
            .reopen_current_regular(&self.original_path)
            .ok()
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        original_path: PathBuf,
        restore_source: Arc<crate::fs::ImageSource>,
    ) -> Self {
        Self {
            trashed_path: Some(original_path.clone()),
            platform_id: Some(OsString::from("test-trash-item")),
            original_path,
            restore_source: Some(restore_source),
            capture_status: TrashReceiptCaptureStatus::Bound,
        }
    }

    #[cfg(test)]
    pub(crate) fn without_restore_for_test(original_path: PathBuf) -> Self {
        Self {
            original_path,
            trashed_path: None,
            platform_id: None,
            restore_source: None,
            capture_status: TrashReceiptCaptureStatus::NoCandidate,
        }
    }
}

/// Fixed, path-private result of attempting to bind a native Trash receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    target_os = "macos",
    allow(
        dead_code,
        reason = "shared diagnostic categories include Windows and Linux listing outcomes"
    )
)]
pub(crate) enum TrashReceiptCaptureStatus {
    Bound,
    /// Historical category for a pre-move listing failure. Capture no longer
    /// pre-lists Trash, but restore and diagnostic code still understand it.
    #[allow(dead_code)] // retained so older capture evidence categories stay complete
    PreListFailed,
    PostListFailed,
    NoCandidate,
    AmbiguousCandidate,
    IdentityMismatch,
    Unsupported,
    NotAttempted,
}

impl TrashReceiptCaptureStatus {
    #[must_use]
    pub(crate) const fn category(self) -> &'static str {
        match self {
            Self::Bound => "bound",
            Self::PreListFailed => "pre_list_failed",
            Self::PostListFailed => "post_list_failed",
            Self::NoCandidate => "no_candidate",
            Self::AmbiguousCandidate => "ambiguous_candidate",
            Self::IdentityMismatch => "identity_mismatch",
            Self::Unsupported => "unsupported",
            Self::NotAttempted => "not_attempted",
        }
    }
}

/// Fixed restore failure evidence and its safe next action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    target_os = "macos",
    allow(
        dead_code,
        reason = "shared recovery copy includes Windows/Linux-only failure categories"
    )
)]
pub(crate) enum TrashRestoreError {
    DestinationOccupied,
    AccessDenied,
    OperationFailed,
    MissingFromTrash,
    AmbiguousReceipt,
    Unsupported,
    InvalidReceipt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrashRestoreDisposition {
    RetryNow,
    ResolveThenRetry,
    ManualReview,
    Terminal,
}

impl TrashRestoreError {
    /// A provider can report an error after it has committed a restore.
    /// Never offer a retry against an item that cannot be verified in Trash.
    pub(crate) const fn after_move_error(self, still_in_trash: bool) -> Self {
        if still_in_trash {
            self
        } else {
            Self::InvalidReceipt
        }
    }

    #[must_use]
    pub(crate) const fn disposition(self) -> TrashRestoreDisposition {
        match self {
            Self::OperationFailed => TrashRestoreDisposition::RetryNow,
            Self::DestinationOccupied | Self::AccessDenied => {
                TrashRestoreDisposition::ResolveThenRetry
            }
            Self::AmbiguousReceipt | Self::Unsupported | Self::InvalidReceipt => {
                TrashRestoreDisposition::ManualReview
            }
            Self::MissingFromTrash => TrashRestoreDisposition::Terminal,
        }
    }

    #[must_use]
    pub(crate) const fn category(self) -> &'static str {
        match self {
            Self::DestinationOccupied => "destination_occupied",
            Self::AccessDenied => "access_denied",
            Self::OperationFailed => "operation_failed",
            Self::MissingFromTrash => "exact_item_missing",
            Self::AmbiguousReceipt => "ambiguous_receipt",
            Self::Unsupported => "unsupported",
            Self::InvalidReceipt => "invalid_receipt",
        }
    }

    #[must_use]
    pub(crate) const fn message(self) -> &'static str {
        match self {
            Self::DestinationOccupied => {
                "the original folder already contains an item with that name"
            }
            Self::AccessDenied => "restore access was denied",
            Self::OperationFailed => "the operating system could not restore the file",
            Self::MissingFromTrash => "the exact item is no longer in the system Trash",
            Self::AmbiguousReceipt => "the exact Trash receipt is ambiguous",
            Self::Unsupported => "in-app restore is unsupported on this platform",
            Self::InvalidReceipt => "the exact Trash receipt is unavailable",
        }
    }
}

#[derive(Debug)]
pub(crate) struct TrashRestoreFailure {
    pub(crate) record: TrashedFile,
    pub(crate) error: TrashRestoreError,
}

pub(crate) struct TrashRestoreOutcome {
    pub(crate) restored: Vec<TrashedFile>,
    pub(crate) failures: Vec<TrashRestoreFailure>,
}

impl TrashRestoreOutcome {
    /// A consumed receipt can leave an empty playlist without an anchor.
    /// Use the original location only for a rescan in the same folder scope.
    pub(crate) fn reconciliation_path(&self) -> Option<&Path> {
        self.failures
            .iter()
            .find(|failure| {
                matches!(
                    failure.error.disposition(),
                    TrashRestoreDisposition::ManualReview | TrashRestoreDisposition::Terminal
                )
            })
            .map(|failure| failure.record.receipt.original_path())
    }

    #[must_use]
    pub(crate) fn failure_count(&self, disposition: TrashRestoreDisposition) -> usize {
        self.failures
            .iter()
            .filter(|failure| failure.error.disposition() == disposition)
            .count()
    }

    #[must_use]
    pub(crate) fn first_failure(&self) -> Option<TrashRestoreError> {
        self.failures.first().map(|failure| failure.error)
    }

    #[must_use]
    pub(crate) fn restored_playlist_index(&self, original_index: usize) -> usize {
        let missing_before = self
            .failures
            .iter()
            .filter(|failure| failure.record.playlist_index < original_index)
            .count();
        original_index.saturating_sub(missing_before)
    }

    pub(crate) fn take_retryable_records(&mut self) -> Vec<TrashedFile> {
        let failures = std::mem::take(&mut self.failures);
        let omitted_indices = failures
            .iter()
            .filter(|failure| {
                matches!(
                    failure.error.disposition(),
                    TrashRestoreDisposition::ManualReview | TrashRestoreDisposition::Terminal
                )
            })
            .map(|failure| failure.record.playlist_index)
            .collect::<Vec<_>>();
        let mut retryable = failures
            .into_iter()
            .filter(|failure| {
                matches!(
                    failure.error.disposition(),
                    TrashRestoreDisposition::RetryNow | TrashRestoreDisposition::ResolveThenRetry
                )
            })
            .map(|failure| failure.record)
            .collect::<Vec<_>>();
        rebase_trashed_file_indices(&mut retryable, &omitted_indices);
        retryable
    }
}

pub(crate) fn rebase_trashed_file_indices(records: &mut [TrashedFile], omitted_indices: &[usize]) {
    for record in records {
        let omitted_before = omitted_indices
            .iter()
            .filter(|index| **index < record.playlist_index)
            .count();
        record.playlist_index = record.playlist_index.saturating_sub(omitted_before);
    }
}

pub(crate) fn rebase_trashed_file_indices_after_current_removals(
    records: &mut [TrashedFile],
    removed_current_indices: &[usize],
) {
    let pending_indices = records
        .iter()
        .map(|record| record.playlist_index)
        .collect::<Vec<_>>();
    for record in records {
        let pending_before = pending_indices
            .iter()
            .filter(|index| **index < record.playlist_index)
            .count();
        let current_gap = record.playlist_index.saturating_sub(pending_before);
        let removed_before = removed_current_indices
            .iter()
            .filter(|index| **index < current_gap)
            .count();
        record.playlist_index = record.playlist_index.saturating_sub(removed_before);
    }
}

/// Why a source-bound action failed or could not be confirmed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum GuardedActionError {
    /// The pathname no longer identifies the accepted presentation source.
    Changed,
    /// The accepted source has disappeared from its pathname.
    Missing,
    /// The source or current entry is a link, reparse point, or non-regular object.
    Unsupported,
    /// The operating system would not provide trustworthy identity evidence.
    Unavailable,
    /// Source identity matched, but the platform operation failed.
    OperationFailed(String),
    Trash(TrashFailure),
}

impl GuardedActionError {
    /// Fixed path-private category for operator diagnostics.
    #[must_use]
    pub(crate) fn category(&self) -> &'static str {
        match self {
            Self::Changed => "changed",
            Self::Missing => "missing",
            Self::Unsupported => "unsupported",
            Self::Unavailable => "identity_unavailable",
            Self::OperationFailed(_) => "operation_failed",
            Self::Trash(error) => error.category(),
        }
    }
}

/// After removing `removed` paths from `files`, return the index to show next.
///
/// Prefers the slot that previously held `old_index` (the image that "took the
/// place" of a deleted one). Clamps when the list shrinks past the end.
#[must_use]
/// Choose the catalog index to present after `removed` paths leave the playlist.
///
/// `old_index` is the pre-removal catalog index of the deleted selection. Callers
/// that already moved selection elsewhere should not use this helper to force
/// navigation; they should keep the surviving selection path instead.
pub fn index_after_removals(files: &[PathBuf], old_index: usize, removed: &[PathBuf]) -> usize {
    if files.is_empty() {
        return 0;
    }
    // Post-removal list only: clamping lands on the image that filled the deleted
    // slot, or the new last image when the deleted selection was the end.
    let _ = removed;
    old_index.min(files.len().saturating_sub(1))
}

/// Remove every path in `to_remove` from `files`, preserving relative order.
///
/// Returns the paths that were actually present and removed.
pub fn remove_from_playlist(files: &mut Vec<PathBuf>, to_remove: &[PathBuf]) -> Vec<PathBuf> {
    let kill: HashSet<&Path> = to_remove.iter().map(PathBuf::as_path).collect();
    let mut removed = Vec::new();
    files.retain(|p| {
        if kill.contains(p.as_path()) {
            removed.push(p.clone());
            false
        } else {
            true
        }
    });
    removed
}

/// Move `path` to the system trash / recycle bin.
///
/// # Errors
/// Returns a human-readable reason if the platform trash API fails.
pub fn move_to_trash(path: &Path) -> Result<TrashReceipt, String> {
    let source = Arc::new(
        crate::fs::ImageSource::open(path)
            .map_err(|error| file_access_failure(error.kind()).to_owned())?,
    );
    move_source_to_trash(path, &source).map_err(|error| match error {
        GuardedActionError::OperationFailed(message) => message,
        other => other.category().to_owned(),
    })
}

fn move_to_trash_unbound(
    path: &Path,
    restore_source: Arc<crate::fs::ImageSource>,
    #[cfg(target_os = "linux")] home_trash: Option<PathBuf>,
) -> Result<TrashReceipt, TrashFailure> {
    let original_path =
        crate::fs::canonical_existing_file_path(path).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => TrashFailure::Missing,
            std::io::ErrorKind::PermissionDenied => TrashFailure::Denied,
            std::io::ErrorKind::ResourceBusy => TrashFailure::Busy,
            _ => TrashFailure::Unavailable,
        })?;

    #[cfg(target_os = "macos")]
    let (trashed_path, capture_status) = {
        let trashed_path = crate::macos::move_to_trash(&original_path, &restore_source)?;
        if restore_source.same_object_at_path(&trashed_path) {
            (Some(trashed_path), TrashReceiptCaptureStatus::Bound)
        } else {
            (None, TrashReceiptCaptureStatus::IdentityMismatch)
        }
    };

    #[cfg(target_os = "linux")]
    let platform_id = Some(linux_volume::move_file(
        &original_path,
        &restore_source,
        home_trash,
    )?);
    #[cfg(not(target_os = "linux"))]
    let platform_id = None;
    #[cfg(target_os = "windows")]
    windows_volume::move_file(&original_path, &restore_source)?;
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    return Err(TrashFailure::Unavailable);
    #[cfg(not(target_os = "macos"))]
    let trashed_path = None;

    #[cfg(not(target_os = "macos"))]
    let capture_status = if cfg!(any(
        target_os = "windows",
        all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        )
    )) {
        TrashReceiptCaptureStatus::NotAttempted
    } else {
        TrashReceiptCaptureStatus::Unsupported
    };

    Ok(TrashReceipt {
        original_path,
        trashed_path,
        platform_id,
        restore_source: Some(restore_source),
        capture_status,
    })
}

/// Resolve the Trash environment before the last source check. Linux
/// reserves an exact receipt. Windows lists the Recycle Bin after the move.
#[cfg_attr(not(target_os = "linux"), derive(Clone, Copy))]
struct TrashReceiptCapture {
    #[cfg(target_os = "linux")]
    home_trash: Option<PathBuf>,
}

impl TrashReceiptCapture {
    fn new() -> Self {
        Self {
            #[cfg(target_os = "linux")]
            home_trash: linux_home_trash_dir(),
        }
    }

    fn move_and_bind(
        path: &Path,
        source: Arc<crate::fs::ImageSource>,
        capture: Self,
    ) -> Result<TrashReceipt, TrashFailure> {
        let Self {
            #[cfg(target_os = "linux")]
            home_trash,
        } = capture;
        let mut receipt = move_to_trash_unbound(
            path,
            source,
            #[cfg(target_os = "linux")]
            home_trash,
        )?;
        Self::bind_receipts(std::iter::once(&mut receipt));
        Ok(receipt)
    }

    fn bind_receipts<'a>(receipts: impl IntoIterator<Item = &'a mut TrashReceipt>) {
        #[cfg(target_os = "windows")]
        {
            let receipts_vec: Vec<&'a mut TrashReceipt> = receipts.into_iter().collect();
            let (remote_receipts, local_receipts): (Vec<_>, Vec<_>) = receipts_vec
                .into_iter()
                .partition(|receipt| is_remote_path(&receipt.original_path));

            for receipt in remote_receipts {
                receipt.platform_id = None;
                receipt.capture_status = TrashReceiptCaptureStatus::NoCandidate;
            }

            if !local_receipts.is_empty() {
                Self::bind_receipts_with(local_receipts, trash::os_limited::list);
            }
        }

        #[cfg(target_os = "linux")]
        {
            let receipts_vec: Vec<&'a mut TrashReceipt> = receipts.into_iter().collect();
            let items = receipts_vec
                .iter()
                .map(|receipt| {
                    let path = Path::new(
                        receipt
                            .platform_id
                            .as_ref()
                            .ok_or(TrashRestoreError::InvalidReceipt)?,
                    );
                    parse_trashinfo_file(path, derive_trashinfo_relative_base(path).as_deref())
                })
                .collect::<Result<Vec<_>, _>>();
            Self::bind_receipts_with(receipts_vec, || items);
        }

        #[cfg(all(
            unix,
            not(target_os = "linux"),
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        ))]
        {
            Self::bind_receipts_with(receipts, trash::os_limited::list);
        }

        #[cfg(not(any(
            target_os = "windows",
            all(
                unix,
                not(target_os = "macos"),
                not(target_os = "ios"),
                not(target_os = "android")
            )
        )))]
        {
            for _ in receipts {}
        }
    }

    #[cfg(any(
        target_os = "windows",
        all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        )
    ))]
    fn bind_receipts_with<'a, E>(
        receipts: impl IntoIterator<Item = &'a mut TrashReceipt>,
        list: impl FnOnce() -> Result<Vec<trash::TrashItem>, E>,
    ) {
        let mut receipts = receipts.into_iter().peekable();
        if receipts.peek().is_none() {
            return;
        }

        let items = list();
        let Ok(items) = items else {
            for receipt in receipts {
                receipt.platform_id = None;
                receipt.capture_status = TrashReceiptCaptureStatus::PostListFailed;
            }
            return;
        };

        for receipt in receipts {
            match exact_trash_item_id_for_receipt(&items, receipt) {
                Ok(platform_id) => {
                    receipt.platform_id = Some(platform_id);
                    receipt.capture_status = TrashReceiptCaptureStatus::Bound;
                }
                Err(status) => {
                    receipt.platform_id = None;
                    receipt.capture_status = status;
                }
            }
        }
    }
}

fn source_bound_trash_with<T>(
    path: &Path,
    source: &Arc<crate::fs::ImageSource>,
    prepare: impl FnOnce() -> T,
    trash: impl FnOnce(&Path, Arc<crate::fs::ImageSource>, T) -> Result<TrashReceipt, TrashFailure>,
) -> Result<TrashReceipt, GuardedActionError> {
    let prepared = prepare();
    verify_accepted_source(path, source)?;
    trash(path, Arc::clone(source), prepared).map_err(GuardedActionError::Trash)
}

/// Move the current entry to Trash only if it is still the accepted source.
///
/// # Errors
/// Returns a fixed source-rejection category or the path-private platform error.
pub(crate) fn move_source_to_trash(
    path: &Path,
    source: &Arc<crate::fs::ImageSource>,
) -> Result<TrashReceipt, GuardedActionError> {
    source_bound_trash_with(
        path,
        source,
        TrashReceiptCapture::new,
        TrashReceiptCapture::move_and_bind,
    )
}

/// Permanently delete `path` (not recoverable via OS trash).
///
/// Callers must obtain explicit user confirmation first.
///
/// # Errors
/// Returns a human-readable reason if the filesystem remove fails.
pub fn permanent_delete(path: &Path) -> Result<(), String> {
    std::fs::remove_file(path).map_err(|error| file_access_failure(error.kind()).to_owned())
}

/// Permanently delete the current entry only if it is still the accepted source.
///
/// Callers must obtain explicit user confirmation first. A separate pre-confirmation
/// call to [`verify_accepted_source_native`] avoids presenting a stale destructive
/// prompt without reading the whole file on the event loop; this function performs
/// the full content check after confirmation immediately before deletion.
///
/// # Errors
/// Returns a fixed source-rejection category or the path-private filesystem error.
pub(crate) fn permanent_delete_source(
    path: &Path,
    source: &crate::fs::ImageSource,
) -> Result<(), GuardedActionError> {
    #[cfg(unix)]
    {
        verify_accepted_source(path, source)?;
        let Some(file_name) = path.file_name().filter(|name| !name.is_empty()) else {
            return Err(GuardedActionError::Unavailable);
        };
        let parent_path = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let canonical_parent = parent_path.canonicalize().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                GuardedActionError::Missing
            } else {
                GuardedActionError::OperationFailed(file_access_failure(error.kind()).to_owned())
            }
        })?;
        let parent = crate::fs::DirectorySource::open(&canonical_parent).map_err(|error| {
            GuardedActionError::OperationFailed(file_access_failure(error.kind()).to_owned())
        })?;
        let entry_identity = parent.open_image_identity(file_name).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                GuardedActionError::Missing
            } else if error.kind() == std::io::ErrorKind::InvalidInput
                || error.raw_os_error() == Some(libc::ELOOP)
            {
                GuardedActionError::Changed
            } else {
                GuardedActionError::Unavailable
            }
        })?;
        if !entry_identity.same_object(source) {
            return Err(GuardedActionError::Changed);
        }
        parent.unlink_regular_entry(file_name).map_err(|error| {
            GuardedActionError::OperationFailed(file_access_failure(error.kind()).to_owned())
        })
    }
    #[cfg(target_os = "windows")]
    {
        verify_accepted_source(path, source)?;
        crate::fs::delete_regular_file_if_same_object(path, source, true).map_err(|error| {
            match error {
                crate::fs::HandleDeleteError::Missing => GuardedActionError::Missing,
                crate::fs::HandleDeleteError::Changed
                | crate::fs::HandleDeleteError::Unsupported => GuardedActionError::Changed,
                crate::fs::HandleDeleteError::OperationFailed(io_error) => {
                    GuardedActionError::OperationFailed(
                        file_access_failure(io_error.kind()).to_owned(),
                    )
                }
            }
        })
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        guarded_source_action_with(path, source, permanent_delete)
    }
}

/// Verify that `path` still identifies the source which supplied accepted pixels.
///
/// # Errors
/// Returns a fixed category when object identity cannot be proven unchanged.
pub(crate) fn verify_accepted_source(
    path: &Path,
    source: &crate::fs::ImageSource,
) -> Result<(), GuardedActionError> {
    classify_source_match(source.matches_path(path))
}

/// Perform the bounded native-only check used before presenting a destructive
/// confirmation. The post-confirmation worker repeats the full content check.
pub(crate) fn verify_accepted_source_native(
    path: &Path,
    source: &crate::fs::ImageSource,
) -> Result<(), GuardedActionError> {
    classify_source_match(source.matches_path_native(path))
}

fn classify_source_match(
    source_match: crate::fs::ImageSourceMatch,
) -> Result<(), GuardedActionError> {
    match source_match {
        crate::fs::ImageSourceMatch::Same => Ok(()),
        crate::fs::ImageSourceMatch::Changed => Err(GuardedActionError::Changed),
        crate::fs::ImageSourceMatch::Missing => Err(GuardedActionError::Missing),
        crate::fs::ImageSourceMatch::Unsupported => Err(GuardedActionError::Unsupported),
        crate::fs::ImageSourceMatch::Unavailable => Err(GuardedActionError::Unavailable),
    }
}

#[cfg_attr(
    any(unix, target_os = "windows"),
    allow(
        dead_code,
        reason = "used by fallback permanent_delete_source targets and unit tests"
    )
)]
fn guarded_source_action_with<T>(
    path: &Path,
    source: &crate::fs::ImageSource,
    action: impl FnOnce(&Path) -> Result<T, String>,
) -> Result<T, GuardedActionError> {
    verify_accepted_source(path, source)?;
    action(path).map_err(GuardedActionError::OperationFailed)
}

/// Best-effort restore of a previously trashed path from the OS trash.
///
/// # Errors
/// Returns an error if the trash cannot be listed, the item is gone, or restore fails.
pub fn restore_from_trash(receipt: &TrashReceipt) -> Result<(), String> {
    restore_from_trash_platform(receipt).map_err(|error| error.message().to_owned())
}

#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "linux"),
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
pub(crate) fn restore_trash_batch(records: Vec<TrashedFile>) -> TrashRestoreOutcome {
    restore_trash_batch_with_shared_state(
        records,
        || trash::os_limited::list().map_err(|error| trash_restore_error(&error)),
        restore_from_trash_snapshot,
    )
}

#[cfg(not(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "linux"),
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
)))]
pub(crate) fn restore_trash_batch(records: Vec<TrashedFile>) -> TrashRestoreOutcome {
    restore_trash_batch_with(records, restore_from_trash_platform)
}

fn restore_trash_batch_with(
    records: Vec<TrashedFile>,
    mut restore: impl FnMut(&TrashReceipt) -> Result<(), TrashRestoreError>,
) -> TrashRestoreOutcome {
    let mut restored = Vec::new();
    let mut failures = Vec::new();
    for record in records {
        match restore(&record.receipt) {
            Ok(()) => restored.push(record),
            Err(error) => {
                failures.push(TrashRestoreFailure { record, error });
            }
        }
    }
    TrashRestoreOutcome { restored, failures }
}

#[cfg(any(
    test,
    target_os = "windows",
    all(
        unix,
        not(target_os = "linux"),
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
fn restore_trash_batch_with_shared_state<S>(
    records: Vec<TrashedFile>,
    prepare: impl FnOnce() -> Result<S, TrashRestoreError>,
    mut restore: impl FnMut(&TrashReceipt, &mut S) -> Result<(), TrashRestoreError>,
) -> TrashRestoreOutcome {
    let mut shared = match prepare() {
        Ok(shared) => shared,
        Err(error) => {
            return TrashRestoreOutcome {
                restored: Vec::new(),
                failures: records
                    .into_iter()
                    .map(|record| TrashRestoreFailure { record, error })
                    .collect(),
            };
        }
    };
    restore_trash_batch_with(records, |receipt| restore(receipt, &mut shared))
}

#[cfg(target_os = "macos")]
fn restore_from_trash_platform(receipt: &TrashReceipt) -> Result<(), TrashRestoreError> {
    let trashed_path = receipt
        .trashed_path
        .as_deref()
        .ok_or(TrashRestoreError::InvalidReceipt)?;
    let restore_source = receipt
        .restore_source
        .as_deref()
        .ok_or(TrashRestoreError::InvalidReceipt)?;
    if !restore_source.same_object_at_path(trashed_path) {
        return Err(TrashRestoreError::InvalidReceipt);
    }
    crate::macos::restore_from_trash(trashed_path, &receipt.original_path, restore_source)
}

#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "linux"),
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
fn restore_from_trash_platform(receipt: &TrashReceipt) -> Result<(), TrashRestoreError> {
    let mut items = trash::os_limited::list().map_err(|error| trash_restore_error(&error))?;
    restore_from_trash_snapshot(receipt, &mut items)
}

#[cfg(target_os = "linux")]
fn restore_from_trash_platform(receipt: &TrashReceipt) -> Result<(), TrashRestoreError> {
    let expected_id = receipt
        .platform_id
        .as_ref()
        .ok_or(TrashRestoreError::InvalidReceipt)?;
    let restore_source = receipt
        .restore_source
        .as_deref()
        .ok_or(TrashRestoreError::InvalidReceipt)?;
    let info_path = Path::new(expected_id);
    if !info_path.is_absolute()
        || info_path.parent().and_then(Path::file_name) != Some(OsStr::new("info"))
        || info_path.extension() != Some(OsStr::new("trashinfo"))
        || info_path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(TrashRestoreError::InvalidReceipt);
    }
    let relative_base = derive_trashinfo_relative_base(info_path);
    let (item, info_file) = open_trashinfo_file(info_path, relative_base.as_deref())?;
    if !same_trash_origin(&receipt.original_path, &item.original_path()) {
        return Err(TrashRestoreError::InvalidReceipt);
    }
    if !trash_item_matches_source(&item, restore_source) {
        return Err(TrashRestoreError::InvalidReceipt);
    }
    linux_volume::restore(
        info_path,
        &info_file,
        &receipt.original_path,
        restore_source,
    )
}

#[cfg(target_os = "linux")]
const MAX_TRASHINFO_BYTES: u64 = 64 * 1024;

#[cfg(target_os = "linux")]
fn linux_home_trash_dir() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|value| !value.is_empty()) {
        let path = PathBuf::from(xdg);
        if path.is_absolute() {
            return Some(path.join("Trash"));
        }
    }
    let home = std::env::var_os("HOME").filter(|value| !value.is_empty())?;
    let path = PathBuf::from(home);
    path.is_absolute()
        .then(|| path.join(".local").join("share").join("Trash"))
}

#[cfg(target_os = "linux")]
fn parse_proc_mounts(contents: &[u8]) -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStringExt;

    let mut mounts = Vec::new();
    for raw_line in contents.split(|byte| *byte == b'\n') {
        let line = raw_line.trim_ascii_start();
        if line.is_empty() || line.starts_with(b"#") {
            continue;
        }
        let Some(encoded_mount) = line
            .split(|byte| matches!(byte, b' ' | b'\t'))
            .filter(|field| !field.is_empty())
            .nth(1)
        else {
            continue;
        };
        let Some(decoded) = decode_proc_mount_field(encoded_mount) else {
            continue;
        };
        if decoded.first() == Some(&b'/') {
            mounts.push(PathBuf::from(OsString::from_vec(decoded)));
        }
    }
    mounts
}

#[cfg(target_os = "linux")]
fn decode_proc_mount_field(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' {
            if bytes.get(index + 1) == Some(&b'\\') {
                decoded.push(b'\\');
                index += 2;
                continue;
            }
            if index + 3 < bytes.len()
                && bytes[index + 1..index + 4]
                    .iter()
                    .all(|byte| matches!(byte, b'0'..=b'7'))
            {
                let value = u16::from(bytes[index + 1] - b'0') * 64
                    + u16::from(bytes[index + 2] - b'0') * 8
                    + u16::from(bytes[index + 3] - b'0');
                let byte = u8::try_from(value).ok()?;
                if byte == 0 {
                    return None;
                }
                decoded.push(byte);
                index += 4;
                continue;
            }
            decoded.push(b'\\');
            index += 1;
        } else {
            if bytes[index] == 0 {
                return None;
            }
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    Some(decoded)
}

#[cfg(target_os = "linux")]
fn longest_mount_prefix<'a>(path: &Path, mounts: &'a [PathBuf]) -> Option<&'a Path> {
    use std::os::unix::ffi::OsStrExt;

    mounts
        .iter()
        .filter(|mount| path.starts_with(mount))
        .max_by_key(|mount| mount.as_os_str().as_bytes().len())
        .map(PathBuf::as_path)
}

#[cfg(target_os = "linux")]
fn candidate_trash_dirs_for_paths(
    paths: &[&Path],
    home_trash: Option<PathBuf>,
    mounts: &[PathBuf],
    uid: u32,
) -> Vec<(PathBuf, Option<PathBuf>)> {
    use std::os::unix::fs::MetadataExt;

    let mut dirs = Vec::new();
    let mut push_unique = |trash_dir: PathBuf, relative_base: Option<PathBuf>| {
        if !dirs.iter().any(|(existing, _)| existing == &trash_dir) {
            dirs.push((trash_dir, relative_base));
        }
    };
    let home_topdir = home_trash.as_deref().and_then(|home| {
        let canonical = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
        longest_mount_prefix(&canonical, mounts)
    });
    if let Some(home) = home_trash {
        let base = home.parent().map(Path::to_path_buf);
        push_unique(home, base);
    }
    for path in paths {
        let Some(topdir) = longest_mount_prefix(path, mounts) else {
            continue;
        };
        if Some(topdir) == home_topdir {
            continue;
        }
        let shared_root = topdir.join(".Trash");
        if let Ok(meta) = std::fs::symlink_metadata(&shared_root)
            && meta.is_dir()
            && (meta.mode() & 0o1000) != 0
        {
            let shared_user = shared_root.join(uid.to_string());
            let usable = match std::fs::symlink_metadata(&shared_user) {
                Ok(meta) => meta.is_dir() && meta.uid() == uid,
                Err(error) => error.kind() == std::io::ErrorKind::NotFound,
            };
            if usable {
                push_unique(shared_user, Some(topdir.to_path_buf()));
            }
        }
        let private_root = topdir.join(format!(".Trash-{uid}"));
        if let Ok(meta) = std::fs::symlink_metadata(&private_root)
            && meta.is_dir()
            && meta.uid() == uid
        {
            push_unique(private_root, Some(topdir.to_path_buf()));
        }
    }
    dirs
}

#[cfg(target_os = "linux")]
fn derive_trashinfo_relative_base(info_path: &Path) -> Option<PathBuf> {
    let trash_dir = info_path.parent()?.parent()?;
    let trash_name = trash_dir.file_name()?;
    let trash_parent = trash_dir.parent()?;
    if trash_parent.file_name() == Some(OsStr::new(".Trash")) {
        return trash_parent.parent().map(Path::to_path_buf);
    }
    if trash_name.as_encoded_bytes().starts_with(b".Trash-") {
        return Some(trash_parent.to_path_buf());
    }
    Some(trash_parent.to_path_buf())
}

#[cfg(target_os = "linux")]
fn decode_percent_bytes(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let value = if bytes[index] == b'%' {
            let hi = hex_nibble(*bytes.get(index + 1)?)?;
            let lo = hex_nibble(*bytes.get(index + 2)?)?;
            index += 3;
            (hi << 4) | lo
        } else {
            let byte = bytes[index];
            index += 1;
            byte
        };
        if value == 0 {
            return None;
        }
        output.push(value);
    }
    Some(output)
}

#[cfg(target_os = "linux")]
const fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn parse_ascii_digits(bytes: &[u8]) -> Option<i64> {
    if bytes.is_empty() || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let mut value = 0_i64;
    for &byte in bytes {
        value = value.checked_mul(10)?.checked_add(i64::from(byte - b'0'))?;
    }
    Some(value)
}

#[cfg(target_os = "linux")]
fn parse_deletion_date(value: &str) -> i64 {
    let bytes = value.trim().as_bytes();
    let bytes = if bytes.len() == 20 && bytes[19] == b'Z' {
        &bytes[..19]
    } else if bytes.len() == 19 {
        bytes
    } else {
        return 0;
    };
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return 0;
    }
    let (Some(year), Some(month), Some(day), Some(hour), Some(minute), Some(second)) = (
        parse_ascii_digits(&bytes[0..4]),
        parse_ascii_digits(&bytes[5..7]),
        parse_ascii_digits(&bytes[8..10]),
        parse_ascii_digits(&bytes[11..13]),
        parse_ascii_digits(&bytes[14..16]),
        parse_ascii_digits(&bytes[17..19]),
    ) else {
        return 0;
    };
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=60).contains(&second)
    {
        return 0;
    }
    // Howard Hinnant's civil-from-days inverse formula for proleptic Gregorian dates.
    let adjusted_year = year - i64::from(month <= 2);
    let era = adjusted_year.div_euclid(400);
    let yoe = adjusted_year - era * 400;
    let adjusted_month = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * adjusted_month + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86_400 + hour * 3_600 + minute * 60 + second
}

#[cfg(target_os = "linux")]
fn parse_trashinfo_file(
    info_path: &Path,
    relative_base: Option<&Path>,
) -> Result<trash::TrashItem, TrashRestoreError> {
    open_trashinfo_file(info_path, relative_base).map(|(item, _)| item)
}

#[cfg(target_os = "linux")]
fn open_trashinfo_file(
    info_path: &Path,
    relative_base: Option<&Path>,
) -> Result<(trash::TrashItem, std::fs::File), TrashRestoreError> {
    use std::io::Read;
    use std::os::unix::ffi::OsStringExt;

    let meta = std::fs::symlink_metadata(info_path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            TrashRestoreError::MissingFromTrash
        } else {
            restore_io_error(error.kind())
        }
    })?;
    if !meta.file_type().is_file() || meta.len() > MAX_TRASHINFO_BYTES {
        return Err(TrashRestoreError::InvalidReceipt);
    }
    let file = crate::fs::open_regular_file_no_follow(info_path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            TrashRestoreError::MissingFromTrash
        } else {
            restore_io_error(error.kind())
        }
    })?;
    let mut contents = String::new();
    (&file)
        .take(MAX_TRASHINFO_BYTES + 1)
        .read_to_string(&mut contents)
        .map_err(|_| TrashRestoreError::InvalidReceipt)?;
    if contents.len() as u64 > MAX_TRASHINFO_BYTES {
        return Err(TrashRestoreError::InvalidReceipt);
    }
    let mut lines = contents.lines();
    if lines.next().map(str::trim) != Some("[Trash Info]") {
        return Err(TrashRestoreError::InvalidReceipt);
    }
    let mut path_raw = None;
    let mut time_deleted = None;
    for line in lines {
        if let Some(value) = line.strip_prefix("Path=") {
            // Freedesktop Trash spec section 6: first occurrence wins.
            if path_raw.is_none() {
                path_raw = Some(value.trim());
            }
        } else if let Some(value) = line.strip_prefix("DeletionDate=")
            && time_deleted.is_none()
        {
            time_deleted = Some(parse_deletion_date(value));
        }
    }
    let decoded = path_raw
        .and_then(decode_percent_bytes)
        .ok_or(TrashRestoreError::InvalidReceipt)?;
    let parsed_path = PathBuf::from(OsString::from_vec(decoded));
    let original_path = if parsed_path.is_absolute() {
        parsed_path
    } else {
        if parsed_path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
        {
            return Err(TrashRestoreError::InvalidReceipt);
        }
        relative_base
            .ok_or(TrashRestoreError::InvalidReceipt)?
            .join(parsed_path)
    };
    let name = original_path
        .file_name()
        .filter(|name| !name.is_empty())
        .map(OsStr::to_os_string)
        .ok_or(TrashRestoreError::InvalidReceipt)?;
    let original_parent = original_path
        .parent()
        .ok_or(TrashRestoreError::InvalidReceipt)?
        .to_path_buf();
    Ok((
        trash::TrashItem {
            id: info_path.as_os_str().to_os_string(),
            name,
            original_parent,
            time_deleted: time_deleted.unwrap_or(0),
        },
        file,
    ))
}

#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "linux"),
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
fn restore_from_trash_snapshot(
    receipt: &TrashReceipt,
    items: &mut Vec<trash::TrashItem>,
) -> Result<(), TrashRestoreError> {
    let expected_id = receipt
        .platform_id
        .as_ref()
        .ok_or(TrashRestoreError::InvalidReceipt)?;
    let restore_source = receipt
        .restore_source
        .as_deref()
        .ok_or(TrashRestoreError::InvalidReceipt)?;
    let item = take_exact_trash_item(items, expected_id, &receipt.original_path)?;
    if !trash_item_matches_source(&item, restore_source) {
        return Err(TrashRestoreError::InvalidReceipt);
    }
    #[cfg(target_os = "windows")]
    windows_volume::check_restore(&receipt.original_path, restore_source)?;
    let trash_path = trash_item_data_path(&item);
    let item = restore_item_at_receipt(item, receipt);
    trash::os_limited::restore_all([item]).map_err(|error| {
        trash_restore_error(&error)
            .after_move_error(restore_source.same_object_at_path(&trash_path))
    })?;
    if !restore_source.same_object_at_path(&receipt.original_path) {
        return Err(TrashRestoreError::InvalidReceipt);
    }
    Ok(())
}

/// Restore to the receipt path, not the name the platform listing reported.
///
/// Windows Recycle Bin listings use the shell display name. When extensions
/// for known file types are hidden, `photo.jpg` is reported as `photo`, and
/// `restore_all` would move the file back under that shortened name.
#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
#[cfg(any(test, not(target_os = "linux")))]
fn restore_item_at_receipt(mut item: trash::TrashItem, receipt: &TrashReceipt) -> trash::TrashItem {
    let original = restore_destination_path(receipt.original_path());
    if let (Some(parent), Some(name)) = (original.parent(), original.file_name())
        && !parent.as_os_str().is_empty()
        && !name.is_empty()
    {
        item.original_parent = parent.to_path_buf();
        item.name = name.to_os_string();
    }
    item
}

/// The shell move accepts an ordinary path. `canonicalize` stores `\\?\C:\...`.
#[cfg(target_os = "windows")]
fn windows_shell_path(path: &Path) -> PathBuf {
    crate::fs::windows_shell_path(path)
}

#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
#[cfg(any(test, not(target_os = "linux")))]
fn restore_destination_path(path: &Path) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        windows_shell_path(path)
    }
    #[cfg(not(target_os = "windows"))]
    {
        path.to_path_buf()
    }
}

#[cfg(all(
    test,
    any(
        target_os = "windows",
        all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        )
    )
))]
fn exact_trash_item(
    mut items: Vec<trash::TrashItem>,
    expected_id: &OsString,
    original_path: &Path,
) -> Result<trash::TrashItem, TrashRestoreError> {
    take_exact_trash_item(&mut items, expected_id, original_path)
}

#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "linux"),
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    ),
    all(test, target_os = "linux")
))]
fn take_exact_trash_item(
    items: &mut Vec<trash::TrashItem>,
    expected_id: &OsString,
    original_path: &Path,
) -> Result<trash::TrashItem, TrashRestoreError> {
    let index = {
        let mut matching = items
            .iter()
            .enumerate()
            .filter(|(_, item)| &item.id == expected_id);
        let (index, item) = matching.next().ok_or(TrashRestoreError::MissingFromTrash)?;
        if matching.next().is_some() {
            return Err(TrashRestoreError::AmbiguousReceipt);
        }
        if !same_trash_origin(original_path, &item.original_path()) {
            return Err(TrashRestoreError::InvalidReceipt);
        }
        index
    };
    Ok(items.swap_remove(index))
}

#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
#[cfg(any(test, not(target_os = "linux")))]
fn trash_restore_error(error: &trash::Error) -> TrashRestoreError {
    match error {
        trash::Error::Os { code, .. } => {
            #[cfg(target_os = "windows")]
            {
                windows_volume::restore_error(*code)
            }
            #[cfg(not(target_os = "windows"))]
            {
                restore_io_error(std::io::Error::from_raw_os_error(*code).kind())
            }
        }
        #[cfg(all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        ))]
        trash::Error::FileSystem { source, .. } => restore_io_error(source.kind()),
        trash::Error::RestoreCollision { .. } => TrashRestoreError::DestinationOccupied,
        trash::Error::RestoreTwins { .. } => TrashRestoreError::AmbiguousReceipt,
        trash::Error::TargetedRoot | trash::Error::ConvertOsString { .. } => {
            TrashRestoreError::Unsupported
        }
        trash::Error::Unknown { .. }
        | trash::Error::CouldNotAccess { .. }
        | trash::Error::CanonicalizePath { .. } => TrashRestoreError::OperationFailed,
    }
}

#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
#[cfg(not(target_os = "windows"))]
const fn restore_io_error(kind: std::io::ErrorKind) -> TrashRestoreError {
    match kind {
        std::io::ErrorKind::PermissionDenied => TrashRestoreError::AccessDenied,
        std::io::ErrorKind::AlreadyExists => TrashRestoreError::DestinationOccupied,
        _ => TrashRestoreError::OperationFailed,
    }
}

pub(crate) const fn file_access_failure(kind: std::io::ErrorKind) -> &'static str {
    match kind {
        std::io::ErrorKind::NotFound => "the file could not be found",
        std::io::ErrorKind::PermissionDenied => "access was denied",
        std::io::ErrorKind::AlreadyExists => {
            "the original folder already contains an item with that name"
        }
        _ => "the operating system rejected the file operation",
    }
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)] // one audited Win32 ordinal path comparison
fn windows_path_eq_ignore_case(left: &Path, right: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};

    let left = left.as_os_str().encode_wide().collect::<Vec<_>>();
    let right = right.as_os_str().encode_wide().collect::<Vec<_>>();
    let (Ok(left_len), Ok(right_len)) = (i32::try_from(left.len()), i32::try_from(right.len()))
    else {
        return false;
    };
    // SAFETY: Both pointers reference initialized UTF-16 buffers for the exact
    // explicit lengths supplied. `CompareStringOrdinal` does not retain them.
    unsafe {
        CompareStringOrdinal(left.as_ptr(), left_len, right.as_ptr(), right_len, 1) == CSTR_EQUAL
    }
}

#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
fn same_trash_origin(receipt_path: &Path, listed_path: &Path) -> bool {
    crate::fs::canonical_file_path(listed_path).is_ok_and(|path| {
        #[cfg(target_os = "windows")]
        {
            trash_origins_name_the_same_file(receipt_path, &path)
        }

        #[cfg(not(target_os = "windows"))]
        {
            path == receipt_path
        }
    })
}

/// Windows display names drop the extension of a known file type.
///
/// `photo.jpg` and `photo.png` can both be listed as `photo`. The stem match
/// is only an origin hint: capture and restore still require the exact Trash
/// identifier and the retained file identity.
#[cfg(target_os = "windows")]
fn trash_origins_name_the_same_file(receipt_path: &Path, listed_path: &Path) -> bool {
    if windows_path_eq_ignore_case(receipt_path, listed_path) {
        return true;
    }
    match (
        receipt_path.parent(),
        listed_path.parent(),
        receipt_path.file_name(),
        listed_path.file_name(),
    ) {
        (Some(receipt_parent), Some(listed_parent), Some(receipt_name), Some(listed_name)) => {
            windows_path_eq_ignore_case(receipt_parent, listed_parent)
                && listed_name_is_receipt_stem(receipt_name, listed_name)
        }
        _ => false,
    }
}

/// `photo.jpg` listed as `photo`. A name with no extension does not match.
#[cfg(any(test, target_os = "windows"))]
fn listed_name_is_receipt_stem(receipt_name: &OsStr, listed_name: &OsStr) -> bool {
    let Some(stem) = extended_file_stem(receipt_name) else {
        return false;
    };
    #[cfg(target_os = "windows")]
    {
        windows_path_eq_ignore_case(Path::new(stem), Path::new(listed_name))
    }
    #[cfg(not(target_os = "windows"))]
    {
        stem == listed_name
    }
}

#[cfg(any(test, target_os = "windows"))]
fn extended_file_stem(name: &OsStr) -> Option<&OsStr> {
    let path = Path::new(name);
    let stem = path.file_stem()?;
    let extension = path.extension()?;
    if stem.is_empty() || extension.is_empty() {
        None
    } else {
        Some(stem)
    }
}

#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
fn exact_trash_item_id_for_receipt(
    items: &[trash::TrashItem],
    receipt: &TrashReceipt,
) -> Result<OsString, TrashReceiptCaptureStatus> {
    let restore_source = receipt
        .restore_source
        .as_deref()
        .ok_or(TrashReceiptCaptureStatus::IdentityMismatch)?;
    classify_trash_item_id(items, &receipt.original_path, |item| {
        trash_item_matches_source(item, restore_source)
    })
}

#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
fn classify_trash_item_id(
    items: &[trash::TrashItem],
    original_path: &Path,
    mut matches_source: impl FnMut(&trash::TrashItem) -> bool,
) -> Result<OsString, TrashReceiptCaptureStatus> {
    let mut saw_same_origin = false;
    let mut captured = None;
    for item in items {
        if !same_trash_origin(original_path, &item.original_path()) {
            continue;
        }
        saw_same_origin = true;
        if !matches_source(item) {
            continue;
        }
        if captured.is_some() {
            return Err(TrashReceiptCaptureStatus::AmbiguousCandidate);
        }
        captured = Some(item.id.clone());
    }
    captured.ok_or(if saw_same_origin {
        TrashReceiptCaptureStatus::IdentityMismatch
    } else {
        TrashReceiptCaptureStatus::NoCandidate
    })
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)] // one audited read-only Win32 drive-type query
fn is_remote_path(path: &Path) -> bool {
    const DRIVE_REMOTE: u32 = 4;
    use std::path::Prefix;
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;

    // `canonicalize` writes a local file as `\\?\C:\...`. That verbatim disk
    // prefix is not a UNC share, so Trash capture still lists it.
    let mut components = path.components();
    let Some(std::path::Component::Prefix(prefix)) = components.next() else {
        return false;
    };
    match prefix.kind() {
        Prefix::UNC(..) | Prefix::VerbatimUNC(..) => true,
        Prefix::Disk(disk) | Prefix::VerbatimDisk(disk) => {
            let root = [u16::from(disk), u16::from(b':'), u16::from(b'\\'), 0];
            // SAFETY: `root` is a valid null-terminated UTF-16 wide string.
            let drive_type = unsafe { GetDriveTypeW(root.as_ptr()) };
            drive_type == DRIVE_REMOTE
        }
        _ => false,
    }
}

#[cfg(target_os = "windows")]
fn trash_item_data_path(item: &trash::TrashItem) -> PathBuf {
    PathBuf::from(&item.id)
}

#[cfg(all(
    unix,
    not(target_os = "macos"),
    not(target_os = "ios"),
    not(target_os = "android")
))]
fn trash_item_data_path(item: &trash::TrashItem) -> PathBuf {
    let info_path = Path::new(&item.id);
    let Some(trash_root) = info_path.parent().and_then(Path::parent) else {
        return PathBuf::new();
    };
    let Some(name_in_trash) = info_path.file_stem() else {
        return PathBuf::new();
    };
    trash_root.join("files").join(name_in_trash)
}

#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
fn trash_item_matches_source(item: &trash::TrashItem, source: &crate::fs::ImageSource) -> bool {
    source.same_object_at_path(&trash_item_data_path(item))
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
)))]
fn restore_from_trash_platform(_receipt: &TrashReceipt) -> Result<(), TrashRestoreError> {
    Err(TrashRestoreError::Unsupported)
}

#[cfg(test)]
mod tests {
    use super::{
        GuardedActionError, TrashReceipt, TrashReceiptCaptureStatus, TrashedFile,
        index_after_removals, move_source_to_trash, permanent_delete_source, remove_from_playlist,
        restore_from_trash, restore_trash_batch_with, verify_accepted_source,
    };
    use crate::ephemeral::TempWorkspace;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    const RESTORE_STRESS_RECEIPTS: usize = 64;

    #[test]
    fn trashed_file_record_holds_path() {
        let t = TrashedFile {
            receipt: TrashReceipt {
                original_path: PathBuf::from("a.jpg"),
                trashed_path: None,
                platform_id: None,
                restore_source: None,
                capture_status: TrashReceiptCaptureStatus::NoCandidate,
            },
            playlist_index: 3,
        };
        assert_eq!(t.playlist_index, 3);
        assert_eq!(t.receipt.original_path(), PathBuf::from("a.jpg"));
    }

    #[test]
    fn remove_from_playlist_preserves_order_and_index_clamp() {
        let mut files = vec![
            PathBuf::from("a.jpg"),
            PathBuf::from("b.jpg"),
            PathBuf::from("c.jpg"),
            PathBuf::from("d.jpg"),
        ];
        let removed = remove_from_playlist(
            &mut files,
            &[PathBuf::from("b.jpg"), PathBuf::from("d.jpg")],
        );
        assert_eq!(removed.len(), 2);
        assert_eq!(files, vec![PathBuf::from("a.jpg"), PathBuf::from("c.jpg")]);
        assert_eq!(index_after_removals(&files, 3, &removed), 1);
        assert_eq!(index_after_removals(&files, 0, &removed), 0);
        assert_eq!(index_after_removals(&[], 0, &removed), 0);
    }

    #[test]
    fn permanent_delete_removes_file() {
        let ws = TempWorkspace::new("curate_perm").unwrap();
        let path = ws.path().join("gone.png");
        image::RgbImage::from_pixel(2, 2, image::Rgb([9, 9, 9]))
            .save(&path)
            .unwrap();
        let source = crate::fs::ImageSource::open(&path).unwrap();
        assert!(path.is_file());
        permanent_delete_source(&path, &source).unwrap();
        assert!(!path.is_file());
    }

    #[test]
    fn source_bound_single_trash_rejects_replacement_before_sink() {
        let workspace = TempWorkspace::new("curate_single_trash_replacement").unwrap();
        let path = workspace.path().join("selected.png");
        let original = workspace.path().join("original.png");
        std::fs::write(&path, b"accepted object").unwrap();
        let source = crate::fs::ImageSource::open(&path).unwrap();
        std::fs::rename(&path, &original).unwrap();
        std::fs::write(&path, b"unreviewed replacement").unwrap();

        let mut sink_calls = 0;
        let error = super::guarded_source_action_with(&path, &source, |_| -> Result<(), String> {
            sink_calls += 1;
            panic!("a replacement must not reach the single Trash sink")
        })
        .unwrap_err();

        assert_eq!(error, GuardedActionError::Changed);
        assert_eq!(sink_calls, 0);
        assert!(path.is_file());
        assert!(original.is_file());
    }

    #[test]
    fn single_trash_revalidates_after_receipt_preparation() {
        let workspace = TempWorkspace::new("curate_trash_receipt_preparation_swap").unwrap();
        let path = workspace.path().join("selected.png");
        let original = workspace.path().join("original.png");
        std::fs::write(&path, b"accepted object").unwrap();
        let source = Arc::new(crate::fs::ImageSource::open(&path).unwrap());

        let mut sink_calls = 0;
        let error = super::source_bound_trash_with(
            &path,
            &source,
            || {
                std::fs::rename(&path, &original).unwrap();
                std::fs::write(&path, b"replacement during receipt preparation").unwrap();
            },
            |_, _, ()| -> Result<TrashReceipt, super::TrashFailure> {
                sink_calls += 1;
                panic!("a preparation-window replacement must not reach Trash")
            },
        )
        .unwrap_err();

        assert_eq!(error, GuardedActionError::Changed);
        assert_eq!(sink_calls, 0);
        assert!(path.is_file());
        assert!(original.is_file());
    }

    #[test]
    fn permanent_delete_revalidates_after_the_confirmation_window() {
        let workspace = TempWorkspace::new("curate_permanent_confirmation_swap").unwrap();
        let path = workspace.path().join("selected.png");
        let original = workspace.path().join("original.png");
        std::fs::write(&path, b"accepted object").unwrap();
        let source = crate::fs::ImageSource::open(&path).unwrap();

        verify_accepted_source(&path, &source).expect("pre-confirmation identity is current");
        std::fs::rename(&path, &original).unwrap();
        std::fs::write(&path, b"replacement while confirmation is open").unwrap();

        let mut sink_calls = 0;
        let error = super::guarded_source_action_with(&path, &source, |_| -> Result<(), String> {
            sink_calls += 1;
            panic!("a confirmation-window replacement must not reach remove_file")
        })
        .unwrap_err();

        assert_eq!(error, GuardedActionError::Changed);
        assert_eq!(sink_calls, 0);
        assert!(path.is_file());
        assert!(original.is_file());
    }

    #[test]
    fn guarded_action_reports_fixed_source_and_operation_categories() {
        let workspace = TempWorkspace::new("curate_guarded_categories").unwrap();
        let missing = workspace.path().join("missing.png");
        std::fs::write(&missing, b"accepted then removed").unwrap();
        let missing_source = crate::fs::ImageSource::open(&missing).unwrap();
        std::fs::remove_file(&missing).unwrap();
        assert_eq!(
            verify_accepted_source(&missing, &missing_source),
            Err(GuardedActionError::Missing)
        );

        let unavailable = workspace.path().join("unavailable.png");
        std::fs::write(&unavailable, b"identity intentionally unavailable").unwrap();
        let unavailable_source =
            crate::fs::ImageSource::open_without_identity_for_test(&unavailable).unwrap();
        assert_eq!(
            verify_accepted_source(&unavailable, &unavailable_source),
            Err(GuardedActionError::Unavailable)
        );

        let current = workspace.path().join("current.png");
        std::fs::write(&current, b"same object").unwrap();
        let current_source = crate::fs::ImageSource::open(&current).unwrap();
        let operation_error = super::guarded_source_action_with(&current, &current_source, |_| {
            Err::<(), _>("access denied".to_owned())
        })
        .unwrap_err();
        assert_eq!(
            operation_error,
            GuardedActionError::OperationFailed("access denied".to_owned())
        );
        assert_eq!(GuardedActionError::Changed.category(), "changed");
        assert_eq!(GuardedActionError::Missing.category(), "missing");
        assert_eq!(GuardedActionError::Unsupported.category(), "unsupported");
        assert_eq!(
            GuardedActionError::Unavailable.category(),
            "identity_unavailable"
        );
        assert_eq!(operation_error.category(), "operation_failed");
    }

    #[test]
    fn batch_restore_preserves_only_failed_receipts_for_retry() {
        let records = ["first.jpg", "blocked.jpg", "third.jpg"]
            .into_iter()
            .enumerate()
            .map(|(playlist_index, name)| TrashedFile {
                receipt: TrashReceipt {
                    original_path: PathBuf::from(name),
                    trashed_path: None,
                    platform_id: None,
                    restore_source: None,
                    capture_status: TrashReceiptCaptureStatus::NoCandidate,
                },
                playlist_index,
            })
            .collect();

        let mut outcome = restore_trash_batch_with(records, |receipt| {
            if receipt.original_path() == Path::new("blocked.jpg") {
                Err(super::TrashRestoreError::DestinationOccupied)
            } else {
                Ok(())
            }
        });

        assert_eq!(outcome.restored.len(), 2);
        assert_eq!(outcome.failures.len(), 1);
        assert_eq!(
            outcome.failures[0].record.receipt.original_path(),
            Path::new("blocked.jpg")
        );
        assert_eq!(
            outcome.failures[0].error,
            super::TrashRestoreError::DestinationOccupied
        );
        assert_eq!(
            outcome.failure_count(super::TrashRestoreDisposition::ResolveThenRetry),
            1
        );
        assert_eq!(
            outcome.first_failure(),
            Some(super::TrashRestoreError::DestinationOccupied)
        );
        assert_eq!(outcome.reconciliation_path(), None);
        outcome.failures[0].error = super::TrashRestoreError::InvalidReceipt;
        assert_eq!(
            outcome.reconciliation_path(),
            Some(Path::new("blocked.jpg"))
        );
    }

    #[test]
    fn batch_restore_prepares_shared_state_once_for_the_bounded_receipt_set() {
        use std::cell::Cell;

        let records = (0..RESTORE_STRESS_RECEIPTS)
            .map(|playlist_index| TrashedFile {
                receipt: TrashReceipt::without_restore_for_test(PathBuf::from(format!(
                    "image-{playlist_index}.jpg"
                ))),
                playlist_index,
            })
            .collect();
        let preparation_calls = Cell::new(0);
        let restore_calls = Cell::new(0);

        let outcome = super::restore_trash_batch_with_shared_state(
            records,
            || {
                preparation_calls.set(preparation_calls.get() + 1);
                Ok(())
            },
            |_, ()| {
                restore_calls.set(restore_calls.get() + 1);
                Ok(())
            },
        );

        assert_eq!(preparation_calls.get(), 1);
        assert_eq!(restore_calls.get(), RESTORE_STRESS_RECEIPTS);
        assert_eq!(outcome.restored.len(), RESTORE_STRESS_RECEIPTS);
        assert!(outcome.failures.is_empty());
    }

    #[test]
    fn batch_restore_snapshot_failure_preserves_every_receipt_for_retry() {
        use std::cell::Cell;

        let records = (0..RESTORE_STRESS_RECEIPTS)
            .map(|playlist_index| TrashedFile {
                receipt: TrashReceipt::without_restore_for_test(PathBuf::from(format!(
                    "image-{playlist_index}.jpg"
                ))),
                playlist_index,
            })
            .collect();
        let restore_calls = Cell::new(0);

        let mut outcome = super::restore_trash_batch_with_shared_state(
            records,
            || -> Result<(), super::TrashRestoreError> {
                Err(super::TrashRestoreError::OperationFailed)
            },
            |_, ()| {
                restore_calls.set(restore_calls.get() + 1);
                Ok(())
            },
        );

        assert_eq!(restore_calls.get(), 0);
        assert!(outcome.restored.is_empty());
        assert_eq!(outcome.failures.len(), RESTORE_STRESS_RECEIPTS);
        assert_eq!(
            outcome.first_failure(),
            Some(super::TrashRestoreError::OperationFailed)
        );
        assert_eq!(
            outcome.take_retryable_records().len(),
            RESTORE_STRESS_RECEIPTS
        );
    }

    #[test]
    fn partial_restore_indices_account_for_earlier_failures() {
        let failed = |name: &str, playlist_index, error| super::TrashRestoreFailure {
            record: TrashedFile {
                receipt: TrashReceipt {
                    original_path: PathBuf::from(name),
                    trashed_path: None,
                    platform_id: None,
                    restore_source: None,
                    capture_status: TrashReceiptCaptureStatus::NoCandidate,
                },
                playlist_index,
            },
            error,
        };
        let outcome = super::TrashRestoreOutcome {
            restored: Vec::new(),
            failures: vec![
                failed("b.jpg", 1, super::TrashRestoreError::DestinationOccupied),
                failed("d.jpg", 3, super::TrashRestoreError::MissingFromTrash),
            ],
        };

        assert_eq!(outcome.restored_playlist_index(0), 0);
        assert_eq!(outcome.restored_playlist_index(2), 1);
        assert_eq!(outcome.restored_playlist_index(4), 2);
    }

    #[test]
    fn second_restore_attempt_rebases_after_a_terminal_predecessor() {
        let records = ["terminal-a.jpg", "retry-b.jpg", "retry-c.jpg"]
            .into_iter()
            .enumerate()
            .map(|(playlist_index, name)| TrashedFile {
                receipt: TrashReceipt {
                    original_path: PathBuf::from(name),
                    trashed_path: None,
                    platform_id: None,
                    restore_source: None,
                    capture_status: TrashReceiptCaptureStatus::NoCandidate,
                },
                playlist_index,
            })
            .collect();
        let mut first_attempt = restore_trash_batch_with(records, |receipt| {
            match receipt.original_path().to_string_lossy().as_ref() {
                "terminal-a.jpg" => Err(super::TrashRestoreError::MissingFromTrash),
                "retry-b.jpg" => Err(super::TrashRestoreError::OperationFailed),
                _ => Err(super::TrashRestoreError::DestinationOccupied),
            }
        });

        let retryable = first_attempt.take_retryable_records();
        assert_eq!(
            retryable
                .iter()
                .map(|record| record.playlist_index)
                .collect::<Vec<_>>(),
            vec![0, 1]
        );

        let second_attempt = restore_trash_batch_with(retryable, |_| Ok(()));
        assert!(second_attempt.failures.is_empty());
        assert_eq!(
            second_attempt
                .restored
                .iter()
                .map(|record| record.playlist_index)
                .collect::<Vec<_>>(),
            vec![0, 1],
            "terminal receipts cannot leave holes in a later successful retry"
        );
    }

    #[test]
    fn restore_failures_have_exhaustive_safe_dispositions() {
        use super::{TrashRestoreDisposition as Disposition, TrashRestoreError as Error};

        let cases = [
            (
                Error::OperationFailed,
                Disposition::RetryNow,
                "operation_failed",
            ),
            (
                Error::DestinationOccupied,
                Disposition::ResolveThenRetry,
                "destination_occupied",
            ),
            (
                Error::AccessDenied,
                Disposition::ResolveThenRetry,
                "access_denied",
            ),
            (
                Error::AmbiguousReceipt,
                Disposition::ManualReview,
                "ambiguous_receipt",
            ),
            (Error::Unsupported, Disposition::ManualReview, "unsupported"),
            (
                Error::InvalidReceipt,
                Disposition::ManualReview,
                "invalid_receipt",
            ),
            (
                Error::MissingFromTrash,
                Disposition::Terminal,
                "exact_item_missing",
            ),
        ];
        for (error, disposition, category) in cases {
            assert_eq!(error.disposition(), disposition);
            assert_eq!(error.category(), category);
            assert!(!error.message().contains(['\\', '/']));
        }
    }

    #[test]
    fn trash_receipt_debug_never_exposes_paths_or_platform_identifiers() {
        let secret = "C:\\Users\\private\\album\\secret.png";
        let receipt = TrashReceipt {
            original_path: PathBuf::from(secret),
            trashed_path: Some(PathBuf::from(secret)),
            platform_id: Some(std::ffi::OsString::from(secret)),
            restore_source: None,
            capture_status: TrashReceiptCaptureStatus::AmbiguousCandidate,
        };

        let debug = format!("{receipt:?}");
        assert!(debug.contains("has_platform_id: true"));
        assert!(debug.contains("has_trashed_path: true"));
        assert!(debug.contains("has_restore_source: false"));
        assert!(!debug.contains("private"));
        assert!(!debug.contains("secret.png"));
    }

    #[test]
    fn native_restore_errors_require_the_retained_item_before_retry() {
        use super::{TrashRestoreDisposition as Disposition, TrashRestoreError as Error};
        for error in [
            Error::DestinationOccupied,
            Error::AccessDenied,
            Error::OperationFailed,
        ] {
            assert_eq!(error.after_move_error(true), error);
            assert_eq!(
                error.after_move_error(false).disposition(),
                Disposition::ManualReview
            );
        }
    }

    #[test]
    fn missing_platform_path_is_not_a_missing_verified_source() {
        use super::TrashFailure;
        assert_eq!(
            TrashFailure::Missing.with_source_present(),
            TrashFailure::Unavailable
        );
        assert_eq!(
            TrashFailure::Uncertain.with_source_present(),
            TrashFailure::Uncertain
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn external_trash_errors_never_expose_payloads_or_paths() {
        let secret = "C:\\Users\\private\\album\\secret.png\n\u{202e}gpj";
        let errors = [
            trash::Error::Unknown {
                description: secret.to_owned(),
            },
            trash::Error::Os {
                code: 5,
                description: secret.to_owned(),
            },
            trash::Error::CouldNotAccess {
                target: secret.to_owned(),
            },
            trash::Error::CanonicalizePath {
                original: PathBuf::from(secret),
            },
            trash::Error::ConvertOsString {
                original: std::ffi::OsString::from(secret),
            },
        ];
        for error in errors {
            let message = super::trash_restore_error(&error).category();
            assert!(!message.contains("private"));
            assert!(!message.contains('\n'));
            assert!(!message.contains('\u{202e}'));
            assert!(!message.contains(['\\', '/']));
        }
    }

    #[cfg(any(
        target_os = "windows",
        all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        )
    ))]
    #[test]
    fn trash_origin_comparison_normalizes_platform_path_spelling() {
        let listed = std::env::current_dir().unwrap().join("Cargo.toml");
        let receipt = crate::fs::canonical_file_path(&listed).unwrap();
        #[cfg(target_os = "windows")]
        {
            let canonical_listed = crate::fs::canonical_file_path(&listed).unwrap();
            assert!(super::windows_path_eq_ignore_case(
                &receipt,
                &canonical_listed
            ));
            assert!(!super::windows_path_eq_ignore_case(
                &receipt,
                &canonical_listed.with_file_name("README.md")
            ));
        }
        #[cfg(not(target_os = "windows"))]
        {
            assert!(super::same_trash_origin(&receipt, &listed));
            assert!(!super::same_trash_origin(
                &receipt,
                &listed.with_file_name("README.md")
            ));
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn trash_origin_comparison_uses_windows_case_semantics() {
        let workspace = TempWorkspace::new("trash_case_match").unwrap();
        let actual = workspace.path().join("MiXeDCase.JPG");
        std::fs::write(&actual, b"case probe").unwrap();
        let listed = crate::fs::canonical_file_path(&actual).unwrap();
        let receipt = listed.with_file_name("mixedcase.jpg");

        assert!(super::windows_path_eq_ignore_case(&receipt, &listed));
    }

    #[cfg(any(
        target_os = "windows",
        all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        )
    ))]
    #[test]
    fn exact_trash_restore_selection_never_falls_back_to_path() {
        let workspace = TempWorkspace::new("exact_trash_selection").unwrap();
        let parent = workspace.path().canonicalize().unwrap();
        let item = |id: &str, name: &str| trash::TrashItem {
            id: id.into(),
            name: name.into(),
            original_parent: parent.clone(),
            time_deleted: 0,
        };
        let original = parent.join("photo.jpg");
        let expected = std::ffi::OsString::from("new");
        let selected = super::exact_trash_item(
            vec![item("old", "photo.jpg"), item("new", "photo.jpg")],
            &expected,
            &original,
        )
        .unwrap();
        assert_eq!(selected.id, expected);

        assert_eq!(
            super::exact_trash_item(
                vec![item("old", "photo.jpg")],
                &std::ffi::OsString::from("new"),
                &original,
            )
            .unwrap_err(),
            super::TrashRestoreError::MissingFromTrash
        );
        assert_eq!(
            super::exact_trash_item(
                vec![item("new", "other.jpg")],
                &std::ffi::OsString::from("new"),
                &original,
            )
            .unwrap_err(),
            super::TrashRestoreError::InvalidReceipt
        );
        assert_eq!(
            super::exact_trash_item(
                vec![item("new", "photo.jpg"), item("new", "photo.jpg")],
                &std::ffi::OsString::from("new"),
                &original,
            )
            .unwrap_err(),
            super::TrashRestoreError::AmbiguousReceipt
        );
    }

    #[cfg(any(
        target_os = "windows",
        all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        )
    ))]
    #[test]
    fn receipt_capture_uses_one_post_move_listing_and_fails_closed() {
        use std::cell::Cell;

        let mut post_list_receipt = TrashReceipt::without_restore_for_test("post.jpg".into());
        let post_list_calls = Cell::new(0);
        super::TrashReceiptCapture::bind_receipts_with(
            std::iter::once(&mut post_list_receipt),
            || -> Result<Vec<trash::TrashItem>, ()> {
                post_list_calls.set(post_list_calls.get() + 1);
                Err(())
            },
        );
        assert_eq!(
            post_list_receipt.capture_status(),
            TrashReceiptCaptureStatus::PostListFailed
        );
        assert_eq!(post_list_calls.get(), 1);

        let empty_list_calls = Cell::new(0);
        super::TrashReceiptCapture::bind_receipts_with(
            std::iter::empty(),
            || -> Result<Vec<trash::TrashItem>, ()> {
                empty_list_calls.set(empty_list_calls.get() + 1);
                Ok(Vec::new())
            },
        );
        assert_eq!(empty_list_calls.get(), 0);

        let workspace = TempWorkspace::new("receipt_capture_no_candidate").unwrap();
        let path = workspace.path().join("missing.jpg");
        std::fs::write(&path, b"accepted object").unwrap();
        let mut no_candidate = TrashReceipt {
            original_path: path.clone(),
            trashed_path: None,
            platform_id: None,
            restore_source: Some(Arc::new(crate::fs::ImageSource::open(&path).unwrap())),
            capture_status: TrashReceiptCaptureStatus::NotAttempted,
        };
        super::TrashReceiptCapture::bind_receipts_with(
            std::iter::once(&mut no_candidate),
            || -> Result<Vec<trash::TrashItem>, ()> { Ok(Vec::new()) },
        );
        assert_eq!(
            no_candidate.capture_status(),
            TrashReceiptCaptureStatus::NoCandidate
        );
    }

    #[cfg(any(
        target_os = "windows",
        all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        )
    ))]
    #[test]
    fn receipt_candidate_classification_is_exact_and_fail_closed() {
        let workspace = TempWorkspace::new("receipt_candidate_classification").unwrap();
        let parent = workspace.path().canonicalize().unwrap();
        let original = parent.join("photo.jpg");
        let item = |id: &str| trash::TrashItem {
            id: id.into(),
            name: "photo.jpg".into(),
            original_parent: parent.clone(),
            time_deleted: 0,
        };
        let first = item("first");
        let second = item("second");
        let unrelated = trash::TrashItem {
            id: "other".into(),
            name: "other.jpg".into(),
            original_parent: parent.join("elsewhere"),
            time_deleted: 0,
        };

        assert_eq!(
            super::classify_trash_item_id(&[], &original, |_| true),
            Err(TrashReceiptCaptureStatus::NoCandidate)
        );
        assert_eq!(
            super::classify_trash_item_id(&[unrelated], &original, |_| true),
            Err(TrashReceiptCaptureStatus::NoCandidate),
            "unrelated Trash items cannot satisfy the receipt"
        );
        assert_eq!(
            super::classify_trash_item_id(std::slice::from_ref(&first), &original, |_| false,),
            Err(TrashReceiptCaptureStatus::IdentityMismatch)
        );
        assert_eq!(
            super::classify_trash_item_id(
                &[first.clone(), second.clone()],
                &original,
                |candidate| candidate.id == first.id,
            ),
            Ok(first.id.clone()),
            "one identity-bound candidate remains exact among same-origin items"
        );
        assert_eq!(
            super::classify_trash_item_id(&[first, second], &original, |_| true),
            Err(TrashReceiptCaptureStatus::AmbiguousCandidate)
        );
    }

    #[cfg(any(
        target_os = "windows",
        all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        )
    ))]
    #[test]
    fn receipt_capture_requires_the_moved_source_identity() {
        let workspace = TempWorkspace::new("identity_bound_trash_capture").unwrap();
        let parent = workspace.path().canonicalize().unwrap();
        let original = parent.join("photo.jpg");
        std::fs::write(&original, b"accepted object").unwrap();
        let source = Arc::new(crate::fs::ImageSource::open(&original).unwrap());

        #[cfg(target_os = "windows")]
        let (platform_id, data_path) = {
            let data_path = parent.join("trashed-photo.jpg");
            std::fs::rename(&original, &data_path).unwrap();
            (data_path.as_os_str().to_owned(), data_path)
        };

        #[cfg(all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        ))]
        let (platform_id, data_path) = {
            let trash_root = parent.join("trash-root");
            let info_dir = trash_root.join("info");
            let files_dir = trash_root.join("files");
            std::fs::create_dir_all(&info_dir).unwrap();
            std::fs::create_dir_all(&files_dir).unwrap();
            let info_path = info_dir.join("trashed-photo.jpg.trashinfo");
            let data_path = files_dir.join("trashed-photo.jpg");
            std::fs::write(&info_path, b"[Trash Info]").unwrap();
            std::fs::rename(&original, &data_path).unwrap();
            (info_path.as_os_str().to_owned(), data_path)
        };

        let item = trash::TrashItem {
            id: platform_id.clone(),
            name: "photo.jpg".into(),
            original_parent: parent.clone(),
            time_deleted: 0,
        };
        let receipt = TrashReceipt {
            original_path: original,
            trashed_path: None,
            platform_id: None,
            restore_source: Some(source),
            capture_status: TrashReceiptCaptureStatus::NotAttempted,
        };
        assert_eq!(
            super::exact_trash_item_id_for_receipt(std::slice::from_ref(&item), &receipt,),
            Ok(platform_id)
        );

        let retained = parent.join("retained-original-object");
        std::fs::rename(&data_path, retained).unwrap();
        std::fs::write(&data_path, b"same-path substitute").unwrap();
        assert_eq!(
            super::exact_trash_item_id_for_receipt(&[item], &receipt),
            Err(TrashReceiptCaptureStatus::IdentityMismatch),
            "a sole same-origin item is not enough without source identity"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn mixed_case_windows_trash_receipt_restores() {
        let workspace = TempWorkspace::new("trash_case_roundtrip").unwrap();
        let actual = workspace.path().join("MiXeDCase.JPG");
        std::fs::write(&actual, b"case probe").unwrap();
        let alias = workspace.path().join("mixedcase.jpg");

        let receipt = super::move_to_trash(&alias).unwrap();
        assert_eq!(
            receipt.original_path().file_name().unwrap(),
            std::ffi::OsStr::new("MiXeDCase.JPG")
        );
        assert!(!actual.exists(), "file should leave the folder after trash");
        assert!(
            receipt.can_restore_in_app(),
            "a trashed file must stay undoable, category={}",
            receipt.capture_status().category()
        );
        restore_from_trash(&receipt).unwrap();
        assert!(actual.is_file());
        assert_eq!(std::fs::read(&actual).unwrap(), b"case probe");
    }

    #[test]
    fn restore_rejects_a_path_without_a_matching_trash_receipt() {
        let ws = TempWorkspace::new("curate_missing_restore").unwrap();
        let receipt = TrashReceipt {
            original_path: ws.path().join("never-trashed.png"),
            trashed_path: None,
            platform_id: None,
            restore_source: None,
            capture_status: TrashReceiptCaptureStatus::NoCandidate,
        };
        assert!(restore_from_trash(&receipt).is_err());
    }

    #[test]
    fn trash_and_restore_roundtrip() {
        let ws = PackageFixture::new("curate_roundtrip");
        let path = ws.file("photo.png");
        let img = image::RgbImage::from_pixel(4, 4, image::Rgb([1, 2, 3]));
        img.save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();

        let Some(receipt) = trash_receipt_or_skip(&path) else {
            return;
        };
        assert!(!path.is_file(), "file should leave the folder after trash");
        restore_from_trash(&receipt).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn trash_restore_keeps_a_jpeg_rating_across_repeated_deletes() {
        let ws = PackageFixture::new("curate_rating_roundtrip");
        let path = ws.file("photo.jpg");
        image::RgbImage::from_pixel(8, 8, image::Rgb([9, 8, 7]))
            .save(&path)
            .unwrap();
        let rating = crate::ratings::Rating::new(4).unwrap();
        let source = crate::fs::ImageSource::open(&path).unwrap();
        let written = crate::ratings::write_rating(
            &path,
            &source,
            crate::ratings::RatingAssignment::Set(rating),
        )
        .unwrap();
        assert_eq!(written.state, crate::ratings::RatingState::Rated(rating));

        for _ in 0..2 {
            let Some(receipt) = trash_receipt_or_skip(&path) else {
                return;
            };
            assert!(!path.exists());
            restore_from_trash(&receipt).unwrap();
            assert!(path.is_file());
            let restored = crate::fs::ImageSource::open(&path).unwrap();
            assert_eq!(
                crate::ratings::observe_source(&restored, &path).state,
                crate::ratings::RatingState::Rated(rating)
            );
        }
    }

    #[test]
    fn restoring_the_latest_receipt_leaves_the_earlier_file_in_trash() {
        let ws = PackageFixture::new("curate_latest_receipt");
        let first = ws.file("first.png");
        let second = ws.file("second.png");
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();

        let Some(first_receipt) = trash_receipt_or_skip(&first) else {
            return;
        };
        let Some(second_receipt) = trash_receipt_or_skip(&second) else {
            restore_from_trash(&first_receipt).unwrap();
            return;
        };
        assert!(!first.exists());
        assert!(!second.exists());

        restore_from_trash(&second_receipt).unwrap();
        assert!(!first.exists(), "an older delete stays in Trash");
        assert_eq!(std::fs::read(&second).unwrap(), b"second");

        restore_from_trash(&first_receipt).unwrap();
        assert_eq!(std::fs::read(&first).unwrap(), b"first");
    }

    #[test]
    fn hidden_extension_matches_only_the_final_stem() {
        fn name(value: &str) -> &std::ffi::OsStr {
            std::ffi::OsStr::new(value)
        }
        assert!(super::listed_name_is_receipt_stem(
            name("photo.jpg"),
            name("photo")
        ));
        assert!(super::listed_name_is_receipt_stem(
            name("photo.tar.gz"),
            name("photo.tar")
        ));
        assert!(!super::listed_name_is_receipt_stem(
            name("photo.jpg"),
            name("photo.png")
        ));
        assert!(!super::listed_name_is_receipt_stem(
            name("photo.jpg"),
            name("photograph")
        ));
        assert!(!super::listed_name_is_receipt_stem(
            name("photo"),
            name("photo")
        ));
        assert!(!super::listed_name_is_receipt_stem(
            name(".jpg"),
            name("jpg")
        ));
        if cfg!(windows) {
            assert!(super::listed_name_is_receipt_stem(
                name("Photo.JPG"),
                name("photo")
            ));
        } else {
            assert!(!super::listed_name_is_receipt_stem(
                name("Photo.JPG"),
                name("photo")
            ));
        }
    }

    #[cfg(any(
        target_os = "windows",
        all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        )
    ))]
    #[test]
    fn restore_destination_keeps_the_original_filename() {
        let ws = PackageFixture::new("curate_restore_name");
        let path = ws.file("photo.jpg");
        std::fs::write(&path, b"bytes").unwrap();
        let source = Arc::new(crate::fs::ImageSource::open(&path).unwrap());
        let receipt = TrashReceipt::for_test(path.clone(), source);
        let item = trash::TrashItem {
            id: std::ffi::OsString::from("recycle-id"),
            name: std::ffi::OsString::from("photo"),
            original_parent: path.parent().unwrap().to_path_buf(),
            time_deleted: 0,
        };
        let restored = super::restore_item_at_receipt(item, &receipt);
        assert_eq!(restored.id, std::ffi::OsString::from("recycle-id"));
        assert_eq!(
            restored.original_path(),
            super::restore_destination_path(&path)
        );
        assert_eq!(
            restored.original_path().file_name(),
            Some(std::ffi::OsStr::new("photo.jpg"))
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn restore_destination_drops_the_verbatim_prefix() {
        let workspace = TempWorkspace::new("curate_shell_restore").unwrap();
        let path = workspace.path().join("photo.jpg");
        std::fs::write(&path, b"bytes").unwrap();
        let source = Arc::new(crate::fs::ImageSource::open(&path).unwrap());
        let canonical = crate::fs::canonical_file_path(&path).unwrap();
        assert!(
            canonical.as_os_str().to_string_lossy().starts_with(r"\\?\"),
            "canonicalize should keep the verbatim prefix"
        );
        let receipt = TrashReceipt::for_test(canonical.clone(), source);
        let item = trash::TrashItem {
            id: std::ffi::OsString::from("recycle-id"),
            name: std::ffi::OsString::from("photo"),
            original_parent: workspace.path().to_path_buf(),
            time_deleted: 0,
        };
        let restored = super::restore_item_at_receipt(item, &receipt);
        let destination = restored.original_path();
        assert_eq!(destination, super::windows_shell_path(&canonical));
        assert!(
            !destination
                .as_os_str()
                .to_string_lossy()
                .starts_with(r"\\?\"),
            "the shell destination must be an ordinary path"
        );
        assert_eq!(
            destination.file_name(),
            Some(std::ffi::OsStr::new("photo.jpg"))
        );
    }

    #[cfg(any(
        target_os = "windows",
        all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        )
    ))]
    #[test]
    fn hidden_extension_listing_binds_only_on_windows() {
        let ws = PackageFixture::new("curate_hidden_extension");
        let parent = ws.path().to_path_buf();
        let photo = ws.file("photo.jpg");
        let other = ws.file("photo.png");
        std::fs::write(&photo, b"jpeg").unwrap();
        std::fs::write(&other, b"png").unwrap();
        let source = Arc::new(crate::fs::ImageSource::open(&photo).unwrap());
        let receipt = TrashReceipt::for_test(photo.clone(), source);
        let listed = |name: &str, id: &Path| trash::TrashItem {
            id: id.as_os_str().to_os_string(),
            name: std::ffi::OsString::from(name),
            original_parent: parent.clone(),
            time_deleted: 0,
        };
        let items = [listed("photo", &photo), listed("photo", &other)];
        let bound = super::exact_trash_item_id_for_receipt(&items, &receipt);
        if cfg!(windows) {
            assert_eq!(bound.unwrap(), photo.as_os_str());
        } else {
            assert_eq!(bound.unwrap_err(), TrashReceiptCaptureStatus::NoCandidate);
        }

        let hidden = super::same_trash_origin(&photo, &parent.join("photo"));
        let exact = super::same_trash_origin(&photo, &photo);
        assert!(!super::same_trash_origin(&photo, &parent.join("photo.png")));
        assert!(!super::same_trash_origin(
            &photo,
            &parent.join("photograph")
        ));
        assert!(exact);
        if cfg!(windows) {
            assert!(hidden);
        } else {
            assert!(!hidden);
        }
    }

    /// A directory under `target/viewr-curate-fixtures` for Trash fixture files.
    ///
    /// The directory is created from that fixed relative path and then
    /// canonicalized. Each file name is one component and must remain inside
    /// the canonical directory.
    struct PackageFixture {
        path: PathBuf,
    }

    impl PackageFixture {
        fn new(label: &str) -> Self {
            let label = single_component(label);
            let root = PathBuf::from("target/viewr-curate-fixtures");
            std::fs::create_dir_all(&root).unwrap();
            let root = root.canonicalize().unwrap();
            let dir = root.join(format!(
                "{label}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |duration| duration.as_nanos())
            ));
            std::fs::create_dir(&dir).unwrap();
            let mut fixture = Self { path: dir };
            let path = fixture.path.canonicalize().unwrap();
            if path.starts_with(&root) {
                fixture.path = path;
                fixture
            } else {
                panic!("fixture escaped its directory");
            }
        }

        fn path(&self) -> &Path {
            &self.path
        }

        fn file(&self, name: &str) -> PathBuf {
            let name = single_component(name);
            let path = self.path.join(name);
            if path.starts_with(&self.path) {
                path
            } else {
                panic!("fixture file escaped its directory");
            }
        }
    }

    impl Drop for PackageFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn single_component(name: &str) -> &str {
        if fixture_component(name) {
            name
        } else {
            panic!("fixture name must be one path component");
        }
    }

    #[test]
    fn package_fixture_file_stays_in_its_directory() {
        let fixture = PackageFixture::new("curate_fixture_containment");
        let path = fixture.file("photo.png");
        assert!(path.starts_with(fixture.path()));
        assert_eq!(path.file_name(), Some(std::ffi::OsStr::new("photo.png")));
        std::fs::write(&path, b"ok").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"ok");
        assert!(fixture_component("photo.jpg"));
        assert!(!fixture_component(".."));
        assert!(!fixture_component("a/b"));
        assert!(!fixture_component(r"a\b"));
        assert!(!fixture_component(""));
        assert!(!fixture_component("photo..jpg"));
    }

    fn fixture_component(name: &str) -> bool {
        !name.is_empty()
            && name != "."
            && name != ".."
            && !name.contains('/')
            && !name.contains('\\')
            && !name.contains('\0')
            && !name.contains("..")
    }

    /// Trash succeeded, so Undo must be able to put this file back.
    ///
    /// Returns `None` only when this environment cannot reach the system Trash.
    fn trash_receipt_or_skip(path: &Path) -> Option<TrashReceipt> {
        let source = Arc::new(crate::fs::ImageSource::open(path).unwrap());
        match move_source_to_trash(path, &source) {
            Ok(receipt) => {
                assert!(
                    receipt.can_restore_in_app(),
                    "a trashed file must stay undoable, category={}",
                    receipt.capture_status().category()
                );
                Some(receipt)
            }
            Err(
                GuardedActionError::OperationFailed(_)
                | GuardedActionError::Trash(
                    super::TrashFailure::Unavailable | super::TrashFailure::Denied,
                ),
            ) => {
                assert!(path.is_file());
                eprintln!("source-bound Trash API unavailable in this environment");
                None
            }
            Err(error) => panic!("current accepted source should pass preflight: {error:?}"),
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_mount_scoped_trash_parses_mounts_and_trashinfo_without_scanning_remotes() {
        use std::os::unix::ffi::OsStrExt;

        let mounts = super::parse_proc_mounts(
            b"# comment line\n\
              rootfs / rootfs rw 0 0\n\
              /dev/nvme0n1p2 /home ext4 rw 0 0\n\
              bad /mnt/\xffinvalid ext4 rw 0 0\n\
              bad /mnt/over\\777flow ext4 rw 0 0\n\
              bad /mnt/nul\\000byte ext4 rw 0 0\n\
              onedrive: /home/user/OneDrive\\040Work fuse.rclone rw 0 0\n\
              /dev/sda1 /mnt/data\\\\disk ext4 rw 0 0\n",
        );
        assert_eq!(
            mounts,
            vec![
                PathBuf::from("/"),
                PathBuf::from("/home"),
                PathBuf::from(std::ffi::OsStr::from_bytes(b"/mnt/\xffinvalid")),
                PathBuf::from("/home/user/OneDrive Work"),
                PathBuf::from(r"/mnt/data\disk"),
            ]
        );
        assert_eq!(
            super::longest_mount_prefix(Path::new("/home/user/photos/a.jpg"), &mounts),
            Some(Path::new("/home"))
        );
        assert_eq!(
            super::longest_mount_prefix(Path::new(r"/mnt/data\disk/b.png"), &mounts),
            Some(Path::new(r"/mnt/data\disk"))
        );

        // Non-ASCII UTF-8, missing colons, signs, and trailing junk return 0 without panicking.
        assert_eq!(super::parse_deletion_date("2026-12-25T10:20:3é"), 0);
        assert_eq!(super::parse_deletion_date("2026-12-25T10;20:30"), 0);
        assert_eq!(super::parse_deletion_date("+026-12-25T10:20:30"), 0);
        assert_eq!(super::parse_deletion_date("2026-12-25T10:20:30xyz"), 0);
        assert!(super::parse_deletion_date("2026-12-25T10:20:30Z") > 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_trashinfo_validation_and_shared_dir_guards() {
        let dir = tempfile::TempDir::new().expect("temp dir");
        let trash_dir = dir.path().join("Trash");
        let info_dir = trash_dir.join("info");
        std::fs::create_dir_all(&info_dir).expect("create info dir");
        let abs_info = info_dir.join("abs.trashinfo");
        std::fs::write(
            &abs_info,
            "[Trash Info]\nPath=/tmp/hello%20world.png\nPath=/tmp/ignored.png\nDeletionDate=2026-12-25T10:20:30\n",
        )
        .expect("write abs trashinfo");
        let item = super::parse_trashinfo_file(&abs_info, None).expect("parse abs trashinfo");
        assert_eq!(item.id, abs_info.as_os_str());
        assert_eq!(item.original_path(), Path::new("/tmp/hello world.png"));
        assert!(item.time_deleted > 0);

        let traversal_info = info_dir.join("traversal.trashinfo");
        std::fs::write(
            &traversal_info,
            "[Trash Info]\nPath=../escape/photo.jpg\nDeletionDate=2026-12-25T10:20:30\n",
        )
        .expect("write traversal trashinfo");
        assert_eq!(
            super::parse_trashinfo_file(&traversal_info, Some(dir.path())).unwrap_err(),
            super::TrashRestoreError::InvalidReceipt
        );

        let nul_info = info_dir.join("nul.trashinfo");
        std::fs::write(
            &nul_info,
            "[Trash Info]\nPath=/tmp/bad%00name.png\nDeletionDate=2026-12-25T10:20:30\n",
        )
        .expect("write nul trashinfo");
        assert_eq!(
            super::parse_trashinfo_file(&nul_info, None).unwrap_err(),
            super::TrashRestoreError::InvalidReceipt
        );

        let rel_info = info_dir.join("rel.trashinfo");
        std::fs::write(
            &rel_info,
            "[Trash Info]\nPath=photos/cat%201.jpg\nDeletionDate=2026-12-25T10:20:30\n",
        )
        .expect("write rel trashinfo");
        let rel_item = super::parse_trashinfo_file(
            &rel_info,
            super::derive_trashinfo_relative_base(&rel_info).as_deref(),
        )
        .expect("parse rel trashinfo");
        assert_eq!(
            rel_item.original_path(),
            dir.path().join("photos/cat 1.jpg")
        );

        let missing = info_dir.join("missing.trashinfo");
        assert_eq!(
            super::parse_trashinfo_file(&missing, None).unwrap_err(),
            super::TrashRestoreError::MissingFromTrash
        );

        // Shared .Trash/$uid is rejected when missing or a symlink.
        let volume = dir.path().join("vol");
        let shared = volume.join(".Trash");
        std::fs::create_dir_all(&shared).expect("create .Trash");
        let decoys = dir.path().join("decoy");
        std::fs::create_dir_all(&decoys).expect("create decoy");
        std::os::unix::fs::symlink(&decoys, shared.join("1000")).expect("symlink .Trash/1000");
        let vol_mounts = vec![PathBuf::from("/"), volume.clone()];
        let candidates = super::candidate_trash_dirs_for_paths(
            &[&volume.join("a.jpg")],
            Some(PathBuf::from("/home/user/.local/share/Trash")),
            &vol_mounts,
            1000,
        );
        assert_eq!(
            candidates,
            vec![(
                PathBuf::from("/home/user/.local/share/Trash"),
                Some(PathBuf::from("/home/user/.local/share")),
            )]
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_remote_path_detection() {
        assert!(super::is_remote_path(Path::new(
            r"\\server\share\photo.jpg"
        )));
        assert!(super::is_remote_path(Path::new(r"//nas/media/image.png")));
        assert!(super::is_remote_path(Path::new(
            r"\\?\UNC\server\share\photo.jpg"
        )));
        assert!(!super::is_remote_path(Path::new(r"C:\Windows\System32")));
        assert!(!super::is_remote_path(Path::new(
            r"\\?\C:\Users\runner\photo.jpg"
        )));
        assert!(!super::is_remote_path(Path::new(r"\\?\D:\Temp\photo.png")));
    }
}
