# viewr

**Fast, private desktop photo viewing on Windows, macOS, and Linux.**

[![CI](https://github.com/blisspixel/viewr/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/blisspixel/viewr/actions/workflows/ci.yml)

Open a photo or a folder and move straight through it. Cull as you go with
standard 0-to-5 XMP JPEG ratings, rating filters, full-image collage, and Trash
with Undo. Make light edits in memory (rotate, flip, crop with straighten,
resize, Spot Heal) and save a metadata-stripped copy without touching the original.

viewr is native Rust with no catalog, no cloud library, no account, no
telemetry, and no background update check. Its dependency graph has no HTTP or
TLS client; only an explicit user-run `viewr update` invokes the system HTTPS
tool to check the official release page.

![viewr displaying an alpine lake in Dark appearance with File, Edit, View, Tools, and Help menus](docs/screenshots/viewr-dark-example.png)

*Programmatic application-only capture of a repository-safe synthetic scene. For
docked panels with live histogram, Two-Up Compare, Full-Image Collage, Crop with
composition guides and straighten, and Print Preview with soft-proofing, see
[Design](docs/DESIGN.md).*

## Highlights

- **Instant navigation.** Decoding starts while the window initializes,
  neighboring photos prefetch inside fixed memory limits, and startup,
  navigation, idle-redraw, and memory budgets run in CI. See
  [Performance](docs/PERFORMANCE.md).
- **Private by design.** Photos, paths, metadata, ratings, and diagnostics stay
  local. Normal runs write no log files. Optional C-backed decoders run in a
  bounded, network-denied helper. See [Privacy](docs/PRIVACY.md) and
  [Security Policy](SECURITY.md).
- **Focused workflow, zero bloat.** Browse folders Latest First or by natural
  name, compare two photos side by side at linked zoom, view up to 12 complete
  photos in a transient collage, rate JPEGs in standard XMP, apply light edits,
  inspect transparency and Source Privacy, and hand off deeper edits through
  native Open With.
- **Native, accessible, multilingual.** One Rust codebase across Windows, macOS,
  and Linux with native dialogs, keyboard-first controls, AccessKit semantics,
  four chrome appearances (System, Light, Dark, Console), and bundled English,
  Spanish, French, and German catalogs.

## Install

v0.8.13 is the preview described here. Its portable archives are checksummed and
attested, but they are not Authenticode-signed on Windows or notarized on macOS.
Normal operating-system trust warnings may appear; do not disable platform
security controls to launch viewr. The representative-hardware and
assistive-technology matrices remain open and are recorded in the
[v0.8.13 release notes](docs/releases/v0.8.13.md).

### Windows 10 or 11 (x64)

```powershell
irm https://github.com/blisspixel/viewr/releases/download/v0.8.13/install.ps1 | iex
```

Installs per-user under `%LOCALAPPDATA%\Programs\viewr`, adds it to your user
`PATH`, and creates a Start menu shortcut without elevation or background
services.

### macOS or Linux

```sh
curl -fsSL https://github.com/blisspixel/viewr/releases/download/v0.8.13/install.sh | sh
```

Installs under `~/.local` on Apple Silicon macOS, Intel macOS, and x86-64 and
ARM64 glibc Linux (built on Ubuntu 24.04; measured GLIBC floor is 2.39, using
desktop ID `io.github.blisspixel.viewr`).

Each command uses an immutable v0.8.13 installer. It verifies the archive's
SHA-256 sidecar and internal per-file manifest before installing the newest
stable release (pin with
`VIEWR_VERSION=0.8.13` or `-Version 0.8.13`). For review-first install, manual
verification, `viewr update`, file associations, uninstall, Linux identity
migration, or building from source, see [Installing viewr](docs/INSTALL.md).

## Capabilities

- **Formats:** JPEG (including DCF 2.0 Adobe RGB EXIF conversion), PNG, GIF,
  WebP, TIFF, SVG, JPEG XL, OpenEXR, and common bitmaps, with bounded animation
  and multi-page/icon navigation. DNG, ARW, CR2, CR3, NEF, RAF, ORF, and RW2
  files read only bounded header and preview ranges inside the sandboxed worker
  to show their largest decodable embedded baseline JPEG as a labelled preview;
  full camera RAW sensor decoding stays tracked in
  [#185](https://github.com/blisspixel/viewr/issues/185). See
  [Formats](docs/FORMATS.md).
- **Culling and ratings:** Standard 0-to-5 XMP ratings written directly to
  supported JPEG files with fail-closed identity checks, minimum-star and
  Unrated session filters, session-only RAW+JPEG pair collapsing, optional
  Advance after rating, and system Trash with receipt-bound Undo. See
  [Ratings](docs/RATINGS.md).
- **Light editing, printing, and privacy:** Non-destructive in-memory rotate,
  flip, crop with composition guides and horizon straighten, resize, and Spot
  Heal; actual-size Print preview with exact-point PDF export and session-only
  ICC soft-proofing with gamut warning. Windows can also send a job to a
  printer. On macOS and Linux, export the PDF and print it from a PDF viewer.
  Save As strips supported metadata by default. It can remove JPEG
  APP1/XMP/IPTC/COM/thumbnail segments without recompression when no pixel
  edit, ICC profile, DCF Adobe RGB tag, or non-identity orientation prevents
  it. Paste clipboard images with `Ctrl/Cmd+V`. Source Privacy shows which
  kinds of metadata are present without displaying their values.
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
| Hold for 100% loupe | Hold `Z` over the photo to zoom to 100% under the cursor (200% if already at 100%); release restores view |
| Exposure clipping & focus peaking | `E` toggles highlight/shadow clipping zebras; `P` toggles GPU focus peaking |
| Two-up compare | `Shift+C`, then `Tab` to switch panes and `Enter` to open the focused photo |
| Rate or clear rating | `1` through `5` on the focused JPEG, or `0` to clear |
| Fullscreen | `F` or `F11` |
| Save As | `Ctrl/Cmd+Shift+S`, or File > Save Path |
| Keyboard shortcuts | `?` or `F1`, or Help > Keyboard Shortcuts |

The complete table (including ratings, Trash, collage, and Two-Up Compare) is in
[Controls](docs/CONTROLS.md). Interaction behavior is specified in
[Design](docs/DESIGN.md).

## Verify privacy yourself

Normal browsing opens no Internet sockets. Installer scripts and an explicit
`viewr update` contact GitHub only when you run them. Steps to inspect live
sockets and network activity on Linux, macOS, and Windows are in
[Privacy](docs/PRIVACY.md#check-a-running-viewer).

## Documentation

| Topic | Guide |
| --- | --- |
| Installation, updates, source builds | [Installing viewr](docs/INSTALL.md) |
| Keyboard, mouse, and menu controls | [Controls](docs/CONTROLS.md) |
| Formats, limits, embedded previews | [Formats](docs/FORMATS.md) |
| XMP ratings, filters, Trash, Undo | [Ratings](docs/RATINGS.md) & [Design](docs/DESIGN.md) |
| Privacy boundary & verification | [Privacy](docs/PRIVACY.md) |
| Accessibility & localization | [Accessibility](docs/ACCESSIBILITY.md) & [Localization](docs/LOCALIZATION.md) |
| Architecture, stack, and standards | [Architecture](docs/ARCHITECTURE.md), [Stack](docs/STACK.md), [Engineering Standards](docs/STANDARDS.md) |
| Local checks & CI proof | [Verification](docs/VERIFY.md) & [Documentation Index](docs/README.md) |

## Project status

v0.8.13 is the current preview. It fixes a Linux D-Bus issue that could
interrupt accessibility and desktop portal communication. The canvas,
filmstrip and Print Preview use the same display profile. Returning to viewr
checks for profile changes even if the window stayed on one monitor.
Display conversion leaves the source image and exported PDF unchanged.

See the [v0.8.12 notes](docs/releases/v0.8.12.md) for Compare, histogram
and print fixes and [opt-in Trash timings](docs/PERFORMANCE.md#local-curation-timing-evidence).

Open acceptance gaps (representative hardware, screen readers, original-M1
receipt, and native catalog review) live in [Roadmap](docs/ROADMAP.md),
[Product quality](docs/PRODUCT-QUALITY.md), and
[Publishing](docs/PUBLISHING.md). See [Contributing](CONTRIBUTING.md) and
[CHANGELOG.md](CHANGELOG.md) for source builds and history.

**Before deleting from a mounted volume:** v0.8.13 on Linux can fall back
to home Trash if the volume has no usable Trash. A file could leave an
unlocked encrypted volume. Avoid Delete in that build where storage
boundaries matter. The source build adds [volume checks](docs/DESIGN.md#volume-local-trash)
and refuses unsupported moves. [Native qualification](https://github.com/blisspixel/viewr/issues/477)
is still open.

### What is next and why

- **Next milestone (`v0.9.0`, publisher-authenticated RC):** Windows
  Authenticode signing, macOS Developer ID signing and notarization, and a
  verified Linux package, paired with closing the open acceptance rows
  (representative Windows, macOS, and Linux hardware, Narrator/VoiceOver/Orca
  screen readers in [#364](https://github.com/blisspixel/viewr/issues/364),
  physical print and PDF receipts in
  [#397](https://github.com/blisspixel/viewr/issues/397), the original-M1
  runtime floor in [#202](https://github.com/blisspixel/viewr/issues/202), and
  native catalog review). CI exercises the viewer and fuzzes image decoding,
  worker protocol frames, JPEG metadata stripping and XMP ratings. Only
  native tests can tell us what a screen reader announces, how a print
  measures or whether the app launches on the oldest supported hardware.
- **Isolated parallel and post-1.0 tracks:** kept separate from the `v0.9.0`
  freeze unless explicitly scoped: true 10-bit and Display P3 wide-gamut
  presentation ([#406](https://github.com/blisspixel/viewr/issues/406)),
  [native culling and queue measurements](docs/PERFORMANCE.md#linux-candidate-rehearsal-for-v0813)
  ([#447](https://github.com/blisspixel/viewr/issues/447)), algorithm-agile
  long-horizon update trust
  ([#446](https://github.com/blisspixel/viewr/issues/446)), scaled JPEG
  quality and latency measurements ([#416](https://github.com/blisspixel/viewr/issues/416)),
  system-decoder HEIC evaluation
  ([#419](https://github.com/blisspixel/viewr/issues/419)), upstream GPU/UI
  crate alignment ([#235](https://github.com/blisspixel/viewr/issues/235)), and
  post-1.0 camera RAW sensor decoding pending a decoder license decision
  ([#185](https://github.com/blisspixel/viewr/issues/185)).

## License

Licensed under the [Apache License 2.0](LICENSE). See [NOTICE](NOTICE) and
[THIRD_PARTY_LICENSES.txt](THIRD_PARTY_LICENSES.txt).
