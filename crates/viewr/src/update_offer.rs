//! User-run update check. The GUI, doctor, and packaged sandboxes never call this.
//!
//! A check reads one official GitHub releases redirect. An install, when the
//! user confirms it, runs the documented installer and does not grow a second
//! downloader.

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Component, Path};
use std::process::Command;

/// Official stable release redirect. GitHub resolves it to one tag URL.
pub(crate) const LATEST_REDIRECT_URL: &str = "https://github.com/blisspixel/viewr/releases/latest";
const NOTES_PREFIX: &str = "https://github.com/blisspixel/viewr/releases/tag/";
const REPOSITORY_LINE: &str = "repository=blisspixel/viewr";
const REPOSITORY_JSON: &str = "\"repository\":\"blisspixel/viewr\"";
const FLATPAK_ID: &str = "io.github.blisspixel.viewr";
const MARKER_LIMIT: usize = 512;

/// Stable `major.minor.patch` release, with no prerelease or build suffix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ReleaseVersion {
    major: u64,
    minor: u64,
    patch: u64,
}

impl ReleaseVersion {
    fn display(self) -> String {
        format!("{}.{}.{}", self.major, self.minor, self.patch)
    }

    fn tag(self) -> String {
        format!("v{}", self.display())
    }
}

/// How this binary was installed. The kind decides whether a check may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstallMethod {
    /// `target/debug` or `target/release` from a source checkout.
    SourceCheckout,
    /// Release directory with this repository's installer marker.
    InstallerOwned,
    /// Flatpak id `io.github.blisspixel.viewr`.
    Flatpak,
    /// Package sandbox or any other Flatpak id. No GitHub request.
    SandboxDenied,
    /// A copied binary with no ownership marker. Check only, never replace.
    Unmanaged,
}

/// Text and the decision that follows a check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UpdateReport {
    pub text: String,
    pub exit_code: u8,
    /// Ask for `yes` and then run the documented installer.
    pub offer_install: bool,
}

/// Installer commands quoted in the report. The caller owns the canonical strings.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ReleaseGuidance<'a> {
    pub releases_url: &'a str,
    pub windows_install: &'a str,
    pub unix_install: &'a str,
}

/// Parse `v1.2.3` or `1.2.3`. Leading zeros and prerelease tags are rejected.
pub(crate) fn parse_stable_version(text: &str) -> Option<ReleaseVersion> {
    let text = text.strip_prefix('v').unwrap_or(text);
    let mut parts = text.split('.');
    let major = parse_component(parts.next()?)?;
    let minor = parse_component(parts.next()?)?;
    let patch = parse_component(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some(ReleaseVersion {
        major,
        minor,
        patch,
    })
}

fn parse_component(text: &str) -> Option<u64> {
    if text.is_empty() || (text.len() > 1 && text.starts_with('0')) {
        return None;
    }
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Accept only the official tag URL produced by the latest-release redirect.
pub(crate) fn stable_tag_from_latest_redirect(effective_url: &str) -> Option<String> {
    let rest = effective_url.trim().strip_prefix(NOTES_PREFIX)?;
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if rest.contains(['/', '?', '#', '\\', ' ', '\t']) {
        return None;
    }
    let version = parse_stable_version(rest)?;
    Some(version.tag())
}

/// Arguments for one fixed `curl` invocation. `-q` is first so a curlrc cannot
/// retarget the request. The URL is last and is not taken from user input.
pub(crate) fn latest_redirect_curl_args(null_device: &str) -> Vec<String> {
    [
        "-q",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--tlsv1.2",
        "-fsSL",
        "--connect-timeout",
        "15",
        "--max-time",
        "30",
        "--max-redirs",
        "5",
        "--retry",
        "2",
        "-o",
        null_device,
        "-w",
        "%{url_effective}",
        LATEST_REDIRECT_URL,
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

pub(crate) fn null_device() -> &'static str {
    if cfg!(windows) { "NUL" } else { "/dev/null" }
}

#[cfg(windows)]
fn windows_system_binary(relative_under_system32: &str, fallback: &str) -> std::ffi::OsString {
    if let Some(system_root) = std::env::var_os("SystemRoot") {
        let root = std::path::PathBuf::from(system_root);
        if root.is_absolute() {
            let candidate = root.join("System32").join(relative_under_system32);
            if candidate.is_file() {
                return candidate.into_os_string();
            }
        }
    }
    std::ffi::OsString::from(fallback)
}

/// Resolve the latest stable tag through the system `curl`. Nothing is written
/// except that process's own captured output, which the caller discards after
/// parsing.
pub(crate) fn query_latest_tag() -> Result<ReleaseVersion, ()> {
    #[cfg(windows)]
    let program = windows_system_binary("curl.exe", "curl.exe");
    #[cfg(not(windows))]
    let program = "curl";
    let output = Command::new(program)
        .env_remove("CURL_HOME")
        .args(latest_redirect_curl_args(null_device()))
        .output()
        .map_err(|_| ())?;
    if !output.status.success() || output.stdout.len() > MARKER_LIMIT {
        return Err(());
    }
    let url = String::from_utf8(output.stdout).map_err(|_| ())?;
    let tag = stable_tag_from_latest_redirect(&url).ok_or(())?;
    parse_stable_version(&tag).ok_or(())
}

pub(crate) fn confirmation_accepts(line: &str) -> bool {
    matches!(line.trim(), "y" | "Y" | "yes" | "Yes" | "YES")
}

pub(crate) fn is_cargo_target_binary(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    let Some(profile) = parent.file_name() else {
        return false;
    };
    let Some(target) = parent.parent().and_then(Path::file_name) else {
        return false;
    };
    target == OsStr::new("target")
        && (profile == OsStr::new("debug") || profile == OsStr::new("release"))
}

fn normal_component_is(component: Component<'_>, expected: &str) -> bool {
    match component {
        Component::Normal(name) => name.to_str() == Some(expected),
        Component::Prefix(_) | Component::RootDir | Component::CurDir | Component::ParentDir => {
            false
        }
    }
}

pub(crate) fn is_bundled_or_store_binary(path: &Path) -> bool {
    let components: Vec<Component<'_>> = path.components().collect();
    let app_bundle = components.windows(2).any(|pair| {
        normal_component_is(pair[0], "Contents") && normal_component_is(pair[1], "MacOS")
    });
    let store = components
        .iter()
        .any(|component| normal_component_is(*component, "WindowsApps"));
    app_bundle || store
}

/// Classify a resolved executable path.
///
/// `flatpak_id` is the process environment value. Any id other than the viewr
/// Flatpak id is treated as a sandbox. `platform_sandbox` is the macOS
/// container variable.
#[cfg(test)]
pub(crate) fn classify_install(
    executable: &Path,
    flatpak_id: Option<&str>,
    platform_sandbox: bool,
) -> InstallMethod {
    classify_install_with_policy(executable, flatpak_id, platform_sandbox, false, None)
}

/// Classify a resolved executable path, requiring `InstallerOwned` binaries to
/// reside inside `default_root` when a default install root is supplied so
/// custom-root installs are never silently duplicated in the default directory.
/// When `default_root` is `None`, sandbox and source-checkout classifications
/// still take priority, while marker-bearing binaries fail closed to `Unmanaged`.
pub(crate) fn classify_install_for_default_root(
    executable: &Path,
    flatpak_id: Option<&str>,
    platform_sandbox: bool,
    default_root: Option<&Path>,
) -> InstallMethod {
    classify_install_with_policy(executable, flatpak_id, platform_sandbox, true, default_root)
}

fn classify_install_with_policy(
    executable: &Path,
    flatpak_id: Option<&str>,
    platform_sandbox: bool,
    require_default_root: bool,
    default_root: Option<&Path>,
) -> InstallMethod {
    if flatpak_id == Some(FLATPAK_ID) {
        return InstallMethod::Flatpak;
    }
    if platform_sandbox || flatpak_id.is_some() || is_bundled_or_store_binary(executable) {
        return InstallMethod::SandboxDenied;
    }
    if is_cargo_target_binary(executable) {
        return InstallMethod::SourceCheckout;
    }
    let root_ok = !require_default_root
        || default_root.is_some_and(|root| binary_matches_default_root(executable, root));
    if installer_marker_matches(executable) && root_ok {
        return InstallMethod::InstallerOwned;
    }
    InstallMethod::Unmanaged
}

fn binary_matches_default_root(executable: &Path, default_root: &Path) -> bool {
    let Some(parent) = executable.parent() else {
        return false;
    };
    let canonical_root = default_root
        .canonicalize()
        .unwrap_or_else(|_| default_root.to_path_buf());
    #[cfg(windows)]
    {
        let canonical_parent = parent
            .canonicalize()
            .unwrap_or_else(|_| parent.to_path_buf());
        canonical_parent.to_string_lossy().to_ascii_lowercase()
            == canonical_root.to_string_lossy().to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        let canonical_parent = parent
            .canonicalize()
            .unwrap_or_else(|_| parent.to_path_buf());
        let releases_dir = canonical_root.join("releases");
        canonical_parent
            .strip_prefix(&releases_dir)
            .is_ok_and(|relative| relative.components().count() == 1)
    }
}

fn installer_marker_matches(executable: &Path) -> bool {
    let Some(directory) = executable.parent() else {
        return false;
    };
    matches!(
        (
            marker_state(&directory.join(".viewr-install"), MarkerKind::Unix),
            marker_state(&directory.join(".viewr-install.json"), MarkerKind::Json),
        ),
        (MarkerState::Match, MarkerState::Match | MarkerState::Absent)
            | (MarkerState::Absent, MarkerState::Match)
    )
}

#[derive(Clone, Copy)]
enum MarkerKind {
    Unix,
    Json,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MarkerState {
    Absent,
    Match,
    Reject,
}

fn marker_state(path: &Path, kind: MarkerKind) -> MarkerState {
    // Open without following links before reading metadata so a link swap
    // between check and open cannot bypass the regular-file check.
    let file = match crate::fs::open_regular_file_no_follow(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return MarkerState::Absent,
        Err(_) => return MarkerState::Reject,
    };
    let Ok(metadata) = file.metadata() else {
        return MarkerState::Reject;
    };
    if !metadata.is_file() || metadata.len() > u64::try_from(MARKER_LIMIT).unwrap_or(u64::MAX) {
        return MarkerState::Reject;
    }
    let mut bytes = Vec::new();
    if file
        .take(
            u64::try_from(MARKER_LIMIT)
                .unwrap_or(u64::MAX)
                .saturating_add(1),
        )
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() > MARKER_LIMIT
    {
        return MarkerState::Reject;
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return MarkerState::Reject;
    };
    if marker_text_matches(&text, kind) {
        MarkerState::Match
    } else {
        MarkerState::Reject
    }
}

fn marker_text_matches(text: &str, kind: MarkerKind) -> bool {
    match kind {
        MarkerKind::Unix => {
            text.lines().any(|line| line == REPOSITORY_LINE)
                && text
                    .lines()
                    .filter(|line| line.starts_with("repository="))
                    .all(|line| line == REPOSITORY_LINE)
        }
        MarkerKind::Json => {
            let compact: String = text.chars().filter(|ch| !ch.is_whitespace()).collect();
            compact.matches(REPOSITORY_JSON).count() == 1
        }
    }
}

pub(crate) fn report_local(method: InstallMethod, guidance: ReleaseGuidance<'_>) -> UpdateReport {
    let text = match method {
        InstallMethod::SourceCheckout => format!(
            "\
This copy is a source build. viewr will not download or replace it.
{NO_BACKGROUND}

For a source checkout, close viewr and rebuild the updated checkout with:

  cargo build --release --workspace --locked

Official releases:

  {url}

There is no `viewr update --download`.
",
            url = guidance.releases_url,
        ),
        InstallMethod::Flatpak => format!(
            "\
This copy is the Flatpak {FLATPAK_ID}. Update it with the package manager.
viewr will not download a replacement.
{NO_BACKGROUND}

  flatpak update {FLATPAK_ID}
"
        ),
        InstallMethod::SandboxDenied => format!(
            "\
This copy is inside a network-denied package. viewr will not contact GitHub from here.
Open the official release page, or update the package with its own tool.
{NO_BACKGROUND}

  {url}
",
            url = guidance.releases_url,
        ),
        InstallMethod::InstallerOwned | InstallMethod::Unmanaged => manual_guidance(guidance),
    };
    UpdateReport {
        text,
        exit_code: 0,
        offer_install: false,
    }
}

const NO_BACKGROUND: &str = "viewr creates no background updater and does not check on launch.";

pub(crate) fn report_checked(
    method: InstallMethod,
    running: ReleaseVersion,
    latest: Result<ReleaseVersion, ()>,
    check_only: bool,
    interactive: bool,
    guidance: ReleaseGuidance<'_>,
) -> UpdateReport {
    let Ok(published) = latest else {
        return UpdateReport {
            text: format!(
                "viewr could not reach the official release page.\n{}",
                manual_guidance(guidance)
            ),
            exit_code: 1,
            offer_install: false,
        };
    };
    let notes = format!("{NOTES_PREFIX}{}", published.tag());
    let comparison = match (
        running.major.cmp(&published.major),
        running.minor.cmp(&published.minor),
        running.patch.cmp(&published.patch),
    ) {
        (Ordering::Equal, Ordering::Equal, Ordering::Equal) => "viewr is up to date.",
        (Ordering::Greater, _, _)
        | (Ordering::Equal, Ordering::Greater, _)
        | (Ordering::Equal, Ordering::Equal, Ordering::Greater) => {
            "This build is newer than the latest stable release. viewr will not replace it."
        }
        _ => "An update is available.",
    };
    let newer = comparison == "An update is available.";
    let may_install = method == InstallMethod::InstallerOwned && newer;
    let offer_install = may_install && !check_only && interactive;
    let mut text = format!(
        "\
Running version: {running}
Latest stable release: {published}
Release notes: {notes}

{comparison}
{NO_BACKGROUND}
",
        running = running.display(),
        published = published.display(),
    );
    if newer && method == InstallMethod::Unmanaged {
        text.push_str(
            "\nThis copy is not an installer-owned release. viewr will not replace it.\n",
        );
        text.push_str(&installer_commands(guidance));
    } else if newer && method == InstallMethod::InstallerOwned {
        text.push_str(
            "\nThe installer verifies the release checksum and manifest before it replaces this copy.\n",
        );
        text.push_str(&installer_commands(guidance));
        if offer_install {
            text.push_str(
                "\nType yes to install the latest stable release. Any other answer leaves this installation unchanged.\n",
            );
        } else if !check_only {
            text.push_str("\nThis is not an interactive terminal, so viewr did not install.\n");
        }
    }
    UpdateReport {
        text,
        exit_code: 0,
        offer_install,
    }
}

fn installer_commands(guidance: ReleaseGuidance<'_>) -> String {
    format!(
        "\
Windows PowerShell:

  {windows}

macOS or Linux:

  {unix}
",
        windows = guidance.windows_install,
        unix = guidance.unix_install,
    )
}

pub(crate) fn manual_guidance(guidance: ReleaseGuidance<'_>) -> String {
    format!(
        "\
viewr update - manual and explicit

Official releases:

  {releases}

Run the installer again to update from a verified release archive.
{commands}
The installer contacts only the official GitHub repository after you run it and
verifies the release checksum and manifest. Those commands download the
immutable v0.8.11 installer script, not a moving branch. The script installs the
newest stable release unless you choose one. On macOS or Linux, put
VIEWR_VERSION=0.8.11 before sh. On Windows, save the script and run it with
-Version 0.8.11. Run the command again, without a version, to install the
newest stable release.
{NO_BACKGROUND}

For a source checkout, close viewr and rebuild the updated checkout with:

  cargo build --release --workspace --locked

Keep the binaries side by side:

  target/release/viewr
  target/release/viewr-decode

Optional C-backed worker formats (needs system libraries):

  cargo build --release -p viewr-decode --features avif,heic

Keep both binaries from the same trusted release or build side by side.
There is no `viewr update --download`.
",
        releases = guidance.releases_url,
        commands = installer_commands(guidance),
    )
}

/// Run the documented installer. The command string is a constant, not user input.
pub(crate) fn run_documented_installer(windows_command: &str, unix_command: &str) -> bool {
    documented_installer(windows_command, unix_command)
        .status()
        .is_ok_and(|status| status.success())
}

/// Harden the Unix installer pipeline when executed by `viewr update`.
///
/// Putting `-q` first disables `~/.curlrc` so a local config file cannot inject
/// unexpected curl options; explicit HTTPS-only protocol, TLS 1.2+, timeouts,
/// and redirect bounds prevent plaintext downgrades and hangs.
#[cfg_attr(
    windows,
    allow(
        dead_code,
        reason = "Windows spawns powershell; Unix builds and the tests use this helper"
    )
)]
pub(crate) fn hardened_unix_installer_command(unix_command: &str) -> String {
    if let Some(url) = unix_command
        .strip_prefix("curl -fsSL ")
        .and_then(|rest| rest.strip_suffix(" | sh"))
        .filter(|url| {
            url.starts_with("https://")
                && !url.chars().any(|ch| {
                    ch.is_whitespace() || matches!(ch, '\'' | '"' | '`' | '$' | ';' | '|')
                })
        })
    {
        format!(
            "tmp=$(mktemp -- \"${{TMPDIR:-/tmp}}/viewr-update.XXXXXX\") && trap 'rm -f -- \"$tmp\"' EXIT && trap 'exit 1' HUP INT TERM && curl -q --proto '=https' --proto-redir '=https' --tlsv1.2 --connect-timeout 15 --max-time 60 --max-redirs 5 --max-filesize 1048576 -fsSL -o \"$tmp\" '{url}' && [ -s \"$tmp\" ] && [ \"$(wc -c < \"$tmp\" | tr -d '[:space:]')\" -le 1048576 ] && sh \"$tmp\""
        )
    } else if let Some(rest) = unix_command.strip_prefix("curl -fsSL ") {
        format!(
            "curl -q --proto '=https' --proto-redir '=https' --tlsv1.2 --connect-timeout 15 --max-time 60 --max-redirs 5 {rest}"
        )
    } else {
        unix_command.to_owned()
    }
}

/// Harden the Windows installer command when executed by `viewr update` on
/// Windows PowerShell 5.1 by pinning TLS 1.2/1.3, disabling automatic
/// redirects so every hop is checked to remain HTTPS, bounding timeouts and
/// response size, and stopping on download errors.
#[cfg_attr(
    not(windows),
    allow(
        dead_code,
        reason = "Unix spawns bash; Windows builds and the tests use this helper"
    )
)]
pub(crate) fn hardened_windows_installer_command(windows_command: &str) -> String {
    let command = if let Some(url) = windows_command
        .strip_prefix("irm ")
        .and_then(|rest| rest.strip_suffix(" | iex"))
        .filter(|url| {
            url.starts_with("https://")
                && !url.chars().any(|ch| {
                    ch.is_whitespace() || matches!(ch, '\'' | '"' | '`' | '$' | ';' | '|')
                })
        }) {
        format!(
            "$u = [Uri]::new('{url}'); $body = $null; for ($i = 0; $i -le 5; $i++) {{ if ($u.Scheme -cne 'https') {{ throw 'non-HTTPS redirect' }}; $r = [Net.HttpWebRequest][Net.WebRequest]::Create($u); $r.AllowAutoRedirect = $false; $r.Timeout = 60000; $r.ReadWriteTimeout = 60000; $r.UserAgent = 'viewr-updater'; $resp = $null; try {{ try {{ $resp = [Net.HttpWebResponse]$r.GetResponse() }} catch [Net.WebException] {{ if ($_.Exception.Response -is [Net.HttpWebResponse] -and ([int]$_.Exception.Response.StatusCode -in 301,302,303,307,308)) {{ $resp = [Net.HttpWebResponse]$_.Exception.Response }} else {{ throw }} }}; $c = [int]$resp.StatusCode; if ($c -in 301,302,303,307,308) {{ if ($i -eq 5) {{ throw 'too many redirects' }}; $loc = $resp.Headers['Location']; if ([string]::IsNullOrWhiteSpace($loc)) {{ throw 'missing redirect location' }}; $u = [Uri]::new($u, $loc); continue }}; if ($c -lt 200 -or $c -ge 300) {{ throw \"HTTP $c\" }}; $s = $resp.GetResponseStream(); $ms = [IO.MemoryStream]::new(); try {{ $buf = New-Object byte[] 16384; while (($n = $s.Read($buf, 0, $buf.Length)) -gt 0) {{ if ($ms.Length + $n -gt 1048576) {{ throw 'installer script too large' }}; $ms.Write($buf, 0, $n) }}; $body = [Text.Encoding]::UTF8.GetString($ms.ToArray()) }} finally {{ $ms.Dispose(); $s.Dispose() }}; break }} finally {{ if ($null -ne $resp) {{ $resp.Dispose() }} }} }}; if ($null -eq $body) {{ throw 'download failed' }}; iex $body"
        )
    } else {
        windows_command.to_owned()
    };
    format!(
        "$ErrorActionPreference = 'Stop'; $tls = [Net.SecurityProtocolType]::Tls12; if ([Enum]::GetNames([Net.SecurityProtocolType]) -contains 'Tls13') {{ $tls = $tls -bor [Net.SecurityProtocolType]::Tls13 }}; [Net.ServicePointManager]::SecurityProtocol = $tls; {command}"
    )
}

/// Program and arguments for the Unix installer.
///
/// `sh -c` reports only the last stage of a pipeline. `curl | sh` exits 0
/// when curl fails and `sh` reads an empty script. `bash -o pipefail` keeps
/// curl's failure. A missing bash is a failed install, not a success.
#[cfg_attr(
    windows,
    allow(
        dead_code,
        reason = "Windows spawns powershell; Unix builds and the tests use this argv"
    )
)]
pub(crate) fn unix_installer_program_and_args(unix_command: &str) -> (String, Vec<String>) {
    (
        "bash".to_owned(),
        vec![
            "--noprofile".to_owned(),
            "--norc".to_owned(),
            "-o".to_owned(),
            "pipefail".to_owned(),
            "-c".to_owned(),
            hardened_unix_installer_command(unix_command),
        ],
    )
}

const SCRUBBED_INSTALLER_ENV_VARS: &[&str] = &[
    "BASH_ENV",
    "ENV",
    "CURL_HOME",
    "VIEWR_DECODE_BIN",
    "VIEWR_LOCAL_RELEASE",
    "VIEWR_VERSION",
    "VIEWR_INSTALL_ROOT",
    "VIEWR_BIN_DIR",
    "VIEWR_USER_PATH_FILE",
    "VIEWR_START_MENU_DIR",
];

fn documented_installer(windows_command: &str, unix_command: &str) -> Command {
    #[cfg(windows)]
    let mut command = {
        let _ = unix_command;
        let program =
            windows_system_binary(r"WindowsPowerShell\v1.0\powershell.exe", "powershell.exe");
        let hardened = hardened_windows_installer_command(windows_command);
        let mut command = Command::new(program);
        command.args(["-NoProfile", "-NonInteractive", "-Command", &hardened]);
        command
    };
    #[cfg(not(windows))]
    let mut command = {
        let _ = windows_command;
        let (program, args) = unix_installer_program_and_args(unix_command);
        let mut command = Command::new(program);
        command.args(args);
        command
    };
    for name in SCRUBBED_INSTALLER_ENV_VARS {
        command.env_remove(name);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::{
        FLATPAK_ID, InstallMethod, LATEST_REDIRECT_URL, ReleaseGuidance, classify_install,
        confirmation_accepts, hardened_unix_installer_command, hardened_windows_installer_command,
        is_bundled_or_store_binary, is_cargo_target_binary, latest_redirect_curl_args,
        manual_guidance, parse_stable_version, report_checked, report_local,
        stable_tag_from_latest_redirect, unix_installer_program_and_args,
    };
    use std::fs;

    fn guidance() -> ReleaseGuidance<'static> {
        ReleaseGuidance {
            releases_url: "https://github.com/blisspixel/viewr/releases",
            windows_install: "irm https://github.com/blisspixel/viewr/releases/download/v0.8.0/install.ps1 | iex",
            unix_install: "curl -fsSL https://github.com/blisspixel/viewr/releases/download/v0.8.0/install.sh | sh",
        }
    }

    fn version(text: &str) -> super::ReleaseVersion {
        parse_stable_version(text).expect("stable version")
    }

    #[test]
    fn stable_versions_reject_prefixes_and_prerelease_tags() {
        assert_eq!(version("0.7.11").display(), "0.7.11");
        assert_eq!(version("v1.2.3").tag(), "v1.2.3");
        for rejected in [
            "",
            "v",
            "1",
            "1.2",
            "01.2.3",
            "1.02.3",
            "1.2.3-rc.1",
            "1.2.3+build",
            "v1.2.3.4",
        ] {
            assert!(parse_stable_version(rejected).is_none(), "{rejected}");
        }
    }

    #[test]
    fn latest_redirect_accepts_only_the_official_tag_url() {
        assert_eq!(
            stable_tag_from_latest_redirect(
                "https://github.com/blisspixel/viewr/releases/tag/v0.7.11"
            )
            .as_deref(),
            Some("v0.7.11")
        );
        assert_eq!(
            stable_tag_from_latest_redirect(
                "https://github.com/blisspixel/viewr/releases/tag/v0.7.11/"
            )
            .as_deref(),
            Some("v0.7.11")
        );
        for rejected in [
            "http://github.com/blisspixel/viewr/releases/tag/v0.7.11",
            "https://github.com.evil/blisspixel/viewr/releases/tag/v0.7.11",
            "https://evil.example/github.com/blisspixel/viewr/releases/tag/v0.7.11",
            "https://github.com/other/viewr/releases/tag/v0.7.11",
            "https://github.com/blisspixel/viewr/releases/tag/v0.7.11?download=1",
            "https://github.com/blisspixel/viewr/releases/tag/v0.7.11#notes",
            "https://github.com/blisspixel/viewr/releases/tag/v0.7.11/extra",
            "https://github.com/blisspixel/viewr/releases/tag/v0.7.12-rc.1",
            "https://user:pass@github.com/blisspixel/viewr/releases/tag/v0.7.11",
        ] {
            assert!(
                stable_tag_from_latest_redirect(rejected).is_none(),
                "{rejected}"
            );
        }
    }

    #[test]
    fn curl_arguments_are_fixed_and_ignore_curlrc() {
        let args = latest_redirect_curl_args("/dev/null");
        assert_eq!(args.first().map(String::as_str), Some("-q"));
        assert_eq!(args.last().map(String::as_str), Some(LATEST_REDIRECT_URL));
        assert!(args.windows(2).any(|pair| pair == ["--proto", "=https"]));
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--proto-redir", "=https"])
        );
        assert!(
            !args
                .iter()
                .any(|arg| arg.contains("reqwest") || arg.contains('|'))
        );
    }

    #[test]
    fn unix_installer_keeps_curl_failure_in_the_pipeline_status() {
        let (program, args) = unix_installer_program_and_args(
            "curl -fsSL https://github.com/blisspixel/viewr/releases/download/v0.7.11/install.sh | sh",
        );
        assert_eq!(program, "bash");
        assert_eq!(
            args,
            [
                "--noprofile",
                "--norc",
                "-o",
                "pipefail",
                "-c",
                "tmp=$(mktemp -- \"${TMPDIR:-/tmp}/viewr-update.XXXXXX\") && trap 'rm -f -- \"$tmp\"' EXIT && trap 'exit 1' HUP INT TERM && curl -q --proto '=https' --proto-redir '=https' --tlsv1.2 --connect-timeout 15 --max-time 60 --max-redirs 5 --max-filesize 1048576 -fsSL -o \"$tmp\" 'https://github.com/blisspixel/viewr/releases/download/v0.7.11/install.sh' && [ -s \"$tmp\" ] && [ \"$(wc -c < \"$tmp\" | tr -d '[:space:]')\" -le 1048576 ] && sh \"$tmp\"",
            ]
        );
        assert_eq!(
            hardened_unix_installer_command("sh custom.sh"),
            "sh custom.sh"
        );
        let win = hardened_windows_installer_command(
            "irm https://github.com/blisspixel/viewr/releases/download/v0.8.1/install.ps1 | iex",
        );
        assert!(win.contains("$ErrorActionPreference = 'Stop'"));
        assert!(win.contains("Tls12"));
        assert!(win.contains("Tls13"));
        assert!(win.contains("$r.AllowAutoRedirect = $false"));
        assert!(win.contains("$u.Scheme -cne 'https'"));
        assert!(win.contains("$r.Timeout = 60000"));
        assert!(
            win.contains(
                "https://github.com/blisspixel/viewr/releases/download/v0.8.1/install.ps1"
            )
        );
        assert!(win.ends_with("iex $body"));
        assert!(hardened_windows_installer_command("custom-cmd").ends_with("custom-cmd"));
        #[cfg(unix)]
        {
            let status = std::process::Command::new("bash")
                .args(["-o", "pipefail", "-c", "false | true"])
                .status()
                .expect("bash");
            assert!(
                !status.success(),
                "pipefail must report the failed first stage"
            );
        }
    }

    #[test]
    fn confirmation_accepts_only_yes() {
        for accepted in ["y", "Y", "yes", "Yes", "YES", " yes "] {
            assert!(confirmation_accepts(accepted), "{accepted}");
        }
        assert!(confirmation_accepts("y\n"));
        for rejected in ["", "n", "no", "yes please", "yes\nno", "true"] {
            assert!(!confirmation_accepts(rejected), "{rejected}");
        }
    }

    #[test]
    fn install_method_follows_path_and_package_markers() {
        let root = tempfile::tempdir().expect("temp directory");
        let source = root.path().join("target").join("release").join("viewr");
        fs::create_dir_all(source.parent().expect("profile")).expect("profile directory");
        fs::write(&source, b"binary").expect("binary");
        assert!(is_cargo_target_binary(&source));
        assert_eq!(
            classify_install(&source, None, false),
            InstallMethod::SourceCheckout
        );

        let owned = root.path().join("releases").join("v0.7.11").join("viewr");
        fs::create_dir_all(owned.parent().expect("release")).expect("release directory");
        fs::write(&owned, b"binary").expect("binary");
        fs::write(
            owned.parent().expect("release").join(".viewr-install"),
            "repository=blisspixel/viewr\nversion=0.7.11\ntarget=x86_64-unknown-linux-gnu\n",
        )
        .expect("marker");
        assert_eq!(
            classify_install(&owned, None, false),
            InstallMethod::InstallerOwned
        );

        let windows = root.path().join("Programs").join("viewr").join("viewr.exe");
        fs::create_dir_all(windows.parent().expect("install")).expect("install directory");
        fs::write(&windows, b"binary").expect("binary");
        fs::write(
            windows.parent().expect("install").join(".viewr-install.json"),
            "{\"repository\":\"blisspixel/viewr\",\"version\":\"0.7.11\",\"target\":\"x86_64-pc-windows-msvc\"}\n",
        )
        .expect("json marker");
        assert_eq!(
            classify_install(&windows, None, false),
            InstallMethod::InstallerOwned
        );

        fs::write(
            owned.parent().expect("release").join(".viewr-install"),
            "repository=other/viewr\n",
        )
        .expect("foreign marker");
        assert_eq!(
            classify_install(&owned, None, false),
            InstallMethod::Unmanaged
        );

        let copied = root.path().join("desktop").join("viewr");
        fs::create_dir_all(copied.parent().expect("desktop")).expect("desktop");
        fs::write(&copied, b"binary").expect("binary");
        assert_eq!(
            classify_install(&copied, None, false),
            InstallMethod::Unmanaged
        );
        assert_eq!(
            classify_install(&copied, Some(FLATPAK_ID), false),
            InstallMethod::Flatpak
        );
        assert_eq!(
            classify_install(&copied, Some("com.example.other"), false),
            InstallMethod::SandboxDenied
        );
        assert_eq!(
            classify_install(&copied, None, true),
            InstallMethod::SandboxDenied
        );

        let bundle = root
            .path()
            .join("viewr.app")
            .join("Contents")
            .join("MacOS")
            .join("viewr");
        assert!(is_bundled_or_store_binary(&bundle));
        assert_eq!(
            classify_install(&bundle, None, false),
            InstallMethod::SandboxDenied
        );
        let store = root
            .path()
            .join("WindowsApps")
            .join("viewr")
            .join("viewr.exe");
        assert!(is_bundled_or_store_binary(&store));
    }

    #[test]
    fn a_linked_marker_does_not_count_as_ownership() {
        let root = tempfile::tempdir().expect("temp directory");
        let release = root.path().join("release");
        fs::create_dir_all(&release).expect("release");
        let binary = release.join("viewr");
        fs::write(&binary, b"binary").expect("binary");
        let real_marker = root.path().join("outside-marker");
        fs::write(&real_marker, "repository=blisspixel/viewr\n").expect("marker");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&real_marker, release.join(".viewr-install"))
                .expect("symlink");
            assert_eq!(
                classify_install(&binary, None, false),
                InstallMethod::Unmanaged
            );
        }
    }

    #[test]
    fn local_methods_do_not_offer_an_install() {
        for method in [
            InstallMethod::SourceCheckout,
            InstallMethod::Flatpak,
            InstallMethod::SandboxDenied,
        ] {
            let report = report_local(method, guidance());
            assert_eq!(report.exit_code, 0);
            assert!(!report.offer_install);
            assert!(report.text.contains(no_background_sentence()));
            assert!(!report.text.contains("Running version:"));
        }
        let source = report_local(InstallMethod::SourceCheckout, guidance());
        assert!(source.text.contains("source build"));
        assert!(
            source
                .text
                .contains("cargo build --release --workspace --locked")
        );
        let flatpak = report_local(InstallMethod::Flatpak, guidance());
        assert!(
            flatpak
                .text
                .contains("flatpak update io.github.blisspixel.viewr")
        );
        assert!(!flatpak.text.contains("install.ps1"));
    }

    fn no_background_sentence() -> &'static str {
        "viewr creates no background updater and does not check on launch."
    }

    #[test]
    fn a_failed_check_keeps_the_manual_guidance() {
        let report = report_checked(
            InstallMethod::InstallerOwned,
            version("0.7.11"),
            Err(()),
            false,
            true,
            guidance(),
        );
        assert_eq!(report.exit_code, 1);
        assert!(!report.offer_install);
        assert!(
            report
                .text
                .contains("could not reach the official release page")
        );
        let manual = manual_guidance(guidance());
        assert!(manual.contains("verifies the release checksum and manifest"));
        assert!(manual.contains("immutable v0.8.11 installer script"));
        assert!(manual.contains("newest stable release"));
        assert!(manual.contains("VIEWR_VERSION=0.8.11"));
        assert!(manual.contains("-Version 0.8.11"));
        assert!(
            manual.contains("there is no `viewr update --download`")
                || manual.contains("There is no `viewr update --download`")
        );
        assert!(!manual.contains("git pull"));
        assert!(!manual.contains("latest version"));
        assert!(
            report
                .text
                .contains("verifies the release checksum and manifest")
        );
    }

    #[test]
    fn check_results_cover_current_newer_and_cancelled_install_paths() {
        let current = report_checked(
            InstallMethod::InstallerOwned,
            version("0.7.11"),
            Ok(version("0.7.11")),
            false,
            true,
            guidance(),
        );
        assert_eq!(current.exit_code, 0);
        assert!(!current.offer_install);
        assert!(current.text.contains("viewr is up to date."));
        assert!(
            current
                .text
                .contains("https://github.com/blisspixel/viewr/releases/tag/v0.7.11")
        );

        let ahead = report_checked(
            InstallMethod::InstallerOwned,
            version("0.8.0"),
            Ok(version("0.7.11")),
            false,
            true,
            guidance(),
        );
        assert!(!ahead.offer_install);
        assert!(ahead.text.contains("newer than the latest stable release"));

        let check_only = report_checked(
            InstallMethod::InstallerOwned,
            version("0.7.11"),
            Ok(version("0.9.0")),
            true,
            true,
            guidance(),
        );
        assert!(!check_only.offer_install);
        assert!(check_only.text.contains("An update is available."));
        assert!(check_only.text.contains("Running version: 0.7.11"));
        assert!(check_only.text.contains("Latest stable release: 0.9.0"));

        let offered = report_checked(
            InstallMethod::InstallerOwned,
            version("0.7.11"),
            Ok(version("0.9.0")),
            false,
            true,
            guidance(),
        );
        assert!(offered.offer_install);
        assert!(offered.text.contains("Type yes to install"));
        assert!(offered.text.contains("leaves this installation unchanged"));

        let pipe = report_checked(
            InstallMethod::InstallerOwned,
            version("0.7.11"),
            Ok(version("0.9.0")),
            false,
            false,
            guidance(),
        );
        assert!(!pipe.offer_install, "a pipe must not install");
        assert!(pipe.text.contains("not an interactive terminal"));
        assert!(!pipe.text.contains("Type yes"));
        assert!(!check_only.text.contains("not an interactive terminal"));

        let unmanaged = report_checked(
            InstallMethod::Unmanaged,
            version("0.7.11"),
            Ok(version("0.9.0")),
            false,
            true,
            guidance(),
        );
        assert!(!unmanaged.offer_install);
        assert!(unmanaged.text.contains("will not replace it"));
    }

    #[test]
    fn installer_env_scrub_includes_worker_override() {
        assert!(super::SCRUBBED_INSTALLER_ENV_VARS.contains(&"VIEWR_DECODE_BIN"));
    }

    #[test]
    fn custom_install_root_is_classified_as_unmanaged() {
        let temp = tempfile::tempdir().expect("temp dir");
        let default_root = temp.path().join("default");
        let custom_root = temp.path().join("custom");
        #[cfg(not(windows))]
        let (default_bin, custom_bin, marker_name, marker_body) = (
            default_root.join("releases").join("v0.8.10").join("viewr"),
            custom_root.join("releases").join("v0.8.10").join("viewr"),
            ".viewr-install",
            "repository=blisspixel/viewr\nversion=0.8.10\n",
        );
        #[cfg(windows)]
        let (default_bin, custom_bin, marker_name, marker_body) = (
            default_root.join("viewr.exe"),
            custom_root.join("viewr.exe"),
            ".viewr-install.json",
            r#"{"repository":"blisspixel/viewr","version":"0.8.10","target":"x86_64-pc-windows-msvc"}"#,
        );
        for bin in [&default_bin, &custom_bin] {
            fs::create_dir_all(bin.parent().expect("parent")).expect("dir");
            fs::write(bin, b"bin").expect("bin");
            fs::write(bin.parent().expect("parent").join(marker_name), marker_body)
                .expect("marker");
        }
        assert_eq!(
            super::classify_install_for_default_root(
                &default_bin,
                None,
                false,
                Some(&default_root)
            ),
            InstallMethod::InstallerOwned
        );
        assert_eq!(
            super::classify_install_for_default_root(&custom_bin, None, false, Some(&default_root)),
            InstallMethod::Unmanaged
        );
        assert_eq!(
            super::classify_install_for_default_root(&default_bin, None, false, None),
            InstallMethod::Unmanaged
        );
        assert_eq!(
            super::classify_install_for_default_root(&default_bin, Some(FLATPAK_ID), false, None),
            InstallMethod::Flatpak
        );
        assert_eq!(
            super::classify_install_for_default_root(&default_bin, None, true, None),
            InstallMethod::SandboxDenied
        );
    }
}
