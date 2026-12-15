# viewr

**Fast, private desktop photo viewing on Windows, macOS, and Linux.**

[![CI](https://github.com/blisspixel/viewr/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/blisspixel/viewr/actions/workflows/ci.yml)

Open a photo or a folder and move straight through it. Cull as you go with
standard 0-to-5 XMP JPEG ratings, rating filters, full-image collage, and Trash
with Undo. Make light edits in memory (rotate, flip, crop, Spot Heal) and save
a metadata-stripped copy without touching the original.

viewr is native Rust with no catalog, no cloud library, no account, no
telemetry, and no background update check. Its dependency graph has no HTTP or
TLS client; only an explicit user-run `viewr update` invokes the system HTTPS
tool to check the official release page.

![viewr displaying an alpine lake in Dark appearance with File, Edit, View, Tools, and Help menus](docs/screenshots/viewr-dark-example.png)

*Programmatic application-only capture of a repository-safe synthetic scene. For
docked panels, appearance presets, collage, and Two-Up Compare, see
[Design](docs/DESIGN.md).*

## Why viewr

- **Fast and responsive.** Decoding starts while the window initializes,
  neighboring photos prefetch inside fixed memory limits, and startup,
  navigation, idle-redraw, and memory budgets run in CI. See
  [Performance](docs/PERFORMANCE.md).
- **Private by construction.** Photos, paths, metadata, ratings, and
  diagnostics stay local. Normal runs write no log files. Optional C-backed
  decoders run in a bounded, network-denied helper. See
  [Privacy](docs/PRIVACY.md) and [Security Policy](SECURITY.md).
- **Focused tools, zero bloat.** Browse folders Latest First or by natural
  name, view up to 12 complete photos in a transient collage, rate JPEGs in
  standard XMP, apply light edits, inspect transparency and Source Privacy, and
  hand off deeper edits through native Open With.
- **Cross-platform and accessible.** One Rust codebase across Windows, macOS,
  and Linux with native dialogs, keyboard-first controls, AccessKit semantics,
  four chrome appearances (System, Light, Dark, Console), and offline English,
  Spanish, French, and German catalogs.

## Install

v0.8.3 is the preview described here. Its portable archives are checksummed and
attested, but they are not Authenticode-signed on Windows or notarized on macOS.
Normal operating-system trust warnings may appear; do not disable platform
security controls to launch viewr. The representative-hardware and
assistive-technology matrices remain open and are recorded in the
[v0.8.3 release notes](docs/releases/v0.8.3.md).

### Windows 10 or 11, x64

```powershell
irm https://github.com/blisspixel/viewr/releases/download/v0.8.3/install.ps1 | iex
```

Installs for the current user under `%LOCALAPPDATA%\Programs\viewr`, adds it to
the user PATH, and creates a Start menu shortcut without elevation or a
background updater.

### macOS or Linux

```sh
curl -fsSL https://github.com/blisspixel/viewr/releases/download/v0.8.3/install.sh | sh
```

Installs under `~/.local` on Apple Silicon macOS, Intel macOS, and x86-64 glibc
Linux (built on Ubuntu 24.04; measured GLIBC floor is 2.39, using desktop ID
`io.github.blisspixel.viewr`).

Both commands fetch the immutable v0.8.3 installer script, which verifies the
SHA-256 sidecar and internal per-file manifest before installing the newest
stable release (pin with `VIEWR_VERSION=0.8.3` or `-Version 0.8.3`). For
review-first install, manual verification, `viewr update`, file associations,
uninstall, Linux identity migration, or source builds, see
[Installing viewr](docs/INSTALL.md).

## Capabilities

- **Formats:** JPEG, PNG, GIF, WebP, TIFF, SVG, JPEG XL, OpenEXR, and common
  bitmaps, with bounded animation and multi-page/icon navigation. DNG and Sony
  ARW files show their largest decodable embedded baseline JPEG as a labelled
  preview; full camera RAW sensor decoding stays tracked in
  [#185](https://github.com/blisspixel/viewr/issues/185). See
  [Formats](docs/FORMATS.md).
- **Culling and ratings:** Standard 0-to-5 XMP ratings written directly to
  supported JPEG files with fail-closed identity checks, minimum-star and
  Unrated session filters, optional Advance after rating, and system Trash with
  receipt-bound Undo. See [Ratings](docs/RATINGS.md).
- **Light editing and privacy:** Non-destructive in-memory rotate, flip, crop,
  and Spot Heal; Save As strips supported metadata by default and shows a
  presence-only Source Privacy summary.
- **Localization and accessibility:** Follows OS language by default (English,
  Spanish, French, German in File > Preferences), supports OS text scaling, and
  exposes keyboard-first controls with AccessKit names. See
  [Localization](docs/LOCALIZATION.md) and
  [Accessibility](docs/ACCESSIBILITY.md).

## Essential controls

| Action | Control |
| --- | --- |
| Open file | `O`, `Ctrl/Cmd+O`, or drop a file |
| Open folder | `Ctrl/Cmd+Shift+O`, or drop a folder |
| Open typed path | Empty-card path field, or File > Open Path; Enter opens |
| Paste path | `Ctrl/Cmd+V` |
| Copy image | Right-click, Edit > Copy, or `Ctrl/Cmd+C` |
| Previous or next image | Left/Right, Home/End, Page Up/Page Down |
| Folder order | File > Preferences or View > Folder Sort (Latest First by default) |
| Interface language | File > Preferences (System by default) |
| Previous or next page or frame | `[` / `]` |
| Pan | Drag the image; hold Space for temporary pan in Crop or Spot Heal |
| Fit or actual size | Space tap fits; double-click toggles Fit/100%; `Ctrl/Cmd+0` / `Ctrl/Cmd+1` |
| Fullscreen | `F` or `F11`; Escape leaves after crop, Spot Heal, compare, and collage |
| Full-image collage | Up or `Shift+G` (4, 9, 12 photos); Down steps back or opens; Enter opens; Escape leaves |
| Two-up compare | `Shift+C` or View > Two-Up Compare (linked zoom and pan; `Tab` switches side; `1`-`5`/`0` rates; Escape returns) |
| Zoom | `+`, `-`, wheel or trackpad (anchored under the pointer) |
| Browse with the mouse | Back/Forward side buttons |
| Tools, folder previews, image information | `T`, `G`, `I` |
| Rate or clear rating | `1` through `5`, `0` |
| Show unrated photos | View > Rating Filter > Unrated |
| Crop or Spot Heal | `C`, `J` (`Ctrl/Cmd+Z` / `Ctrl/Cmd+Shift+Z` undo/redo Spot Heal; `/` refreshes source) |
| Rotate and flip | `R`, `L`, `H`, `V` |
| Reload after an external edit | `F5` |
| Save As | `Ctrl/Cmd+Shift+S`, or File > Save Path |
| Exit | File > Exit or Quit viewr; `Ctrl/Cmd+Q` |
| Move current image to Trash | Delete (`Shift+Delete` permanently deletes after confirmation) |
| Undo the latest recoverable Trash action | `U` |
| Keyboard shortcuts | `?` or `F1`, or Help > Keyboard Shortcuts |

Every action is also reachable from the top menus, with no bare-letter delete
shortcut or hidden catalog. See [Design](docs/DESIGN.md) for full behavior.

## Verify privacy yourself

Normal browsing opens no Internet sockets. You can verify the `viewr` process
directly (separate installer scripts and explicit `viewr update` contact GitHub
only when you run them):

- **Linux (verified 2026-11-16):** `strace -f -e trace=network viewr <folder>`
  showed only local Unix-domain sockets; Internet sockets returned `EPERM`.
- **macOS:** Monitor `viewr` in `nettop` or a firewall while browsing a folder.
- **Windows:** Filter Resource Monitor's Network tab to `viewr.exe` while
  browsing a folder.

## Project status and development

v0.8.3 is the current security, reliability, accessibility, localization, and
quality patch on the v0.8 line in [Roadmap](docs/ROADMAP.md#order-of-operations-to-10):
v0.8 release readiness, v0.9 publisher authentication (Authenticode and Apple
notarization), then v1.0. Open acceptance gaps (representative hardware, screen
readers, original-M1 receipt, and native catalog review) are tracked in
[Roadmap](docs/ROADMAP.md), [Product quality](docs/PRODUCT-QUALITY.md), and
[Publishing](docs/PUBLISHING.md).

Local verification gate (pinned toolchain in `rust-toolchain.toml`):

```text
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --all-targets --locked
cargo test --workspace --doc --locked
```

Read [Contributing](CONTRIBUTING.md), [Verification](docs/VERIFY.md),
[Architecture](docs/ARCHITECTURE.md), the
[documentation index](docs/README.md), and [CHANGELOG.md](CHANGELOG.md).

## License

Licensed under the [Apache License 2.0](LICENSE). See [NOTICE](NOTICE) and
[THIRD_PARTY_LICENSES.txt](THIRD_PARTY_LICENSES.txt).
