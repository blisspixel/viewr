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

v0.8.5 is the preview described here. Its portable archives are checksummed and
attested, but they are not Authenticode-signed on Windows or notarized on macOS.
Normal operating-system trust warnings may appear; do not disable platform
security controls to launch viewr. The representative-hardware and
assistive-technology matrices remain open and are recorded in the
[v0.8.5 release notes](docs/releases/v0.8.5.md).

### Windows 10 or 11, x64

```powershell
irm https://github.com/blisspixel/viewr/releases/download/v0.8.5/install.ps1 | iex
```

Installs for the current user under `%LOCALAPPDATA%\Programs\viewr`, adds it to
the user PATH, and creates a Start menu shortcut without elevation or a
background updater.

### macOS or Linux

```sh
curl -fsSL https://github.com/blisspixel/viewr/releases/download/v0.8.5/install.sh | sh
```

Installs under `~/.local` on Apple Silicon macOS, Intel macOS, and x86-64 glibc
Linux (built on Ubuntu 24.04; measured GLIBC floor is 2.39, using desktop ID
`io.github.blisspixel.viewr`).

Both commands fetch the immutable v0.8.5 installer script, which verifies the
SHA-256 sidecar and internal per-file manifest before installing the newest
stable release (pin with `VIEWR_VERSION=0.8.5` or `-Version 0.8.5`). For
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
| Previous or next image | Left/Right, Page Up/Page Down |
| First or last image | Home/End |
| Previous or next page or frame | `[` / `]` |
| Fit or actual size | Space tap fits; double-click toggles Fit/100%; `Ctrl/Cmd+0` / `Ctrl/Cmd+1` |
| Two-up compare | `Shift+C`, then `Tab` to switch panes and `Enter` to open the focused photo |
| Rate or clear rating | `1` through `5` on the focused JPEG, or `0` to clear |
| Fullscreen | `F` or `F11` |
| Save As | `Ctrl/Cmd+Shift+S`, or File > Save Path |
| Keyboard shortcuts | `?` or `F1`, or Help > Keyboard Shortcuts |

The full table, including ratings, Trash, collage, and Two-Up Compare, is in
[Controls](docs/CONTROLS.md). Behavior is in [Design](docs/DESIGN.md).

## Verify privacy yourself

Normal browsing opens no Internet sockets. Installer scripts and an explicit
`viewr update` contact GitHub only when you run them. Steps for checking a
running viewer on Linux, macOS, and Windows are in
[Privacy](docs/PRIVACY.md#check-a-running-viewer).

## Project status and development

v0.8.5 is the tag-ready preview. Its installer links become available when
publication finishes. This patch restores macOS RAW previews, tightens
decoder limits and fixes Two-Up Compare focus and zoom.
Publisher authentication is the next milestone. Open acceptance
gaps (representative hardware, screen readers, original-M1 receipt, and native
catalog review) stay in [Roadmap](docs/ROADMAP.md),
[Product quality](docs/PRODUCT-QUALITY.md), and
[Publishing](docs/PUBLISHING.md).

The local verification gate is in [Verification](docs/VERIFY.md). Also read
[Contributing](CONTRIBUTING.md), [Architecture](docs/ARCHITECTURE.md), the
[documentation index](docs/README.md), and [CHANGELOG.md](CHANGELOG.md).

## License

Licensed under the [Apache License 2.0](LICENSE). See [NOTICE](NOTICE) and
[THIRD_PARTY_LICENSES.txt](THIRD_PARTY_LICENSES.txt).
