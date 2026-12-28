//! Narrow macOS integration for Launch Services and recoverable trash.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::OnceLock;

use objc2::ffi;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Imp, Sel};
use objc2::sel;
use objc2_app_kit::{NSApplication, NSModalResponseOK, NSOpenPanel, NSWorkspace};
use objc2_foundation::{MainThreadMarker, NSArray, NSFileManager, NSString, NSURL};
use winit::event_loop::EventLoopProxy;

use crate::app::UserEvent;
use crate::curate::{TrashFailure, TrashRestoreError};
use crate::fs::{DirectorySource, ImageSource, ImageSourceMatch};

static OPEN_FILE_PROXY: OnceLock<EventLoopProxy<UserEvent>> = OnceLock::new();

type OpenUrlsMethod = unsafe extern "C-unwind" fn(&AnyObject, Sel, &NSApplication, &NSArray<NSURL>);

/// Add Launch Services delivery to winit's existing application delegate.
///
/// Winit owns its delegate and stores event-loop state in that object. Replacing
/// it would prevent startup callbacks and later panic inside winit, so this
/// integration adds only the missing selector to the exact delegate class that
/// winit 0.30 registers.
pub(crate) fn install_open_file_handler(
    proxy: EventLoopProxy<UserEvent>,
) -> Result<(), &'static str> {
    let mtm = MainThreadMarker::new().ok_or("macOS event loop is not on the main thread")?;
    let application = NSApplication::sharedApplication(mtm);
    let delegate = application
        .delegate()
        .ok_or("winit did not register its macOS application delegate")?;
    let object: &AnyObject = AsRef::<AnyObject>::as_ref(&*delegate);
    let class = object.class();
    if class.name() != c"WinitApplicationDelegate" {
        return Err("the macOS application delegate is not owned by winit 0.30");
    }

    let selector = sel!(application:openURLs:);
    if class.instance_method(selector).is_some() {
        return Err("winit's macOS application delegate already handles open URLs");
    }
    if OPEN_FILE_PROXY.set(proxy).is_err() {
        return Err("the macOS open-file handler was already installed");
    }

    // SAFETY: Objective-C stores method implementations as erased function
    // pointers. The concrete callback signature is validated against the
    // selector and type encoding in the `class_addMethod` safety argument.
    let implementation: Imp =
        unsafe { std::mem::transmute(application_open_urls as OpenUrlsMethod) };
    // SAFETY: `class` is the registered winit delegate class and remains valid
    // for the process lifetime. The implementation signature and `v@:@@` type
    // encoding exactly match `application:openURLs:`. No existing method is
    // replaced, as checked above.
    let added = unsafe {
        ffi::class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            selector,
            implementation,
            c"v@:@@".as_ptr(),
        )
    };
    if !added.as_bool() {
        return Err("could not extend winit's macOS delegate with open-file delivery");
    }
    Ok(())
}

unsafe extern "C-unwind" fn application_open_urls(
    _delegate: &AnyObject,
    _selector: Sel,
    _application: &NSApplication,
    urls: &NSArray<NSURL>,
) {
    let path = first_core_path(urls);
    if let (Some(proxy), Some(path)) = (OPEN_FILE_PROXY.get(), path) {
        let _ = proxy.send_event(UserEvent::OpenFile(path));
    }
}

fn first_core_path(urls: &NSArray<NSURL>) -> Option<PathBuf> {
    urls.iter()
        .filter_map(|url| file_url_path(&url))
        .find(|path| !crate::fs::is_apple_double_sidecar(path) && crate::fs::is_core_format(path))
}

fn posix_failure(code: i32) -> TrashFailure {
    match code {
        libc::EACCES | libc::EPERM | libc::EROFS => TrashFailure::Denied,
        libc::EBUSY | libc::ETXTBSY => TrashFailure::Busy,
        libc::ENOENT => TrashFailure::Missing,
        libc::EXDEV | libc::ENOTSUP | libc::EOPNOTSUPP | libc::ENOSPC | libc::EDQUOT => {
            TrashFailure::Unavailable
        }
        _ => TrashFailure::Uncertain,
    }
}

fn native_failure(error: &objc2_foundation::NSError) -> TrashFailure {
    native_code(&error.domain(), error.code())
}

fn native_code(domain: &NSString, code: isize) -> TrashFailure {
    use objc2_foundation as ns;
    // SAFETY: Foundation exports both immutable domain constants for the
    // process lifetime. No userInfo or localized path-bearing text escapes.
    let (posix, cocoa) = unsafe { (ns::NSPOSIXErrorDomain, ns::NSCocoaErrorDomain) };
    if domain.isEqualToString(posix) {
        return i32::try_from(code).map_or(TrashFailure::Uncertain, posix_failure);
    }
    if !domain.isEqualToString(cocoa) {
        return TrashFailure::Uncertain;
    }
    match code {
        ns::NSFileReadNoPermissionError
        | ns::NSFileWriteNoPermissionError
        | ns::NSFileWriteVolumeReadOnlyError => TrashFailure::Denied,
        ns::NSFileNoSuchFileError | ns::NSFileReadNoSuchFileError => TrashFailure::Missing,
        ns::NSFileWriteOutOfSpaceError | ns::NSFileWriteUnsupportedSchemeError => {
            TrashFailure::Unavailable
        }
        _ => TrashFailure::Uncertain,
    }
}

// Lookup cannot have moved the source. A missing Trash directory does
// not imply the source is missing.
fn lookup_failure(failure: TrashFailure) -> TrashFailure {
    match failure {
        TrashFailure::Denied | TrashFailure::Busy => failure,
        _ => TrashFailure::Unavailable,
    }
}

fn directory_failure(error: &std::io::Error) -> TrashFailure {
    lookup_failure(posix_failure(error.raw_os_error().unwrap_or_default()))
}

fn private_trash(target: &std::fs::Metadata) -> bool {
    // SAFETY: geteuid takes no arguments and cannot fail.
    let user = unsafe { libc::geteuid() };
    target.is_dir() && target.uid() == user && target.mode() & 0o777 == 0o700
}

fn check_volume(source: u64, trash: u64) -> Result<(), TrashFailure> {
    if source != 0 && source == trash {
        Ok(())
    } else {
        Err(TrashFailure::Unavailable)
    }
}

fn check_source(path: &Path, source: &ImageSource) -> Result<(), TrashFailure> {
    match source.matches_path(path) {
        ImageSourceMatch::Same => Ok(()),
        ImageSourceMatch::Missing => Err(TrashFailure::Missing),
        _ => Err(TrashFailure::Unavailable),
    }
}

/// Resolve Trash for this volume before handing any file to a move API.
pub(crate) fn move_to_trash(path: &Path, source: &ImageSource) -> Result<PathBuf, TrashFailure> {
    use objc2_foundation::{NSHomeDirectory, NSSearchPathDirectory, NSSearchPathDomainMask};

    objc2::rc::autoreleasepool(|_| {
        let manager = NSFileManager::defaultManager();
        let url = file_url(path).map_err(|_| TrashFailure::Unavailable)?;
        let trash_url = manager
            .URLForDirectory_inDomain_appropriateForURL_create_error(
                NSSearchPathDirectory::TrashDirectory,
                NSSearchPathDomainMask::UserDomainMask,
                Some(&url),
                false,
            )
            .map_err(|error| lookup_failure(native_failure(&error)))?;
        let trash = file_url_path(&trash_url).ok_or(TrashFailure::Unavailable)?;
        let destination =
            std::fs::symlink_metadata(&trash).map_err(|error| directory_failure(&error))?;
        if !private_trash(&destination) || path.starts_with(&trash) {
            return Err(TrashFailure::Unavailable);
        }
        let device = std::fs::symlink_metadata(path)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => TrashFailure::Missing,
                _ => directory_failure(&error),
            })?
            .dev();
        check_volume(device, destination.dev())?;
        let home = std::fs::metadata(NSHomeDirectory().to_string())
            .map_err(|error| directory_failure(&error))?;
        if device != home.dev() {
            return move_on_other_volume(path, source, &trash, device);
        }

        // Only the home volume can safely use the native home Trash route.
        // This preserves the app's grant to the resulting URL without
        // enumerating Trash or requesting Full Disk Access.
        check_source(path, source)?;
        let mut result = None;
        manager
            .trashItemAtURL_resultingItemURL_error(&url, Some(&mut result))
            .map_err(|error| {
                if check_source(path, source).is_ok() {
                    native_failure(&error).with_source_present()
                } else {
                    TrashFailure::Uncertain
                }
            })?;
        let moved = result
            .as_deref()
            .and_then(file_url_path)
            .ok_or(TrashFailure::Uncertain)?;
        if !source.same_object_at_path(&moved) {
            return Err(TrashFailure::Uncertain);
        }
        Ok(moved)
    })
}

/// An external source must never be handed to an API that can fall back
/// to the home Trash. Pin both directories and require an exclusive rename.
fn move_on_other_volume(
    path: &Path,
    source: &ImageSource,
    trash: &Path,
    device: u64,
) -> Result<PathBuf, TrashFailure> {
    let parent = path.parent().ok_or(TrashFailure::Unavailable)?;
    let name = path.file_name().ok_or(TrashFailure::Unavailable)?;
    let from = DirectorySource::open(parent).map_err(|error| directory_failure(&error))?;
    let to = DirectorySource::open(trash).map_err(|error| directory_failure(&error))?;
    let target = to.metadata().map_err(|error| directory_failure(&error))?;
    check_volume(
        device,
        from.metadata()
            .map_err(|error| directory_failure(&error))?
            .dev(),
    )?;
    check_volume(device, target.dev())?;
    if !private_trash(&target) {
        return Err(TrashFailure::Unavailable);
    }
    check_source(path, source)?;
    for number in 0..100 {
        let mut candidate = name.to_owned();
        if number != 0 {
            candidate = format!("{number} ").into();
            candidate.push(name);
        }
        if !to.matches_path(trash)
            || !from.matches_path(parent)
            || !from
                .open_image_identity(name)
                .is_ok_and(|item| item.same_object(source))
            || source.matches_path_native(path) != ImageSourceMatch::Same
        {
            return Err(TrashFailure::Unavailable);
        }
        match from.rename_noreplace_to(name, &to, &candidate) {
            Ok(()) => {
                let moved = trash.join(candidate);
                return if source.same_object_at_path(&moved) {
                    Ok(moved)
                } else {
                    Err(TrashFailure::Uncertain)
                };
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                if source.matches_path_native(path) != ImageSourceMatch::Same {
                    return Err(TrashFailure::Uncertain);
                }
            }
            Err(_) if check_source(path, source).is_err() => return Err(TrashFailure::Uncertain),
            Err(error) if error.kind() == std::io::ErrorKind::Unsupported => {
                return Err(TrashFailure::Unavailable);
            }
            Err(error) => {
                return Err(
                    posix_failure(error.raw_os_error().unwrap_or_default()).with_source_present()
                );
            }
        }
    }
    Err(TrashFailure::Unavailable)
}

/// Restore only the retained item. A rename cannot copy between volumes
/// if the destination mount has changed since the receipt was issued.
pub(crate) fn restore_from_trash(
    trashed_path: &Path,
    original_path: &Path,
    source: &ImageSource,
) -> Result<(), TrashRestoreError> {
    let from = CString::new(trashed_path.as_os_str().as_bytes())
        .map_err(|_| TrashRestoreError::InvalidReceipt)?;
    let to = CString::new(original_path.as_os_str().as_bytes())
        .map_err(|_| TrashRestoreError::InvalidReceipt)?;
    if !source.same_object_at_path(trashed_path) {
        return Err(TrashRestoreError::InvalidReceipt);
    }
    // SAFETY: both paths are NUL-terminated for this call. RENAME_EXCL
    // atomically rejects an occupied destination. Do not open the Trash
    // directory itself, which would require wider access than this receipt.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } != 0 {
        let error = std::io::Error::last_os_error();
        let failure = match error.raw_os_error() {
            Some(libc::EEXIST) => TrashRestoreError::DestinationOccupied,
            Some(libc::EACCES | libc::EPERM | libc::EROFS) => TrashRestoreError::AccessDenied,
            Some(libc::EXDEV | libc::ENOTSUP | libc::EOPNOTSUPP) => TrashRestoreError::Unsupported,
            _ => TrashRestoreError::OperationFailed,
        };
        return Err(failure.after_move_error(source.same_object_at_path(trashed_path)));
    }
    if source.same_object_at_path(original_path) {
        Ok(())
    } else {
        Err(TrashRestoreError::InvalidReceipt)
    }
}

/// Ask the user which application should open `path`, then hand the original
/// file to that application through `NSWorkspace`.
///
/// `allowedFileTypes` and `openFile:withApplication:` are the synchronous
/// chooser APIs. The replacements require Uniform Type Identifiers or a
/// completion handler that would return before the user-mediated launch
/// finishes.
#[allow(deprecated)]
pub(crate) fn show_open_with_chooser(
    path: &Path,
    language: crate::locale::Language,
) -> crate::open_with::OpenWithOutcome {
    use crate::locale::tr;
    use crate::open_with::OpenWithOutcome;

    let Ok(file) = file_url(path) else {
        return OpenWithOutcome::InvalidPath;
    };
    objc2::rc::autoreleasepool(|_| {
        #[allow(deprecated)]
        {
            let Some(mtm) = MainThreadMarker::new() else {
                return OpenWithOutcome::Failed;
            };
            let panel = NSOpenPanel::openPanel(mtm);
            panel.setCanChooseFiles(true);
            panel.setCanChooseDirectories(false);
            panel.setAllowsMultipleSelection(false);
            panel.setResolvesAliases(true);
            let title = NSString::from_str(language.text(tr!("Open With")));
            panel.setTitle(Some(&title));
            let message = NSString::from_str(
                language.text(tr!("Choose the application that should open this image.")),
            );
            panel.setMessage(Some(&message));
            let prompt = NSString::from_str(language.text(tr!("Open")));
            panel.setPrompt(Some(&prompt));
            if let Ok(applications) = file_url(Path::new("/Applications")) {
                panel.setDirectoryURL(Some(&applications));
            }
            panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&[NSString::from_str(
                "app",
            )])));
            if panel.runModal() != NSModalResponseOK {
                return OpenWithOutcome::Cancelled;
            }
            let Some(application) = panel.URL() else {
                return OpenWithOutcome::Cancelled;
            };
            let Some(file_path) = file_url_path(&file) else {
                return OpenWithOutcome::InvalidPath;
            };
            let Some(application_path) = file_url_path(&application) else {
                return OpenWithOutcome::Cancelled;
            };
            let Some(file_name) = path_as_nsstring(&file_path) else {
                return OpenWithOutcome::InvalidPath;
            };
            let Some(application_name) = path_as_nsstring(&application_path) else {
                return OpenWithOutcome::Cancelled;
            };
            if NSWorkspace::sharedWorkspace()
                .openFile_withApplication(&file_name, Some(&application_name))
            {
                OpenWithOutcome::Launched
            } else {
                OpenWithOutcome::Failed
            }
        }
    })
}

fn path_as_nsstring(path: &Path) -> Option<Retained<NSString>> {
    Some(NSString::from_str(path.to_str()?))
}

fn file_url(path: &Path) -> Result<Retained<NSURL>, String> {
    let bytes = path.as_os_str().as_bytes();
    let representation =
        CString::new(bytes).map_err(|_| "macOS path contains an embedded null byte".to_owned())?;
    let pointer = NonNull::new(representation.as_ptr().cast_mut())
        .ok_or("macOS path representation is null")?;
    // SAFETY: `CString` supplies a valid, null-terminated filesystem path for
    // the duration of this call. NSURL copies the representation it needs.
    Ok(unsafe {
        NSURL::fileURLWithFileSystemRepresentation_isDirectory_relativeToURL(pointer, false, None)
    })
}

fn file_url_path(url: &NSURL) -> Option<PathBuf> {
    if !url.isFileURL() {
        return None;
    }

    let representation = url.fileSystemRepresentation();
    // SAFETY: Foundation documents `fileSystemRepresentation` as a stable,
    // null-terminated pointer for the lifetime of this autorelease context.
    let bytes = unsafe { CStr::from_ptr(representation.as_ptr()) }.to_bytes();
    (!bytes.is_empty()).then(|| PathBuf::from(OsStr::from_bytes(bytes)))
}

#[cfg(test)]
mod tests {
    use super::{file_url, file_url_path, first_core_path};
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    use objc2_foundation::NSArray;

    #[test]
    fn errors_respect_native_domains_and_operation_phase() {
        use super::{TrashFailure, lookup_failure, native_code};
        use objc2_foundation as ns;

        let cocoa = ns::NSString::from_str("NSCocoaErrorDomain");
        let posix = ns::NSString::from_str("NSPOSIXErrorDomain");
        let other = ns::NSString::from_str("UnknownDomain");
        assert_eq!(
            native_code(&cocoa, ns::NSFileWriteVolumeReadOnlyError),
            TrashFailure::Denied
        );
        assert_eq!(
            native_code(&posix, libc::EBUSY as isize),
            TrashFailure::Busy
        );
        assert_eq!(
            native_code(&posix, libc::EXDEV as isize),
            TrashFailure::Unavailable
        );
        assert_eq!(
            native_code(&other, ns::NSFileWriteNoPermissionError),
            TrashFailure::Uncertain
        );
        let missing = native_code(&cocoa, ns::NSFileReadNoSuchFileError);
        assert_eq!(missing, TrashFailure::Missing);
        assert_eq!(lookup_failure(missing), TrashFailure::Unavailable);
        assert_eq!(
            lookup_failure(TrashFailure::Uncertain),
            TrashFailure::Unavailable
        );
    }

    #[test]
    fn external_route_rejects_unknown_device_shared_target_and_swapped_source() {
        use super::{ImageSource, TrashFailure, check_volume, move_on_other_volume};
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        assert_eq!(check_volume(0, 0), Err(TrashFailure::Unavailable));
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("image.png");
        let trash = root.path().join("trash");
        std::fs::create_dir(&trash).unwrap();
        std::fs::write(&path, b"original").unwrap();
        let source = ImageSource::open(&path).unwrap();
        let device = path.metadata().unwrap().dev();
        let attempt = |dev| move_on_other_volume(&path, &source, &trash, dev);
        std::fs::set_permissions(&trash, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(attempt(device), Err(TrashFailure::Unavailable));
        std::fs::set_permissions(&trash, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(attempt(device ^ 1), Err(TrashFailure::Unavailable));
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        std::fs::rename(&path, root.path().join("retained.png")).unwrap();
        std::fs::write(&path, b"replacement").unwrap();
        assert_eq!(attempt(device), Err(TrashFailure::Unavailable));
        assert_eq!(std::fs::read(&path).unwrap(), b"replacement");
        assert_eq!(std::fs::read_dir(trash).unwrap().count(), 0);
    }

    #[test]
    fn external_route_and_restore_do_not_replace_collisions() {
        use super::{ImageSource, TrashRestoreError, move_on_other_volume, restore_from_trash};
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("photo.png");
        let trash = root.path().join("trash");
        std::fs::create_dir(&trash).unwrap();
        std::fs::set_permissions(&trash, std::fs::Permissions::from_mode(0o700)).unwrap();
        let previous = trash.join("photo.png");
        std::fs::write(&previous, b"older").unwrap();
        std::fs::write(&path, b"original").unwrap();
        let source = ImageSource::open(&path).unwrap();
        let moved =
            move_on_other_volume(&path, &source, &trash, path.metadata().unwrap().dev()).unwrap();
        assert_ne!(moved, previous);
        std::fs::write(&path, b"newer").unwrap();
        assert_eq!(
            restore_from_trash(&moved, &path, &source),
            Err(TrashRestoreError::DestinationOccupied)
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"newer");
        std::fs::rename(&path, root.path().join("other.png")).unwrap();
        restore_from_trash(&moved, &path, &source).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        assert_eq!(std::fs::read(previous).unwrap(), b"older");
        assert!(!moved.exists());
    }

    #[test]
    fn file_url_round_trip_preserves_non_utf8_path_bytes() {
        let path = PathBuf::from(OsStr::from_bytes(b"/tmp/viewr_\xff.png"));
        let url = file_url(&path).unwrap();
        assert_eq!(file_url_path(&url), Some(path));
    }

    #[test]
    fn launch_services_selection_skips_non_core_and_apple_double_files() {
        let text = file_url(Path::new("/tmp/readme.txt")).unwrap();
        let sidecar = file_url(Path::new("/tmp/._photo.png")).unwrap();
        let image = file_url(Path::new("/tmp/photo.png")).unwrap();
        let urls = NSArray::from_retained_slice(&[text, sidecar, image]);
        assert_eq!(
            first_core_path(&urls),
            Some(PathBuf::from("/tmp/photo.png"))
        );
    }
}
