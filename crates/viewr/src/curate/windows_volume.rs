//! Windows only. Query the source volume before asking the Shell to recycle.
//! Never ask the Shell to perform a generic delete.

use super::{TrashFailure, TrashRestoreError};
use crate::fs::{ImageSource, ImageSourceMatch};
use std::path::Path;
use windows_sys::Win32::{Foundation as win, UI::Shell as shell};

/// The Shell reports HRESULTs. Only `FACILITY_WIN32` carries a Win32 error
/// in the low word. In particular 0x80270002 means elevation, not missing.
fn win32_error(code: i32) -> Option<u32> {
    let bits = code.cast_unsigned();
    (bits >> 16 == 0x8007).then_some(bits & 0xffff)
}

fn failure(code: i32) -> TrashFailure {
    match code {
        shell::COPYENGINE_E_RECYCLE_FORCE_NUKE
        | shell::COPYENGINE_E_RECYCLE_SIZE_TOO_BIG
        | shell::COPYENGINE_E_RECYCLE_PATH_TOO_LONG
        | shell::COPYENGINE_E_RECYCLE_BIN_NOT_FOUND
        | shell::COPYENGINE_E_PATH_NOT_FOUND_DEST
        | shell::COPYENGINE_E_DISK_FULL
        | shell::COPYENGINE_E_DISK_FULL_CLEAN => TrashFailure::Unavailable,
        shell::COPYENGINE_E_REQUIRES_ELEVATION
        | shell::COPYENGINE_E_ACCESS_DENIED_SRC
        | shell::COPYENGINE_E_ACCESS_DENIED_DEST
        | shell::COPYENGINE_E_ACCESSDENIED_READONLY
        | shell::COPYENGINE_E_BLOCKED_BY_EDP_POLICY => TrashFailure::Denied,
        shell::COPYENGINE_E_SHARING_VIOLATION_SRC | shell::COPYENGINE_E_SHARING_VIOLATION_DEST => {
            TrashFailure::Busy
        }
        shell::COPYENGINE_E_PATH_NOT_FOUND_SRC => TrashFailure::Missing,
        _ => match win32_error(code) {
            Some(win::ERROR_FILE_NOT_FOUND | win::ERROR_PATH_NOT_FOUND) => TrashFailure::Missing,
            Some(
                win::ERROR_ACCESS_DENIED
                | win::ERROR_WRITE_PROTECT
                | win::ERROR_FILE_READ_ONLY
                | win::ERROR_PRIVILEGE_NOT_HELD,
            ) => TrashFailure::Denied,
            Some(win::ERROR_BUSY | win::ERROR_SHARING_VIOLATION | win::ERROR_LOCK_VIOLATION) => {
                TrashFailure::Busy
            }
            Some(win::ERROR_DISK_FULL | win::ERROR_NOT_SAME_DEVICE | win::ERROR_INVALID_NAME) => {
                TrashFailure::Unavailable
            }
            _ => TrashFailure::Uncertain,
        },
    }
}

fn preflight(status: Option<i32>) -> Result<(), TrashFailure> {
    match status {
        Some(win::S_OK) => Ok(()),
        Some(code) => Err(match failure(code) {
            TrashFailure::Denied => TrashFailure::Denied,
            TrashFailure::Busy => TrashFailure::Busy,
            // A failed query concerns the bin. No source move was requested.
            _ => TrashFailure::Unavailable,
        }),
        None => Err(TrashFailure::Unavailable),
    }
}

pub(super) fn move_file(path: &Path, source: &ImageSource) -> Result<(), TrashFailure> {
    preflight(crate::fs::windows_recycle_bin_status(path, source))?;
    super::verify_accepted_source(path, source).map_err(|error| {
        if matches!(error, super::GuardedActionError::Missing) {
            TrashFailure::Missing
        } else {
            TrashFailure::Unavailable
        }
    })?;

    // trash 5.4.2 uses ITransferSource::RecycleItem. Keep this recycle-only
    // contract when updating it. Do not copy or retry as permanent delete.
    let result = trash::delete(path);
    outcome(&result, source.matches_path_native(path))
}

// A provider can disappear or replace the source while the Shell is busy.
// Keep ambiguous successes and failures out of ordinary playlist rollback.
fn outcome(
    result: &Result<(), trash::Error>,
    current: ImageSourceMatch,
) -> Result<(), TrashFailure> {
    match (result, current) {
        (Ok(()), ImageSourceMatch::Missing) => Ok(()),
        (Err(trash::Error::Os { code, .. }), ImageSourceMatch::Same) => {
            Err(failure(*code).with_source_present())
        }
        _ => Err(TrashFailure::Uncertain),
    }
}

pub(super) fn check_restore(path: &Path, source: &ImageSource) -> Result<(), TrashRestoreError> {
    preflight(crate::fs::windows_recycle_bin_status(path, source)).map_err(|error| match error {
        TrashFailure::Denied => TrashRestoreError::AccessDenied,
        TrashFailure::Busy => TrashRestoreError::OperationFailed,
        _ => TrashRestoreError::Unsupported,
    })
}

pub(super) fn restore_error(code: i32) -> TrashRestoreError {
    if matches!(
        code,
        shell::COPYENGINE_E_ALREADY_EXISTS_NORMAL
            | shell::COPYENGINE_E_ALREADY_EXISTS_READONLY
            | shell::COPYENGINE_E_ALREADY_EXISTS_SYSTEM
            | shell::COPYENGINE_E_ALREADY_EXISTS_FOLDER
    ) || matches!(
        win32_error(code),
        Some(win::ERROR_ALREADY_EXISTS | win::ERROR_FILE_EXISTS)
    ) {
        return TrashRestoreError::DestinationOccupied;
    }
    match failure(code) {
        TrashFailure::Denied => TrashRestoreError::AccessDenied,
        _ => TrashRestoreError::OperationFailed,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ImageSourceMatch, TrashFailure, TrashRestoreError, failure, outcome, preflight,
        restore_error, shell, win,
    };

    #[test]
    fn postflight_rejects_contradictory_or_unverifiable_results() {
        let missing = Err(trash::Error::Os {
            code: shell::COPYENGINE_E_PATH_NOT_FOUND_SRC,
            description: String::new(),
        });
        assert_eq!(
            outcome(&missing, ImageSourceMatch::Same),
            Err(TrashFailure::Unavailable)
        );
        let denied = Err(trash::Error::Os {
            code: win::E_ACCESSDENIED,
            description: r"private\photo.jpg".to_owned(),
        });
        assert_eq!(
            outcome(&denied, ImageSourceMatch::Same),
            Err(TrashFailure::Denied)
        );
        assert_eq!(outcome(&Ok(()), ImageSourceMatch::Missing), Ok(()));
        for current in [
            ImageSourceMatch::Missing,
            ImageSourceMatch::Unavailable,
            ImageSourceMatch::Changed,
        ] {
            assert_eq!(outcome(&denied, current), Err(TrashFailure::Uncertain));
        }
        for current in [
            ImageSourceMatch::Same,
            ImageSourceMatch::Unavailable,
            ImageSourceMatch::Changed,
        ] {
            assert_eq!(outcome(&Ok(()), current), Err(TrashFailure::Uncertain));
        }
    }

    #[test]
    fn shell_and_win32_facilities_do_not_alias() {
        for (code, expected) in [
            (
                shell::COPYENGINE_E_RECYCLE_FORCE_NUKE,
                TrashFailure::Unavailable,
            ),
            (
                shell::COPYENGINE_E_RECYCLE_SIZE_TOO_BIG,
                TrashFailure::Unavailable,
            ),
            (
                shell::COPYENGINE_E_RECYCLE_BIN_NOT_FOUND,
                TrashFailure::Unavailable,
            ),
            (
                shell::COPYENGINE_E_ACCESSDENIED_READONLY,
                TrashFailure::Denied,
            ),
            (shell::COPYENGINE_E_REQUIRES_ELEVATION, TrashFailure::Denied),
            (
                shell::COPYENGINE_E_SHARING_VIOLATION_SRC,
                TrashFailure::Busy,
            ),
            (
                shell::COPYENGINE_E_PATH_NOT_FOUND_SRC,
                TrashFailure::Missing,
            ),
            (
                shell::COPYENGINE_E_PATH_NOT_FOUND_DEST,
                TrashFailure::Unavailable,
            ),
            (win::E_ACCESSDENIED, TrashFailure::Denied),
            (0x8007_0002_u32.cast_signed(), TrashFailure::Missing),
            (0x8007_0020_u32.cast_signed(), TrashFailure::Busy),
            (win::E_FAIL, TrashFailure::Uncertain),
            (5, TrashFailure::Uncertain),
        ] {
            assert_eq!(failure(code), expected);
        }
        assert_eq!(
            restore_error(win::E_ACCESSDENIED),
            TrashRestoreError::AccessDenied
        );
        assert_eq!(
            restore_error(shell::COPYENGINE_E_ALREADY_EXISTS_FOLDER),
            TrashRestoreError::DestinationOccupied
        );
        assert_eq!(
            restore_error(0x8007_00b7_u32.cast_signed()),
            TrashRestoreError::DestinationOccupied
        );
    }

    #[test]
    fn recycle_bin_query_requires_explicit_success() {
        assert_eq!(preflight(Some(win::S_OK)), Ok(()));
        for status in [
            None,
            Some(win::S_FALSE),
            Some(win::E_FAIL),
            Some(0x8007_0002_u32.cast_signed()),
        ] {
            assert_eq!(preflight(status), Err(TrashFailure::Unavailable));
        }
        assert_eq!(
            preflight(Some(win::E_ACCESSDENIED)),
            Err(TrashFailure::Denied)
        );
    }
}
