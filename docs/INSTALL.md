# Installing viewr

viewr is pre-1.0. v0.8.7 is the preview described here, extending embedded
camera RAW baseline JPEG previews across eight formats, adding optical culling
inspection (histogram, clipping zebras, focus peaking, Hold-to-Inspect loupe),
Horizon Straighten in Crop, clipboard image paste, zero-recompression JPEG
metadata stripping, and faster burst culling over v0.8.6. Its portable
archives are checksummed, manifest-verified, and attested, but the Windows
artifacts are not Authenticode-signed and the macOS artifacts are not
Developer ID-signed or notarized. Normal operating-system trust warnings
may appear. Installation is per user and never requires elevation. The
representative-hardware product-quality matrix was not completed for this
tag; the [v0.8.7 notes](releases/v0.8.7.md) record that gap and the open
print receipts.

## One-command install and update

### Windows 10 or 11, x64

```powershell
irm https://github.com/blisspixel/viewr/releases/download/v0.8.7/install.ps1 | iex
```

The URL is the immutable v0.8.7 installer script, not a moving branch. The
script installs the newest stable release unless `-Version` is set.

The installer:

- resolves the latest stable release through the GitHub Releases API;
- accepts only the expected `blisspixel/viewr` asset URL;
- verifies the archive SHA-256 sidecar, safe ZIP paths, release identity, manifest,
  size, and per-file hashes;
- replaces only an installer-owned directory, with rollback if activation fails;
- installs under `%LOCALAPPDATA%\Programs\viewr`;
- adds that directory to the user PATH and creates a Start menu shortcut.

Close viewr before updating. Windows will not replace a running executable. Run the
same command again for an explicit update, or run `viewr update` (`viewr update
--check` checks without installing) when you want to check the official release
page. The viewer does not check in the background.

To install a specific version from a reviewed local copy of the script:

```powershell
irm https://github.com/blisspixel/viewr/releases/download/v0.8.7/install.ps1 `
  -OutFile $env:TEMP\viewr-install.ps1
& $env:TEMP\viewr-install.ps1 -Version 0.8.7
```

`-NoPath` skips the user PATH change, and `-NoShortcut` skips the Start menu
shortcut. `-InstallDir` is accepted only inside the current user's
`%LOCALAPPDATA%\Programs` directory.

### macOS and Linux

```sh
curl -fsSL https://github.com/blisspixel/viewr/releases/download/v0.8.7/install.sh | sh
```

The URL is the immutable v0.8.7 installer script, not a moving branch. The
script installs the newest stable release unless `VIEWR_VERSION` is set.

The shell installer:

- resolves the latest stable release through the official GitHub release redirect;
- downloads only the archive and sidecar for the detected supported target;
- requires HTTPS with TLS 1.2 or newer and verifies SHA-256 before extraction;
- rejects duplicate, traversal, absolute, and unexpected archive paths;
- installs versioned binaries under `${XDG_DATA_HOME:-$HOME/.local/share}/viewr`;
- atomically updates an installer-owned symlink in `~/.local/bin`;
- installs the desktop entry and icon on Linux without changing default handlers.

If update activation fails, the installer restores the previous release. If the
operating system also prevents restoration, it reports the exact retained backup
directory instead of claiming recovery succeeded.
Reinstalling a version refuses to replace its directory if that directory has
unexpected files, linked entries, or a changed ownership marker. Move personal
files out of the release directory before retrying; the installer does not delete
them.

Supported release targets are macOS Intel, macOS Apple Silicon, and Linux glibc on
x86-64 and ARM64. Linux ARM64 archives start after 0.8.7. This preview's Linux
archive was linked on Ubuntu 24.04 and its measured
GLIBC floor is 2.39. The already published v0.7.8 archive still needs glibc 2.43.
v0.7.7 needs glibc 2.39. musl users must build from source for now.

To pin a release or override the user-local locations:

```sh
VIEWR_VERSION=0.8.7 \
VIEWR_INSTALL_ROOT="$HOME/.local/share/viewr" \
VIEWR_BIN_DIR="$HOME/.local/bin" \
sh install.sh
```

If `~/.local/bin` is not already on PATH, add it through the shell's normal profile
configuration. The installer reports this without editing profile files.

## Review before running

Pipe-to-shell commands are convenient but execute installer code. The commands
above download the immutable `v0.8.7` installer script rather than a moving
branch. The script installs the newest stable release unless `VIEWR_VERSION`
or `-Version` selects one.
To review it first:

```sh
curl -fsSLO https://github.com/blisspixel/viewr/releases/download/v0.8.7/install.sh
less install.sh
sh install.sh
```

On Windows, use the two-step version-pinning example above and inspect the downloaded
file before invoking it. The installer performs foreground network requests only
after the user runs it. The installed application has no HTTP or TLS crate.
Ordinary viewing does not inherit installer network capability. Only explicit
user-run `viewr update` spawns the system HTTPS tool to check the official
release page; a failed download leaves the current files in place.

If the requested release or its verification material cannot be resolved, the
installer stops without changing the machine.

## Manual release installation

Download the archive and matching `.sha256` file from the
[official releases page](https://github.com/blisspixel/viewr/releases). Release
names are:

- `viewr-<version>-x86_64-pc-windows-msvc.zip`
- `viewr-<version>-x86_64-unknown-linux-gnu.zip`
- `viewr-<version>-aarch64-unknown-linux-gnu.zip` (after 0.8.7)
- `viewr-<version>-x86_64-apple-darwin.zip`
- `viewr-<version>-aarch64-apple-darwin.zip`

Verify the sidecar before extraction. If GitHub CLI 2.49 or newer is installed,
also verify build provenance. Older `gh` builds do not have the `attestation`
command, in which case the sidecar and the internal per-file manifest remain the
available integrity evidence:

```text
gh attestation verify <archive> --repo blisspixel/viewr
```

Extract the archive and keep `bin/viewr` and `bin/viewr-decode` side by side. The
archive also contains the project license, notice, third-party license inventory,
security policy, canonical documentation, and a per-file release manifest.

GitHub checksums and attestations improve integrity and provenance. The v0.8.7
portable archives are not Authenticode-signed or Apple-notarized, so
operating-system trust dialogs may still apply. Do not disable platform security
controls to force a launch.

## Build from source

Install the Rust toolchain selected by `rust-toolchain.toml`, clone the repository,
and run:

```text
git clone https://github.com/blisspixel/viewr.git
cd viewr
cargo build --release --workspace --locked
```

The v0.8.7 tag is the published preview. See the [changelog](../CHANGELOG.md)
for any subsequent changes on main.

The binaries are written to `target/release`. Keep the main executable and worker
from the same build together. On Linux, the build also needs the normal Wayland/X11
development packages listed in `.github/workflows/ci.yml`.

On Linux, building alone does not install a launcher or register viewr in Open
With. To add both for the current user, run these optional commands from the
repository root after building:

```sh
install -Dm755 target/release/viewr "$HOME/.local/bin/viewr"
install -Dm755 target/release/viewr-decode "$HOME/.local/bin/viewr-decode"
install -Dm644 assets/linux/viewr.desktop \
  "${XDG_DATA_HOME:-$HOME/.local/share}/applications/io.github.blisspixel.viewr.desktop" &&
install -Dm644 assets/icon.svg \
  "${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps/io.github.blisspixel.viewr.svg" &&
rm -f -- \
  "${XDG_DATA_HOME:-$HOME/.local/share}/applications/com.github.blisspixel.viewr.desktop" \
  "${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps/com.github.blisspixel.viewr.svg"
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "${XDG_DATA_HOME:-$HOME/.local/share}/applications"
fi
```

Ensure `$HOME/.local/bin` is on the graphical session's `PATH`. These commands
replace any existing viewr binaries at that location; repeat both binary copies
together after rebuilding. They add an available application without changing
default image handlers. The desktop entry and icon match viewr's Wayland
application ID and X11 window class, `io.github.blisspixel.viewr`. Removing only
the previous viewr launcher and icon avoids duplicate entries after a source
upgrade. See Linux identity migration below for existing associations and rules.

Maintainers can exercise the canonical release-archive contract for one supported
target without publishing anything. Build with an explicit target, then package
and independently verify the resulting archive:

```text
cargo build --release --workspace --locked --target <target>
python -B scripts/release_artifact.py build --target <target> --binary-dir target/<target>/release
python -B scripts/release_artifact.py verify target/release-artifacts/viewr-<version>-<target>.zip
```

`<target>` must be one of the four release targets listed under Manual release
installation. The builder also verifies the archive before returning, while the
last command demonstrates the standalone verification path used after download.

CI installs published v0.7.4 with that release's own installer, then installs
the workspace candidate over it on Linux, Windows, and the portable Apple
Silicon command. The published step passes version 0.7.4. Linux and macOS use
`VIEWR_VERSION`, and Windows uses `-Version`. Without that pin the published
installer selects the latest stable release, which is no longer v0.7.4. The
candidate step sets `VIEWR_LOCAL_RELEASE` (or `-LocalRelease` on Windows) to
the absolute directory that contains the archive and its `.sha256` sidecar,
together with an explicit version. Checksum, manifest, version, and doctor
checks still run. An empty value keeps the public download. The macOS job
requires a successful worker IPC probe through the installed command symlink
and checks preserved preferences and the retained v0.7.4 tree.
It does not register a file type or build the application bundle. A
hosted Apple Silicon runner is not an original-M1 receipt.

Optional AVIF and HEIC support requires native libheif dependencies and a separate
worker build:

```text
cargo build --release -p viewr-decode --features avif,heic
```

Default public archives use the pure-Rust feature set. They do not claim optional
C-backed formats or RAW support.

## Platform integration

Current viewr association launches supply the selected file but do not supply one
portable value for the active Explorer, Finder, or Linux file-manager folder sort.
viewr keeps the selected image current and uses its saved default folder order;
File > Preferences or View > Folder Sort switches between Latest First and Name.
Windows packaged activation defines a separate neighboring-files query contract,
but the current public desktop installer does not use that activation path.

The folder order is stored as one validated word with no image path or activity
history: `%APPDATA%\viewr\folder-sort` on Windows,
`~/Library/Application Support/viewr/folder-sort` on macOS, and
`${XDG_CONFIG_HOME:-~/.config}/viewr/folder-sort` on Linux. Deleting it restores
Latest First on the next launch.

### Windows

The installer creates a Start menu shortcut but does not change file associations.
After launching viewr, File > Default Image Viewer opens an opt-in guide and a
button for Windows Default Apps. Choose viewr separately for `.png`, `.jpg`, and
`.jpeg`, plus only the other extensions you deliberately want it to own. If viewr
is not listed, use an image's Open with dialog, browse to `viewr.exe`, and choose
Always for that extension.

The capability-free AppContainer package remains a locally validated profile, not
a signed public installer. Maintainers can validate it with:

```powershell
cargo build --workspace --locked
.\scripts\build-windows-appcontainer.ps1 -BinaryDirectory target\debug
```

### Linux

Portable Linux archives link the C runtime only. The windowing stack loads its
keyboard and display libraries at run time, so `ldd bin/viewr` does not list
them and a missing package appears only when a window is opened. A desktop
session needs:

| Session | Libraries | Debian or Ubuntu | Fedora or RHEL | Arch |
| --- | --- | --- | --- | --- |
| X11 | `libxkbcommon.so.0`, `libxkbcommon-x11.so.0`, `libX11.so.6` | `libxkbcommon0 libxkbcommon-x11-0 libx11-6` | `libxkbcommon libxkbcommon-x11 libX11` | `libxkbcommon libxkbcommon-x11 libx11` |
| Wayland | `libxkbcommon.so.0`, `libwayland-client.so.0` | `libxkbcommon0 libwayland-client0` | `libxkbcommon libwayland-client` | `libxkbcommon wayland` |

Presenting images needs one of the two graphics runtimes viewr renders through,
also loaded at run time. Mesa's DRI drivers alone are not enough, because the
OpenGL backend reaches them through EGL:

| Runtime | Library | Debian or Ubuntu | Fedora or RHEL | Arch |
| --- | --- | --- | --- | --- |
| OpenGL, including Mesa software rendering | `libEGL.so.1` | `libegl1 libegl-mesa0` | `mesa-libEGL` | `mesa` |
| Vulkan | `libvulkan.so.1` plus an installed driver | `mesa-vulkan-drivers` | `mesa-vulkan-drivers` | `vulkan-swrast` |

The Vulkan loader is packaged separately from every driver, so a host can have
`libvulkan.so.1` and still enumerate nothing. `viewr doctor` reports that state
as a loader without a driver rather than as a working runtime.

Most desktop installations already have all of this. Minimal containers, remote
X hosts, and virtual machines often do not.

`viewr doctor` checks the windowing libraries for the current session and both
graphics runtimes, and names the package to install when one is missing.
Launching without them prints the same guidance and exits non-zero rather than
aborting inside the dynamic loader or failing without a reason.

`WAYLAND_DISPLAY` left over from an earlier session names a compositor that is
not running. viewr uses the X server named by `DISPLAY` in that case rather than
failing, and says so in the doctor report.

The published v0.7.4 installer registers `com.github.blisspixel.viewr.desktop`.
The v0.8.7 archive uses `io.github.blisspixel.viewr.desktop`. Neither
installation changes a default. File > Default
Image Viewer offers commands matching its build. For current source builds,
opt in explicitly:

```sh
xdg-mime default io.github.blisspixel.viewr.desktop image/png
xdg-mime default io.github.blisspixel.viewr.desktop image/jpeg
```

Run similar commands only for MIME types you deliberately choose. Linux startup
requires standard seccomp support and local Unix D-Bus for accessibility. It exits
rather than running with a weakened network boundary.

For the published v0.7.4 archive, use `com.github.blisspixel.viewr.desktop` in
those commands instead.

#### Linux identity migration

The Linux desktop ID is now `io.github.blisspixel.viewr`, following the
[code-hosted application naming rule](https://docs.flathub.org/docs/for-app-authors/requirements#application-id).
This is local identity maintenance, not a Flathub submission. macOS and Windows
package identifiers remain unchanged.

When installing an archive, the current installer uses the identity declared in
that verified archive's desktop entry and removes the other viewr launcher and
icon after installing the replacements. This also avoids duplicate entries on
an explicit rollback to an older archive. Source installations should use the
copy-and-cleanup commands above. Only the two named viewr files are removed.

Existing MIME defaults are left untouched. If an association points to the
removed desktop filename, choose viewr again in desktop settings or repeat the
`xdg-mime default` command for each format you want to associate. Update any
window rules keyed on the previous ID, and unpin and repin stale launchers.
Wayland app_id, X11 WM_CLASS, StartupWMClass, desktop filename, and icon name
match the new ID in current builds; the X11 instance name stays `viewr`.

### macOS

**Portable v0.8.4 workaround.** On macOS the installed command can miss its
decode helper. If `viewr doctor` warns that `viewr-decode` is missing, launch
the viewer directly from the verified release directory. For the default
installation, run `~/.local/share/viewr/releases/v0.8.4/viewr doctor` and
check for a successful worker IPC probe. Use the same full path to open
DNG and ARW previews. Keep both executables together.

The intended hardware baseline is Apple Silicon ARM64, including the original M1.
Intel qualification is not required for new baseline work. This is intent.
It is not a record of a machine that has run viewr.

`packaging/macos/Info.plist` sets `LSMinimumSystemVersion` to 12.0. That key
applies to the sandbox bundle. The pinned Rust toolchain, 1.100.1, links
`aarch64-apple-darwin` at deployment target 11.0.
It also links `x86_64-apple-darwin` at deployment target 10.12.
The repository does not set `MACOSX_DEPLOYMENT_TARGET`.
winit 0.30.13 documents macOS 10.11.
wgpu-hal 30.0.2 documents a Metal minimum of macOS 10.13.
For the bundle, the strictest declared floor is macOS 12.0.
For the portable Apple Silicon archive, the declared floor is the 11.0 link target.
These figures are declarations, not a runtime qualification.
A build host's operating system is not the application floor.

Original M1 hardware and those declared floors have no install, startup, or
image-opening receipt. A newer Apple Silicon computer, the hosted arm64 lane,
and a cross-compiled Intel archive are not those receipts. The product-quality
macOS row stays open until those runs exist.

Published archives stay `viewr-<version>-aarch64-apple-darwin.zip` and
`viewr-<version>-x86_64-apple-darwin.zip`. Existing Intel releases remain
valid history.

The portable command launches the GUI but is not a notarized application bundle.
Developers can build the local ad-hoc-signed sandbox bundle with:

```sh
cargo build --release --workspace --locked
bash scripts/build-macos-sandboxed-app.sh target/release
```

This local bundle is for validation only. Do not present it as a notarized public
distribution.

For an application bundle, File > Default Image Viewer explains the native
Finder flow. Select a PNG, choose File > Get Info, select viewr under Open with,
and choose Change All. Repeat with a JPEG and any other type you deliberately
want viewr to own. The portable command is not an application bundle and cannot
be selected as a Finder default.

## Uninstall

Close viewr and change any file-type defaults first. Uninstalling viewr never
changes file associations or deletes photos.

The v0.8.7 installer removes an installer-owned directory, the command or PATH
entry that points at it, and the Linux launcher and icon or the Windows Start
menu shortcut that opens it. A directory with any other file stays in place.
Review the fixed-version script, then run:

```sh
curl -fsSLO https://github.com/blisspixel/viewr/releases/download/v0.8.7/install.sh
sh install.sh uninstall
```

```powershell
irm https://github.com/blisspixel/viewr/releases/download/v0.8.7/install.ps1 `
  -OutFile $env:TEMP\viewr-install.ps1
& $env:TEMP\viewr-install.ps1 -Uninstall
```

The already published v0.7.5 installer has no uninstall command. Remove that
release by hand:

On Windows, remove the installer-owned
`%LOCALAPPDATA%\Programs\viewr` directory, remove that exact directory from the user
PATH, and remove the `viewr` Start menu shortcut. Do not delete a directory that
lacks `.viewr-install.json` unless it is a reviewed legacy installation containing
only the two viewr executables.

On macOS or Linux, first confirm that `~/.local/bin/viewr` points inside the
installer-owned viewr releases directory, then remove that symlink and the
`${XDG_DATA_HOME:-$HOME/.local/share}/viewr` directory. Linux users may also remove
the `io.github.blisspixel.viewr.desktop` and `io.github.blisspixel.viewr.svg`
files from their user data directories, plus the corresponding
`com.github.blisspixel.viewr` files if an older installation remains.

The source installer performs those steps and stops when a release contains any
other file:

```sh
sh install.sh uninstall
```

```powershell
.\install.ps1 -Uninstall
```

## Verify an installation

```text
viewr --version
viewr doctor
```

`doctor` verifies binary placement, the worker protocol, platform identity,
privacy boundaries, an in-memory decode self-test, and the windowing
prerequisites of the current desktop session. It performs no network request and
creates no diagnostic log. On a terminal, only the status tag is colored and
rows wrap to the terminal width. Piped output, `NO_COLOR`, and `TERM=dumb` stay
plain. A failing report counts the critical checks and warnings, and its install
sentence matches the number of missing window prerequisites.

What `doctor` cannot prove is a working GPU surface, because it never opens a
window. It says so in its report. If viewr then fails to present, the launch
prints the reason on stderr and exits non-zero; developer logging is not
required to see it.

`bin/viewr-decode` is the isolated decode worker. viewr starts it and speaks a
binary protocol over its standard input and output. Running it by hand prints a
short explanation and exits.

Developers and maintainers should use the complete matrix in [VERIFY.md](VERIFY.md).
Release publication is documented separately in [PUBLISHING.md](PUBLISHING.md).
