//! User-mediated Open With choosers.
//!
//! Windows uses `SHOpenWithDialog`. macOS uses an application picker plus
//! `NSWorkspace`. Linux uses the desktop-portal `OpenURI` chooser with `ask`.
//! None of these paths constructs a shell command or silently launches a
//! default application.
#![allow(unsafe_code)]

use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OpenWithOutcome {
    Launched,
    Cancelled,
    InvalidPath,
    Failed,
}

#[cfg(target_os = "windows")]
pub(crate) fn show_open_with_dialog(
    path: &Path,
    parent: windows_sys::Win32::Foundation::HWND,
) -> OpenWithOutcome {
    show_windows_open_with_dialog(path, parent)
}

#[cfg(target_os = "macos")]
pub(crate) fn show_open_with_dialog(
    path: &Path,
    language: crate::locale::Language,
) -> OpenWithOutcome {
    crate::macos::show_open_with_chooser(path, language)
}

#[cfg(target_os = "linux")]
pub(crate) fn show_open_with_dialog(
    path: &Path,
    _language: crate::locale::Language,
) -> OpenWithOutcome {
    show_linux_open_with_dialog(path)
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
pub(crate) fn show_open_with_dialog(
    _path: &Path,
    _language: crate::locale::Language,
) -> OpenWithOutcome {
    OpenWithOutcome::Failed
}

#[cfg(target_os = "windows")]
fn classify_open_with_hresult(result: i32) -> OpenWithOutcome {
    const HRESULT_CANCELLED: u32 = 0x8007_04c7;
    match result {
        0 => OpenWithOutcome::Launched,
        value if value.cast_unsigned() == HRESULT_CANCELLED => OpenWithOutcome::Cancelled,
        _ => OpenWithOutcome::Failed,
    }
}

#[cfg(target_os = "windows")]
fn show_windows_open_with_dialog(
    path: &Path,
    parent: windows_sys::Win32::Foundation::HWND,
) -> OpenWithOutcome {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{OAIF_EXEC, OPENASINFO, SHOpenWithDialog};

    let shell_path = crate::fs::windows_shell_path(path);
    let mut path_wide = shell_path.as_os_str().encode_wide().collect::<Vec<_>>();
    if path_wide.contains(&0) {
        return OpenWithOutcome::InvalidPath;
    }
    path_wide.push(0);
    let request = OPENASINFO {
        pcszFile: path_wide.as_ptr(),
        pcszClass: std::ptr::null(),
        oaifInFlags: OAIF_EXEC,
    };
    // SAFETY: `path_wide` remains alive and NUL-terminated for the synchronous
    // call, `request` contains valid pointers, and `parent` is either viewr's
    // live HWND or null as explicitly accepted by the Windows API.
    classify_open_with_hresult(unsafe { SHOpenWithDialog(parent, &raw const request) })
}

#[cfg(target_os = "linux")]
const PORTAL_DESKTOP_DEST: &str = "org.freedesktop.portal.Desktop";
#[cfg(target_os = "linux")]
const PORTAL_DESKTOP_PATH: &str = "/org/freedesktop/portal/desktop";
#[cfg(target_os = "linux")]
const PORTAL_OPEN_URI_INTERFACE: &str = "org.freedesktop.portal.OpenURI";
/// `OpenURI` takes a URI string. `OpenFile` takes a file descriptor and must
/// not be called with a `file://` path.
#[cfg(target_os = "linux")]
const PORTAL_OPEN_URI_METHOD: &str = "OpenURI";

#[cfg(target_os = "linux")]
fn show_linux_open_with_dialog(path: &Path) -> OpenWithOutcome {
    match file_uri(path) {
        None => OpenWithOutcome::InvalidPath,
        Some(uri) => linux_open_uri(&uri).unwrap_or(OpenWithOutcome::Failed),
    }
}

#[cfg(any(target_os = "linux", test))]
fn portal_request_path(unique_name: &str, handle_token: &str) -> Option<String> {
    let sender = unique_name.strip_prefix(':')?;
    if sender.is_empty()
        || !sender
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'_')
    {
        return None;
    }
    if handle_token.is_empty()
        || !handle_token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return None;
    }
    let sanitized_sender = sender.replace('.', "_");
    Some(format!(
        "/org/freedesktop/portal/desktop/request/{sanitized_sender}/{handle_token}"
    ))
}

#[cfg(target_os = "linux")]
fn linux_open_uri(uri: &str) -> Option<OpenWithOutcome> {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use zbus::blocking::Connection;
    use zbus::zvariant::{ObjectPath, OwnedObjectPath, Value};

    static TOKEN_COUNTER: AtomicU64 = AtomicU64::new(1);

    let connection = Connection::session().ok()?;
    let handle_token = format!(
        "viewr_open_with_{}_{}",
        std::process::id(),
        TOKEN_COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    // Subscribe to the deterministic request path before calling OpenURI so an
    // immediate portal Response signal cannot be missed and hang the call.
    let expected_path = connection
        .unique_name()
        .and_then(|name| portal_request_path(name.as_str(), &handle_token));
    let expected_signal = expected_path.as_deref().and_then(|path| {
        let request = zbus::blocking::Proxy::new(
            &connection,
            PORTAL_DESKTOP_DEST,
            path,
            "org.freedesktop.portal.Request",
        )
        .ok()?;
        request.receive_signal("Response").ok()
    });

    let proxy = zbus::blocking::Proxy::new(
        &connection,
        PORTAL_DESKTOP_DEST,
        PORTAL_DESKTOP_PATH,
        PORTAL_OPEN_URI_INTERFACE,
    )
    .ok()?;
    let mut options = HashMap::new();
    options.insert("ask", Value::from(true));
    options.insert("handle_token", Value::from(handle_token.as_str()));
    let handle: OwnedObjectPath = proxy
        .call(PORTAL_OPEN_URI_METHOD, &("", uri, options))
        .ok()?;
    let signal = if expected_path.as_deref() == Some(handle.as_str())
        && let Some(signal) = expected_signal
    {
        signal
    } else {
        let handle = ObjectPath::try_from(handle.as_str()).ok()?;
        let request = zbus::blocking::Proxy::new(
            &connection,
            PORTAL_DESKTOP_DEST,
            handle.as_str(),
            "org.freedesktop.portal.Request",
        )
        .ok()?;
        request.receive_signal("Response").ok()?
    };
    let message = signal.into_iter().next()?;
    let (code, _results): (u32, HashMap<String, Value<'_>>) = message.body().deserialize().ok()?;
    Some(match code {
        0 => OpenWithOutcome::Launched,
        1 => OpenWithOutcome::Cancelled,
        _ => OpenWithOutcome::Failed,
    })
}

#[cfg(target_os = "linux")]
fn file_uri(path: &Path) -> Option<String> {
    use std::fmt::Write;
    use std::os::unix::ffi::OsStrExt;

    let path = path.canonicalize().ok()?;
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                uri.push(char::from(byte));
            }
            _ => {
                let _ = write!(uri, "%{byte:02X}");
            }
        }
    }
    Some(uri)
}

#[cfg(test)]
mod tests {
    use super::OpenWithOutcome;

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_open_with_hresult_is_classified_without_path_details() {
        assert_eq!(
            super::classify_open_with_hresult(0),
            OpenWithOutcome::Launched
        );
        assert_eq!(
            super::classify_open_with_hresult(0x8007_04c7_u32.cast_signed()),
            OpenWithOutcome::Cancelled
        );
        assert_eq!(
            super::classify_open_with_hresult(0x8000_4005_u32.cast_signed()),
            OpenWithOutcome::Failed
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_open_with_uses_open_uri_with_ask_not_open_file() {
        assert_eq!(super::PORTAL_OPEN_URI_METHOD, "OpenURI");
        assert_eq!(
            super::PORTAL_OPEN_URI_INTERFACE,
            "org.freedesktop.portal.OpenURI"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_file_uri_percent_encodes_only_untrusted_bytes() {
        let dir = tempfile::TempDir::new().expect("temp dir");
        let path = dir.path().join("hello world.png");
        std::fs::write(&path, b"fixture").expect("write spaced name");
        let uri = super::file_uri(&path).expect("canonicalize spaced path");
        assert!(uri.starts_with("file://"));
        assert!(uri.contains("hello%20world.png"));
        assert!(!uri.contains(' '));
    }

    #[test]
    fn failed_and_cancelled_are_distinct_from_a_launch() {
        assert_ne!(OpenWithOutcome::Failed, OpenWithOutcome::Launched);
        assert_ne!(OpenWithOutcome::Cancelled, OpenWithOutcome::Launched);
        assert_ne!(OpenWithOutcome::InvalidPath, OpenWithOutcome::Launched);
    }

    #[test]
    fn portal_request_path_formats_valid_dbus_sender_and_rejects_malformed_inputs() {
        assert_eq!(
            super::portal_request_path(":1.42", "viewr_open_with_1").as_deref(),
            Some("/org/freedesktop/portal/desktop/request/1_42/viewr_open_with_1")
        );
        assert!(super::portal_request_path("1.42", "tok").is_none());
        assert!(super::portal_request_path(":1.42", "").is_none());
        assert!(super::portal_request_path(":1.42", "bad/token").is_none());
        assert!(super::portal_request_path(":1/42", "tok").is_none());
    }
}
