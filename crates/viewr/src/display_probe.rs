//! Thin native display boundary: ICC, Advanced Color, accessibility display
//! settings, and delivery of a lost X11 drawable to the application owner.
#![allow(unsafe_code)]
// DisplayConfig, GetICMProfile, libX11 property reads, and
// the high-contrast and text-size reads, and a borrowed Xlib error event
//!
//! Policy and admission live in `display_state` and `system_accessibility`.
//! This module asks the operating system for display facts and confines native
//! event access. It never builds a
//! transform or writes pixels.

use crate::display_state::{DisplayHints, MonitorIdentity};
use crate::system_accessibility::SystemAccessibilityReading;

/// Keep a software-GL upload to a lost X11 drawable out of winit's unrelated
/// input-context error slot. Route the loss to the sole application owner.
#[cfg(target_os = "linux")]
pub(crate) fn install_x11_drawable_hook(
    window: &winit::window::Window,
    proxy: winit::event_loop::EventLoopProxy<crate::app::UserEvent>,
) {
    use winit::raw_window_handle::{
        HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
    };

    let (Ok(display), Ok(handle)) = (window.display_handle(), window.window_handle()) else {
        return;
    };
    let (RawDisplayHandle::Xlib(display), RawWindowHandle::Xlib(handle)) =
        (display.as_raw(), handle.as_raw())
    else {
        return;
    };
    let Some(display) = display.display else {
        return;
    };
    let display_address = display.as_ptr() as usize;
    let own_window = handle.window;
    winit::platform::x11::register_xlib_error_hook(Box::new(move |display, event| {
        if event.is_null() {
            return false;
        }
        // Safety: winit invokes this hook with a live Xlib XErrorEvent for the
        // duration of the callback. x11-dl defines its native C layout. Read
        // only numeric fields; do not retain the pointer or issue X requests
        // from the error callback, which runs under Xlib/winit locks.
        let event = unsafe { &*event.cast::<x11_dl::xlib::XErrorEvent>() };
        if !crate::display_state::is_destroyed_x11_upload(
            display as usize == display_address,
            own_window,
            event.resourceid,
            event.error_code,
            event.request_code,
            event.minor_code,
        ) {
            return false;
        }
        // BadDrawable for our own XPutImage means the native window no longer
        // exists. Never let a later frame use it, even if Destroyed is delayed.
        let _ = proxy.send_event(crate::app::UserEvent::NativeDrawableLost);
        true
    }));
}

/// Refresh host color-management facts that can change when the window moves.
#[must_use]
pub(crate) fn refresh_display_hints(
    hints: DisplayHints,
    monitor: Option<&MonitorIdentity>,
) -> DisplayHints {
    #[cfg(windows)]
    {
        let mut hints = hints;
        hints.advanced_color = windows_advanced_color(monitor.and_then(MonitorIdentity::name));
        hints
    }
    #[cfg(not(windows))]
    {
        let _ = monitor;
        hints
    }
}

/// Fetch the display ICC associated with the monitor that owns the window.
///
/// Missing, oversized, unreadable, or non-file results become `None` so the
/// caller keeps the deterministic sRGB fallback. macOS and compositor-managed
/// Linux sessions do not fetch: those hosts already convert tagged sRGB.
#[must_use]
pub(crate) fn fetch_display_profile_bytes(
    monitor_name: Option<&str>,
    window: Option<&winit::window::Window>,
) -> Option<Vec<u8>> {
    #[cfg(windows)]
    {
        let _ = window;
        windows_icm_profile_bytes(monitor_name)
    }
    #[cfg(target_os = "linux")]
    {
        let _ = monitor_name;
        // The root property identifies an X screen, not an individual
        // output. Never assign it to an arbitrary monitor in a shared root.
        let window = window?;
        if window.available_monitors().count() != 1 {
            return None;
        }
        x11_root_icc_profile(Some(window))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (monitor_name, window);
        None
    }
}

/// Read one regular file if it is within the protocol ICC bound.
#[cfg(any(windows, test))]
#[must_use]
pub(crate) fn read_bounded_profile_file(path: &std::path::Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let file = crate::fs::open_regular_file_no_follow(path).ok()?;
    let length = usize::try_from(file.metadata().ok()?.len()).ok()?;
    if length == 0 || length > viewr_protocol::MAX_COLOR_PROFILE_BYTES {
        return None;
    }
    // A changing profile cannot extend the read beyond the admitted length.
    let mut bytes = Vec::with_capacity(length + 1);
    file.take((length + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() == length).then_some(bytes)
}

/// Copy an X11 `_ICC_PROFILE` property only when it is a complete 8-bit blob.
#[cfg(any(target_os = "linux", test))]
#[must_use]
fn copy_x11_icc_property(
    format: i32,
    nitems: usize,
    bytes_after: usize,
    data: &[u8],
) -> Option<Vec<u8>> {
    if format != 8
        || bytes_after != 0
        || nitems == 0
        || nitems > viewr_protocol::MAX_COLOR_PROFILE_BYTES
    {
        return None;
    }
    (data.len() >= nitems).then(|| data[..nitems].to_vec())
}

#[cfg(windows)]
fn windows_icm_profile_bytes(monitor_name: Option<&str>) -> Option<Vec<u8>> {
    let path = windows_icm_profile_path(monitor_name)?;
    if !local_profile_path(&path) {
        return None;
    }
    read_bounded_profile_file(&path)
}

#[cfg(windows)]
fn local_profile_path(path: &std::path::Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    use std::path::{Component, Prefix};
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW};

    const DRIVE_FIXED: u32 = 3;
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return false;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return false;
    };
    if components.next() != Some(Component::RootDir) || path.file_name().is_none() {
        return false;
    }
    let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: root is a live NUL-terminated UTF-16 drive root.
    if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
        return false;
    }
    // Check from the root down. A junction in a local path may lead to a
    // share, even when the final filename is an ordinary file.
    let mut dir = std::path::PathBuf::from(prefix.as_os_str());
    dir.push(r"\");
    let _ = components.next_back();
    for part in components {
        let Component::Normal(name) = part else {
            return false;
        };
        dir.push(name);
        if !std::fs::symlink_metadata(&dir)
            .is_ok_and(|m| m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
        {
            return false;
        }
    }
    true
}

/// Ask Windows whether Advanced Color / auto color management is enabled.
///
/// `None` means the query failed; policy then keeps compositor-managed sRGB so
/// a display ICC cannot be applied twice. Bit 1 of the Advanced Color info
/// value is `advancedColorEnabled`.
#[cfg(windows)]
#[allow(unsafe_code)]
fn windows_advanced_color(monitor_name: Option<&str>) -> Option<bool> {
    use windows_sys::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO,
        DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS,
        QueryDisplayConfig,
    };
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;

    let mut path_count = 0_u32;
    let mut mode_count = 0_u32;
    // Safety: both out-parameters are live stack integers.
    let sized = unsafe {
        GetDisplayConfigBufferSizes(
            QDC_ONLY_ACTIVE_PATHS,
            &raw mut path_count,
            &raw mut mode_count,
        )
    };
    if sized != ERROR_SUCCESS || path_count == 0 || path_count > 64 || mode_count > 128 {
        return None;
    }
    let mut paths =
        vec![unsafe { std::mem::zeroed::<DISPLAYCONFIG_PATH_INFO>() }; path_count as usize];
    let mut modes =
        vec![unsafe { std::mem::zeroed::<DISPLAYCONFIG_MODE_INFO>() }; mode_count as usize];
    // Safety: buffers match the counts just returned; topology id is optional
    // and may be null for QDC_ONLY_ACTIVE_PATHS.
    let queried = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &raw mut path_count,
            paths.as_mut_ptr(),
            &raw mut mode_count,
            modes.as_mut_ptr(),
            std::ptr::null_mut(),
        )
    };
    if queried != ERROR_SUCCESS {
        return None;
    }
    paths.truncate(path_count as usize);
    let wanted = wide_nul(monitor_name.filter(|name| !name.is_empty())?)?;
    let mut matched = None;
    for path in &paths {
        let mut source = unsafe { std::mem::zeroed::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() };
        source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
        source.header.size = u32::try_from(std::mem::size_of_val(&source)).ok()?;
        source.header.adapterId = path.sourceInfo.adapterId;
        source.header.id = path.sourceInfo.id;
        // Safety: header size matches this stack struct; adapter and source
        // ids come from QueryDisplayConfig.
        let named = unsafe { DisplayConfigGetDeviceInfo(&raw mut source.header) };
        if named != 0 {
            return None;
        }
        let gdi_name = utf16_z(&source.viewGdiDeviceName);
        if gdi_name != utf16_z(&wanted) {
            continue;
        }
        // Cloned targets can share a GDI source but differ in capability.
        if matched.is_some() {
            return None;
        }
        let mut info = unsafe { std::mem::zeroed::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() };
        info.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
        info.header.size = u32::try_from(std::mem::size_of_val(&info)).ok()?;
        info.header.adapterId = path.targetInfo.adapterId;
        info.header.id = path.targetInfo.id;
        // Safety: header size matches this stack struct; adapter and target
        // ids come from QueryDisplayConfig.
        let got = unsafe { DisplayConfigGetDeviceInfo(&raw mut info.header) };
        if got != 0 {
            return None;
        }
        let enabled = (unsafe { info.Anonymous.value } & 0b10) != 0;
        matched = Some(enabled);
    }
    matched
}

/// Ask Windows for the ICM profile path of one display device.
///
/// `GetICMProfileW` writes a filesystem path, not profile bytes. The path is
/// treated as untrusted operating-system output and only then read under the
/// same size cap as an embedded ICC.
#[cfg(windows)]
#[allow(unsafe_code)]
fn windows_icm_profile_path(monitor_name: Option<&str>) -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;

    use windows_sys::Win32::Graphics::Gdi::{CreateDCW, DeleteDC};
    use windows_sys::Win32::UI::ColorSystem::GetICMProfileW;

    let driver = wide_nul("DISPLAY")?;
    let device = match monitor_name {
        Some(name) => Some(wide_nul(name)?),
        None => None,
    };
    let device_ptr = device.as_ref().map_or(std::ptr::null(), Vec::as_ptr);

    // Safety: driver is a NUL-terminated "DISPLAY" string. device_ptr is
    // either null (the default display) or a NUL-terminated monitor name.
    // The DEVMODE pointer is null, which CreateDCW documents as the default
    // mode. The returned DC is exclusively owned and released below.
    let dc = unsafe {
        CreateDCW(
            driver.as_ptr(),
            device_ptr,
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    if dc.is_null() {
        return None;
    }

    let mut characters: u32 = 0;
    // Safety: size-only query. The buffer pointer is null and the length
    // out-parameter is a live u32. A false return still leaves `characters`
    // as the required count when Windows reports one.
    let sized = unsafe { GetICMProfileW(dc, &raw mut characters, std::ptr::null_mut()) };
    if characters == 0 || characters > 32_768 {
        // Safety: exclusive DC from CreateDCW above.
        unsafe { DeleteDC(dc) };
        return None;
    }
    let mut buffer = vec![0u16; characters as usize];
    // Safety: buffer length matches the character count Windows just
    // reported. The DC is still the one CreateDCW returned.
    let got = unsafe { GetICMProfileW(dc, &raw mut characters, buffer.as_mut_ptr()) } != 0;
    // Safety: exclusive DC from CreateDCW above.
    unsafe { DeleteDC(dc) };
    if !got {
        return None;
    }
    let _ = sized;
    let end = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    if end == 0 {
        return None;
    }
    let path = std::ffi::OsString::from_wide(&buffer[..end]);
    let path = std::path::PathBuf::from(path);
    path.is_absolute().then_some(path)
}

#[cfg(windows)]
fn wide_nul(value: &str) -> Option<Vec<u16>> {
    if value.contains('\0') {
        return None;
    }
    Some(value.encode_utf16().chain(std::iter::once(0)).collect())
}

#[cfg(windows)]
fn utf16_z(units: &[u16]) -> Vec<u16> {
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units.len());
    units[..end].to_vec()
}

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
fn x11_root_icc_profile(window: Option<&winit::window::Window>) -> Option<Vec<u8>> {
    use std::ffi::CString;
    use std::os::raw::{c_char, c_int, c_long, c_uchar, c_ulong, c_void};

    use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};

    type InternAtom = unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_ulong;
    type RootWindow = unsafe extern "C" fn(*mut c_void, c_int) -> c_ulong;
    type GetWindowProperty = unsafe extern "C" fn(
        *mut c_void,
        c_ulong,
        c_ulong,
        c_long,
        c_long,
        c_int,
        c_ulong,
        *mut c_ulong,
        *mut c_int,
        *mut c_ulong,
        *mut c_ulong,
        *mut *mut c_uchar,
    ) -> c_int;
    type XFree = unsafe extern "C" fn(*mut c_void) -> c_int;

    let window = window?;
    let RawDisplayHandle::Xlib(handle) = window.display_handle().ok()?.as_raw() else {
        return None;
    };
    let display = handle.display?.as_ptr();
    let screen = handle.screen;

    let lib = CString::new("libX11.so.6").ok()?;
    // Safety: soname is a live C string. The handle is released before return.
    let x11 = unsafe { libc::dlopen(lib.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
    if x11.is_null() {
        return None;
    }

    let intern = unsafe { libc::dlsym(x11, c"XInternAtom".as_ptr()) };
    let root_window = unsafe { libc::dlsym(x11, c"XRootWindow".as_ptr()) };
    let get_prop = unsafe { libc::dlsym(x11, c"XGetWindowProperty".as_ptr()) };
    let x_free = unsafe { libc::dlsym(x11, c"XFree".as_ptr()) };
    if intern.is_null() || root_window.is_null() || get_prop.is_null() || x_free.is_null() {
        unsafe { libc::dlclose(x11) };
        return None;
    }
    let intern: InternAtom = unsafe { std::mem::transmute(intern) };
    let root_window: RootWindow = unsafe { std::mem::transmute(root_window) };
    let get_prop: GetWindowProperty = unsafe { std::mem::transmute(get_prop) };
    let x_free: XFree = unsafe { std::mem::transmute(x_free) };

    let names: Vec<CString> = x11_icc_property_names(screen)
        .into_iter()
        .filter_map(|atom| CString::new(atom).ok())
        .collect();
    let mut profile = None;
    for name in names {
        // Safety: display is the live Xlib connection winit owns. only_if_exists
        // is true so a missing atom is None rather than created.
        let atom = unsafe { intern(display, name.as_ptr(), 1) };
        if atom == 0 {
            continue;
        }
        let root = unsafe { root_window(display, screen) };
        if root == 0 {
            continue;
        }
        let max_longs = c_long::try_from(viewr_protocol::MAX_COLOR_PROFILE_BYTES / 4).ok()?;
        let mut actual_type = 0_u64 as c_ulong;
        let mut actual_format = 0_i32;
        let mut nitems = 0_u64 as c_ulong;
        let mut bytes_after = 0_u64 as c_ulong;
        let mut data: *mut c_uchar = std::ptr::null_mut();
        // Safety: display and root belong to this window's X connection. The
        // property is read, not deleted. Out-parameters are live stack values.
        let status = unsafe {
            get_prop(
                display,
                root,
                atom,
                0,
                max_longs,
                0,
                0,
                &raw mut actual_type,
                &raw mut actual_format,
                &raw mut nitems,
                &raw mut bytes_after,
                &raw mut data,
            )
        };
        if status == 0 && !data.is_null() {
            let nitems = usize::try_from(nitems).unwrap_or(0);
            let slice = unsafe { std::slice::from_raw_parts(data, nitems) };
            profile = copy_x11_icc_property(
                actual_format,
                nitems,
                usize::try_from(bytes_after).unwrap_or(usize::MAX),
                slice,
            );
        }
        if !data.is_null() {
            unsafe { x_free(data.cast()) };
        }
        if profile.is_some() {
            break;
        }
    }
    unsafe { libc::dlclose(x11) };
    profile
}

/// Whether reading the accessibility display settings can block, so the
/// caller must run it off the UI thread. Only the Linux portal call can.
pub(crate) const SYSTEM_ACCESSIBILITY_READ_BLOCKS: bool = cfg!(target_os = "linux");

/// Read the operating system's high-contrast and text-size settings.
///
/// Values are raw and untrusted; `system_accessibility` validates them. A
/// platform without a setting, or a failed read, reports `None` for it.
#[must_use]
pub(crate) fn read_system_accessibility() -> SystemAccessibilityReading {
    #[cfg(windows)]
    {
        SystemAccessibilityReading {
            high_contrast: windows_high_contrast(),
            text_scale: windows_text_scale_percent()
                .map(crate::system_accessibility::text_scale_from_percent),
        }
    }
    #[cfg(target_os = "macos")]
    {
        // macOS has no system-wide text size for AppKit apps; the display
        // scale already applies. Increase Contrast is the contrast setting.
        let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
        SystemAccessibilityReading {
            high_contrast: Some(workspace.accessibilityDisplayShouldIncreaseContrast()),
            text_scale: None,
        }
    }
    #[cfg(target_os = "linux")]
    {
        linux_portal_accessibility().unwrap_or_default()
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        SystemAccessibilityReading::default()
    }
}

/// Ask Windows whether a contrast theme is active.
#[cfg(windows)]
#[allow(unsafe_code)]
fn windows_high_contrast() -> Option<bool> {
    use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW};

    let size = u32::try_from(std::mem::size_of::<HIGHCONTRASTW>()).ok()?;
    let mut contrast = HIGHCONTRASTW {
        cbSize: size,
        dwFlags: 0,
        lpszDefaultScheme: std::ptr::null_mut(),
    };
    // Safety: `contrast` is a live, correctly sized HIGHCONTRASTW whose size is
    // passed in both `cbSize` and `uiParam`; no update flags are requested.
    let succeeded =
        unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, size, (&raw mut contrast).cast(), 0) }
            != 0;
    succeeded.then_some(contrast.dwFlags & HCF_HIGHCONTRASTON != 0)
}

/// Read Settings > Accessibility > Text size, stored as a whole percentage.
#[cfg(windows)]
#[allow(unsafe_code)]
fn windows_text_scale_percent() -> Option<u32> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

    let key = wide_nul("Software\\Microsoft\\Accessibility")?;
    let value_name = wide_nul("TextScaleFactor")?;
    let mut value = 0_u32;
    let mut size = u32::try_from(std::mem::size_of::<u32>()).ok()?;
    // Safety: the key and value names are NUL-terminated UTF-16 buffers that
    // outlive the call, `RRF_RT_REG_DWORD` restricts the result to a DWORD, and
    // `value` with its byte `size` is the only output buffer.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast(),
            &raw mut size,
        )
    };
    (status == ERROR_SUCCESS).then_some(value)
}

/// Read the desktop portal's contrast preference and, where the desktop
/// exposes it, the GNOME text scaling factor. The session bus is local IPC.
#[cfg(target_os = "linux")]
fn linux_portal_accessibility() -> Option<SystemAccessibilityReading> {
    use zbus::{OwnedVariant, Proxy, Variant};

    async fn read(proxy: &Proxy<'_>, namespace: &str, key: &str) -> Option<OwnedVariant> {
        if let Ok(value) = proxy.call("ReadOne", &(namespace, key)).await {
            return Some(value);
        }
        // Portal versions before ReadOne wrap the value in a variant.
        let outer: OwnedVariant = proxy.call("Read", &(namespace, key)).await.ok()?;
        match Variant::from(outer) {
            Variant::Variant(inner) => OwnedVariant::try_from(*inner).ok(),
            value => OwnedVariant::try_from(value).ok(),
        }
    }

    zbus::block_on(async {
        let connection = crate::privacy::portal_connection_builder()?
            .method_timeout(std::time::Duration::from_secs(2))
            .build()
            .await
            .ok()?;
        let proxy = Proxy::new(
            &connection,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
        )
        .await
        .ok()?;
        let high_contrast = read(&proxy, "org.freedesktop.appearance", "contrast")
            .await
            .and_then(|value| u32::try_from(value).ok())
            .map(crate::system_accessibility::portal_contrast_is_high);
        let text_scale = read(&proxy, "org.gnome.desktop.interface", "text-scaling-factor")
            .await
            .and_then(|value| f64::try_from(value).ok());
        Some(SystemAccessibilityReading {
            high_contrast,
            text_scale,
        })
    })
}

#[cfg(any(target_os = "linux", test))]
fn x11_icc_property_names(screen: i32) -> Vec<String> {
    if screen > 0 {
        vec![format!("_ICC_PROFILE_{screen}"), "_ICC_PROFILE".to_owned()]
    } else {
        vec!["_ICC_PROFILE".to_owned()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x11_icc_property_order_prefers_per_screen_atom_on_secondary_screens() {
        assert_eq!(x11_icc_property_names(0), vec!["_ICC_PROFILE"]);
        assert_eq!(
            x11_icc_property_names(1),
            vec!["_ICC_PROFILE_1", "_ICC_PROFILE"]
        );
        assert_eq!(
            x11_icc_property_names(2),
            vec!["_ICC_PROFILE_2", "_ICC_PROFILE"]
        );
    }

    #[test]
    fn bounded_profile_read_rejects_missing_empty_and_oversized_files() {
        let directory = tempfile::tempdir().expect("temp profile directory");
        let missing = directory.path().join("missing.icc");
        assert!(read_bounded_profile_file(&missing).is_none());

        let empty = directory.path().join("empty.icc");
        std::fs::write(&empty, []).expect("write empty profile");
        assert!(read_bounded_profile_file(&empty).is_none());

        let oversized = directory.path().join("oversized.icc");
        std::fs::write(
            &oversized,
            vec![0; viewr_protocol::MAX_COLOR_PROFILE_BYTES + 1],
        )
        .expect("write oversized profile");
        assert!(read_bounded_profile_file(&oversized).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn automatic_profile_lookups_reject_network_and_device_names() {
        for path in [
            r"\\nas\share\photo.icc",
            r"\\?\UNC\nas\share\photo.icc",
            r"\\.\device",
            r"relative.icc",
            r"C:\Windows\..\test.icc",
        ] {
            assert!(!local_profile_path(std::path::Path::new(path)));
        }
        assert!(local_profile_path(&std::env::temp_dir().join("test.icc")));
    }

    #[cfg(unix)]
    #[test]
    fn bounded_profile_read_rejects_links() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("display.icc");
        let link = directory.path().join("link.icc");
        std::fs::write(&path, b"profile").unwrap();
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(read_bounded_profile_file(&link).is_none());
    }

    #[test]
    fn bounded_profile_read_returns_an_exact_regular_file() {
        let directory = tempfile::tempdir().expect("temp profile directory");
        let path = directory.path().join("display.icc");
        let expected = b"not a real ICC, but bounded";
        std::fs::write(&path, expected).expect("write profile fixture");
        assert_eq!(
            read_bounded_profile_file(&path).as_deref(),
            Some(expected.as_slice())
        );
    }

    #[test]
    fn x11_icc_property_requires_complete_eight_bit_bytes() {
        let data = b"display icc bytes!!";
        assert_eq!(
            copy_x11_icc_property(8, data.len(), 0, data).as_deref(),
            Some(data.as_slice())
        );
        assert!(copy_x11_icc_property(16, data.len(), 0, data).is_none());
        assert!(copy_x11_icc_property(8, data.len(), 1, data).is_none());
        assert!(copy_x11_icc_property(8, 0, 0, data).is_none());
        assert!(copy_x11_icc_property(8, data.len() + 1, 0, data).is_none());
        assert!(
            copy_x11_icc_property(8, viewr_protocol::MAX_COLOR_PROFILE_BYTES + 1, 0, data)
                .is_none()
        );
    }
}
