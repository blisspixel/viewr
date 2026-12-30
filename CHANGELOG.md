# Changelog

All notable changes to this project are documented here. The format is human-written
and organized by user-visible concern.

## Unreleased

## 0.8.15 - 2026-12-30

- Skip RAW + JPEG indexing when pairing is off. Opening, sorting and
  updating large folders do less work. Turning pairing on builds the
  index from the current files.
- Reduce work when drawing the filmstrip in large folders and resizing
  previews. Navigation checks now count only drawn photos and track the
  same marker through reduced and full JPEG frames.
- Update the Linux accessibility and portal D-Bus dependency to zbus 6.11.0
  for [RUSTSEC-2026-0740](https://rustsec.org/advisories/RUSTSEC-2026-0740).
  The published v0.8.14 binaries predate this fix.
- Refresh cached ratings when a folder scan finds an edited or replaced
  photo, including edits made alongside a rename.
- Keep Zoom Out from enlarging a photo after switching Compare panes or
  resizing the window. Report magnification above 6400% for small images.
- Avoid a full JPEG decode when a reduced preview already supplies every
  pixel the display budget permits. Explain JPEG and JPEG XL memory failures
  without suggesting that the file is damaged.
- Align adjacent Windows print tiles even when their shared edge falls
  exactly halfway between device pixels.
- Keep Compare accessibility focus on the same photo when folder order
  changes. Give a replacement photo its own accessible node even when its
  displayed name and position match the previous one.
- Keep exact print dimensions when switching units and respect decimal
  commas when returning to custom paper. Crop and gamut controls follow
  the visible photo when switching between sheet and single-photo views.
- Reject PDF placements outside the printable area or too small to render
  at PDF coordinate precision.
- Stop superseded image reads without retrying indefinitely during rapid
  navigation. Reuse buffered JPEG header data when skipping metadata segments.

## 0.8.14 - 2026-12-28

- Wait for a full image frame before accepting Trash or permanent delete
  in single-image view. This protects cached photos before their first
  redraw and JPEG previews that fail to upgrade.
- Composite transparent pixels over white paper in linear light before
  Print Preview and gamut checks, matching the print and PDF tile renderer.
- With `VIEWR_LOG=info`, measure the first successor frame and the full
  decode separately after Delete in single-image view.

- If a queued move to Trash cannot start, announce the number of photos
  left in place, including the one that failed to start.
- Align adjoining Windows print tiles and trim marks on the same device
  pixels. Exact-size printing requires the driver to confirm 100% scaling.

- Check the volume before moving a photo to Trash. Linux uses an
  exclusive rename for Trash and Undo, without copying to home Trash.
  Windows checks Recycle Bin availability and macOS checks the system
  Trash location. If a provider cannot confirm a move, viewr refreshes
  the folder and asks you to review it and the system Trash.
- Update thiserror, zune-core and zune-jpeg patch releases.

## 0.8.13 - 2026-12-27

- Keep Print Preview, the filmstrip and the canvas on the same display
  profile, including after soft-proofing. Changing monitors or returning
  to viewr refreshes the display policy. Unchanged profiles reuse uploaded
  images. Ambiguous Windows targets and multiple logical X11 monitors fall
  back to sRGB. Source files and exported PDFs keep their color handling.
- Update Linux accessibility and desktop portal communication to zbus 6.9.0
  for [RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724).
  An unfamiliar message header could interrupt local D-Bus communication.
  The Open With chooser and display settings query accept only Unix sockets.

## 0.8.12 - 2026-12-26

- Keep Two-Up Compare responsive in large folders by borrowing the filtered
  list and reading ratings by pane index. Long filenames move below the rating
  when space is tight. JPEG panes report loading and rating errors in the
  selected language, including through AccessKit.
- Skip a redundant read and allocation when JPEG prefetch can tell from the
  header that it needs a full decode.
- Fix misleading highlight and shadow percentages on repeating patterns.
  Limit histogram sampling to 262,144 pixels and reuse the empty result for
  fully transparent images.
- Reject exact-size photos and trim marks that would exceed the printable
  area, including after small changes in printer margins.
- Add opt-in local Trash queue timings and synthetic culling and rating checks
  for release testing (#461, #462).

## 0.8.11 - 2026-12-26

- Harden XMP rating parsing, installers, updater checks, and canonical ZIP verification (#455): handle XML `GeneralRef` entities explicitly in `ratings.rs` with XML 1.0 legal-character validation, merged outside-description handling, and `MAX_HEADER_SEGMENTS` enforcement in `rewrite_header`; switch `install.ps1` updates to per-file moves into a sibling backup directory with clean empty-backup removal on rollback and per-file rollback error warnings; wrap `install.sh` in `main() { ... }` with newline checks before regex validation; update `scripts/install-windows-smoke.ps1` to exercise multi-file activation rollback; buffer `update_offer.rs` Unix downloads with size and trap checks before running `sh`; fail closed on missing or mismatched `default_root` for marker-bearing installs in `cli.rs`; and enforce canonical local headers, flags, ZIP64 extra records, and data descriptors in `scripts/release_artifact.py`.
- Harden crop, edit, heal, print, and handle-relative commits (#456): keep `CropRatio::Original` out of integer GCD reduction so coprime dimensions do not snap back to full frame; add `crop_pixel_rect_for_straighten` with inward rounding, O(log N) binary search, aspect-preserving `Original` shrinking, and flip-parity-aware UI pixel bounds via `crop_straighten_effective_degrees`; strip DCF 2.0 Adobe RGB `ColorSpace` (`0xA001`) across all four IFD groups and `InteropIndex` (`0x0001` in `INTEROP` only, preserving `GPSLatitudeRef`) while writing sRGB `ColorSpace = 1`; make Spot Heal boundary tone and patch match scoring alpha-aware; clamp small custom paper printable margins symmetrically; suppress Retain EXIF and synthetic `source_path` for clipboard Save As and Print preview; preserve saved Windows DEVMODE/DEVNAMES across plan edits while clearing `DM_FORMNAME` and validating `DEVNAMES` offsets with minimal patched fallback on invalid headers; add handle-relative `DirectorySource::rename_entry_at` and `install_noclobber_at` (atomic `renameat2`/`renameatx_np` with `linkat` fallback and fd-relative error cleanup) on Unix commits; and widen `build_golden_triangles` math to `f64`.
- Harden GPU viewport math, RGBA16F premultiplication, loupe unwind, and Compare upgrades (#457): guard `reachable_pan_offset` when `lo >= hi` with `f32::midpoint(lo, hi)` and validate `cursor_to_ndc` in `f64` with finite `f32` output checks; replace transparent-black out-of-bounds straighten output in `shader.wgsl` with `discard;`; add pure-Rust IEEE-754 binary16 round-to-nearest-even encoding (`f32_to_f16_bits` and `premultiply_linear_rgba16f`) preserving sRGB `1..=6` shadows and faint alpha within the existing `max_base_pixels * 4` byte budget with deterministic `Rgba8Unorm` fallback and dedicated mipmap blitters; unwind active 100% loupe on egui-consumed `Z` release; clamp finite `MouseWheel::LineDelta` steps; probe `_ICC_PROFILE_{screen}` before `_ICC_PROFILE` on secondary X11 screens; delegate off-pane Two-Up Compare wheel/pinch zoom to `compare_step_zoom`; and upgrade reduced-IDCT Compare panes safely via `Session::set_presented_background` without spin-looping or disturbing the focused selection state.

## 0.8.10 - 2026-12-26

- Harden ranged embedded RAW preview IPC, witness verification, directory change stamps, DCF 2.0 Adobe RGB parsing, opacity detection, and error propagation (#450): reject `round == MAX_RANGE_ROUNDS` before I/O or `VRC2` writes, enforce sorted non-overlapping byte ranges within and across rounds, stream hashes via incremental `WitnessHasher`, add `expected_total_len` and stricter bounds validation to `RangedContentWitness`, check length and modification time on rename adoption, re-verify `DirectorySource` after `read_dir`, skip CR2 `0xC640` and `BitsPerSample > 8` sensor IFDs (matching Olympus ORF tag 258 first), probe 64 KiB baseline JPEGs (including `TEM` `0x01`) before fetching multi-MB strips, route sparse RAF/TIFF/CR3 planners through `coalesce_unserved_ranges`, fall back cleanly when CR3 `CMT1 > 256 KiB`, harden `jpeg_strip` (`MAX_IFD_ENTRIES = 4096`, fail-closed `DcfAdobeRgbStatus`, exact `R03`/`R03\0`, consistent duplicate-tag loops), propagate `> 1 MiB` previewless RAW/worker errors via `decode_route_with_meta`, and replace extension-based opacity assumptions with `source_has_alpha`.
- Fix reduced-IDCT preview upgrades, Print preview ICC soft-proofing, and RAW+JPEG pair redirects (#451): add `Session::set_presented_preview` so foreground full-resolution loads keep running during reduced previews, evict or skip reduced-IDCT prefetch entries in two-up compare, multi-photo Print, and compare copy, guard Compare/Crop/Spot Heal/Resize/Print/Copy/Save As against reduced previews and `load_error` while allowing clipping and peaking overlays to be toggled off and zeroing `inspect_params[0..=1]` while reduced, add paired `RelativeColorimetric`/`Perceptual` ICC fallback (rejecting mismatched A2B/B2A pairs), sanitize ICC filenames with `privacy_safe_file_name`, track per-slot `out_of_gamut_percent`, unify slot insertion in `install_print_slot`, roll back soft-proof profile/intent mutations with visible errors instead of silently rendering raw sRGB, and add explicit `paired_redirect` tracking plus `resolve_visible_pair_index`/`resolve_active_pair_index` across `show_all`, scan/rename-onto-paired-twin reconciliation, failed Trash reversion, and post-removal selection.

## 0.8.9 - 2026-12-25

- Add session-only `View > Show RAW+JPEG pairs once` culling projection collapsing exact same-folder JPEG + camera RAW pairs to the JPEG, writing ratings strictly to the JPEG, reporting the hidden RAW twin in Image Information, and revealing the RAW twin on JPEG Trash with Undo re-pairing (#438, Closes #418).
- Add bounded ranged embedded RAW preview IPC (`VWR2`/`VRC2`) across all 8 listed camera RAW formats (`DNG`, `ARW`, `CR2`, `CR3`, `NEF`, `RAF`, `ORF`, `RW2`) with `RangedContentWitness` verification and transparent whole-file fallback so opening embedded RAW previews avoids copying full sensor payloads across the worker pipe (#442, Closes #417).
- Add DCF 2.0 Adobe RGB (`ColorSpace 0xFFFF` + `InteropIndex R03`) color normalization on full and scaled JPEG decode paths with lossless-strip Save As refusal (#442, Closes #414), compute RGBA opacity once off the UI thread and use version-first folder coherence polling on >256-entry folders (#442, Closes #415), and decode >32 MiB neighboring JPEGs at display-covering reduced IDCT scales during single-photo prefetch with seamless foreground full-resolution upgrade and pixel-exact tool guards (#442, Part of #416).
- Add session-only Print preview ICC soft-proofing (local bounded RGB/CMYK/Grayscale `.icc`/`.icm` profiles plus built-in Grayscale Gamma 2.2, Relative Colorimetric / Perceptual intent, and out-of-gamut highlight overlay with percentage readout; preview-only while printed/PDF output stays sRGB) and extend `color.rs` with typed `WorkingPixelFormat::Rgba16Float`, `OutputColorSpace::DisplayP3`, and linear sRGB/Display P3 matrix foundations (#442, Part of #406, #397).
- Use mount-scoped Linux Trash (`$topdir/.Trash-$uid` with exact origin/receipt checks), route Linux Open With through the desktop `OpenFile` portal, and harden application state transitions and docs (#444); harden single-scan reduced-IDCT JPEG scaling, Spot Heal `evicted_undo` tracking and edge clipping, outer-perimeter multi-photo trim marks, AVIF straight alpha, and animation frame/byte limits (#443); update the Rust toolchain to 1.101.0 (#434).
- Refresh all documentation screenshots (Dark hero, Quick Tools + Image Information with live RGB/Luminance Histogram, Two-Up Compare, 4-photo Full-Image Collage, Crop with Rule of Thirds & Horizon Straighten, and Print Preview with Soft-Proofing) using application-only captures of synthetic scenes (#442).

## 0.8.8 - 2026-12-25

- Fix the Linux ARM64 source build where an X11 display-profile binding assumed signed C `char`, and publish `aarch64-unknown-linux-gnu` portable archives selected automatically by `install.sh` (#424, #428, Part of #427).
- Cut redundant SHA-256 passes during image inspection with witness-bracketed auxiliary loading (keeping full SHA-256 verification at write and destructive boundaries), add runtime-detected hardware SHA-256 on non-Windows x86-64 (SHA-NI/SSE4.1/SSSE3) and AArch64 (Armv8 SHA-2) with scalar fallback, wait on rating keys during pending auxiliary loads (`RatingObservationStatus::Pending`), and scope prefetch budget deferrals to the current selection (#430).
- Decode filmstrip thumbnails and full-image collage slots at whole-MCU-safe reduced IDCT scales via direct `zune-core`/`zune-jpeg` with bounded fallback to full decode, keeping primary viewing, zoom, loupe, Crop, Spot Heal, Save As, Print, Compare, and neighbor prefetch at full resolution (#431).
- Harden CR3 `uuid` box and `extract_cr3_jpeg_box` bounds checks, reject duplicate `SOF` markers and use checked segment/`ByteOrder` arithmetic in `jpeg_strip`, fix `inscribed_crop_rect` lower clamping for extreme rotated panoramas, re-parse rewritten XMP packets to fail closed on XML limits, and add `jpeg_strip` and `ratings_xmp` `cargo-fuzz` targets with synthetic seeds and static `include_bytes!` replay tests (#432).
- Skip corrupt coverage profiles from killed helper processes (#426), move Dependabot to daily updates covering Cargo, fuzz, GitHub Actions, pip quality tools, and the Rust toolchain (#429, Closes #420), update `taiki-e/install-action` to v2.91.6 (#421), and update `libc` to 0.2.192 with refreshed dependency records (#422).

## 0.8.7 - 2026-12-21

- Improve burst culling speed, cache priority, and hardening (#403):
  - Expand unidirectional directional prefetch momentum (`NavigationVelocity`) from `+3` ahead / `-1` behind to `+4` ahead / `-1` behind during continuous stepping within the exact 5-entry / 256 MiB cache ceiling, and retain outgoing `-1` images using ranked insertion so `-1` never evicts `+1` under byte pressure.
  - Use 64 KiB buffered decode readers, zero-copy `RGBA8` / fallible chunked `RGB8` and `Luma8` conversion in `SourceImage`, block-16 `rgba_has_transparency` folding, and lazy histogram calculation deferred until Image Information (`I`) is open.
  - Harden `jpeg_strip` with fallible output reservation, strict 14-byte JFIF APP0 length checking, padded restart-marker handling in entropy scans, and `TaggedSrgb` compatibility (still falling back on embedded ICC profiles or non-identity orientation), and harden `present_clipboard_image` against busy workers, open modals, and accidental disk metadata lookups.
- Add horizon straighten, clipboard image paste, and lossless JPEG metadata-strip export (#405):
  - Horizon Straighten (`-45` to `+45` degrees) inside Crop (`C`) with live GPU preview, automatic largest inscribed-rectangle crop lock, and linear-light Catmull-Rom bicubic resampling on Apply.
  - Clipboard Image Paste (`Ctrl/Cmd+V`) decoding OS clipboard RGBA image pixels into an in-memory session (`clipboard.png`) ready for inspection, crop, resize, heal, print, and Save As (preserving copied file/folder path priority when present).
  - Zero-recompression JPEG metadata stripping (`jpeg_strip`) during Save As when saving unedited identity-orientation sRGB JPEGs without an embedded ICC profile and with metadata retention off, dropping APP1 EXIF/XMP, APP3..APP13, COM, JFIF thumbnails, and post-EOI trailing bytes while keeping DCT entropy intact (`losslessly stripped`).
- Add optical culling inspection overlays and loupe (#402):
  - RGB and Rec. 709 luminance histogram with clipped shadow/highlight percentages in the Image Information panel (`I`), subsampled cleanly with zero extra decoded buffers.
  - Zero-cost GPU clipping zebras (`E` or View > Exposure Clipping) marking 254-255 highlights in red and 0-1 shadows in blue across single-image view and Two-Up Compare with zero idle redraws.
  - GPU 3x3 Sobel focus peaking (`P` or View > Focus Peaking) highlighting sharpest in-focus edges in green.
  - Hold-to-inspect 100% loupe (`Z`, or 200% when already at 100%) anchored under the pointer with automatic unwind on release or window focus loss (`Ctrl/Cmd+Z` stays Undo Edit).
- Extend pure-Rust embedded baseline JPEG preview extraction in `viewr-decode` and `viewr-protocol` from DNG and Sony ARW to Canon CR2/CR3, Nikon NEF, Fujifilm RAF, Olympus ORF, and Panasonic RW2 (#404, Part of #185), preserving container EXIF orientation fallback without double rotation, sensor-data isolation, and `protocol_frames` fuzz coverage.

## 0.8.6 - 2026-12-21

- Add `File > Print...` (`Ctrl/Cmd+P`) with actual-size physical print preview (#397):
  - Support `Fit`, `Fill-crop` (draggable focal offset inside the print box), and `Exact size` modes in inches or millimeters without shrinking images silently.
  - Keep `4 x 6 in` and `10 x 15 cm` distinct alongside `Letter`, `A4`, and validated `Custom` paper stocks in Portrait and Landscape orientations.
  - Support multi-photo no-shrink sheet layout with up to 12 photos (including folder additions that skip deferred camera RAW files), configurable gap spacing, and optional trim marks with explicit omit prompts instead of silent downscaling.
  - Compute effective physical PPI (`PrintResolutionQuality`) across tiles with a low-resolution advisory below 150 PPI.
  - Export exact-point single-page PDF 1.4 files (`FlateDecode` RGB24 composited over white paper) with `/ViewerPreferences << /PrintScaling /None >>`, deterministic zero-timestamp `/ICCBased` sRGB color space, sequential tile compression, zero path/username/clock emission, and handle-bound atomic file replacement (`write_print_pdf_from_slots`).
  - On Windows, seed `DEVMODEW` via `PD_RETURNDEFAULT` for the selected stock/orientation, integrate native `PrintDlgExW` and `StretchDIBits` (`HALFTONE` + `SetBrushOrgEx`) with linear `Lanczos3` prescaling for tiles exceeding 2x device resolution, persist `DEVMODEW` / `DEVNAMES` across Apply and reconfirmation prompts, validate `dmSize + dmDriverExtra`, and reject non-100%, N-up, borderless auto-expand, or clipping settings before submitting any spool job. Non-Windows builds show an honest PDF-export-ready notice.
- Add shared composition guide overlays (`Off`, `Rule of Thirds`, `Golden Ratio`, `Golden Spiral`, `Golden Triangles`, `Diagonals`, `Center Crosshair`) in View and Crop mode, cycled with `K` and flipped across 4 orientations with `Shift+K` while keeping `O` for Open file.
- Add non-destructive in-memory `Edit > Resize...` (`Ctrl/Cmd+Shift+R`) up to 16,384 px per edge / 64 MP with locked aspect ratio, percent presets (`25%`, `50%`, `75%`, `200%`), four resampling filters (`Lanczos3`, `Catmull-Rom`, `Triangle`, `Nearest`), linear-light IEC 61966-2-1 resampling with bit-exact sRGB LUT round-tripping and transparent straight-alpha premultiplication, bounded sliding-window memory streaming, and cooperative cancellation when closed.
- Add Save As format extension pills (`JPEG`, `PNG`, `WebP`, `BMP`, `TIFF`, `QOI`) beside File > Save Path and matching native Save As chooser filters.
- Harden modal/job gating across Print, Resize, Crop, Spot Heal, Save As, rating assignment, and `OpenFile` events, discarding superseded background print-slot decodes and canceled resize results cleanly.

## 0.8.5 - 2026-12-17

- Fix macOS portable installs missing the decode worker when launched through the command symlink. Doctor and image decoding now look beside the resolved viewer. The macOS update check requires the worker IPC probe to pass through the installed command.

- Keep linked Fit steady during small pointer movements when clicking a Compare pane. Double-click zoom requires both clicks in the same pane. Add synthetic JPEGs and a keyboard screen-reader procedure for filtered two-up ratings (#364).

- Harden decoders, the vendored JPEG XL renderer, worker environment handling, and the release workflow on main after the v0.8.4 tag (#389). These changes are not in the published v0.8.4 archives: JPEG-compressed TIFF is rejected, JPEG XL splines are rejected, WebP and DNG/ARW embedded-JPEG bounds are tighter, `viewr doctor` and the decode worker agree on a scrubbed `VIEWR_DECODE_BIN`, and the release profile keeps unwind so isolation boundaries still run in shipped binaries.
- Update `zune-jpeg` to 0.5.17, `zune-core` to 0.5.5, `zune-inflate` to 0.2.55, `zlib-rs` to 0.6.10, and `rustc-hash` to 2.1.5. A JPEG without an end marker is still rejected before decode.
- Disable Play and Pause while a copy already blocks frame stepping, and show both Spot Heal redo shortcuts. Two-Up Compare keeps focus on the decision slot when a rating drops that photo from the filter, so the next rating key hits the replacement candidate.
- Move the full control table to `docs/CONTROLS.md`. The README keeps a short summary and points privacy checks and the verification gate at their guides. New release archives include that guide when the README links to it. Published v0.7.4 through v0.8.4 archives do not, and verifying them does not require the file.

## 0.8.4 - 2026-12-15

- Update `egui` 0.38.1 workspace dependencies and pinned `taiki-e/install-action` v2.91.2, refresh `THIRD_PARTY_LICENSES.txt` and `packaging/flatpak/cargo-sources.json`, allow `dependabot-records.yml` to commit one or two generated dependency records, and wrap software-GL `apt-get` installs in `scripts/ci-install-packages.sh` (#382).
- Harden decoders, ICC profiles, EXIF sanitization, worker containment, Windows filesystem operations, and installers (#383): enforce OpenEXR attribute and `displayWindow` preflight checks, unconditional JPEG XL `patches()` rejection (#371), Classic TIFF and BigTIFF IFD chain/cycle/bounds/type preflight, WebP `VP8L` standalone and `ANMF` header validation, ICC `curv` size/tag/text/cumulative caps with `moxcms::ParsingOptions`, full EXIF sub-IFD strip/thumbnail/orientation/dimension removal, mutex-synchronized Unix worker PGID termination and liveness checks, Windows handle-bound no-follow replace/rename/delete via `FileRenameInfoEx`/`FileDispositionInfoEx`, HTTPS-only manual redirects in `install.ps1` and `viewr update`, and hardened `install.sh` `IFS`/`mktemp`/`stor` checks.
- Fix state-machine, concurrency, and GPU bugs across Compare, Collage, and edits (#384): generate background `ImagePreview` thumbnails for over-limit Compare panes and clamp Collage textures to GPU adapter limits, trigger redraws on renderer reconfiguration, preserve active Compare/Collage modes and path-based selections across Undo Trash (`U`), fix locked-aspect crop drags past opposite anchors, unify `crop_in_progress()` across preview jobs, reset stale view transforms and load errors when leaving Collage, reload externally edited unfocused `presented_path` files quietly during Compare/Collage while reclaiming prefetch budget, keep `auxiliary_job` running across non-destructive Crop/Spot Heal entry, pre-validate every animation frame and TIFF page with `PageCursor` rollback on step failure, add `WakeOnDrop` RAII guards on rating/heal workers, clear transient pointer state on mode transitions, align Compare scaling and Collage transform matching, guard macOS `OpenFile` modals and Save As `SourceVerification`, and preserve `outside_filter` on Windows case-only renames.
- Polish accessibility, 640x480 layout, localization, CLI, packaging, and docs (#385): propagate modal disabling into all background `Area`/`Window` overlays and `WidgetInfo` calls, constrain and wrap Collage/Compare status bars and canvas toasts within 640x480 and scaled viewports, anchor Image Information `Close` inside a fixed-height header with shortcut `I`, keep empty-state cards below the top bar with bounded vertical scrolling, omit `"Unrated"` on read-only non-JPEG Compare panes, use `colors.border` on Tools icons and a contrasting backing halo behind the crop outline, sync dynamic Crop/Spot Heal labels and keyboard shortcuts, support `Option` fine-tuning for crop arrows on macOS, guard mosaic `Shift+G` with `!primary_modifier_pressed`, honor Console monospace fonts across remaining widgets, fix ES/FR/DE singular/plural rating counters, plural French `"Non notées"` filter choice, calques, quote typography, attached `{zoom}%`, and consistent English shortcut key names, classify TIFF-header `.dng`/`.arw` files as `DNG`/`ARW` while keeping sniffed non-TIFF magic formats and localizing `"Camera RAW"`, skip AppleDouble sidecars in macOS Launch Services file selection, treat bare `help` as a path in `viewr open` and `viewr performance-probe` with consistent `--` and trailing help-flag handling, update `viewr doctor` DNG/ARW worker copy, sync sandbox manifest versions with `Cargo.toml`, and refresh `ACCESSIBILITY.md`, `DESIGN.md`, `PUBLISHING.md`, `ROADMAP.md`, and `STACK.md`.

## 0.8.3 - 2026-12-15

- Harden decoders, filesystem writes, isolated worker, and Windows installer (#376): enforce ICC `mluc`/tag validation, OpenEXR tiled/RLE/`type`/scanline preflight limits, SVG stroke/segment/scanline limits, JPEG progressive and multi-scan baseline inter-scan metadata limits, JPEG XL large-frame `patches()` limits (#371), and ICO overlapping/cumulative pixel bounds; bound Save As IFD1/EXIF size and harden Windows atomic replacement (`FileRenameInfoEx`), reserved device-name rejection, and case-sensitive directory checks; use Unix handle-relative `unlinkat` for permanent delete; preserve JPEG XMP `viewrRating*` prefix bindings; scrub worker environment variables (`env_clear()`), enforce Linux seccomp unconditionally, and deduplicate DNG/ARW preview candidates with `BTreeSet`; validate `TempWorkspace` prefixes and allocate via `tempfile::Builder`; and add `install.ps1` network timeouts, streaming 256 MiB ZIP extraction, and transient-lock directory cleanup retries.
- Fix viewer state-machine, concurrency, and GPU bugs (#377): suspend auxiliary sequence uploads and gate sequence controls during Full-Image Collage and Two-Up Compare, skip redundant `viewr-rating-scan` passes under `RatingFilter::All`, report retryable localized failures when files change mid-decode, enforce busy/modal guards for `OpenSource`, `ChangeFolderSort`, and dropped files, require exact `(old, new)` pair matching for followed renames and refresh `current_source` on verified renames/case adoptions, drop decoded pixels before Save As/Copy completions, guard Spot Heal source refresh and Save As against overlapping jobs, fix LIFO Trash queue rollback and overview-mode stale state cleanup, clamp Actual Size zoom and GPU renderer dimensions, decrement finished finite-loop animation cycle counts on backward steps, clear `mosaic_current_slot` on image clear, extend `file://` clipboard URL parsing, and honor presented transforms and redraws in Two-Up Compare.
- Improve accessibility, 640x480 layout, localization, and QoL (#378): wrap Collage and Folder Previews items in enclosing AccessKit `List` containers, add AccessKit `value` on the top-bar page chip and `keyboard_shortcut` metadata on menu/panel shortcut buttons, keep Collage/Compare focus synchronized with active selection while deferring cleanly to modals, add scrollable containers and wrapped controls verified across all five catalogs at 640x480, add polite confirmation on Linux PNG/JPEG command copy, localize Image Information decimals and macOS Open With dialogs, refine Spanish, French, German, and English pluralized Collage/Compare copy, parent Save As and Permanent Delete native dialogs with Save As initial directory, add trackpad pinch-to-zoom (`PinchGesture`), refit Compare on fullscreen toggle, wire `Tab`/`Shift+Tab`, `Down`/`Enter`, `Shift+G`, `Ctrl/Cmd+C`, and edit-refusal notices in Compare, and defer `viewr benchmark <DIR>` table headers until the first decoded row with non-zero exit when zero images decode.

## 0.8.2 - 2026-12-15

- Upgrade `resvg` to 0.51.0, `trash` to 5.4.2 (with explicit `freedesktop` support), optional C-decoder wrappers (`libavif-image` 0.15, `libavif-sys` 0.18, `libheif-rs` 3.0), `arbitrary` 1.5.0, compatible lockfile patches, and pinned `taiki-e/install-action` v2.91.1.
- Harden EXIF/TIFF preflight (reject duplicate sub-IFD pointers and `little_exif` panic-prone `INT16U`-to-`INT8U` and empty-string `GPSAltitudeRef` inputs), `jxl-render` spline count and pixel-work budgets, OpenEXR deep/DWA/DWAB/RipMap/multi-part limits, animated WebP `ANMF` sub-chunk dimension checks, Radiance HDR and PNM/PAM header bounds, JPEG header metadata limits, and Linux `aarch64`/`riscv64` seccomp builds.
- Harden `install.sh` (`--help`/`-h`, `viewr update` closing note, absolute `XDG_DATA_HOME`, symlink-safe backup and legacy desktop cleanup), `install.ps1` (reject `Programs\` root, 256 MiB uncompressed ZIP cap, `-Force` reparse checks, `viewr update` closing note), `release_artifact.py` (dangling symlink check), `update_offer` no-follow marker reads, and `open_with` Linux D-Bus portal pre-subscription.
- Fix large-JPEG EOI tail checks when metadata segments contain marker-like bytes, large PNG files with more than 4096 `IDAT`/`fdAT` chunks, grayscale JPEG XL sRGB color conversion, linear-light alpha compositing in Save As, premultiplied-alpha Spot Heal blending, aspect-locked Crop drag geometry, multi-page TIFF vs ICO page matching, root-relative Windows shell paths, and `G`/`Page Up`/`Page Down`/`J` keyboard routing in collage and compare views.
- Improve two-up compare keyboard culling and screen-reader truthfulness (#364): key pane AccessKit nodes by slot and catalog index inside a `List` container, include filenames on compare panes, rating disclosure modals, and rating-saved toasts, separate the polite status bar from the static `0-5` keyboard hint, preserve polite rating toasts when a photo moves outside the active filter, exit compare cleanly to the remaining matching photo without re-decoding or wiping the rating toast, handle `RecoveryFailed` in compare, and move non-presented compare pane rating observation and source verification off the UI thread.
- Fix failed-load rating safety and QoL polish (#202): preserve rating capability when returning from a failed load to the already-presented photo, name failed compare panes when refusing rating keys, prioritize loading/load-failure state in `Edit > Rating`, allow `F5` to retry failed opens, align `View` collage/compare menu enablement and tooltips with keyboard shortcuts, clear stale filmstrip thumbnails on empty folder scans, and align CLI `benchmark` help copy with its in-memory default.
- Reserve a foreground file-decode permit when concurrency exceeds one, add cooperative cancellation for off-window and folder-switched filmstrip thumbnails, and add the standalone `qualify_busy_latency` desktop qualification harness and rendezvous regression tests (#365).
- Fix Save As `.webp` with Retain EXIF for non-square and transparent images via `image-webp`'s native VP8X/EXIF writer, close animated WebP `ANMF` unpadded-final and odd-length multi-frame preflight bypasses, bound JPEG XL frame counts (`MAX_LOADED_FRAMES`) and spline control points/large-frame spline pre-allocations (#371), align Radiance HDR `\r\n` header preflight with `image::codecs::hdr`, harden `viewr update` subprocess curl/PowerShell flags, avoid post-commit Windows rating backup rollback on `NotFound`/transient locks, and guard `install.ps1 -Uninstall` against modifying an unset or unrelated user `Path`.
- Synchronize documentation across `docs/ARCHITECTURE.md`, `docs/STANDARDS.md`, `docs/STACK.md`, `docs/PRODUCT-QUALITY.md`, `docs/ROADMAP.md`, `docs/PUBLISHING.md`, `docs/ACCESSIBILITY.md`, `docs/DESIGN.md`, `docs/LOCALIZATION.md`, `docs/VERIFY.md`, `docs/README.md`, `packaging/linux/SECCOMP.md`, and `SECURITY.md` with regression tests preventing stale v0.7.11 release prose.
- Reject links when opening installer markers and limit preference paths to the three supported file names.

## 0.8.1 - 2026-12-08

- Two-up compare at linked zoom (`Shift+C` or View > Two-Up Compare, from
  single-photo view or collage) places two photos side by side inside the
  existing 640 MiB cache budget with zero on-disk state. Linked zoom and pan
  stay pixel-aligned at 100% for identical dimensions and use normalized
  relative alignment with an explicit status label when dimensions differ.
  `Tab` switches the focused side, `Left`/`Right`/`Page Up`/`Page Down`/`Home`/
  `End` and mouse Back/Forward step the focused side through the active folder
  projection, `1`-`5`/`0` rates the focused side through the existing
  fail-closed XMP pipeline, `Delete`/`Shift+Delete`/`U` trashes, permanently
  deletes, and undoes, double-click toggles Fit/100%, `Enter` opens the focused
  photo, and `Escape` returns to the previous view (single photo or collage).
  Both panes expose localized AccessKit list-item names (including rating
  descriptions) and polite status announcements.
- Hardened local preference persistence (no-follow reads, `DirectorySource`
  validation before writes, and absolute `APPDATA`/`HOME`/`XDG_CONFIG_HOME`),
  Linux `x86_64` x32 compat seccomp rules for the six 512+ network syscalls,
  `viewr benchmark` (bounded `scan_images`, sanitized terminal output, raw Unix
  paths, and `--` option termination), `dng_preview` candidate deduplication and
  bounded decode retries, and `jxl-color` ICC parametric gamma and post-`chad`
  chromaticity validation.
- Fixed collage GPU slot synchronization and focus preservation after Trash or
  folder refresh, non-finite Crop/pan viewport collapse guards, extreme-aspect
  Crop move preservation and free-resize clamping, prefetch cache non-destructive
  eviction and transient-budget retry, Two-Up Compare transform reset and
  coherence watching across unfocused panes, rating-discovery deferral during
  active edits, clipboard-copy coordination with Spot Heal undo/redo, LIFO
  abandoned-Trash queue restoration, toast clearance above Collage/Compare
  status bars, scrollable Preferences modal with updated AccessKit labels and
  36px modal buttons, `Ctrl/Cmd+0`/`1` routing when non-text widgets hold focus,
  and Spanish/French/German catalog grammar and terminology fixes.
- JPEG XL decoding now applies the shared `image::Limits` (`MAX_DECODE_DIMENSION`
  and `MAX_RGBA_BYTES`) to `jxl-oxide`'s `AllocTracker` from initialization,
  extracts raw codestreams from ISOBMFF containers without decompressing
  unbounded `brob` auxiliary boxes, and bounds `jxl-render` spline sampling
  against non-advancing floating-point coordinates and excessive sample counts.
- OpenEXR decoding now validates `dataWindow`, channel, and tile bounds before
  chunk decompression; ICO embedded PNG entries enforce embedded ICC limits and
  `PngDecoder::with_limits` before decoding; multi-page TIFF and ICO enforce the
  256 MiB page budget before decoding each frame; HEIC configures libheif's
  maximum image dimension limit; EXIF TIFF validation accepts standard `SHORT`
  strip tags; and SVG rendering unpremultiplies `tiny-skia` pixels to straight
  RGBA8 for accurate semi-transparent display and Save As export.
- JPEG XMP rating writes now reuse existing `XMP_NAMESPACE` prefixes (pruning
  prior synthetic `viewrRating*` bindings), escape double quotes in retained
  single-quoted attributes, enforce read-only rejection up front without leaking
  Windows temp files, use guarded identity-checked Unix rollback and safe backup
  hard-link allocation, re-open committed files with `open_regular`, and handle
  short reads in `files_equal`.
- Hardened `install.sh` (pre-extraction `unzip -Zl` regular-file and size checks
  against symlink Zip Slip, active globbing in `release_entries_are_owned`,
  single-component symlink checks, and curl `-q`/TLS/redirect/origin guards),
  `install.ps1` (TLS 1.2+ floor, `-Version` semver validation, uninstall
  shortcut reparse-point check, StrictMode-safe marker checks), `viewr update`
  (`--max-time`, env-var scrubbing, `--noprofile --norc`, Windows System32
  resolution, bounded marker reads), Windows `Open With` verbatim path
  stripping, Windows zero-FileId rejection, `open_file_no_atime` non-blocking
  and `O_NOATIME` fallback, and absolute `XDG_CONFIG_HOME` validation.
- Fixed UI state-machine and localization issues: Spot Heal now exits cleanly
  across image/folder changes and no longer leaks focused slider or numeric-edit
  keys to viewer shortcuts, right-click brush resize clears on focus/cursor loss
  and chrome release, `X` swaps `CropRatio::Original` accurately on 90/270-degree
  rotated photos, `Enter` outside Crop mode no longer fires crop toasts, Compare
  and Collage honor busy browse guards and pause active animations, Collage
  re-enforces the 640 MiB cache cap on quiet reloads, external disk changes
  observed while busy stay queued instead of being dropped, Keyboard Shortcuts
  preserves modifier/Tab/scroll keys, `View > Panels` and Open File filter
  labels are fully localized, and Compare path reconciliation matches Windows
  case-insensitive paths.

## 0.8.0 - 2026-12-07

- Release-readiness verification now covers the full install, reinstall,
  update, explicit rollback to verified v0.7.4, and uninstall lifecycle on
  Linux, Windows, and macOS Apple Silicon in CI, including Linux opt-in
  `xdg-mime` PNG/JPEG registration, isolated Windows PATH and Start menu
  shortcut lifecycle checks, and the repeatable `scripts/release_artifact.py
  verify-published` 12-asset provenance verifier.
- Source and release builds use the pinned Rust 1.100.1 toolchain.
- The window and controls use egui 0.38. wgpu stays on 30 because egui-wgpu
  0.38 requires it. Outline checks use skrifa 0.49 because epaint requires
  that line.
- `viewr update` checks the official release page only when you run it.
  `viewr update --check` prints the result and does not install. On an
  installer-owned copy, installing asks for yes and then runs the documented
  installer, which verifies the checksum and manifest. A failed download is
  a failed install and leaves the current files in place. A source build, a
  package, and a network-denied sandbox do not make the request. The viewer
  still does not check in the background, and it still has no HTTP or TLS crate.
- A failed open keeps the filename readable in the default window, including
  in German, French, and Spanish. The rating notice uses the shorter
  move-to-a-photo sentence when the full sentence does not fit beside that
  filename. When the shorter sentence also does not fit in two lines, it
  truncates and the open status yields until the notice clears. The full
  sentence stays in the tooltip and the accessible value.

## 0.7.11 - 2026-12-02

- The locked pin-project-lite line is 0.2.19. Version 0.2.17 was yanked
  because the macro could accept `project_replace` together with `PinnedDrop`,
  which violates the pin drop guarantee. The workspace and fuzz lockfiles
  both use 0.2.19.
- A kept RAW preview beside a file that cannot open keeps its filename, and
  the failed-open status stays a reading gap away from the notice. The preview
  does not gain an Unrated or Reading rating chip. A rating key names the file
  that could not be opened and says to move to a photo. It does not ask for a
  load that already failed, and it does not rate the photo still on screen.

## 0.7.10 - 2026-12-01

- Image Information shows `1/125 s` only when the stored exposure is exactly
  that unit fraction. Another sub-second time uses the decimal seconds
  frame, so 2/5 s stays 0.4 s and 4/5 s stays 0.8 s.
- A JPEG opens only when a real end marker is in the last 4 KiB. The same
  two bytes inside a comment or application segment do not finish a cut scan.
  A progressive scan still opens when a later marker shares that read.
  A longer scan is judged from the tail that can hold that marker, and a file
  larger than the decoded image cap is damaged without a full scan.
- The rating disclosure name no longer places a period immediately after the
  question mark.
- An EXIF user comment that contains only its character-code prefix does not
  count as description or comment data.
- Reapplying the current rating filter leaves an explicit outside-filter
  photo where it is. Finishing rating discovery still applies that filter.
  Show All still returns to the photo that was current when the filter was
  applied, including after a file is inserted ahead of it. Rating another
  file does not clear that outside-filter state.
- A pasted `file://` path decodes `%HH` bytes. A path pasted without that
  scheme stays literal.
- Neighbor decodes do not consume the two-slot collage decode cap.
- An external edit that needs F5 shows its badge and short status in the
  selected language. When another status is also in the top bar, the
  screen-reader sentence joins the F5 reminder to that status in the same
  language.
- Quick Tools joins each translated control name to its shortcut, and its
  Open With label uses the same catalog entry as the File menu. Page and
  frame step hover joins a translated name to its shortcut. The shortcut
  stays the key name, and a step's accessible name stays the control name.
- File > Exit, or Quit viewr on macOS, speaks its accelerator from a catalog
  frame. The accelerator stays Ctrl+Q or Cmd+Q.
- A successful Save As joins the saved-copy phrase to its metadata result in
  the selected language. The middle dot stays the separator.
- When the current photo is outside the active rating filter, the top status
  joins the match count to the folder total in the selected language. The
  middle dot stays the separator.
- The rating menu joins each translated choice to its digit shortcut. Four
  spaces keep that shortcut in a column. The accessible name stays the
  existing rating sentence.
- Image Information joins the megapixel count to the aspect ratio in the
  selected language. The middle dot stays the separator, and MP stays the
  unit abbreviation.
- Pixel dimensions in the top bar, Image Information, and the image
  description use one catalog frame. The multiplication sign stays between
  the two counts. Preview dimensions keep their existing sentence.
- Image Information formats a file size with one catalog frame per binary
  unit. B, KiB, MiB, and GiB stay the unit abbreviations, and the count uses
  the language's decimal separator.
- Image Information formats an aperture with one catalog frame. The f/
  notation stays, and the stop uses the language's decimal separator.
- Image Information formats a focal length with one catalog frame. The mm
  abbreviation stays, and the length uses the language's decimal separator.
- Image Information formats an exposure with one catalog frame for a
  fraction of a second and one for a longer time. The fraction stays
  `1/125 s`. A longer time uses the language's decimal separator.
- The crop overlay formats its pixel size with one catalog frame. The
  multiplication sign and the px abbreviation stay between the two counts.
- The zoom control formats its percent with one catalog frame. The percent
  sign stays attached to the rounded count, so English stays 100% and 6400%.
- The panel position menu translates its section headings. English stays
  TOOLS and IMAGE INFORMATION.
- Image Information formats an ISO sensitivity with one catalog frame.
  English stays ISO 400.
- The top status formats a folder position with one catalog frame, and the
  in-progress scan with another. English stays 1 / 2 and 1 / ....
- Image Information joins a format name to its file size with one catalog
  frame. English stays JPEG · 1.0 KiB. The format name stays untranslated.
- The animation position fills its existing catalog frame once. English stays
  Frame 2 of 3. Spanish, French, and German keep their existing sentences.
- Image Information fills the color-profile line and the display-status line
  once. English stays Color · sRGB and Display · sRGB fallback. The profile
  and status text are inserted once.
- Source Privacy fills the supported-EXIF count once. One tag keeps the
  singular sentence and any other count keeps the plural sentence. English
  for one tag and for seven tags stays those existing sentences.
- Source Privacy fills each present-category line once. The already translated
  category is inserted once. English stays Present: location-related data.
- The View menu fills the folder-sort label once. The already translated sort
  name is inserted once. English stays Folder Sort: Latest First.
- The update dialog fills the current-version line once. The package version
  is inserted once. English stays Current version: followed by that version.
- A blocked action fills its wait sentence once. The running work and the
  attempted action are inserted once. A brace inside either half stays literal.
  English stays Wait for the folder scan to finish before moving this file to
  Trash.
- A dock side choice fills its accessible name once. The panel name and the
  side are inserted once. A brace inside the panel name stays literal. English
  stays Tools: Left. French keeps the space before the colon.
- Undo Trash fills its accessible name once. The label and the help sentence
  are inserted once. A brace inside either half stays literal. English stays
  Undo Trash followed by the recoverable-action help.
- A rating choice fills its accessible name once. The value label and the
  shortcut are inserted once. A brace inside either half stays literal.
  English stays Rating 5 of 5, shortcut 5.
- A curation count fills its singular or plural phrase once, and the status
  sentence inserts that phrase once. A brace inside the phrase stays literal.
  English stays Moving 1 file to Trash... and Moving 2 files to Trash...
- A rating filter choice fills its accessible name once. The threshold label
  is inserted once. A brace inside that label stays literal. English stays
  Rating filter: At least 3 and Rating filter: Unrated. French keeps the
  space before the colon.
- The rating filter menu fills its current-threshold status once. The rating
  is inserted once. A brace inside the rating stays literal. English stays
  Rating Filter: At least 3. French keeps the space before the colon.
- The rated status fills its sentence once. The rating is inserted once. A
  brace inside the rating stays literal. English stays Rating: 4 of 5. French
  keeps the space before the colon.
- A rating value fills its phrase once. The rating is inserted once. A brace
  inside the rating stays literal. English stays 5 of 5.
- An edit failure fills its sentence once. The action is inserted once. A
  brace inside the action stays literal. English stays Undo could not be
  applied. The image and edit history are unchanged.
- A Trash or delete failure fills its sentence once. The platform text is
  inserted once. A brace inside that text stays literal. English stays Trash
  failed: access denied. Nothing was moved. French keeps the space before the
  colon.
- A permanent-delete confirmation and its success sentence each fill the
  privacy-safe file name once. A brace inside that name stays literal.
  English stays Permanently deleted "bad???gpj". This cannot be undone.
- An open-status heading fills its file name once. A brace inside that name
  stays literal. English stays Opening night.png. German puts the file name
  first.
- Dock section labels use cataloged display text. English stays TOOLS, SPOT
  HEAL, and FOLDER PREVIEWS. The sentence-case names used by menus stay
  unchanged.
- A clean restore outside the open folder fills its sentence once. The
  restored-count clause and the reopen reminder are inserted once. A brace
  inside either half stays literal. English stays Restored 2 files; reopen
  the source folder to refresh its view. French keeps a space before the
  semicolon.
- A mixed restore summary joins its clauses with one catalog separator and
  keeps the final period. English stays Nothing restored; 1 file requires
  system Trash review; 1 file is no longer available for in-app restore.
  French keeps a space before each semicolon.
- An About shortcut row joins its key chord to the cataloged action once.
  The two spaces stay in every language. A brace inside the chord stays
  literal. English stays F5 followed by Reload file.
- Image Information joins a camera make to its model once. Each half is
  inserted once. A brace inside either half stays literal. English stays
  Acme Two. A model that already begins with the make stays the model alone.
- Capture settings join with one catalog separator. The middle dot and its
  spaces stay in every language. A brace inside a setting stays literal.
  English stays 1/125 s · f/2.8 · ISO 400 · 50.0 mm. One setting stays alone.
- An icon identity joins its cataloged position to the pixel size once. The
  middle dot and the multiplication sign stay in every language. A brace
  inside the position stays literal. English stays Icon 2 of 2 · 32×32.
- The About platform line joins the operating system to the architecture
  once. The slash and its spaces stay in every language. A brace inside
  either half stays literal. English stays linux / x86_64.
- A fixed crop ratio joins its two numbers once. The colon stays in every
  language. A brace inside either half stays literal. English stays 3:2.
  The Aspect menu keeps its existing sentence around that ratio.
- Image Information reduces a pixel aspect through that same ratio frame.
  The colon stays in every language. A brace inside either half stays
  literal. English stays 3:2 and 16:9.
- The custom crop ratio row names width and height in the active language.
  English stays W and :  H. Spanish uses An and :  Al. French uses L and a
  space before :  H. German uses B and :  H. The hover sentences stay the
  existing catalog entries.
- The crop ratio menu's numeric choices use the same ratio frame as Image
  Information. English stays 3:2, 4:3, 5:4, 5:3, 16:9, 2:3, 3:4, 4:5, 3:5,
  and 9:16. Free, Original, and 1:1 Square stay their existing entries.

## 0.7.9 - 2026-11-27

- Malformed JPEG XL input whose adaptive low-frequency channels do not share
  one grid now returns a decode error instead of asserting. The exact hosted
  fuzz discovery is retained in the permanent corpus and replayed by the
  normal integration suite.
- View > Advance after rating is off at launch and lasts for the session. After
  a rating is saved it opens the next photo in the active filter, including
  Unrated, and it does not wrap at the last photo. A failed write and the
  first-rating disclosure stay on the current photo. The filter also shows how
  many numeric ratings are already known.
- Full-image collage density steps with Up and Down. The first Up shows up
  to 4 photos around the selection, the next up to 9, then up to 12. Down
  steps back one level and then opens the focused photo. Page Up and Page
  Down move by the current level. Tiles stay aspect-justified, and the
  group still stays inside the existing memory budget.
- Windowed Fit fills the frame. A small photo enlarges until one axis reaches
  the available viewport, keeping its aspect ratio and the letterbox. View >
  Cap Fit at actual size restores the previous cap for this session and is
  not saved. Actual Size stays one source pixel per display pixel. Fullscreen
  Fit still fills.
- Interface arrows stay drawable when the selected sans has no arrow glyphs.
  The bundled Hack face supplies those symbols.
- `url` 2.5.9 closes the nested `blob:` origin advisory.
- Undo Trash on Windows restores a photo after Delete. A canonical local path
  keeps the `\\?\` prefix and still receives a Recycle Bin receipt, including
  when the listing hides the file extension. Restore hands the shell the
  ordinary path, so the photo returns with its original name and a JPEG rating
  stays in the file. Undo still restores only the latest recoverable Trash
  action.
- The GUI performance job and the C-decoder job run on Ubuntu 26.04.
  The quality matrix stays on `ubuntu-latest` so its required check name
  does not change. The C-decoder wrapper stays on the libheif 1.17 API
  floor. On libheif 1.21, a HEIC source ICC profile stays with the image
  when the decoder does not record an output color profile. A recorded
  output profile still replaces that ICC. The embedded libheif 1.23 lane
  installs libaom and libdav1d development files, which Ubuntu 26.04 no
  longer pulls in through `libheif-dev`. `libaom-dev` imports
  `/usr/bin/aomdec`, so that lane also installs `aom-tools`.
- The Linux release archive is built on Ubuntu 24.04. Its GLIBC symbol
  versions must be 2.39 or older, which Ubuntu 24.04 LTS and Debian 13
  provide. The published v0.7.8 archive was linked on Ubuntu 26.04 and
  needs glibc 2.43. The installer names that requirement before downloading
  v0.7.8, and a staged binary that fails to start repeats the loader reason.
  The GUI performance job and the C-decoder job stay on Ubuntu 26.04.
- The window and controls use the current wgpu 30 and egui 0.37 lines.
  Page-step triangles stay drawn by the bundled icon font. Pictures stay
  on the historical sRGB surface.
- A DNG or Sony ARW file shows its largest decodable embedded baseline
  JPEG and labels that size as a preview. A larger frame that cannot be
  shown does not hide a smaller one. The sensor image is not decoded. A
  DNG or ARW with no such preview, and every other camera RAW type, still
  says that viewr does not open camera RAW files yet.
- Opening that DNG or ARW preview does not also say that container pages
  are unavailable. Those files are TIFF containers, and their sensor IFDs
  are not pages.
- Opening a folder starts on the first photo viewr can show. A camera RAW
  file stays in the folder. When no photo is on screen, moving onto a file
  that cannot be shown keeps the folder position and a short notice, without
  Open File, Open Folder, or Paste Path. When a later photo exists, the
  notice says to press Right. A photo already on screen stays visible. If
  the selected file is gone and the other photos cannot be shown, that
  recovery notice stays until navigation.
- Rating a JPEG puts that file's previous modification time back. Latest
  First keeps the photo in place, and the file time does not show when the
  rating was written. A change during the write still restores the original.
- Help > Keyboard Shortcuts, `?`, and F1 open the same shortcut list as
  About. Escape, the Close button, or another key closes it. The list
  stays closed while Crop, Spot Heal, or a text field has the keyboard.
- A saved or cleared rating message leaves the top bar when the visible
  photo changes. It still disappears after three seconds if the same photo
  stays on screen. A rating that finishes after the view has moved on does
  not place that message on the next photo.

## 0.7.8 - 2026-11-16

- The locked rustix 1.1 line is 1.1.6. Releases from 1.0.0 through 1.1.5
  could mark unwritten bytes as initialized when an extended-attribute read
  was given an empty buffer (RUSTSEC-2026-0486). The 0.38 line required
  by winit is outside that advisory.
- Folder order no longer follows the order a directory was read. The same
  number with fewer digits stays first, so `img2` comes before `img02` and
  before `img10` when modification times match. Names that differ only by
  case stay adjacent in byte order.
- Folder scans and `viewr benchmark` skip AppleDouble sidecar files whose
  names start with `._`. Those files are metadata copied beside a photo.
  Opening one by an explicit path still attempts to decode it.
- Linux accessibility and D-Bus use async-executor 1.14.1. Version 1.14.0 was
  yanked because a waker could use memory after the executor was dropped.
- A failed open names HEIC, AVIF, and camera RAW instead of offering Retry.
  Truncated WebP, TIFF, and ICO files report that the file is damaged or
  incomplete, the same sentence truncated JPEG, PNG, and GIF already use.
- A JPEG whose final 4 KiB contains no end-of-image marker fails to open.
  The message says the file is damaged or incomplete, and Retry is not
  offered. A cut-off scan can otherwise decode as a full image that does not
  end in the grey fill used for unwritten pixels. A JPEG that still has the
  marker opens unchanged.
- `viewr version --help` and `viewr help version` print help for that command.
  `viewr version` with an extra argument exits 2. `--version` and `-V` still
  print the version.
- `viewr benchmark` reports a missing directory and a file as different
  errors, includes the path as typed, and prints no table header until the
  path is a directory.
- The install command downloads one immutable installer script. That script
  installs the newest stable release unless a version is set. README, the
  installation guide, and `viewr update` say so.

## 0.7.7 - 2026-11-01

- A JPEG that ends before its end-of-image marker, and whose decoded image
  finishes in the grey fill used for a missing scan, fails to open. The open
  reports that the file is damaged or incomplete. `viewr benchmark` skips that
  file with the same sentence. A complete JPEG is unchanged.
- ICO entries stored as PNG decode through the PNG decoder, including 24-bit
  RGB PNG entries. BMP icon entries stay on the ICO decoder.
- Image Information formats file size, aperture, focal length, and exposure
  with the active language's decimal separator. English uses a period.
  Spanish, French, and German use a comma. Sizes below 1 KiB stay whole byte
  counts.
- `viewr help` keeps each command and its description in aligned columns. On
  a narrower terminal the description wraps under that column.
- File > Save Path types a Save As destination when the native file chooser
  returns nothing. The field starts with the suggested JPEG name beside the
  open file. An existing destination still asks before replacement, and an
  invalid path reports Save failed. Cancelling a chooser shows that note and
  does not write a file. The typed destination stays in memory for the session.

## 0.7.6 - 2026-10-24

- `install.sh uninstall` and `install.ps1 -Uninstall` remove an installer-owned
  viewr directory, the command or PATH entry that points at it, and the Linux
  launcher and icon or the Windows Start menu shortcut that opens it. A directory
  with any other file stays in place. File associations and photos are left
  unchanged.
- Image Information ends with the measured local decode time for the opened
  image, rounded to 0.1 ms, and whether the sandboxed worker or the in-process
  decoder produced it. The line is static muted text and states that decoding
  used no network.
- `viewr doctor` names the in-memory decode self-test and that it used no
  network.
- The README hero names Windows, macOS, and Linux. Fast by design cites one
  measured `viewr benchmark` row and the command that produced it.
- Composite transparent pixels over the image background. Opaque images keep
  the sRGB texture path. A session-only Checkerboard draws under the image
  rectangle only. Image Information shows `Transparency: yes` when the decoded
  image has any alpha below 255. Saved pixels stay unchanged.

## 0.7.5 - 2026-10-21

- Explain a failed open in one short sentence. A damaged, unsupported, or
  oversized file does not offer Retry. Permission, a missing file, a missing
  viewr-decode helper, and an unrecognized failure still do. Image Information
  keeps the decoder's own line. `viewr benchmark` prints the same sentence for
  a skipped file, and `--verbose` adds the decoder line.
- On Windows, keep the opened image selected when a file dialog and the folder
  listing spell that path with different capitalization. A case-only difference
  is the same file: the catalog keeps its rating, Trash and a folder refresh
  cannot bring that file back under the other spelling, and the session adopts
  the listing's spelling. Other platforms stay case-sensitive.
- Copy the image on screen from the right-click menu, Edit > Copy, or
  Ctrl/Cmd+C. The copy includes unsaved rotation, flips, applied crop, and
  Spot Heal. An image larger than 33554432 pixels is refused before a
  transformed copy is allocated, and the status explains why. A text field
  keeps Ctrl/Cmd+C for its own selection.
- Color `viewr doctor` status tags by role on a terminal, and keep piped output,
  `NO_COLOR`, and `TERM=dumb` plain. Tags share one lowercase form and one
  column. Doctor rows and help wrap to the terminal width, keeping the hanging
  indent, and a parenthetical graphics explanation stays on its own line. A
  failed report counts critical checks and warnings. The install sentence uses
  "item" or "items" to match the number of failed window rows.
- Reject a same-length in-place rewrite when the filesystem leaves the change
  time unchanged. Accepted sources keep an in-memory SHA-256 witness on every
  platform, matching the existing Windows check, and fail closed before a rating
  or metadata write. The digest is not stored or logged.
- Set the Linux window identity to `io.github.blisspixel.viewr` on Wayland and
  X11 so window rules, launchers, and taskbars can match the desktop entry and
  icon. Use the same identity for the local Flatpak manifest, desktop launcher,
  icon, and default-app hints. Installer upgrades remove the previous launcher
  and icon; explicit rollback preserves the selected archive's identity.
  Document per-user source installation and opt-in association migration.
- Allow top-bar notices to wrap onto two lines within the existing bar height.
  Missing-image recovery guidance remains readable beside page, rating, and
  filename controls when native fonts make a single line too wide. Longer
  messages retain a complete hover tooltip.

## 0.7.4 - 2026-10-03

- Retire a destroyed native window before accessibility, input, or rendering
  can query its geometry. On X11, externally destroying the window while the
  rating disclosure is open now exits cleanly. Unconfirmed ratings stay unwritten;
  already accepted file work completes before the process exits.
  Frame geometry uses observed resize dimensions, and a software-GL upload to
  this window's lost X11 drawable follows the same close policy instead of
  contaminating winit's input-context cleanup. Other native errors stay visible.
  Failures after window loss report a path-free process error instead of
  disappearing into an invisible toast; waiting does not retain an expired
  repaint deadline.
  A queued Trash move that cannot start is treated as a failure even when its
  preceding move succeeded, retaining visible recovery guidance on normal close.
- Add an editable image or folder path to the empty card and File > Open Path.
  Enter submits without triggering viewer shortcuts. Missing paths stay editable
  with wrapped inline feedback. Path input is session-only and cleared after
  a successful request.
- Parent native Open File and Open Folder choosers to the viewer. Returning
  without a selection now shows recovery guidance, including while viewing,
  without treating cancellation as a diagnosed portal failure.
- Unsupported formats no longer show a selected Unrated radio in the Rating
  menu. Page and icon navigation have at least 24px hit widths and heights.
- Separate the filename and status when an error has no displayed image facts.
- Add a real X11 close regression to CI using a synthetic JPEG. It checks
  Ctrl+Q and external window destruction with an unconfirmed rating and requires
  a clean exit, silent stderr, and unchanged source bytes.

## 0.7.3 - 2026-10-03

### Viewing controls

- Unsupported formats no longer show a persistent "Rating: JPEG only" badge.
  The rating menu keeps the capability explanation; JPEG rating state and errors
  remain visible.

- File now includes Exit (Quit viewr on macOS), with Ctrl+Q or Cmd+Q. Menu,
  shortcut, and window close share the same pending-write completion behavior.
- Interface type prefers installed platform fonts, including Segoe UI Variable
  on Windows, San Francisco on macOS, and modern Linux sans-serif fallbacks.
  Console prefers the installed monospace font. Bundled glyph fallbacks remain;
  fonts are read once, locally, with size and validity checks.
- Console uses a softer phosphor-green accent and text, quieter themed controls,
  a thinner collage selection outline, and smaller visible crop handles with
  unchanged drag targets.

- Fullscreen starts at Fit and enlarges small images to the available viewport.
  Returning to the window refits there. Actual Size still shows one source pixel
  per physical display pixel, and wheel zoom stays continuous from it.
- Windows uses compact, outlined open and closed hands at the display's DPI,
  replacing the identical four-way arrows returned for both native pan states.
- Corrected theme and inspection backgrounds that were being encoded to sRGB
  twice, making the canvas lighter than the specified color. Dark, Light,
  Console, and high-contrast backgrounds now match their palette values.
- The zoom percentage now opens Fit, Actual Size, Zoom In, and Zoom Out. It
  remains visible at the minimum window size, with a translated accessible name
  and keyboard activation.
- Panning keeps at least 32 logical pixels of each image axis reachable inside
  the area between docked panels, or the complete axis when it is smaller.
  Zoom, rotation, window resizing, and panel changes recheck these bounds.
- Image view now defaults to an open hand. Drag directly to pan, with a closed
  hand during the drag. Crop and Spot Heal keep their editing gestures; holding
  Space temporarily pans in either tool, including over crop handles.
- Dragging no longer primes a subsequent double-click Fit/Actual Size toggle.
  Moving from chrome into the image keeps the pan origin current, and releasing
  Space restores the active edit tool without continuing to pan.
- Docked chrome no longer causes the UI layer to claim the whole image canvas,
  which could swallow pan and wheel zoom before they reached the viewer.
- Help now lists mouse pan, wheel and trackpad zoom, double-click Fit/Actual Size,
  and Back/Forward side-button navigation in every bundled language. Shortcut
  text wraps so translated Help keeps Close reachable at the minimum window size.

### Storage and folder performance

- Fixed Windows folder scans that could reject an unchanged neighboring image
  after a legacy directory metadata probe. Scan and decode now use the same
  child identity and version evidence, including native change time when
  available, without weakening replacement or link checks.
- Opened regular directory entries with `FILE_READ_ATTRIBUTES | SYNCHRONIZE`
  instead of `FILE_GENERIC_READ` during folder scans, preventing unnecessary
  network data-read leases and locks on SMB shares.
- Replaced whole-file SHA-256 rehashing in the background coherence watch loop
  with native non-mutating identity and version checks, eliminating continuous
  network I/O saturation while viewing images on network shares.
- Preserved active background folder scans across file deletion instead of
  restarting the scan from file zero when moving a file to Trash.
- Bypassed full Windows Recycle Bin COM enumeration when trashing files located
  on remote UNC and mapped network shares where Recycle Bin is not supported.
- Updated top status position counter to display folder scan progress ("1 / ...")
  instead of an apparent single-item catalog ("1 / 1") while folder scanning is
  in flight.
- Added Win32 fallback in file version queries for volumes where FileBasicInfo is
  unsupported.
- Displayed active folder scan progress ("Reading folder..." and busy spinner) in
  both the top status bar and on the empty-state startup card when opening folders,
  providing immediate visual and screen-reader feedback while scanning large or
  slow network directories before initial images are presented.

### Dependency maintenance

- Updated the existing Trash, error-derivation, and CRC dependencies within their
  patch release lines. Both lockfiles, the offline Flatpak source map, and the
  third-party license inventory describe the same reviewed dependency versions.

## 0.7.2 - 2026-09-29

### Navigation and launch fallback

- Added an in-window Paste Path action and standard shortcut (Ctrl+V on
  Windows and Linux, Cmd+V on macOS) as a launch fallback on the empty-state
  card and under the File menu.
- On minimal desktop sessions or container environments where native file-chooser
  dialogs fail to present, users can paste a copied file or folder path directly.
- Path normalization handles plain filesystem paths, quoted paths, and `file://`
  or `file:///` URIs, verifying existence and opening the target file (with sibling
  folder browsing) or folder, or delivering polite, localized feedback when empty
  or missing.
- Control labels and notifications are cataloged across English, Spanish, French,
  and German.

## 0.7.1 - 2026-09-28

### Performance verification

- The explicit GUI probe now runs folder rating discovery on its synthetic
  corpus. Its report separates input preparation, background scanning, result
  application, and total elapsed time, so the 50,000-file gate can detect a
  stalled rating scan. The probe also measures source opening, both bounded
  header snapshots, and final identity verification within the worker.
- Folder rating discovery skips a redundant pathname stat before its final
  no-follow handle check. A three-run synthetic Windows gate measured roughly
  16 to 18 seconds per 50,000-file worker, down from roughly 24 seconds before
  the change. The probe also accepts an idle window completed by its deadline
  when event delivery is late.

### Installation

- The macOS and Linux installer now reports the retained backup location if an
  update fails and the operating system also prevents restoration. It no longer
  says the previous version was restored in that case.
- Reinstalling the same macOS or Linux release now refuses to replace a managed
  directory containing extra files, linked entries, or a changed ownership
  marker. Those files remain available for inspection.

## 0.7.0 - 2026-09-28

### Accessibility

- System appearance now follows supported operating-system high-contrast
  settings. Windows Text size and the GNOME desktop portal's text scaling
  factor enlarge the interface within the available window space. macOS
  Increase Contrast is supported; macOS has no system-wide AppKit text-size
  setting. Image pixels and image zoom remain unchanged.
- High-contrast palettes and menu shortcut hints use tested text and control
  colors. The Windows native accessibility smoke covers twelve large collage
  photos, keyboard paging, selection, and return to single-photo view.

### Large folders

- Folder rating discovery now avoids repeated pathname checks before reading
  each file. It still compares two header snapshots and verifies the accepted
  source at the end, while large folders settle sooner.

### Full-image collage

- Large camera photos no longer leave a 12-photo collage with only one visible
  image because their full decodes exhaust the cache. Each collage slot now gets
  a complete, color-correct display image sized for the available memory. Opening
  a selected photo still loads its full-resolution source.
- Entering the collage while a photo is still loading no longer lets its reduced
  collage preview replace the full-resolution single-photo image.
- Collage loading now overlaps at most two full photo decodes before reducing
  them to display size, lowering temporary memory use for very large groups.

## 0.6.5 - 2026-09-25

### Playtest feedback

- The top status now shows TIFF page identity (`Page 2 of 3`) and ICO icon
  identity (`Icon 4 of 4 · 256×256`) beside the folder position at every window
  width. Before, only Image Information showed which page or icon was on screen.
- When a requested image is missing and viewr opens another image from its
  folder, or a folder cannot be browsed fully, the explanation now stays in the
  top status until you navigate or open something else. It no longer vanishes
  after three seconds while the substituted image stays on screen.
- The rating status on formats viewr cannot rate, such as PNG, TIFF, and WebP,
  now reads `Rating: JPEG only` instead of `Rating: Unrated`.

## 0.6.4 - 2026-09-24

### Performance and navigation

- Culling rapidly through a folder no longer freezes or drops Delete commands.
  Browsing now proceeds immediately while a background move to Trash completes,
  and prefetched successor images can be deleted without waiting for presentation
  to settle.
- Speculative neighbor prefetch now prioritizes forward images in navigation order
  and decodes up to 3 upcoming photos ahead into the in-memory cache, keeping
  rapid review and deletion smooth. Navigation to a new index cancels superseded
  in-flight decode jobs so background workers and decoders focus on upcoming photos.
- Opening large folders no longer pauses the UI thread. The initial directory
  stamp for file coherence is taken on the background coherence thread rather
  than synchronously during image presentation.
- Folder membership reconciliation now indexes existing files by identity in
  O(1) time rather than performing a quadratic rename search across every item,
  and reuses borrowed paths instead of cloning path buffers across the catalog.

### Storage and filesystem

- Windows file identity queries now fall back to standard handle information
  when 128-bit file identifiers are unsupported. Photos and folders on network
  storage (NAS, SMB, CIFS, and non-NTFS volumes) open and decode reliably.
- Documentation and roadmap entries clarify that local network storage is
  accessed through standard operating-system file paths under viewr's zero-network
  application privacy model, and plan the transition of repository verification
  scripts to pure-Rust companion tooling.

## 0.6.3 - 2026-09-09

### Localization

- Crop, Save As, reload, and edit-presentation failure copy is now translated,
  including the wait reasons that block those actions. The attempted edit is a
  typed value, so an untranslatable English phrase cannot be passed in.
- Image Information, folder sort, top-chrome busy status, Update, and Save As
  overwrite confirmation follow the selected language, including Capture,
  Source Privacy, Export Privacy, and page or animation stepping names.

## 0.6.2 - 2026-09-09

### Localization

- The first-run card, the opening and failed-open status line, the Retry
  control, and the complete About shortcut list are now translated into Spanish,
  French, and German instead of staying English while the menus changed
  language. A file name is substituted after translation, so each language
  places it where its grammar needs it.
- Every Trash, permanent-delete, and restore message is now translated,
  including the confirmation dialog, its buttons, progress status, failure
  copy, and recovery guidance. Counts and file names are placed by each
  language rather than appended in English word order. A permanent-delete
  confirmation is now recognized in the language it was shown in.
- Dock disclosure controls, panel position and image background choices, the
  rating menu and its filter, every rating status and unavailable reason, and
  Undo Trash are translated, and so are the accessible names a screen reader
  announces for them.
- The "wait for the folder scan to finish" family of messages is translated.
  Each language owns the whole sentence rather than receiving English word
  order, and the attempted action is now a typed value, so an untranslatable
  English phrase cannot be passed in.
- Rating write failures and the loss of the details worker are translated, so
  the message that says whether a file was changed is in the reader's language.
- Interface copy that is missing from the language catalog now fails the build
  rather than rendering English in every language, and the empty-state card and
  status line share one owner so the same sentence cannot drift apart.
- About now names the collage, matching the rest of the interface, instead of
  calling it a mosaic. The German name for the full-image collage no longer
  reads as "fullscreen collage".

### Product quality

- Culling a folder no longer stalls after a few Delete presses. A later folder
  membership refresh keeps the open catalog, ratings, filter, Undo scope, and
  already-decoded neighbors instead of treating the folder as a new open. That
  refresh no longer takes the exclusive folder-scan lock, so Delete and
  navigation do not freeze behind "Wait for the folder scan to finish". The
  folder counter drops as soon as Delete is accepted, instead of waiting for
  the operating-system Trash move. A sibling scan that cannot match the
  current file no longer collapses a populated folder to a one-item playlist.
  Opening a file now keeps a one-item catalog while siblings are enumerated, so
  Delete during that scan cannot blank the window and then reinstall the trashed
  file. Deleting that opened file before the sibling list arrives still installs
  the remaining files instead of leaving an empty window. Collage no longer
  rebuilds unchanged pages after a membership refresh, and Delete in collage
  moves the focused ready photo to Trash. A membership refresh no longer puts a
  trashed file back or collapses the folder when the refresh fails. An external
  delete still keeps the last good frame on screen.
  Speculative neighbor and filmstrip work wait until the selected image is on
  screen, and files already accepted for Trash are not decoded again behind the
  image the user is looking at. Collage Delete of the photo you opened stays in
  the group instead of jumping back to single-photo view. Shift+Delete
  permanently deletes the focused ready photo after confirmation, and U still
  restores. A failed move puts that photo back on the current collage page.

## 0.6.1 - 2026-09-02

### Product quality

- Moving the displayed image to Trash, or permanently deleting it after
  confirmation, now begins presenting the surviving neighbor as soon as the
  background file operation is accepted. Large folders no longer keep the
  deleted image on screen while the operating system finishes the file action.
- Repeated Delete presses now accept each fully presented image into a bounded
  queue and advance immediately while one serialized platform Trash worker
  drains the requests. A still-loading image is never deleted and now receives
  an explicit wait reason instead of appearing to ignore the shortcut.
- Added a persisted System language preference with bundled offline English,
  Spanish, French, and German catalogs. Primary menus, Preferences, file and
  folder entry points, crop controls, and main panel headings switch live.
- Reworked the compact Tools glyphs into directional rotate arcs, mirrored
  shapes for horizontal and vertical flip, a conventional crop mark, and a
  bandage-style Spot Heal symbol while preserving exact accessible names.
- Folder browsing defaults to the most recently modified image first. File >
  Preferences and View > Folder Sort can make natural filename order the saved
  default while preserving selection, ratings, and the active rating filter. The
  UI explains that current viewr association launches provide the selected file
  but not the manager's current folder sort.
- Reduced full-image collage groups from 24 photos to 12 so each complete image
  remains useful while reviewing a folder. Page Up and Page Down still traverse
  every group.
- Routine outcome notices such as Moved to Trash now use the top status area
  instead of covering the bottom of the photo. Immersive fullscreen and the
  full-image collage retain a compact transient overlay because chrome is hidden.
- Spot Heal success now says that the repaired pixels are in memory and directs
  the user to Save As. A quiet top-chrome cue preserves that boundary, and a
  successful export explicitly confirms when the saved copy contains edited
  pixels.
- Added File > Default Image Viewer, an opt-in guide for choosing viewr per file
  type. It opens Windows Default Apps, provides Linux PNG and JPEG commands, and
  explains the native Finder flow on macOS. Installation and startup still never
  change file associations.

### Documentation

- Reworked the roadmap and publishing guide around explicit prerequisite gates,
  candidate identity, version update points, and ordered v0.7 next steps. Planning
  now excludes calendar forecasts and duration estimates while retaining actual
  release dates as history.
- Reduced the README interface gallery to one compact Dark capture so the photo
  remains the focus. The PNG is programmatically limited to viewr application
  content.
- Added a focused localization guide covering bundled catalogs, platform locale
  resolution, persistence, English fallback, contribution rules, and remaining
  review work.

## 0.6.0 - 2026-08-29

### Release evidence

- The representative-hardware product-quality matrix defined in
  `docs/PRODUCT-QUALITY.md` was not completed for this release. No Windows,
  macOS, or Linux acceptance row and none of the eight performance reports were
  recorded. The tag was published on the automated gates alone, and the matrix
  remains open work carried into v0.7.0. The release notes state this limit for
  anyone installing the archives.

### Product quality

- Fullscreen is immersive: persistent chrome hides and the photo uses the whole
  window. `F` and `F11` toggle it. Escape closes a context menu, then cancels
  crop, then leaves Spot Heal, then leaves the full-image collage, then exits
  fullscreen. Spot Heal still docks its inspector while it is active.
- Added View > Full-Image Collage, Up, and `Shift+G`, a dense view of up to 24
  complete, uncropped photos from the active rating projection. Actual photo
  aspect ratios define justified rows with narrow gutters instead of equal blank
  cells. It uses ordinary full decodes, output color normalization, and native
  mipmapped GPU textures, not Folder Previews thumbnails or a durable album cache.
  A collage tile may enlarge a complete small source to use its assigned space;
  single-photo Fit remains capped at actual size.
  Left and Right select; Down, Enter, or click opens; and Page Up or Page Down
  changes groups. Current plus neighbor decoded pixels stay within 256 MiB; when
  a group cannot fit, fewer full photos reflow with an explicit status.
- Space tap fits without clearing rotation, flip, or crop. Pan requires holding
  Space; the resting cursor over the photo is an arrow. Key auto-repeat is
  limited to continuous navigation, Crop nudging, page or frame stepping, and
  zoom, so dialogs, toggles, transforms, Escape, reload, delete, and history
  commands run once per press. Holding Escape cannot cascade through several
  overlays, tools, filters, or fullscreen states, and a widget menu consumes its
  own Escape without also changing the active viewer tool.
- Folder browsing continues while a replacement decode is in flight. The last
  good frame stays until the newly selected image is ready.
- If a selected folder sibling disappears before it can be presented, viewr now
  confirms the absence, removes the stale entry, and advances deterministically.
  If no installed sibling remains, it rescans the parent and opens the first
  surviving image while retaining the last good frame. A missing file that is
  already presented keeps the existing durable file-coherence recovery instead.
  Empty playlists no longer invent a `1 / 1` catalog position or masquerade as
  a rating filter that Escape can clear. Missing-file Retry preserves its parent
  scan recovery until presentation or a concrete non-missing decode error.
- A lost foreground decode result channel now ends the loading state with a
  durable, path-free Retry error while retaining any last good frame.
- Decode failures are one unprefixed sentence. A toast is reserved for the
  last-good-frame case. The first-run card names Open File, Open Folder, and drop
  in one spoken sentence.
- View exposes Play/Pause for GIF, WebP, and APNG. Image Information and the
  Update modal keep Close reachable on the 640 by 480 minimum window. ICO
  identity includes pixel size. Extra mouse buttons step the folder.
- File decode uses extra cores: `logical CPUs minus one`, at least two and at
  most six, so prefetch and the current image are not stuck behind a dual-decoder
  gate on a typical desktop. Foreground opens still outrank speculative work.
  Folder rating discovery uses the same cap for independent JPEG header reads and
  keeps playlist order. The 256 MiB neighbor cache and four-job prefetch bound
  are unchanged.
- An empty rating filter recovers from the keyboard: Escape, Left, and Right show
  all images. Opening a file shows Reading folder... while siblings are scanned.
  `G` explains when Folder Previews need more than one image. Spot Heal Undo and
  Redo quote the same shortcuts as Edit and now work while the idle tool remains
  open. A collected or processing stroke disables history and Refresh Source,
  and Refresh Source reports why it cannot run instead of silently discarding a
  new stroke. Bare `U` does not restore Trash while the tool is open. `J` now
  observes the same in-progress and failed-load blockers as pointer controls.
  Automatic folder-browse failures name Open Folder. Menus and accessible
  controls now disable rating, delete, history, and unavailable transform actions
  under the same folder, source-verification, edit, and worker owners enforced by
  keyboard dispatch. Rotate and flip remain available inside an idle Crop
  selection, where the crop geometry follows the transform, but a live crop drag
  remains exclusive. Save As requires that visible Crop selection to be applied
  or canceled, so export cannot silently omit it. Crop and Spot Heal wait for
  folder scanning and Open With verification before starting, and switching
  tools cannot discard a live heal stroke. A Spot Heal stroke and Refresh Source
  now use the same complete foreground-work preflight as edit history, and radius
  and feather stay fixed while a stroke is being collected. Filmstrip controls
  reflect the same browse blockers as keyboard navigation. Refresh Source is
  disabled when no distinct alternate patch exists. Manual and watcher-driven
  reload wait for folder rating discovery as well as an active rating write, so
  an older scan cannot overwrite freshly reloaded metadata. A rating write also
  waits for folder rating discovery, so a stale scan result cannot replace the
  newly committed in-memory value. The first-write disclosure remains bound to
  the selected and presented source: browsing or reloading cancels stale intent,
  confirmation repeats the complete foreground-work preflight, and every modal
  that opens during action dispatch owns the rest of that action batch.
  Explicit file, folder, and filmstrip browsing cancel superseded Open With
  verification before a native chooser can appear later.
- JPEG rating writes work on macOS and Linux as well as Windows. The Unix path
  copies the accepted source, rewrites the bounded header, preserves mode, and
  replaces the pathname only after verification. A same-directory hard link
  retains the exact original through post-write verification. Extra hard links
  stay read-only.
- The v0.6 manual matrix now uses stable check identifiers and binds Windows,
  macOS, and Linux records to the checksummed archives from one non-publishing
  candidate workflow run. The gate rejects incomplete, placeholder,
  mixed-provenance, or failing records, verifies the successful manual workflow
  run and candidate commit through GitHub CLI, and hashes the downloaded archives
  and sidecars against every platform record. Manual candidate runs now retain a
  fifth, non-published artifact containing the deterministic synthetic browse,
  editing, failure, animation, page, and visual fixtures used by all three
  platforms. A canonical per-file checksum manifest binds those shared fixture
  bytes into every platform record. Manual candidate artifacts use uncompressed
  ZIPs so their remote metadata provides a useful pre-download size bound.
- The evidence gate now binds records and their directory to v0.6.0, rejects
  generic observations and high-severity exceptions, requires representative
  platform metadata, and requires complete numeric candidate-binary performance
  evidence. It freshly downloads the recorded workflow run, canonically verifies
  all four archives, and binds the complete eight-session performance report set
  to the archived executables. Recovery states that cannot be safely injected
  through a production archive are named candidate-wide automated prerequisites
  instead of vague hardware steps.
- The GUI performance gate can write a non-overwriting, path-free JSON record
  containing both tested executable SHA-256 values, sanitized renderer controls,
  the actual wgpu adapter selected by every raw run, enforced budgets, exact
  folder growth, numeric summary, and pass or fail state. It runs private copies
  of the verified executable pair and rejects byte or adapter changes. The CI
  software-GL presentation probe parses the same exact report schema and requires
  viewr's actual adapter to be an identified OpenGL software renderer.
- Performance summaries and budget enforcement use the slower small-folder or
  large-folder median for window and first-pixel timing, plus the worst navigation
  and idle redraw result across every retained run. The evidence validator
  independently recomputes the same envelope, so a slow or noisy non-small run
  cannot be omitted while the report still passes.
- Release archives now include the product-quality matrix linked by their
  documentation index and the reviewed release notes matching the workspace
  version.
- Help > About viewr lists the grouped shortcut catalog instead of a truncated
  line. Pages (`[` / `]`), reload (`F5`), panels (`T` `G` `I`), Space-to-fit,
  fullscreen (`F` / `F11`), Escape, Save As, and Undo Trash are visible. On a
  short window the body scrolls so Close stays reachable.
- Direct decoder tests cover GIF, animated WebP, and APNG through viewr's own
  animation path. UI tests cover animation controls, stable empty, opening, and
  error-card geometry, complete About identity and privacy content, Escape, and
  modal input suppression.
- README essential controls match the event-loop keys. `A` / `D` are not
  navigation shortcuts.

### Documentation

- README now presents ratings, rotation, crop, bounded Spot Heal, Save As, and
  conversion as intentional viewer tools. Deeper work stays with an editor
  chosen through native Open With, without a catalog or subscription.
- The sandbox plan now matches the v0.5 format contract: optional AVIF and HEIC
  remain isolated worker formats, while Camera RAW is explicitly deferred from
  1.0.
- The release procedure now requires reviewed release notes in the candidate
  commit before the annotated tag, matching the publishing workflow's enforced
  order.
- Candidate preparation now keeps v0.5.0 as the truthful public install target
  until v0.6.0 is tagged, while the application and packaged candidate surfaces
  use 0.6.0. Only completed evidence, the release date, and public immutable-link
  status updates are allowed after hardware testing without resetting the
  candidate.
- The source-install guide now includes the canonical target-specific commands to
  build and independently verify a local release archive, matching the path
  referenced by the verification guide.
- README now shows current application-window-only captures of both Dark and
  Console appearances using the same path-safe demonstration image. Both PNGs
  are validated and included in every release archive.

### Maintenance

- GitHub Actions use current immutable revisions. Fuzz corpus caching now runs
  on the supported Node.js 24 action runtime instead of GitHub's compatibility
  fallback for the retired Node.js 20 runtime.

## 0.5.0 - 2026-08-20

### Formats

- Multi-page TIFF and multi-size ICO expose bounded, identifiable page
  navigation. Documents never auto-play. `[` and `]` plus Image Information and
  View step one page without wrapping. TIFF identity is Page N of M. ICO
  identity is Icon N of M plus pixel size, starting on the already-presented
  largest still. An in-progress crop or Spot Heal refuses a page change.
  Animated GIF, WebP, and APNG use the same previous/next step while paused.
- Camera RAW is explicitly deferred from 1.0. Listed RAW extensions still
  produce the documented worker error. The reserved `raw` feature does not
  decode.

## 0.4.0 - 2026-08-19

### File coherence

- A session watcher observes the current file and its folder without writing
  history. External replacement reloads when crop, heal, rotate, and flip are
  idle, and asks for F5 when a silent reload would destroy those edits. A
  missing path keeps the last good frame with a durable status. A rename
  follows the same object in the folder list. Noisy events collapse to one
  visible change. The F5 reminder no longer claims an external app opened the
  file when the change came from disk.
- Open With uses a native user-mediated chooser on Windows, macOS, and Linux.
  It still verifies the accepted source first, never builds a shell command,
  and never launches a default application silently.

## 0.3.0 - 2026-08-19

### Fixed

- A first-open decode failure no longer claims the previous image remains
  visible when the canvas is empty. Retry stays available.

### Color

- Unmanaged Windows-legacy and real X11 convert working sRGB into the admitted
  display ICC at GPU upload and refresh that conversion when the window changes
  monitor. Managed compositors stay tagged sRGB so their transform is not
  applied twice. Image Information reports operating-system managed, applied,
  or fallback sRGB. Display-destination reference vectors for sRGB, Display P3,
  and Adobe RGB are derived from the published matrices and transfer functions.

## 0.2.0 - 2026-08-18

### Changed

- A source smaller than the viewport rests at actual size. Fit scaled every
  image to fill the window, so a 64 by 64 image opened at 812 percent and was
  presented as a soft interpolated wall rather than a small image. Fit now stops
  at one source pixel per physical display pixel, the same 100 percent the zoom
  readout reports. A larger image still shrinks to fit, and enlarging a small one
  is an explicit zoom.

### Reliability

- The v0.2.0 reliability architecture milestone is closed. Background details,
  animation, crop, Save As, folder scans, thumbnails, and prefetch each have one
  bounded event-loop-owned job; stale work cannot mutate a newer selection or
  edit; failure paths are observable and recoverable, including a decode worker
  that dies; native glue is limited to five named integration surfaces; race
  contracts are tested; and owned-logic line coverage is 90.59 percent against
  an 85 percent floor.

## 0.1.5 - 2026-08-17

### Fixed

- A malformed JPEG XL file can no longer terminate the viewer. Frame
  composition clips each channel's region against the output region, and a
  hostile stream could clip a channel to zero area, after which the decoder
  borrowed a zero-width buffer and panicked. Because release builds abort on
  panic and JPEG XL decodes in process, opening one such file ended the process
  instead of reporting a decode error. Compositing an empty region is now
  skipped, which is what it already meant. viewr's own fuzzing gate found this
  before release; it was not reported in the wild, and no other format is
  affected.
- A folder handed to viewr from outside the window opens that folder. `viewr
  help` documents that a folder opens its first naturally sorted image, and the
  empty-state card offers Open Folder, but a folder passed on the command line
  reached the decoder instead of the folder scan and reported that the image
  source must be a regular file. The path is now classified once, and a
  directory starts the same browse the Open Folder button starts. The command
  line, a drop on the window, a desktop Open With, and the macOS open-file event
  all share that decision. A path that does not exist is still opened as a file,
  so the error keeps naming the missing file.
- The menu bar reads as one bar. The five menu titles sat 22 logical pixels
  apart, which reads as five separate controls. Titles now carry 8 points of
  padding on each side and nothing between them, so they sit about 16 pixels
  apart and neighboring highlights meet rather than leaving a dead seam for a
  pointer crossing an open menu bar. The reading strip on the right sets its own
  separation and keeps its 8px gaps.

### Changed

- A decode worker that dies is reported instead of waited on. Each
  replace-latest decode queue now closes when its last worker stops, including a
  worker that unwinds. Previously only the image preview queue did, so a worker
  lost on the foreground decode or current-image details queue left its queue
  accepting work that no thread would ever run, and the operation stayed busy
  with nothing to report. Scheduling now fails with a named message. A queue
  served by several workers still survives losing one of them. Release builds
  continue not to claim general recovery from an in-process thread panic.
- The Windows accessibility smoke test treats its UI Automation focus call as
  the advisory hint it was always documented to be. Native key delivery and each
  caller's semantic assertion remain the gates.

## 0.1.4 - 2026-08-17

### Fixed

- The first window fits the monitor it opens on. viewr asked for a 1000 by 720
  logical window on every display, so on a small screen with a taskbar, dock, or
  panel the window was placed with its lower edge behind that furniture and the
  bottom of the interface could not be read or clicked. The requested size is now
  bounded by the monitor, at most 90 percent of its logical width and 70 percent
  of its height and never below the 640 by 480 minimum, and the window is placed
  5 percent of the monitor height below its top edge, so the bottom fifth of the
  screen stays free for the furniture. Larger displays keep the same size, no
  window changes size while an image loads, and Wayland, which does not accept
  client placement, still gets the bounded size.

### Changed

- The typed error set is inside the measured coverage floor rather than excluded
  from it, and every launch category it reports has a direct test. The remaining
  whole-file coverage exclusions are exactly the native integration surfaces:
  the winit event loop, the wgpu device, the worker sandbox and its process
  limits, and the two binary entry points.

## 0.1.3 - 2026-08-16

### Fixed

- viewr can present through OpenGL again on hosts with no Vulkan driver. The
  display connection is now handed to the wgpu instance, which the GL backend
  requires: without it that backend selects a surfaceless platform and then
  reports every window surface as incompatible, so a session whose only working
  renderer is software Mesa could never open a window. CI proves the OpenGL path
  end to end by presenting a frame on a virtual X session with `WGPU_BACKEND=gl`.
- A Vulkan loader with no driver behind it no longer counts as a graphics
  runtime. `doctor` reports it as a loader without a driver, and a host in that
  state now fails with the packages that actually move the failure instead of
  being told its display is at fault one package too early.

### Documentation

- The installation guide states that the Vulkan loader is packaged separately
  from every driver, and how `viewr doctor` reports that state.

## 0.1.2 - 2026-08-15

### Fixed

- A stale `WAYLAND_DISPLAY` no longer blocks a working X11 session. viewr now
  resolves the backend itself: a Wayland variable whose compositor socket does
  not exist is not a session, so the X server named by `DISPLAY` runs instead of
  winit binding Wayland and failing. The event loop is pinned to the resolved
  backend, and `doctor` reports the same resolution the launch uses.
- A platform error that refuses the event loop is reported as one packaged
  sentence. Dependency errors embed the source path of the machine that built
  viewr, which meant nothing to the reader and looked like an unfinished build.
  The sentence is kept and the path is dropped.
- GPU failure advice no longer recommends packages that are already installed.
  viewr renders through Vulkan or OpenGL, and its OpenGL backend reaches Mesa
  through EGL, so `libgl1-mesa-dri` alone never fixed the failure. The message
  now distinguishes a host with no graphics runtime, which names `libEGL` and
  Vulkan packages per distribution, from a host that has one and still cannot
  present, which points at the session instead.
- `viewr doctor` reports both graphics runtimes and fails when a desktop session
  has neither, because no GPU surface can be created there. Headless hosts stay
  green so installers and CI keep working.
- The last line of a passing `doctor` no longer reads as proof that viewer works.
  It states that no window was opened and names the command that proves it.

### Documentation

- The installation guide lists the graphics runtimes viewr renders through, with
  the package per distribution, and corrects the earlier claim that Mesa's DRI
  drivers alone are enough. It also documents the stale-`WAYLAND_DISPLAY` rule.
- The decode worker is described as printing a short explanation rather than one
  line, matching what it prints.

## 0.1.1 - 2026-08-15

### Security

- Updated the transitive `webbrowser` dependency to 1.2.2, which fixes
  `RUSTSEC-2026-0257`: earlier versions substituted a URL into the `BROWSER`
  template before tokenizing it, so a URL containing spaces could add browser
  arguments. viewr has no HTTP or TLS client and this dependency arrives through
  the egui hyperlink path, but the advisory floor is enforced rather than
  waived. Removing it also converged the macOS `core-foundation` line, so its
  duplicate-version baseline entry is gone rather than left stale.
- Filmstrip labels, status filenames, Image Information basenames, and thumbnail
  texture names now use the same privacy-safe filename helper. Full directory
  paths no longer enter display chrome or in-process texture debug names.

### Performance

- Delete feels closer to ordinary navigation: Trash no longer lists the whole
  system Trash before the move just to prepare Undo, and after a successful move
  the next image reuses any already-prefetched decode instead of clearing the
  entire neighbor cache first. Exact Undo still binds a receipt after the move
  when the platform can prove it.

### Fixed

- A launch that never produces a window now reports why and exits non-zero. A
  failed GPU surface or window creation prints one actionable message on
  standard error instead of logging only under `RUST_LOG` and exiting 0.
- Linux launches check the keyboard and display libraries the windowing backend
  loads at run time. A missing library prints its soname and the package name
  for Debian, Ubuntu, Fedora, RHEL, and Arch, then exits non-zero, instead of
  aborting inside the dynamic loader. A launch with no desktop session says so.
- `viewr doctor` reports window presentation as its own section: the detected
  session, the libraries it needs, and an explicit note that a GPU surface is
  proven only when viewr opens a window. A session that cannot load its
  windowing libraries is now a critical failure rather than a green report.
- `--help` and `-h` are reserved on every subcommand. `viewr doctor --help`,
  `viewr benchmark --help`, `viewr open --help`, `viewr update --help`, and
  `viewr performance-probe --help` print help for that command instead of
  running it, failing on a directory, or opening the GUI on the literal flag.
  `viewr help <command>` prints the same screens.
- An unknown first word that is not an existing path, and does not look like
  one, reports `'word' is not a viewr command` and exits 2 instead of starting
  the GUI on a typo. Files, folders, and Open With handoffs are unchanged.
- Subcommands reject arguments they do not accept, so `viewr doctor --verbose`
  and `viewr benchmark --fast` no longer run as if the argument were absent.
- Running `viewr-decode` by hand no longer hangs waiting for a protocol frame
  that will never arrive. `--help`, `--version`, any argument, or an interactive
  terminal prints a short explanation that viewr starts this worker, then exits.
- The Unix installer prints the `viewr doctor` report when the staged binaries
  fail it, so the missing desktop library is visible rather than swallowed.
- Help examples use the path separator of the platform reading them.
- Finishing Trash no longer forces navigation when the user already moved to
  another surviving image while the move ran. The playlist still drops the
  deleted path, but the current selection is preserved when it was not removed.
- Delete no longer flashes a second busy toast on top of the top-bar spinner
  status. In-progress Trash uses the persistent operation status; outcome toasts
  still report success or failure.

### Changed

- Owned-logic line coverage remeasured under the CI `cargo-llvm-cov` contract at
  90.18 percent (above the 85 percent floor) after the eighth pure-seam step.
  Whole-file exclusions for event-loop, GPU, sandbox, and entry surfaces remain
  explicit debt rather than silent gaps.
- Appearance save failure copy and path-free texture cache ids moved into the
  covered `theme` and `prefetch` modules. User-visible behavior is unchanged.
- Reliability architecture continues for v0.2: generation-tagged work currency,
  folder-scan entry dispositions, edit and curation recovery copy, permanent-
  delete confirmation policy, prefetch destination routing, filter source-
  change gates, rating write and auxiliary disconnect guidance, concurrent work
  preflight, crop recovery, and keyboard routing now live in pure seams
  (`work_currency`, `entry_state`, `edit_state`, `curation_state`, `prefetch`,
  `playlist`, `rating_state`, `current_work`, `crop_state`, `keyboard_route`).
  The application remains the sole worker, playlist, toast, dialog, and
  UI-dispatch owner. User-visible behavior is unchanged.
- The third-party license inventory is plain text (`THIRD_PARTY_LICENSES.txt`)
  instead of HTML. CI still regenerates it offline from the locked release graph
  and compares the inventory by meaning. No application runtime change.
- Windows accessibility smoke expands nested View and Edit submenus more
  reliably: it opens the parent menu only when closed (so a second Invoke cannot
  toggle it shut), expands nested rows with ExpandCollapse, a pointer click on
  the row, Invoke, and focused Right Arrow, and double-Escapes before the
  File-menu reset between attempts.
- Save As lifecycle policy now lives in a 100 percent line-covered private seam.
  Start blockers, folder-scan save gates, terminal close disposition, and app
  close wait coordination are exhaustive pure transitions. The application
  remains the sole destination, worker, image, dialog, and close-application
  owner. User-visible behavior is unchanged.
- Rating lifecycle policy now lives in a 100 percent line-covered private seam.
  Presented state, indeterminate-recovery handling, filter discovery scheduling,
  terminal writer reconciliation, and deferred-close decisions are exhaustive
  pure transitions. The application remains the sole accepted-source, path,
  worker, disclosure, playlist, visible-recovery, UI-dispatch, and close owner.
  User-visible behavior is unchanged.
- Curation lifecycle policy now lives in a 100 percent line-covered private seam.
  Trash, permanent-delete, and restore recovery priority, fixed guidance,
  operation status, count grammar, and deferred-close decisions are exhaustive
  pure transitions, while the application remains the sole worker, path, receipt,
  playlist, and visible-recovery owner. User-visible behavior is unchanged.
- CI now runs the exact locked, all-target formatting, Clippy, test, and build
  contract documented for contributors, with documentation tests kept as a
  separate explicit gate.
- Windows native accessibility automation now closes an unsuccessfully expanded
  View submenu before retrying it, so each attempt starts from a known menu state
  while retaining the exact accessible-child assertions. If UI Automation Invoke
  leaves the submenu unpublished, the retry focuses that exact accessible item
  and uses the conventional Right Arrow expansion before checking the child
  again. Focused shortcut checks prefer `SendInput` and use a native queued-key
  fallback only when the runner denies foreground ownership; every key remains
  verified through the resulting accessible application state. UI Automation
  focus on the live application root or a submenu node is a best-effort hint when
  Windows rejects `SetFocus`; stale elements and unexpected failures still abort
  the attempt.
- Dependency policy now denies every unreviewed duplicate crate version against
  an exact, rationale-backed transitive baseline. Both workspace lockfiles must
  pass cargo-deny without unexplained warnings.
- Current-image details, animation discovery, and rating observation now return
  through a tested single-result owner with a one-item channel. Replaced work
  cannot publish, exact path and generation identity gate every result, and a
  closed completion endpoint wakes the event loop, clears busy state, and exposes
  explicit restart guidance instead of failing silently or promising that an
  unsupervised executor can recover in place.
- Save As now uses the same bounded, consuming completion contract instead of an
  unbounded result channel. Closing viewr waits for the captured output
  transaction to finish successfully, including the defensive case where Trash
  reconciliation is also active. Failure keeps the window open so its result is
  visible, while a lost completion clears busy state, persistently blocks another
  export, and requires restart. Rating replacement and Save As cannot overlap.
  Save completion changes only status for its captured snapshot and cannot mutate
  a newer foreground image.
- Full-resolution crop now uses the bounded, consuming completion owner instead
  of an unbounded result channel. Source replacement signals cooperative
  cancellation and drops ownership so late pixels cannot publish. Exact
  generation, selected path, presented path, and decoded-allocation checks still
  gate recovery and presentation. A normal computation failure restores the
  selection for direct retry, while unexpected completion loss clears busy state,
  keeps Cancel Crop available, persistently blocks another crop, and requires a
  restart without claiming in-process thread recovery.
- Over-limit display preview preparation now uses the bounded, consuming
  completion owner instead of an unbounded result channel. The event loop retains
  exact path, generation, presentation kind, source, and crop recovery context;
  replacing the owner rejects late publication. Typed preparation failures remain
  retryable. The presentation queue closes and drops pending work if its worker
  exits, so replacing an owner cannot hide executor loss or strand the next job.
  Unexpected executor loss clears busy state, restores a current crop selection
  when possible, disables misleading retry only for the affected load, leaves
  later ordinary decode failures retryable, and does not globally disable
  otherwise-ready viewing or export actions. Work that needs the lost preview
  executor remains blocked until restart.
- Filmstrip thumbnails now use a tested event-loop-owned schedule capped at nine
  active jobs instead of an unbounded shared result channel. Exact generation and
  visible-window checks reject stale uploads, while thumbnail workers return only
  validated sRGB pixels or path-free failure categories. Executor saturation
  remains retryable without a redraw loop. A failed or disconnected visible path
  keeps its placeholder without being decoded repeatedly, then becomes eligible
  after leaving the visible window or after an explicit generation reset.
- Neighbor prefetch now gives each accepted speculative decode one bounded,
  event-loop-owned result endpoint instead of sharing an unbounded result channel.
  At most four owners exist across current and cancelled generations. Exact owner
  context rejects stale pixels, a successful foreground open cancels and wins over
  same-path work, and accepted completion loss is observable. Queue rejection
  owns nothing and remains retryable without a wake loop. Worker diagnostics use
  stable path-free categories while terminal suppression and the five-entry,
  256 MiB decoded cache policy remain unchanged.
- Folder scanning now has one consuming completion owner, cooperative replacement
  cancellation during enumeration and natural sorting, an explicit 100,000-image
  ceiling, and a 64 MiB cumulative encoded-path budget. Oversized folders fail
  visibly without installing a truncated playlist; opening one selected image
  still succeeds as a one-item playlist. A lost worker endpoint clears busy state
  and follows a fixed recovery path. Enumeration and nonblocking child opens are
  bound to one retained directory handle, and automatic entries carry exact
  identity-plus-version provenance through foreground decode, prefetch,
  thumbnails, ratings, Trash restore, and explicit F5 refresh. Decode and rating
  results are discarded if their accepted object changes before publication.
  Markable accepted sources also retain their selected pathname in memory and
  reopen it without following its final component during version checks. This
  catches pathname replacement even when a Windows retained handle reports
  unchanged cached timestamps. Windows accepted sources also keep a SHA-256
  content witness only in memory, so an in-place rewrite is rejected even when
  its length and writable timestamp fields are restored. Source acceptance
  rejects encoded files above the shared 512 MiB limit before hashing, and
  superseded decode work stops between fixed 64 KiB witness chunks. Folder
  rating discovery uses a separate read-only native-version seam, reads at most
  the 16 MiB JPEG header twice, compares the exact bytes consumed as well as the
  parsed result, stops between segments, and cannot authorize writes. Two
  different malformed or non-JPEG headers can no longer appear stable merely
  because parsing returned the same error category.
- The restored-provenance regression now changes an explicit modification-time
  field instead of assuming every filesystem reports a version change for an
  immediate rename round trip.
- Full Windows source-content comparisons now run only in owned background work.
  Windows Open With uses one generation-cancellable verification job before the
  native chooser. Trash and permanent delete use the existing single curation
  worker for final strong validation and the platform operation, while restored
  rating and provenance evidence is prepared on that same worker. The event loop
  remains the only playlist and Undo owner. Conflicting mutations wait, ordinary
  navigation cancels Open With verification and every strong content comparison
  in the replace-latest animation, details, and rating task. Indeterminate Trash
  or permanent delete explicitly requires closing and reopening viewr, and a
  failed or partial curation result cancels deferred close so the result remains
  visible.
- Save As now binds metadata retention to serialized reads from the accepted
  source handle that supplied the displayed pixels and rejects length,
  modification-time, or operating-system change-time differences around
  extraction. It retains the canonical parent identity plus destination absence
  or an exact native identity and version after the native dialog. The event-loop
  destination capability exposes no reader, performs no content hash, and does
  not inherit the encoded-source size ceiling; the worker retains every
  source-byte and output-transaction check.
  Every captured existing file now receives an app-owned overwrite prompt whose
  consent is revalidated against that exact object. Its copy accurately describes
  the final identity recheck without overstating the documented pathname race.
  The prompt exclusively owns
  pointer, keyboard, and assistive-technology actions. An operating-system open,
  dropped file, completed explicit folder open, or rating-filter result that
  replaces or clears the source cancels it before changing source. Save As cannot
  begin while an explicit folder open is still being scanned. Save As then rejects
  a changed parent, created destination, replacement, source alias, or in-place
  rewrite before commit. Handle identity
  comparison also covers a
  directly selected symlink target independently of mutation eligibility. Pixel
  encoding and EXIF insertion use the retained temporary handle, whose pathname
  identity is checked before commit. An absent destination uses a no-clobber
  install so a file created after confirmation is preserved. Default metadata
  stripping remains intact.
- SVG rendering now rejects embedded raster resources and external image hrefs
  explicitly, preventing selected markup from reading another local image or
  bypassing its input budget. Gzip-compressed SVG and document type declarations
  are rejected before parser expansion. Markup depth, element count, cumulative
  attribute count and bytes, and live opacity-layer memory are bounded before
  raster allocation. Marker and `use`
  expansion are disabled, while cumulative path geometry has byte and token
  ceilings. Stylesheets, inline styles, text references, gradients, strokes, and features
  with unbounded renderer scratch space are rejected explicitly. Parsed nodes,
  path segments, tiled edge work, and cumulative painted area are also bounded.
  Solid-filled vector shapes, bounded paths, and bounded opacity groups remain
  supported.
- The reviewed JPEG XL patches now require exact zero-reserved 12-byte CICP tags,
  round-trip PQ and HLG CICP transfer evidence,
  require an executable AVX2-plus-FMA dispatch predicate before AVX2 color
  conversion, preserve the first parallel transform error, and publish a terminal
  render state after composition failure. Previously
  vacuous PQ vector tests now exercise the optimized upstream paths against
  explicit accuracy bounds, and both patched vendor crates are workspace-tested.
- Python CI now lints and format-checks the complete `scripts/` tree so new owned
  tooling cannot silently fall outside the gate.
- Manual release workflow runs are inspection-only at the executable job gate;
  only a tag push can receive the write-enabled publication path.
- Dock layout and menu presentation now come from one covered, immutable chrome
  model rather than paint-time policy spread across the event loop and UI. One
  captured dock snapshot drives both image-safe viewport insets and visible
  panels. Shared tool controls now publish consistent readiness, selected state,
  labels, shortcuts, and accessibility semantics across menus, context actions,
  and docks, while active Spot Heal remains closable during conflicting work or
  after opening an image that exceeds the GPU edit limit.
- The egui and AccessKit UI adapter is now included in the enforced 85 percent
  logic-coverage floor. The remaining whole-file exclusions are exact-path scoped,
  so this filter cannot also remove similarly named integration tests or vendored
  source. Mixed native and pure helpers in those files remain explicit v0.2
  extraction debt rather than being described as untestable platform glue.
- GPU image sizing, mip planning, linear-light alpha-correct preview preparation,
  and upload selection now live in a covered CPU-only policy module. The wgpu
  adapter retains device and texture ownership and consumes the same validated
  decisions, so preview behavior and memory limits are unchanged while malformed,
  stale, wrong-color, and canceled inputs receive direct regression coverage.
- GPU surface-format choice, Spot Heal patch upload geometry, placement-buffer
  packing, and clear-color mapping now live in a second private covered policy
  module. Exact tests cover first-supported sRGB selection, every placement field,
  full-resolution and bounds requirements, integer overflow, byte-length mismatch,
  and all clear-color channels without creating a device or texture.
- Selected-versus-presented navigation policy now lives in a private covered
  module instead of the event-loop adapter. Exact tests cover pristine-pixel reuse,
  the near-navigation retention boundary, edited-image rejection, opening-state
  classification, durable loaded-image errors, and exact preview generation/path
  identity while `App` retains all path, cache, session, and job ownership.
- The Windows external-edit reminder is now owned by the last-good frame. A
  failed `F5` refresh or navigation keeps both that frame and its path-private
  reminder instead of implying that the externally handed source was refreshed.
  Fresh accepted pixels or explicit frame invalidation clears both ownership and
  the reminder.

### Documentation

- The installation guide lists the Linux runtime libraries each desktop session
  loads dynamically, with the package name per distribution, and states what
  `viewr doctor` does and does not prove about opening a window. It also
  identifies `bin/viewr-decode` as a worker rather than a command to run.
- The README states the current rating write scope beside the controls table:
  Windows writes ratings to supported JPEG files, while macOS and Linux read and
  filter only.
- The installation and verification guides note that `gh attestation` and
  `gh release verify` need GitHub CLI 2.49 or newer, and name the sidecar and
  internal manifest as the evidence available without them.
- Clarified the README's "No tracking" promise as a literal product boundary:
  viewr rejects spyware and bloatware patterns, has no collection or upload
  machinery, initializes no logger during normal runs, and writes no log file.
  Explicit developer console diagnostics remain local, path-private, and opt-in.
- Corrected the installation guide to identify v0.1.0 as the public, immutable,
  checksummed, attested, and explicitly unsigned preview, and added a repository
  test that rejects stale prerelease claims across canonical release surfaces.
- Recorded the immutable v0.1.0 release, exact hosted CI and fuzz evidence,
  verified 12-asset publication, and the remaining platform-trust gates in the
  roadmap and maintainer publishing guide.
- Replaced the vague jump from v0.1.0 to 1.0 with dependency-ordered v0.2 through
  v0.9 release gates for reliability architecture, display correctness, file
  coherence, format contracts, integrated product proof, accessibility evidence,
  release readiness, and final publisher-authenticated candidate validation.
  Signing and notarization now occur only after the product scope is stable;
  version numbers represent evidence gates rather than percent complete.

## 0.1.0 - 2026-07-31

### Changed

- Reframed the project overview around its fast, focused, cross-platform, and
  local-only product promise; added a concise feature tour, essential controls,
  appearance choices, preview limitations, and a direct documentation path.
- Added reviewed release notes and durable repository instructions so product,
  quality, privacy, documentation, and release boundaries stay explicit as the
  project evolves.
- Public documentation now distinguishes the source build available today, the
  first unsigned pre-1.0 release, and the stronger 1.0 trust bar. The roadmap opens
  with a concise release dashboard, puts trustworthy distribution before new
  product work, links the recorded green hosted evidence, and keeps RAW, HDR,
  advanced healing, clipboard, and touch work from obscuring actual release gates.
- The public repository now enables private vulnerability reporting, Dependabot
  alerts and security updates, secret scanning, push protection, focused discovery
  topics, automatic merged-branch deletion, and immutable releases. Protected
  `main` now requires the seven always-running CI checks, linear history, code-owner
  review, last-push approval, and conversation resolution while blocking force
  pushes and deletion; administrators retain explicit emergency bypass.
- Release packaging now accepts only the explicitly listed, bounded PNG interface
  capture as binary documentation and validates its chunk structure before adding
  it to an archive. The Windows installer smoke also parses the staged version
  without relying on ambient PowerShell match state and now runs at the declared
  Windows PowerShell 5.1 compatibility floor in CI.
- The README now includes a privacy-safe capture of the real desktop interface
  using a clear example image, with dimensions, rating, zoom, and folder-position
  status visible.
- Third-party license drift checks now compare the locked package versions, license
  assignments, and license text semantically. Harmless upstream repository-link,
  section-order, and line-ending differences no longer break cross-platform CI.
  Two dependencies that package the same MIT file now use checksum-backed
  clarifications so every host selects those exact license bytes.
- The newest libheif compatibility check now verifies its observed output profile
  when one is available and the decoder contract's explicit sRGB fallback when the
  converted output is untagged.
- CI uses the current checksum-pinned tool installer release. Dependabot now limits
  each update lane to one grouped patch proposal and suppresses routine breaking
  version proposals, keeping GPU, accessibility, color, and platform transitions
  in deliberate compatibility work while security updates remain enabled.
- Reworked the public project surface around a concise README and a linked
  documentation index. Added focused contribution guidance, structured issue and
  pull-request templates, CODEOWNERS, Dependabot configuration, a public-repository
  checklist, and explicit current-stage claims for the planned canonical GitHub
  home.
- Added user-local one-command installers for Windows and macOS/Linux. They resolve
  only official GitHub Releases, verify the SHA-256 sidecar and bounded archive
  structure before installation, refuse to replace unowned paths, and create no
  updater service. Running the same command performs an explicit update.
- Release tags now assemble a verified four-target archive set plus fixed-version
  installer scripts and checksum sidecars, attest every published asset, use
  reviewed human release notes, and publish only after CI and fuzzing pass. Manual
  workflow runs remain non-publishing inspection builds.
- Restored the verbatim Apache License 2.0 text, added the project NOTICE, and made a
  generated third-party license inventory part of the release archive and CI drift
  checks.
- Help > Get latest release now offers one clear click to the latest official stable
  release while retaining the no-automatic-check contract. Terminal installer
  commands remain in `viewr update` and the install guide instead of occupying the
  graphical Help surface.
- The Windows performance probe now starts its strict 500 ms settled-idle window
  only after egui has no delayed hover or activation repaint outstanding. The
  two-redraw budget is unchanged; a UI that keeps scheduling frames still reaches
  the existing hard timeout. A reproduced 11-redraw activation outlier now yields
  a quiet measured interval, and the optimized seven-process gate records at most
  one redraw per completed idle window.
- The native Windows accessibility smoke now waits for the exact initial toggle
  state of Tools and Image Information before activating either panel. A transient
  accessibility-tree refresh can no longer produce an unhelpful null-parameter
  failure, while a missing or wrongly selected control still reaches the existing
  bounded diagnostic timeout.
- Windows JPEGs now support disclosed 0-to-5 ratings through standard embedded
  `xmp:Rating`; a valid existing `0x4746` SimpleRating value is kept in agreement.
  Bare `1` through `5` assign and `0` clears in normal viewing mode. Edit exposes
  the same radio choices, View filters the current folder to a minimum rating, and
  navigation, previews, counters, Trash, Undo, and restart all preserve canonical
  folder ownership. The bounded parser and failure-atomic writer reject ambiguous
  or stale sources, preserve unrelated bytes, create no catalog, sidecar, alternate
  stream, metadata timestamp, or activity history, and fail closed with persistent
  recovery guidance if replacement cannot be proven settled. Other formats and
  platforms remain visibly read-only.
- Image Information now reads metadata through the retained source handle used for
  the displayed pixels and reports a bounded Source Privacy summary. It counts
  supported EXIF tags and identifies location, ownership, unique identifiers,
  comments, software history, embedded thumbnails, and maker-specific data by
  presence only. Raw sensitive values remain hidden, and the panel explicitly says
  that no supported EXIF is not proof that other metadata or hidden pixel data is
  absent.
- View > Panels now displays `T`, `G`, and `I` as right-aligned shortcuts and
  includes the shortcut text in accessible menu names while preserving selected and
  disabled state.
- Windows now offers Open With... in File and the image right-click surface. It
  uses the native single-file chooser with the current accepted source, never a
  shell command, and does not remember an editor. The handoff explains that the
  external app receives the original file and metadata, excludes unsaved viewr
  edits, and may modify the source. A persistent path-free status directs `F5`
  reload after a successful handoff; cancellation and launch failure remain
  distinct outcomes. macOS and Linux chooser parity remains roadmap work.
- Opening the first image no longer resizes the application window around that
  image. The window keeps its current dimensions while the image fits inside the
  available viewport; window dragging and explicit View zoom or fit actions remain
  under the user's control.
- Removed the session-only mark, review, and batch-trash workflow. Bare `B` and
  `M` are unassigned, normal-mode `X` is unassigned, and `X` remains only the Crop
  ratio-orientation shortcut while Crop is active. `Delete` and File > Move to
  Trash now form the sole recoverable destructive path for the visible image;
  `U` restores its latest exact receipt. Obsolete top-bar, File, Tools, thumbnail,
  state, diagnostics, automation, tests, and documentation were removed together.
- The unchanged first-run card now stays fixed instead of drifting vertically,
  and filename, dimensions, and zoom use distinct reading gaps in the top status.
  Help now includes an accessible explicit Update viewr modal with the running
  version, trusted-channel guidance, and one explicit Get latest release action.
  The CLI retains detailed install and source-build guidance without assuming
  `git pull`; neither surface checks a network or claims the running build is
  latest, and only the explicit graphical action opens a browser.
- The explicit performance probe now preserves path-free per-run idle evidence:
  delivered redraws, non-redraw window events, event-driven and scheduled egui
  repaint requests, final focus, and pointer-inside state. The harness prints it
  on request and automatically when completed reports violate a gate, while normal
  launches remain silent. No repaint scheduling or two-redraw budget changed.
- Default-silent logging now has direct behavior-level proof: absent logging
  variables and unsupported external-only directives construct no logger, while
  `RUST_LOG` keeps precedence over `VIEWR_LOG`. Privacy wrappers retain narrow
  orchestration and ephemeral regression tripwires without claiming to prove every
  possible future Rust file write.
- README now states the current pre-1.0 distribution boundary beside the product
  introduction and links directly to the supported local install and verification
  paths. Archive guidance now distinguishes structure and byte checks against
  co-produced records from publisher authentication and independent source
  provenance. No public release or platform signature is claimed; exact hosted CI
  and fuzz evidence is linked separately.
- File > Undo Trash now exposes settled availability without retaining or showing
  a history count. Its path-free help explains that the latest recoverable action
  may belong to another folder. If a restore worker stops without a result,
  a new Trash move waits for `U` to reconcile the retained receipt; a newer action
  can no longer replace uncertain recovery ownership or falsely clear guidance.
- Appearance save failures now keep the chosen theme for the current session,
  show fixed recovery guidance, and expose only the failed persistence phase to
  opt-in diagnostics. Raw storage errors and configuration paths cannot enter
  the interface or diagnostic record.
- Appearance startup now keeps a normal missing preference quiet while explaining
  abnormal fallback with `Could not restore saved appearance. Using System.`
  Invalid, oversized, unreadable, and unavailable state remain bounded, use fixed
  path-free diagnostic categories, and are never rewritten without an explicit
  appearance choice.
- View > Appearance now describes System, Light, Dark, and Console before
  selection, including Console's near-black, phosphor-green, monospaced
  green-screen treatment. The chooser reports System's effective mode while
  active and clarifies that themes change app chrome and the default canvas, not
  image pixels or an explicit Image Background override. The complete descriptions
  are native accessible radio names, Windows automation selects all four, and the
  parent View entry now summarizes the current preference.
- The first-run surface now explains that Open File browses its containing folder
  when access allows, while Open Folder selects that folder explicitly for the
  session. Both actions add concise pointer help, the explanation is present in
  the native accessibility tree, and README and privacy guidance now disclose
  nearby sibling prefetch. The vague “Maximum privacy” slogan is gone.
- Source pixels now cross one validated, cancellable normalization boundary into
  an explicit RGBA8 sRGB working encoding. Still, JPEG XL, animated, and isolated
  worker decodes check supersession between ICC rows. Crop and pixel transforms
  preserve the encoding; preview generation, thumbnails, export, and renderer
  upload reject incompatible encodings before applying sRGB math or touching an
  output destination. The renderer owns a matching output transform and refuses
  non-sRGB presentation surfaces instead of silently changing the transfer
  contract. Failed or superseded transforms cannot expose partially converted
  pixels.
- Extracted playlist data, GUI performance-probe state, crop/output geometry, and
  selected/loading/presented session state from the application orchestrator.
  Session and performance transitions now have direct unit coverage.
- Page Up and Page Down now navigate one image at a time. Undo Trash is disabled
  when no recoverable receipt exists, and its keyboard shortcut reports that state
  instead of failing silently.
- Trash Undo now binds each receipt to the exact playlist that created it.
  Restoring after a folder change no longer inserts prior-folder files into the
  current view, and the result explains when the source folder needs a refresh.
- Trash Undo now owns one latest safely recoverable action. Windows and Linux
  retain a new system Trash item identifier only when its native file identity
  matches the live accepted-source handle, macOS keeps the exact resulting URL
  with that handle, and restore never substitutes an older item with the same
  original pathname.
  Receiptless successful moves direct recovery to system
  Trash without erasing a prior valid `U` action. Permanent delete also preserves
  that action and its success message makes clear that `U` applies only to the
  earlier Trash operation. Restore failures retain `U` only for transient or
  resolvable conditions; manual-review and terminal outcomes no longer advertise
  a false retry.
- Opt-in curation diagnostics now distinguish baseline Trash listing failure,
  final listing failure, no new candidate, ambiguous candidates, and retained
  source-identity mismatch using fixed categories. Undo reports its total native
  restore duration. These stderr-only records contain counts and elapsed milliseconds,
  never paths, filenames, receipt identifiers, native identities, or raw platform
  errors. User-facing recovery copy and behavior are unchanged.
- Trash restore now runs through one typed native worker instead of blocking
  window repaint. The top bar exposes a polite operation state, conflicting open,
  navigation, edit, and destructive actions wait, and normal close finishes
  reconciliation before exit. Playlist scope and Undo receipts still commit once
  on the event loop. Spawn failure leaves state unchanged; unexpected worker loss
  keeps the receipt and directs system Trash review without claiming success. A
  terminal wake runs even when the worker unwinds. The active state deliberately
  offers no false percentage, estimate, or cancellation control.
- Corrected privacy and build-verification documentation so native dialog history,
  operating-system paging, and cross-environment linker limits are explicit.

### Security

- Updated runtime-reachable `event-listener` to 5.4.2, which fixes
  `RUSTSEC-2026-0221` unsafe cross-thread access through `StackSlot`. Root and fuzz
  audits now fail on every unreviewed warning instead of accepting newly reported
  unsoundness in successful CI output.
- JPEG XL ICC parsing now rejects overflowing tag counts and ranges with a normal
  decode error instead of allowing crafted profile arithmetic to panic the viewer.
- The optional decode helper must be an explicit valid file or the exact colocated
  release binary. Missing or invalid helpers now fail closed and can no longer
  execute a same-named program from `PATH`.
- Public one-command installation now bootstraps from immutable `v0.1.0` release
  assets. The release workflow publishes checksum sidecars for those scripts and
  creates provenance attestations for the complete exact asset set.

- Deterministic release archives now include `SECURITY.md` and the complete
  canonical Markdown documentation set. Verification also rejects unresolved
  local README links written in the repository's simple inline Markdown form with
  repository-relative destinations, so the current package cannot omit its
  advertised privacy, recovery, architecture, accessibility, or disclosure
  guidance.
- Added a security policy with supported-version scope, privacy-safe synthetic
  reproduction guidance, and explicit decode, file-mutation, privacy, sandbox,
  packaging, dependency, and build-provenance boundaries. It records that no
  verified private channel is operational yet and prohibits publishing technical
  details while that release prerequisite remains open.
- Corrected the reviewed `quick-xml` advisory exception to cover both real
  dependency paths. Wayland XML remains fixed build-time input; little_exif uses
  a plain reader and viewr calls its XMP-rewriting write path only on a freshly
  encoded private temporary with no text or XMP chunks. Untrusted source metadata
  crosses the existing bounded TIFF parser into typed tags and never reaches the
  vulnerable XML paths. No compatible patched transitive release exists yet.
- Single Trash and permanent delete now bind destructive intent to the retained
  file handle that supplied accepted pixels. Delete rejects a changed, missing,
  linked, or unverifiable entry before Trash. Shift+Delete verifies the source
  before opening confirmation and repeats the check after acceptance immediately
  before removal, so a confirmation-window replacement remains untouched. Fixed
  path-free categories distinguish identity rejection from platform failure. The
  final pathname operation remains documented as a narrow non-atomic boundary.
- Exact Trash receipts remain in memory only and are neither logged nor
  persisted. Windows and Linux snapshot existing Trash identifiers before the
  move, accept exactly one new same-origin identifier afterward only when its
  native file identity matches the retained source, and repeat that identity
  check before restore. The live handle prevents identifier reuse. In-app restore
  never falls back to matching only the original pathname. The later platform
  identifier resolution remains documented as a narrow non-atomic boundary.
- Opt-in logging now enables only viewr-owned targets. Bare levels and
  `viewr=<level>` remain supported, while dependency directives are ignored so
  path-bearing external warnings cannot cross the documented privacy boundary.
  The boundary accepts only `viewr` or a `viewr::` descendant and rejects prefix
  lookalikes.
- Full-resolution crop work now checks cooperative cancellation before
  allocation and between copied rows. Navigation cannot accumulate obsolete
  crop copies, same-path Reload cannot accept an old-generation result, and
  failed image loads cannot expose last-good pixels to keyboard crop commands.
  Non-finite crop coordinates are rejected instead of becoming unintended
  minimum geometry.
- Permanent-delete confirmation now uses the same bounded, path-free,
  control-safe, bidi-safe, and quote-safe filename contract as loading status.
  Its affirmative button is labeled Delete permanently. Trash and restore errors
  map external platform payloads to fixed actionable categories, so debug
  descriptions, directories, and hostile filenames cannot reach failure copy.
- Windows executables now embed the Common Controls v6 activation manifest
  required by the native custom-button warning dialog, preventing a loader
  failure while keeping the application at normal user privilege.
- Automatic sibling scans now admit regular files only instead of following a
  supported-image symlink to a target outside the selected directory. A directly
  selected symlink remains openable as the user's explicit one-file selection.
- Replaced reachable indexing and conversion assumptions at protocol and
  user-input boundaries with checked access and explicit errors. The existing
  hostile-input rule remains scoped to paths reachable from files and user input;
  test assertions and documented internal invariants may still use unwrap or
  expect.

### Fixed

- Private temporary workspaces now use atomic ownership and remove only the exact
  directory created by the current process. Startup no longer sweeps broadly
  named directories that could belong to another process.
- macOS decode workers no longer apply unsupported address-space or per-user
  process limits, which could reject startup on a normal logged-in system. The
  worker retains its private session, bounded decode protocol, hard deadline,
  and inherited App Sandbox boundary. Cross-platform CI now also
  normalizes upstream license-file line endings, tracks the complete Flatpak
  Cargo source set, and waits for observable rating state changes in the native
  Windows accessibility smoke path.
- Malformed JPEG XL input with an unused out-of-range LF-frame level now returns
  through the bounded decode path instead of triggering an index panic. The
  exact hosted fuzz discovery is retained in the permanent corpus and replayed
  by the normal integration suite.
- Offline Flatpak builds now resolve registry archives from their generated
  `cargo/vendor` directory without colliding with reviewed local dependency
  patches. Latest-libheif compatibility checks also compare the worker with the
  decoder's observed output profile instead of inferring behavior from a
  library version number.
- The top status now contracts further at the 640-pixel minimum width so File,
  Edit, View, Tools, Help, and playlist position remain separate. Pointer actions
  for Trash and Undo share the same Crop, Spot Heal, folder-scan, save, load, and
  restore blockers as their keyboard paths instead of appearing available before
  returning guidance.
- Crop now keeps its exact selection, view transform, paused animation state,
  source generation, and decoded-image identity through computation, preview,
  and renderer presentation. Any current-source failure leaves original pixels
  unchanged, restores the selection, and names the Enter-key retry. Preview
  channel disconnection clears busy ownership instead of hanging indefinitely,
  and very small selections retain exact AccessKit bounds without claiming an
  unusable inner drag target.
- Spot Heal, Undo, and Redo now commit decoded pixels, bounded history, renderer
  state, and success copy as one transaction. A failed patch or full-texture
  presentation restores exact CPU pixels and history; an internal rollback
  failure starts a source reload instead of leaving export state different from
  the canvas. Destructive shortcuts and Trash restore wait for foreground reload,
  preview, crop, Save As, active Spot Heal strokes, and active heal workers while
  explaining the owning work. Restore copy identifies receipts retained for retry
  without exposing paths.
- Genuine cache-miss and first-load status now names the selected target by a
  bounded, control-safe filename while the visible filename, dimensions, and zoom
  continue to describe the last presented pixels. Failure and Retry use the same
  target identity, cropped-image preview preparation is no longer mislabeled as a
  file open, and immediate reverse reuse or full-resolution cache hits remain free
  of loading status. Source-load preview queue, preparation, and GPU upload
  failures now remain durable and retryable. Persistent loading, failure, and
  preview-preparation statuses use polite AccessKit live-region semantics, while
  transient toasts retain their prior semantic, non-live behavior. Target copy is
  capped at the minimum window width without hiding the bounded full text when
  elided.
- Immediate reverse navigation now cancels the abandoned replacement and settles
  on a pristine frame that is already presented without another decode or texture
  upload. After a move within two positions completes, the just-left pristine
  decode is shared into the existing five-entry, 256 MiB LRU without copying
  pixels when those limits permit. Cache selection removes the shared alias before
  edits can resume; larger jumps, crop and Spot Heal results, animation playback
  frames, explicit Reload state, oversized or evicted entries, and old playlists
  remain ineligible.
- Appearance persistence now assembles and syncs the validated one-word value in
  the configuration directory before atomic replacement, so an interrupted
  assembly cannot truncate the last valid choice.
- Neighbor prefetch now tags work with a playlist generation and suppresses a
  failed or over-budget result until that playlist changes or a successful
  foreground presentation proves the path usable. Stale completions cannot seed or
  suppress replacement-playlist or explicit-Reload state, and a late speculative
  failure cannot override a successful foreground presentation. Obsolete reads
  now cancel cooperatively, and the first valid decode for a newly selected
  neighbor wins instead of discarding ready pixels. Each effective terminal outcome
  emits one bounded, filename-only operator diagnostic instead of an autonomous
  retry loop.
- GPU patch updates now reject reduced preview textures instead of applying
  full-resolution Spot Heal coordinates to them. The shared heal, undo, and redo
  fallback rebuilds the displayed image through the existing asynchronous preview
  path, so CPU pixels and the visible preview cannot silently diverge.
- A retained frame can no longer accept Spot Heal input while another image is
  loading. Heal jobs bind both the selected path and image generation, so a late
  result cannot mutate a replacement image even when its dimensions match.
- Optional AVIF and HEIC workers now attach bounded ICC or typed CICP color
  evidence to protocol V2 pixel streams. AVIF decode preserves libavif metadata;
  HEIC reads source ICC size before fallible allocation, preserves source NCLX
  when newer libheif versions would otherwise choose a different output target,
  enables libheif 1.23 bitstream-profile passthrough when no container NCLX
  exists, and keeps the source ICC when passthrough performs no extra gamut
  conversion. Decoded output CICP replaces ICC only when a requested transform
  demonstrably changes the color encoding.
  System-libheif and embedded 1.23 release tests cover the compatibility floor,
  dual-profile precedence, HEVC VUI-only color, matching ICC plus VUI metadata,
  and a libde265 version that can propagate that VUI. The main process converts
  worker ICC input after the cancellable IPC transaction has joined, recognizes
  tagged sRGB, and exposes unsupported or unknown color as an explicit fallback
  instead of silently assuming tagged sRGB.
- Crop export now validates source buffers, uses fallible allocation, and
  quantizes locked selections to exact reduced integer ratios even on odd-sized
  images. The same quantizer supplies exact accessible output bounds. Save As
  validates aliases, formats, pixels, and retention support before touching its
  destination, then persists a completed sibling temporary output. EXIF detection
  follows content rather than extensions; retention supports JPEG, PNG, and WebP.
- Current-image animation, image-information, and GPU-preview work now use
  independent replace-latest queues. Rapid navigation cannot strand the final
  selection behind a full speculative queue. Still-image readers stop at I/O
  boundaries after supersession, animation stops between frames, and worker
  input reads and blocked IPC requests terminate cooperatively. Renamed animated
  containers are detected by content.
- Over-limit GPU previews are now prepared off the window thread with a
  cancellable linear-light, alpha-correct area filter and fallible bounded
  allocation. The release performance gate exercises that path and a high-resolution
  corpus where entry-only cache eviction would exceed the 256 MiB byte budget.
- Image Information now reports detected file content before a misleading filename
  extension. Bounded TIFF metadata is sought anywhere in a large source and
  compacted without pixel strips. PNG text, EXIF, and ICC plus WebP EXIF and ICC
  payloads are bounded before decoder materialization, including post-IDAT APNG
  metadata. JPEG XL initialization now enforces the same 10 MiB ICC ceiling and
  rejects command-stream output amplification. Decoder dimensions and declared
  output bytes, including animation canvases, are validated before pixel-buffer
  allocation.
- The native Windows accessibility gate now verifies the exact Console preference,
  relaunches the process to prove restoration, and enforces one absolute suite
  deadline in addition to per-operation deadlines.
- Tools and Folder Previews can now be fully hidden instead of leaving a disclosure
  rail in the image viewport. View owns explicit visibility controls for all three
  panels, while disclosure chevrons remain available for compact collapse.
- Egui redraw requests no longer schedule another redraw from inside the current
  redraw event. The settled viewer now returns to the sleeping event loop instead
  of continuously presenting frames, and repeated identical chrome styling no
  longer requests needless visual updates. The performance probe now waits for
  legitimate delayed hover repaints to finish before measuring settled idle, so
  machine cursor placement cannot create a false regression.
- Bounded prefetch and thumbnail work now refills from completion events instead
  of depending on incidental paint events. Explicit timer wakes make the
  performance probe's idle interval and one-minute deadline deterministic, while
  normal directory scans avoid redundant per-entry metadata lookups.
- The empty-state privacy line now reads "Maximum privacy. It just works." instead
  of exposing implementation-detail copy inside the viewer.
- Initial image decode and sibling-folder discovery now start before GPU
  initialization and wake the event loop when their background work completes.
  The first window stays responsive with an explicit loading state, and small
  images no longer collapse the application into a cramped layout.
- Persistent tools, folder previews, and Image Information now reserve viewport
  space. Expanding them refits and recenters the photo instead of covering it.
  Empty-state guidance remains readable on a pure-white image background.
- Image drawing is GPU-scissored to the panel-safe viewport at every zoom and pan
  level, and crop geometry is converted from physical pixels to logical UI points
  on high-DPI displays. Load failures now remain visible in the empty state.
- Keyboard shortcuts remain active when a non-text control has accessibility
  focus, while open menus and control activation keep ownership of their keys.
  macOS now uses Command for Open File and Open Folder instead of displaying or
  requiring a Windows-style Control shortcut.
- Delayed egui repaints now drive the sleeping event loop, so stationary-hover
  tooltips and other timed UI appear without unrelated input. Static toasts
  schedule only their expiry repaint instead of forcing a continuous redraw.
- Folder-preview textures are retained only for the bounded visible window and
  completed off-screen thumbnail work is discarded, keeping image-cache memory
  independent of folder length.
- macOS bundles now receive Finder and Open With requests by adding the missing
  Launch Services selector to winit's existing application delegate, preserving
  winit lifecycle ownership and waking its event loop through `EventLoopProxy`.
  macOS trash Undo also preserves the exact resulting item URL and refuses to
  replace an existing restore target.
- Trash receipts now store absolute original paths so relative command-line
  opens restore correctly on Windows and Linux. Undo retains retryable receipts
  and reports when manual system Trash review is required.
- Restored the quality baseline: `cargo fmt`, pedantic `clippy -D warnings`, and the full test suite are green again.
- Raised measured logic coverage from 79.61% to 89.16% by testing CLI behavior and decode-boundary invariants, including diagnostics, benchmark paths, resource limits, explicit in-memory format dispatch, trash receipts, viewport geometry, and the corpus contract.
- Prevented one process from deleting another process's live temporary test workspace by holding and respecting standard-library file locks during stale-debris cleanup.
- Serialized tests that invoke global stale-debris cleanup so parallel test execution cannot erase another test's scrub-safe fixture.
- Implemented SVG decode with pure-Rust `resvg` (corpus and unit tests pass). Default features avoid system fonts and text shaping so the trusted core stays free of unmaintained shaping crates.
- Coverage gate again measures meaningful logic only; CI excludes display/IPC glue (`app`, `gpu`, `ui`, `sandbox`, `worker_limit`, `error`, `main`) per `docs/STANDARDS.md`. Current measured logic coverage remains above 88% lines under that floor, including above 86% for the new healing core.
- Initial image decode now runs off the winit event thread, invalidates stale displayed pixels, and applies only if its path is still current. A two-slot, foreground-priority decode gate bounds aggregate work, and superseded foreground jobs cancel before file access.
- Decode resource limits reject zero, oversized, or inconsistent pixel shapes before parent allocation and pixel-stream copy. SVG and worker inputs are capped, while the C-worker address-space ceiling also bounds allocations performed inside third-party decoders.
- Worker-bound host files are verified as regular files and read with a bounded, fallible allocator before a worker is reserved. The IPC deadline thread now contains only cancellable child-pipe work, and encoded bytes are released immediately after transfer.
- Sandboxed file opens now degrade safely to a one-image playlist when sibling enumeration is denied. **Open Folder** provides explicit session-scoped directory consent for next/previous navigation without broad filesystem capabilities.
- The Windows accessibility smoke gate now allows its complete multi-action UIA
  flow 60 seconds while retaining per-step polling, process-exit detection, and
  the existing hard 120-second parameter ceiling. This removes a reproducible
  cold-machine CI timeout without weakening any accessibility assertion.

### Added

- Added bounded GIF, WebP, and APNG playback with deterministic timing,
  pause/resume state, finite and infinite loop handling, and current-image-only
  memory limits.
- Added Free, Original, 1:1, ten standard landscape and portrait crop ratios,
  orientation swap, exact numeric custom ratios, eight pointer handles, and full
  keyboard movement, resizing, apply, and cancel behavior.
- Added Image Information, a functional accessible About modal, and complete
  System, Light, Dark, and phosphor-green Console appearances. The selected
  appearance is stored as one validated local word and survives restart.
- Added bounded embedded RGB ICC conversion into the current sRGB pipeline, an
  explicit fallback status, and a complete GPU-generated mip chain for stable
  minification. Per-display output transforms and higher-precision wide-gamut or
  HDR presentation remain roadmap work.
- Added focused Spot Heal for small blemishes. `J` opens a temporary docked
  inspector that reserves image space; sparse image-space strokes run through a
  bounded pure-Rust patch-matching worker with feathered compositing and
  byte-bounded in-memory undo/redo. Repairs never write the source file and add
  no model or native dependency. Done and Esc leave the tool without dropping an
  already-submitted repair, and integration coverage verifies repair, undo, redo,
  pixel-only export, and reopen as one flow. Repair, undo, and redo upload only
  the changed texture region; editing is unavailable when a GPU texture limit
  prevents the complete source image from being displayed.
- Documented the strict gate for any future optional local description model:
  explicit one-image activation, separate model packs, path-free pixel IPC,
  process-level network and write denial, zero app-owned logs, no automatic
  speech, and a cross-platform offline model bake-off. No model runtime ships yet.
- Added a dependency-free Windows UI Automation smoke gate over the real app and
  native AccessKit provider. It verifies focusable menus, image context, default
  panel state, panel and disclosure actions, distinct left/right docking state,
  metadata checked state, the Spot Heal action path, previews, and accessible
  thumbnail navigation. The
  canonical manual Narrator, VoiceOver, and Orca matrix remains required and is
  documented separately.
- Added independent left/right docking for Tools and Image Information through
  View > Panel Position. Insets accumulate correctly when panels share an edge,
  every layout refits the image-safe viewport, and hidden panels reserve zero space.
- Added native Linux AccessKit/AT-SPI delivery behind an early fail-closed privacy
  boundary. Startup accepts only Unix-domain D-Bus environment addresses, permits
  local Unix IPC, denies Internet socket families and io_uring before application
  threads start, mirrors every blocked syscall onto its x86-64 x32 ABI alias, and
  fails launch if the policy cannot be verified. The worker baseline filter closes
  the same x32 alias path. Cargo-deny confines the generic D-Bus and process-helper
  crates to the reviewed AccessKit dependency path. Cross-target builds and policy
  contracts are automated; manual Orca acceptance remains release evidence rather
  than an implementation claim.
- Added a dependency-free black-box GUI performance gate for first-window-frame
  and first-image latency, sampled navigation, settled idle redraws, peak resident
  memory, 50,000-file folder scaling, and exact decoded/thumbnail cache bounds.
  The explicit path-free probe is absent from normal launches and CI enforces
  conservative release-mode limits under a virtual display. Large test corpora
  shard hard links across bounded source counts and clean their temporary
  workspace on successful and handled-error exits.
- Added exact-set, opt-in core-image associations for the Linux desktop entry,
  macOS application bundle, and Windows AppContainer manifest. The Flatpak build
  now installs its desktop entry and scalable icon. Contract tests keep all
  declarations aligned with the default pure-Rust decoder set and reject silent
  default-viewer takeover behavior.
- Added a shared, feature-gated Linux default-deny seccomp policy for production AVIF/HEIC workers. It permits only measured decoder, read-only plugin, thread, memory, signal-runtime, time, and pipe syscalls; denies direct and inherited-pipe cross-process signaling; proves activation with an unlisted syscall; and is exercised by release-mode AVIF and HEIC protocol decodes on Ubuntu 24.04 CI.
- Added deterministic dual-binary release archives for Linux x86-64, Windows x86-64, and Intel/Apple Silicon macOS. Each archive revalidates the exact archived executable structures, contains a canonical per-file manifest, has a SHA-256 sidecar, and is built only after the reusable complete CI and fuzz gates pass. The workflow is read-only and does not publish or sign.
- Added exact-set verified Flatpak, macOS App Sandbox, and Windows AppContainer profiles. Platform CI performs a checksum-pinned offline Flatpak build and worker probe, verifies and probes an ad-hoc signed macOS bundle, and validates an unsigned dual-binary MSIX with the Windows SDK. Destructive packaging outputs are fixed beneath `target/profile-check` and reject symlink or reparse-point staging paths.
- Added buildable coverage-guided fuzz targets for every declared pure-Rust decoder and the worker protocol, self-contained deterministic seed regeneration covering every decoder, pinned short-on-change plus 600-second scheduled CI runs, and supply-chain checks for the separate fuzz lockfile.
- Pinned every executable GitHub Action to a reviewed immutable commit and added a weekly audit-only CI run so newly published advisories do not wait for repository activity.
- A dependency-free `viewr-protocol` crate owns versioned bounded encoded-input requests, typed response frames, acknowledgements, and the shared 512 MiB RGBA8 output invariant.
- Packaged `viewr doctor` now requires an exact typed encoded-input protocol handshake from `viewr-decode`, so a present but obsolete helper cannot satisfy the package smoke test with an arbitrary error frame.
- Worker requests have a hard 30-second send/receive deadline, bounded cleanup grace, a 1.5 GiB containment memory ceiling, and tested one-process containment, pipe-saturating termination, and pixel-stream acknowledgement.
- CLI: `viewr help`, `doctor`, `benchmark [dir]`, `update` (local instructions only),
  `version`, `open <path>`; image path still opens the GUI. Windows console attach
  for subcommands under the GUI subsystem.
- Interaction polish: responsive File/Edit/View menus with aligned shortcuts,
  stable filename and folder status, a high-contrast empty/loading card, trash
  toast, an honest crop border and ratio strip, Esc cancel crop, double-click
  fit/actual-size toggle, and grab cursors.
- Cursor-anchored wheel/trackpad zoom; compact disclosure rails for docked Tools
  and Folder Previews; asynchronous real thumbnails; consistent vector icons;
  and keyboard/menu commands for fit, actual size, zoom in, and zoom out.
- The zoom readout now reports physical image scale, so Actual Size is 100 percent
  instead of exposing the internal multiplier relative to Fit.
- Accessibility semantics for custom-painted tool, disclosure, and thumbnail
  controls and exact crop bounds; visible keyboard focus; automated WCAG AA
  contrast checks; and native AccessKit delivery on Windows, macOS, and Linux.
- Filmstrip shows async real thumbnails (`thumbs` module); Space-hold temporary pan, tap Space resets view.
- Linux worker: `no_new_privs`, non-dumpable, and seccomp-bpf that EPERMs classic and io_uring network paths (`seccompiler`).
- Shift+Delete permanent delete with confirmation.
- `viewr-decode` is a workspace member with feature-gated C backends (`avif`, `heic`, `raw`); default build needs no system libraries.
- Folder navigation recognizes worker formats (AVIF/HEIC/RAW extensions); decode routes through the worker when present.
- `docs/FORMATS.md` capability table (core vs worker, RAW deferred).
- System trash via the `trash` crate (`curate` module) with undo from the OS recycle bin / trash.
- Adversarial truncated/garbage image fixtures assert decode returns errors without panicking.
- packaging sketches for Flatpak (no network), macOS sandbox entitlements, Windows AppContainer.
- Decode workers join a one-process Windows Job Object (kill-on-close with parent) or a private Unix session with a one-process policy; discarded workers are terminated on drop.

### Changed

- The main process now opens user-selected C-decoder inputs and sends bounded encoded bytes to `viewr-decode`; the worker receives no path and therefore does not depend on inherited dynamic file grants.
- Replaced worker-owned shared memory with exact-length pixel streaming over the existing pipe, removing mutable-mapping size races and the `shared_memory` dependency.
- Linux seccomp and privilege setup now fail worker spawn on error; network denial covers classic socket and io_uring paths, and non-dumpable state is applied after exec. Windows Job Object creation, assignment, termination, and memory limits also fail closed.
- Removed the unused `muda` dependency and its GTK3 dependency chain, reducing the lockfile by 41 packages and eliminating eight obsolete advisory exceptions.
- CI runs on pushes to `main`, pull requests, its weekly schedule, reusable workflow
  calls, and explicit maintainer dispatch.
- Store publication through the Mac App Store, Microsoft Store, or Flathub remains
  outside the 1.0 gate. Trusted direct distribution does not: Windows signing and
  macOS Developer ID signing and notarization are required before viewr is presented
  as a broadly recommended 1.0. Local builds and explicitly unsigned pre-releases
  remain available without those external credentials.
- Extracted `sandbox.rs` for the `viewr-decode` worker client so process/IPC glue is separate from pure decode logic.
- Phase 6 residuals closed in ROADMAP; next milestone is Phase 7 OS sandbox packaging.
- `deny.toml`: allow OFL/Ubuntu font licenses for egui default fonts; retain a documented exception for the unmaintained but vulnerability-free `paste` crate while required by EXR and metadata dependencies.
