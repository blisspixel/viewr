# Product quality

**Status:** open, and still open after the v0.8.14 tag. This matrix is the
executable contract for first-time, power-user, admin, failure-recovery, and
visual-polish paths. It does not close v0.6.
Representative Windows, macOS, and Linux hardware still have to pass the same rows
using the checksummed archives and synthetic fixture artifact from one retained
candidate workflow run.

v0.6.0 through v0.8.14 were published before any of those rows were recorded. The
released archives therefore carry no representative-hardware evidence, the
release notes state that limit, and this matrix is carried forward as open work
that remains unverified for the v0.8.14 preview unless its candidate-bound
records are completed. The missing rows are disclosed in release notes and do
not halt the explicitly limited preview.

v0.6 broadens the core viewing surface with a transient full-image collage. It
does not add a library, catalog, thumbnail mode, or durable album state. Clipboard
image open and touch gestures stay behind this work. Copying the on-screen image
shipped in v0.7.5. Transparent-pixel compositing, the local decode proof, and
removal of an installer-owned tree shipped in v0.7.6. Damaged JPEG rejection,
PNG icon decoding, localized Image Information values, aligned CLI help, and
a typed Save Path shipped in v0.7.7. Named missing-format opens, damaged
WebP, TIFF, and ICO reports, JPEG end-marker rejection, version-command help,
benchmark path errors, stable folder order, AppleDouble skipping, and the
installer-script explanation shipped in v0.7.8. Windowed Fit, collage
density, advance after rating, the Unrated filter, labelled DNG and Sony ARW
previews, first-showable folder entry, JPEG rating times, the shortcut list,
rating-notice lifetime, Windows Trash undo, arrow glyphs, the Linux archive
floor, and rejection of unequal JPEG XL low-frequency channels shipped in
v0.7.9. Composed Spanish, French, and German status sentences, exact exposure
fractions, JPEG end-marker checks, the rating disclosure name, charset-only
user comments, filter anchors, pasted file URLs, and the collage decode cap
shipped in v0.7.10. A kept RAW preview beside a file that cannot open keeps
its filename, and a rating key on that failed open names the file and says
to move to a photo. That behavior shipped in v0.7.11. Starting in v0.8.0, the
default window also keeps the filename readable after a failed open in
German, French, and Spanish: the rating notice uses the shorter
move-to-a-photo sentence when the full sentence does not fit in two
lines, and `viewr update` provides an explicit user-run release check.
Two-Up Compare at linked zoom shipped in v0.8.1. Native review of the
language catalogs remains open.

## Source of truth

Help, the first-run card, README essential controls, the Windows accessibility
smoke test, and this matrix quote one covered catalog:

- `crates/viewr/src/shortcuts.rs` owns empty-state copy and About shortcut groups.
- About and Help > Keyboard Shortcuts list Open, Browse, View, Edit, and Mouse
  controls, including `[` / `]`, `F5`, `T` `G` `I`, `Up` / `Shift+G` (Full-Image
  Collage), `Shift+C` (Two-Up Compare), Space-to-fit, `F` / `F11`, Escape, Copy
  image, Save As, and Undo Trash.
- The empty card heading distinguishes first-run, opening, and failure. First-run
  copy is:

  `Open File, Open Folder, or drop a file or folder. A dropped file also browses its folder when access allows. Open Folder selects the folder for this session.`

- A failed open shows one short catalog sentence. Retry is named only when a later try can succeed. Image Information keeps the decoder's own line.
- `A` / `D` are not navigation keys. Left and Right, Home and End, and Page Up
  and Page Down own folder browsing.

In-process tests prove the catalog, AccessKit names, bounded errors, and that
About Close stays inside the 640 by 480 minimum window. They do not prove
feel, mixed-DPI layout, or multi-monitor behavior on real hardware.

## In-process evidence versus hardware

| Kind | What it proves | What it does not prove |
| --- | --- | --- |
| Covered policy and UI tests | Copy, shortcut identity, empty/opening/error states, About overflow, contrast tokens | Pointer feel, real type rendering at 150% or 200% scale, monitor-move smoothness |
| Windows UI Automation smoke | Native first-run scope, Open File/Folder, About window and shortcut text, Close, Up stepped through four, nine, and twelve synthetic 6000 by 4000 photos plus a thirteenth small photo, Right, Page Up/Down, Enter, Escape, and Two-Up Compare (View menu and Shift+C label, Tab pane focus, pixel-aligned and relative alignment status, Enter, folder-end re-entry, and Escape) | Speech quality, peak collage memory use, or non-Windows first-run |
| Performance probe in [PERFORMANCE.md](PERFORMANCE.md) | Startup, navigation, idle redraw, and memory budgets on the CI runner | Representative-GPU latency |
| This matrix on retained candidate archives | The v0.6 gate | Nothing until every required platform row is recorded |

## Candidate artifact contract

Run the manual matrix against archives built once from one candidate commit. Do
not test a local developer build or combine archives from different workflow
runs.

1. Put the intended v0.6 runtime, package contents, workspace version, compiled
   installer commands, unreleased changelog, and reviewed prospective release
   notes on `main`. Keep README and INSTALL accurate about which immutable
   release is the current public download. Confirm the normal CI and fuzz
   workflows are green for that exact commit.
2. Dispatch `Release artifacts` on `main` once. A branch dispatch repeats CI and
   fuzzing, builds all four target archives, verifies them, generates one
   deterministic synthetic fixture artifact, and uploads all five artifacts
   without publishing a release. Check each artifact's expiration before
   scheduling manual runs. The repository capped the v0.8.5 candidate at
   30 days despite the workflow requesting 90 days.
   The gate downloads the run again, so every record must pass it before the
   artifacts expire:

   ```text
   gh workflow run release.yml --repo blisspixel/viewr --ref main
   gh run list --repo blisspixel/viewr --workflow release.yml --event workflow_dispatch
   gh run download <run-id> --repo blisspixel/viewr --dir .agent/product-quality/<run-id>/artifacts
   python -B scripts/release_artifact.py verify .agent/product-quality/<run-id>/artifacts/viewr-<target>/<archive>
   ```

3. Record the run URL and its exact `headSha`. Windows, macOS, and Linux must use
   their platform archive and `product-quality-fixtures` from that one run. Each
   platform records its own archive filename and SHA-256 because the target bytes
   differ.
4. If application source, dependencies, workflows, packaging, or user-facing
   behavior instructions change after the candidate build, discard every result
   and start with a new run. Only completed evidence, the release date, and public
   release-status or immutable-download links may change without resetting the
   candidate. Those status-only changes do not alter application behavior. The
   final tag workflow still reruns the complete automated release gate, rebuilds
   the archives with the final public documents, and gives every published asset
   its own checksum and provenance verification.

This separates two claims cleanly. The v0.6 hardware matrix proves the
integrated product on exact candidate bytes before tagging. The v0.8 release-
readiness scope covers clean install, update, uninstall, rollback, and artifact
provenance checks (automated in CI from v0.8.0 onward, with interactive
association and bundle rows carried forward into v0.9.0).

## Validation by environment

Use one retained non-publishing candidate run for the milestone. Record the
commit, workflow run, artifact SHA-256, OS build and observed results. Use
synthetic fixtures. Leave missing devices and unobserved results open.
[The roadmap](ROADMAP.md#what-is-next-and-why) identifies which checks
belong to the milestone and which are separate investigations.

| Environment | What to verify |
| --- | --- |
| Interactive Windows desktop | Test installation, file associations, rollback and mixed DPI. Listen to [Narrator during Compare](ACCESSIBILITY.md#two-up-culling-with-unrated). Check the native print dialog, including cancellation and changes to driver settings. |
| Apple Silicon desktop | Install and launch the bundle, test file associations and external display transitions, and listen to VoiceOver during Compare. Record the [tested OS and package](#manual-matrix). |
| Linux desktop | Test Wayland, X11 or Xwayland, software rendering, Orca and the installed Flatpak. Verify portal cancellation, grants and confinement. |
| Physical printer and ruler | Follow PQ-PW-11 on Windows. Measure both sides of the 1.8 inch square against 45.72 mm. Record the driver and scaling. Also check PDF export and sandbox grants on each applicable desktop. |
| Disposable storage | Follow the [volume checklist](#native-volume-checklist) for BitLocker, encrypted APFS, LUKS and removable media. Never test on personal drives. |
| Color-managed displays | Run [display fidelity](#display-fidelity) on the native desktop. Record the panel and profile. Qualify 10-bit and P3 output separately from the SDR checks. |

Before testing, [prepare a blank platform record](#recording-a-result).
Use the [manual matrix](#manual-matrix) for the full desktop session and
the [performance procedure](#candidate-binary-performance-procedure) for
the separate timing reports. A single issue check can contribute evidence
without completing the whole platform.

Remote access can help stage fixtures and collect results. For claims about
physical output, speech or display behavior, record what someone actually
observed on the tested setup.

## Manual matrix

Use disposable copies, never personal photos. Record operating-system version,
display scale, graphics adapter, package type, artifact filename, and SHA-256
for every platform. Do not mark the roadmap product-quality gate complete until
Windows, macOS, and Linux each have a complete record from one candidate commit
and workflow run.

| Platform | Representative hardware | Status |
| --- | --- | --- |
| Windows | Typical laptop or desktop at 100%, 150%, and 200% scale, including a move between displays with different scale factors | Not yet recorded |
| macOS | Apple Silicon Retina laptop plus an external display, including a live move between them | Not yet recorded |
| Linux | Native Wayland and X11 or Xwayland sessions at a typical desktop scale, plus a Mesa software-GPU session | Not yet recorded |

A platform record may combine explicitly named hosts or sessions when one machine
cannot cover the row. Its metadata and observations must say which host or
session produced each result. Lack of suitable hardware is not a pass; keep the
row open until the coverage exists.

The v0.6 macOS hardware claim is explicitly Apple Silicon. The aarch64 archive
must be the macOS record's artifact. Keep the x86_64 macOS archive, its
checksums and release verification.
As the [install guide](INSTALL.md) explains, Intel hardware qualification is
optional for the new baseline. Cross-compilation does not demonstrate an
Intel runtime result.

An Apple Silicon Mac mini with an attached primary display can cover the
external display session. Run performance checks when idle. A headless
decode benchmark cannot stand in for either GUI session. Use a Retina laptop
for the built-in panel and live display transitions. Keep public workflows
on GitHub-hosted runners.

Any Apple Silicon generation can cover the macOS desktop checks. For
[#202](https://github.com/blisspixel/viewr/issues/202), record each
[declared macOS floor](INSTALL.md) separately. Only a run on the specified
OS version with the matching package qualifies that floor. Hosted CI on
a newer OS and cross-compilation cannot establish minimum OS support.

| Runtime check | Configuration | Status |
| --- | --- | --- |
| Portable floor | Apple Silicon, macOS 11.0, arm64 archive | Not yet recorded |
| Bundle floor | Apple Silicon, macOS 12.0, sandbox bundle | Not yet recorded |

Record candidate commit and workflow, toolchain, package SHA-256, chip,
architecture and OS build. Install and launch normally, open the synthetic
JPEG and PNG, and record the observed pixels and any startup or worker
errors. Record the failed-load rating check (PQ-RC-06) on the portable
archive. Keep a bundle's grants and results tied to its own digest.

## Candidate fixture artifact

The manual run produces `product-quality-fixtures` from the candidate source and
uploads it beside the application archives. It contains only deterministic,
synthetic files, a role manifest, and a canonical SHA-256 manifest; it contains
no personal metadata. Use the downloaded copy unchanged. Every platform record
captures the checksum-manifest digest. The evidence gate rejects a missing,
empty, linked, incomplete, extended, or byte-changed fixture set.

The generator refuses to overwrite an existing directory. To reproduce the
same fixture roles from the candidate checkout without treating a developer
build as the application under test:

```text
cargo run --release --locked -p viewr --example gen_product_quality_fixtures -- <new-output-directory>
python -B scripts/product_quality_evidence.py fixture-manifest <new-output-directory>
```

For [two-up culling](ACCESSIBILITY.md#two-up-culling-with-unrated), copy
`compare/` twice so the Unrated and All runs start with identical JPEGs.
The two landscapes share a pixel grid and the portrait changes alignment.

After each write settles, run this read-only check against the downloaded
`product-quality-fixtures` directory and the manifest digest recorded for the
candidate. Keep disposable copies outside the artifact. Use the original
filenames and make independent copies, not links.

```text
python -B scripts/product_quality_evidence.py check-ratings <product-quality-fixtures> <manifest-sha256> <working-folder> <checkpoint>
```

For PQ-PW-10 use `first` after rating Moon in each folder and `second` after
rating Star in the Unrated run. Repeat after reopening. For PQ-RC-06 use
`blocked` before returning to Sun and `recovered` after rating Sun. The check
compares every byte against the original plus the expected first-write XMP
segment. A change to that packet format requires review of this check.
Retain failures with the candidate record. This checks file outcomes only.
It cannot establish focus, speech, or the hardware used.

Use `browse/1-red.png`, `browse/2-green.png`, and `browse/10-blue.png` for open,
drop, folder, latest-first selection, and natural-order navigation. Use `sequences/` for page and
animation checks, `mosaic/` for the three-group full-image collage, `visual/` for
fit and scale, and `failure/` for rejected input. Every collage photo has four
distinct corner markers, mixed aspect ratios, and a deterministic natural-order
name so cropping, order, and page boundaries are visible. For reload, deletion,
rename, Save As, and Trash checks, first copy `editing/` to a disposable working
directory. Replace the working source with the provided replacement; never
mutate the retained artifact.

The display transitions are evidence targets, not arbitrary permutations.
Microsoft's [desktop high-DPI test guidance](https://learn.microsoft.com/windows/win32/hidpi/high-dpi-desktop-application-development-on-windows#testing-your-changes)
calls for starting and moving a window across different-DPI displays and changing
scale while it runs. Apple's [high-resolution guidance](https://developer.apple.com/library/archive/documentation/GraphicsAnimation/Conceptual/HighResolutionOSX/Explained/Explained.html)
documents that a window's backing resolution changes dynamically as it moves
between displays. Native Wayland and X11 through Xwayland remain distinct display
paths, as described by the [Wayland protocol documentation](https://wayland.freedesktop.org/docs/book/Xwayland.html),
so one Linux session cannot stand in for the other.

Run the same workflow on every platform.

### First-time

| ID | Action | Required result |
| --- | --- | --- |
| PQ-FT-01 | Launch with no path | The window opens at the documented monitor-bounded size. The empty card names Open File, Open Folder, drop, sibling browsing versus explicit folder consent, and the local-only privacy line. No confirmation step is added. |
| PQ-FT-02 | Copy `browse/` to a disposable directory, give its three files distinct modification times, open that directory, confirm Latest First, switch File > Preferences > Default folder sort to Name, browse all three, restart viewr, reopen the directory, then open a disposable copy of `editing/source.png`, overwrite that copy with `failure/malformed.png`, and press F5 | The retained fixture stays unchanged and the newest modified disposable copy opens first. Exactly one folder-sort radio is selected, and its help states that the current association path does not provide the manager's sort. Changing to Name preserves the current image and produces red, green, blue order before and after restart. Each image appears without changing window size. The forced later miss keeps the last good frame visible and reports the reload failure. |
| PQ-FT-03 | Drop `browse/1-red.png`, then the `browse/` folder | The drop is classified the same way as a command-line path: a folder starts the Open Folder browse; a file opens as a file. |
| PQ-FT-04 | Choose `browse/` with Open Folder, then cite the candidate workflow's `tests/sandbox_profiles.rs` job and `selected_file_scan_outcomes_cover_success_and_limits` in the observation | The portable archive browses the selected folder explicitly. The package-profile checks prove the sandbox grants, while the exact entry-state test proves that a failed sibling scan retains only the selected image until explicit folder consent exists. The portable archive is not misrepresented as a sandbox package. |
| PQ-FT-05 | Open Help > About viewr | Version, platform, license, privacy, and the grouped shortcut catalog are readable. Background controls cannot activate. Close and Escape dismiss it. On the 640 by 480 minimum window, Close stays reachable. |
| PQ-FT-06 | Open both files under `failure/` | The card heading names the selected file. A damaged or unsupported file shows one short sentence and does not offer Retry. Menus stay usable. Image Information shows the decoder line when a decode was attempted. Inside an open folder, that failure keeps the folder position and does not replace the window with Open File, Open Folder, or Paste Path. A photo already on screen stays visible. |
| PQ-FT-07 | In File > Preferences select System, English, Spanish, French, and German, restarting after each explicit selection | Exactly one language radio is selected. Primary cataloged menus, actions, headings, and their accessible names change immediately, the explicit choice survives restart, accented glyphs render, and uncataloged advanced copy remains readable through the documented English fallback. |

### Power-user

| ID | Action | Required result |
| --- | --- | --- |
| PQ-PW-01 | Keyboard-only first image | `O` or `Ctrl/Cmd+O` opens a file; `Ctrl/Cmd+Shift+O` opens a folder; Left/Right, Home/End, Page Up/Page Down browse. |
| PQ-PW-02 | Open `sequences/two-page.tiff` and `sequences/two-size.ico` | `[` and `]` plus Image Information and View step one page. Documents do not play. Crop and Spot Heal block a step. |
| PQ-PW-03 | Open all three `sequences/two-frame.*` animations | GIF, WebP, and APNG play in bounds. While paused, `[` and `]` step frames. |
| PQ-PW-04 | Open `visual/small.png` and `visual/large.png`; drag in image view, then repeat while holding Space in Crop and Spot Heal, including over a crop handle; release Space before releasing the mouse; open Help | The image shows an open hand and drags directly to pan, with a closed hand during the drag. Space temporarily pans in editing tools without moving the crop or painting; releasing it restores the edit tool and stops that pan. Space tap fits. Double-click toggles Fit/Actual Size, while a prior drag does not count as its first click. `Ctrl/Cmd+0` fits, `Ctrl/Cmd+1` is actual size, and `+` / `-` zoom around the viewport center. Wheel or trackpad zoom keeps the pointer location fixed within the reachable-image bounds. Drag far past each edge, then resize, rotate, and change docks: at least 32 logical pixels of each image axis remain reachable, or the whole axis when smaller. In a window the small source fills the frame. View can cap Fit at actual size for this session only, and that choice is not saved. After zooming and panning, enter fullscreen: the complete image fits the available screen, including enlargement of small sources. Actual Size remains exact; subsequent wheel steps do not jump. Exit fullscreen and check window Fit. Rotation, flips, and an active crop selection survive fitting. The Windows open and closed hands are distinct compact silhouettes scaled for the display DPI. At 640 by 480 the percentage remains reachable and opens Fit, Actual Size, Zoom In, and Zoom Out by mouse or keyboard. Help lists the mouse gestures. |
| PQ-PW-05 | Panels | `T`, `G`, and `I` show Tools, Folder Previews, and Image Information. Persistent chrome never covers the photo. |
| PQ-PW-06 | Replace a disposable copy of `editing/source.png` with `editing/replacement.png` and press F5. Repeat after making an unsaved crop before the external replacement | The clean case reloads without blanking. The unsaved-edit case keeps the last good frame, does not discard the crop, and asks for F5. |
| PQ-PW-07 | Spot Heal a disposable `editing/source.png`, finish the tool, use Save As, then Trash the source | Heal success and the continuing top cue identify the in-memory Save As boundary. `Ctrl/Cmd+Shift+S` exports a copy containing the repaired pixels while the source stays unchanged. Delete moves the visible image to Trash, and its routine result stays in top chrome instead of covering the photo. `U` restores the recoverable receipt when the platform can prove it. |
| PQ-PW-08 | Open `mosaic/01-wide.png`; press Up to enter Full-Image Collage; wait for the group to settle; traverse it with Left and Right; resize between landscape and portrait; toggle fullscreen; use Page Down and Page Up; step Down back to 4 photos and open one with another Down, open another with Enter, and another with a click; repeat entry with `Shift+G`; then cite `twelve_landscape_photos_fill_the_screen_in_justified_rows`, `source_aspects_define_tiles_without_equal_cell_letterboxing`, `collage_accepts_twelve_photos_and_tiny_views_stay_safe`, `collage_tile_enlarges_a_complete_small_image_without_changing_its_aspect`, `no_eviction_insert_rejects_pressure_without_displacing_existing_images`, and `mosaic_loading_announcement_is_stable_until_the_terminal_count` from the candidate workflow | The first Up shows 4 photos, the next Up shows 9, and the next shows 12. At that densest level the first and second groups contain 12 full photos each and the third contains two in natural order. Every photo preserves all four corner markers and its aspect ratio, with no crop or thumbnail substitution. Actual aspect ratios define dense justified rows with narrow gutters, including 3:4 portrait tiles and panoramic tiles, rather than equal empty cells. Complete small sources enlarge inside their exact tiles. Windowed Fit also fills the frame, and a session-only View control can cap that Fit at actual size. The collage reflows only when another complete photo becomes ready. Selection, position-only accessible names, Up entry, Down, Enter, click, groups, fullscreen, and Escape remain coherent. The cited tests prove dense aspect-aware geometry, complete tile enlargement, bounded no-eviction admission, and one stable loading announcement followed by a terminal count; if a real host reaches a memory or display limit, it shows fewer complete photos with the matching explicit status. |
| PQ-PW-09 | Copy at least 20 images to one disposable folder, open it, then press Delete on each fully presented image as quickly as presentation permits while earlier Trash moves remain active. Press Delete once before a deliberately slow image finishes opening | Every fully presented image is accepted without waiting for the prior platform move and the next neighbor begins presentation immediately. The active count remains visible in top chrome without covering the photo. Platform moves drain in order, the loading image is not admitted and gets an explicit wait reason, a failure stops unsubmitted requests with a path-free count, and `U` refers only to the latest safely recoverable completed move. |
| PQ-PW-10 | Follow [Two-up culling with Unrated](ACCESSIBILITY.md#two-up-culling-with-unrated) on fresh copies. Check the first and second writes, reopen, then run the All control. | Record focus and embedded XMP for each file. Only 2-moon.jpg changes on the first write. Only 3-star.jpg changes on the second. All retains Moon after rating. Record actual speech separately for each screen reader. |
| PQ-PW-11 | Open a copy of `compare/1-sun.jpg` and press Ctrl/Cmd+P. Compare Fit and Fill. Set 4 x 6 inch landscape stock and a centered 1.8 inch square crop in Exact size. Cancel the export, then explicitly export a fresh local PDF. | Cancel creates no file. Record the observed PDF page and image bounds in points (432 x 288 and 129.6 x 129.6), crop position and spooler job count (zero). On Windows also cancel the native dialog. On macOS and Linux verify the PDF-only notice. Keep physical output and sandbox checks separate. |

For [#397](https://github.com/blisspixel/viewr/issues/397), inspect the
exported PDF independently at PQ-PW-11. Use symmetric margins, unlock the
aspect ratio and leave trim marks off. Run this read-only check on the
original export before sending it to a driver or another PDF editor.

```text
python -B scripts/check_print_pdf.py <exported.pdf>
```

Record both the PDF and RGB SHA-256 values. To check the actual pixels,
add `--expected-rgb-sha256 <digest>`. Use an independently checked centered
640 x 640 crop of the 960 x 640 fixture, starting at (160, 0). Hash the
packed RGB8 bytes in row order, top to bottom, without a header or padding.
A different JPEG decoder can round samples differently. Inspect any
difference before accepting the result. Never derive the expected value
from the PDF under test.

The checker accepts only this
single-photo viewr export layout, up to 2 MiB. It checks the page tree,
image placement, 640 x 640 RGB raster size, print scaling preference and
object offsets. When the export embeds an ICC profile, it checks the RGB
header, cleared timestamp and profile ID, required tags and tag bounds.
Inspect the crop visually against the source. The checker cannot establish
color accuracy, source identity, spooler activity or actual print scale.

With symmetric margins, the image
starts at (151.2, 79.2) points from the bottom left. Check the page size,
image transform and `/PrintScaling /None` separately. For a physical receipt,
record printer model, driver, effective stock, printable offsets, scaling and
borderless settings. At 100% measure both sides in mm and report each signed
difference from 45.72 mm. Keep the source PDF and driver-produced output
distinct. Report a missing printer, driver error or unavailable backend
explicitly. A PDF cannot close the physical row.

Repeat Cancel and export in each sandbox package with its own build digest.
Record the destination grant, whether the file appeared and the job count.
Check denial outside the grant with disposable fixtures. Keep these results
separate from the portable archive and record any unsupported operation.

### Admin

| ID | Action | Required result |
| --- | --- | --- |
| PQ-AD-01 | `viewr doctor` | Reports binaries, worker protocol, windowing libraries, and graphics runtimes. A passing last line is not proof that a window opened. |
| PQ-AD-02 | Inspect the installation contract in the candidate archive and open File > Default Image Viewer | README and INSTALL identify v0.8.14 as the preview and its immutable install target. The named modal states that file associations are opt in, provides the platform-specific PNG and JPEG route, and blocks background actions. No background updater runs, and no instruction disables platform security. Automated clean install, update, uninstall, and rollback checks run in CI; manual interactive association and bundle acceptance remain open for v0.9.0. |
| PQ-AD-03 | Help > Get latest release | The Update modal names the running version, refuses to check a network, and only the explicit button hands the release URL to the browser. `viewr update` is a separate user-run command shipped since v0.8.0. |
| PQ-AD-04 | Unsigned preview | OS trust warnings may appear. Docs do not tell anyone to disable platform security. |

### Failure recovery

| ID | Action | Required result |
| --- | --- | --- |
| PQ-RC-01 | Launch directly with `failure/malformed.png` | The empty canvas does not claim a previous image is visible. Retry is not offered for this damaged file. Image Information keeps the decoder line. |
| PQ-RC-02 | Delete a disposable `editing/source.png` outside viewr | The last good frame stays. A polite status says the selected path no longer names that file. |
| PQ-RC-06 | Put fresh copies of `compare/1-sun.jpg` and `failure/malformed.png` together. With All and Name order, open Sun and step to the damaged PNG. After the error, press 5. Check both files, then return to Sun, wait for presentation, press 5 and confirm the disclosure if offered. Reopen Sun. | Record the failed selection, visible filename and rating notice. Both files stay unchanged at the blocked step even if Sun remains visible. Only Sun receives 5 stars in XMP after recovery. Record the announcement and readback. |

### Candidate automated prerequisites

The following fault states have no safe deterministic trigger in the production
interface on every platform. They are candidate-wide automated prerequisites,
not instructions to add a hidden release fault mode. Each platform record still
contains these IDs, but its observation cites the exact candidate CI run and the
named test or controlled job. The same provenance is expected in all three
records.

| ID | Automated procedure | Required result |
| --- | --- | --- |
| PQ-RC-03 | In the exact candidate CI test job, run the workspace suite containing `crop_preview_disconnect_copy_and_recovery_priority_are_truthful`, `dropped_and_panicking_workers_have_stable_terminal_failures`, and `dropped_worker_and_panicking_worker_are_observable_terminal_failures`. | Executor loss becomes a named terminal recovery state. Crop or preview work that cannot continue tells the user to close and reopen before retrying that path. |
| PQ-RC-04 | In the exact candidate CI test job, run the workspace suite containing `recovery_blocks_only_actions_that_need_the_unsettled_owner` and its Undo Trash unsettled-state assertions. | Undo Trash does not claim a settled receipt, and another Trash move stays blocked while restore ownership is unsettled. |
| PQ-RC-05 | In the exact candidate CI test and GUI-performance jobs, run the startup support matrix, missing-library copy tests, doctor tests, and Linux Xvfb software-Mesa presentation probe. | Missing presentation dependencies produce actionable non-zero launch diagnostics, `doctor` names the same class of gap, and the controlled software-GPU environment presents successfully. |

### Visual polish and budgets

| ID | Action | Required result |
| --- | --- | --- |
| PQ-VS-01 | Empty, opening, and error cards | Opaque themed surfaces, AA text, stable geometry across unchanged frames, no vertical drift. |
| PQ-VS-02 | Light, Dark, Console, and inspection backgrounds | Chrome tokens stay AA. Letterbox pixels match the specified palette: Dark `#0B0E14`, Light `#F4F5F7`, and Console `#010502`. Image pixels are unchanged by Appearance. |
| PQ-VS-03 | Move the window repeatedly between the differently scaled displays or sessions named in the platform metadata, then cite `profile_refresh_follows_monitor_identity_changes` and `returning_to_a_prior_monitor_is_a_new_identity` from the candidate workflow | Text, focus rings, and panels stay usable throughout the required platform scale coverage. The manual result records every move. The named automated checks prove display-profile refresh on monitor identity changes without pretending a portable archive exposes internal ICC-refresh state. |
| PQ-VS-04 | Run the candidate-binary performance procedure below | Window-ready, first-pixel, navigation, idle-redraw, memory, 50,000-file, and decoded-cache numbers meet [PERFORMANCE.md](PERFORMANCE.md). The observation records every required rollup value and both tested executable SHA-256 values. |

## Display fidelity

For [#406](https://github.com/blisspixel/viewr/issues/406), use a separate
synthetic folder. Leave the 44 release fixtures unchanged. Record the checkout,
binary hashes, OS, window system, monitor settings and display profile changes
with each run. Generate once and reuse the same files for both builds.

```text
cargo run --locked -p viewr --example gen_display_fixtures -- <new-directory>
```

Start the viewer with `VIEWR_LOG=debug` for the diagnostic pass. Check Image
Information and record these stages separately.

| Stage | Evidence to record |
| --- | --- |
| Source and working pixels | File hash, embedded ICC, conversion status, working format. Current SDR decoding converts supported RGB profiles to sRGB and quantizes to RGBA8. |
| Sampling | Upload format, premultiplication, full or reduced texture, zoom and background. A linear RGBA16F alpha texture alone says nothing about monitor depth. |
| Display conversion | Display ICC applied by viewr, OS policy or sRGB fallback. Record the observed Advanced Color flag separately from the format. |
| Presentation | Actual surface format from the upload log, then independent native evidence for the color space declared by the presenter and accepted by the compositor. Leave unavailable facts unknown. |
| Physical output | Display model, active mode, profile, available headroom or bit depth where verifiable, visible artifacts and measurement method. Screenshots cannot establish final gamut, bit depth or headroom. |

1. Compare `01-ramps.png` at 100% and Fit. Its 16-bit top ramp spans the full
   range. The bottom spans codes 0 through 4092. Record banding, crushed shadow
   steps and neutral casts, including expected SDR quantization.
2. Compare `02-display-p3.png` with `03-srgb-reference.png`. The upper row
   exceeds sRGB and the lower row fits. The reference shows clipped SDR.
   The fixture test checks the decoded patches within one code value per
   channel. Independent D65 XYZ tests check the linear conversion before
   clipping. Matching the clipped reference does not qualify P3 output.
3. Zoom `04-alpha.png` and `05-texture.png` to 75%, 100% and 125% over the
   checkerboard. Look for magenta bleed on the green diagonal, dark fringes,
   uneven gradients or shimmer in the 1, 2, 4 and 8 pixel checks.
4. In Print Preview, enable Grayscale (2.2) with Relative Colorimetric intent
   and gamut warning on `06-proof.png`. Repeat with Perceptual. Only the red
   square should be marked. It covers 25% of source pixels. Record the measured
   preview percentage and intent. Disable proofing and check the original.
5. Move the same image A to B to A between differently profiled displays.
   Repeat with Print Preview open, then change the profile on one monitor
   and refocus viewr. Check attribution, unchanged UI colors, canvas and
   preview agreement, no doubled conversion and no unexpected edit. Recheck
   file hashes. An unchanged encoding should reuse the current texture.

Qualify Windows Advanced Color on and off with the actual DXGI color space,
macOS with the layer color space and display headroom, and each Wayland
compositor separately. Include X11 and an unsupported path. Expect sRGB
fallback on ambiguous shared X11 roots and unknown Windows capability.
The current build does not request live P3, HDR or EDR presentation.

Repeat without diagnostic logging for timing. Against the same baseline,
record sample counts, p95 navigation and zoom latency, peak decoded cache
bytes and measured output differences. Leave missing measurements open.
The GUI budget probe covers navigation and memory, not physical display
fidelity or interactive zoom latency.

## Candidate-binary performance procedure

Use the extracted, archive-verified candidate binary, not a local build. Run the
harness from a clean checkout of the recorded candidate commit. It creates and
deletes its own deterministic 16-image, 50,000-image, and 4096-square cache-stress
corpora. The fixture artifact alone is intentionally small and is not performance
evidence.

First verify the archive and sidecar as described above. The archive extracts into
an archive-prefix directory, and both `viewr` and `viewr-decode` are under `bin/`.
Run the required session commands from the candidate checkout. The harness removes
an inherited `VIEWR_DECODE_BIN`, requires the colocated worker, copies both
verified executables into a private harness directory, and hashes those copies
before and after the complete run. On Windows, make the tested display primary
and run this one-line PowerShell command first at 100% scale. Repeat it at 150%
and 200% after changing the primary display scale, session label, and filename to
`windows-150` and `windows-200`:

```text
python -B scripts/performance_gate.py --binary <extracted-directory>/<archive-prefix>/bin/viewr.exe --no-xvfb --idle-diagnostics --session-label windows-100 --report-file docs/release-evidence/product-quality/v0.8.15/performance/windows-100.json
```

On macOS, make the built-in Retina display the main display and run once with
`macos-retina`, then make the external display the main display and run once with
`macos-external`. Use the same value for the session label and filename. The
report records a one-way SHA-256 identity, built-in and Retina flags, and measured
scale for the main display. On Linux, run in the native sessions named below:

```text
python -B scripts/performance_gate.py --binary <extracted-directory>/<archive-prefix>/bin/viewr --no-xvfb --idle-diagnostics --session-label <session> --report-file docs/release-evidence/product-quality/v0.8.15/performance/<session>.json
```

Use `linux-wayland` and `linux-x11` in the corresponding native sessions. For the
Xwayland variant, also set `WINIT_UNIX_BACKEND=x11` so the measured report records
that explicit backend selection. The Wayland session does not require Xwayland or
`DISPLAY`; its actual renderer identity comes from viewr's wgpu adapter. For the
required software renderer, use an X11 or Xwayland session with `DISPLAY`, install
`glxinfo`, confirm that `glxinfo -B` names Mesa llvmpipe or softpipe, then run:

```text
WGPU_BACKEND=gl LIBGL_ALWAYS_SOFTWARE=1 python -B scripts/performance_gate.py --binary <extracted-directory>/<archive-prefix>/bin/viewr --no-xvfb --idle-diagnostics --session-label linux-mesa-software --report-file docs/release-evidence/product-quality/v0.8.15/performance/linux-mesa-software.json
```

The complete committed report set is exactly `windows-100`, `windows-150`,
`windows-200`, `macos-retina`, `macos-external`, `linux-wayland`, `linux-x11`, and
`linux-mesa-software`, each with the `.json` suffix. Each report contains no path,
refuses to overwrite earlier evidence, includes both candidate executable SHA-256
values, measured display or session evidence, sanitized renderer controls, and all
raw probe records, enforced budgets, exact folder-growth value, summary, and pass
or fail state. Each raw probe records the backend, name, device type, and driver
of the wgpu adapter that actually presented its frames. Only the software-Mesa
session also records the environment's OpenGL query. The gate rejects impossible
platform backends, adapter changes within one session, and raw runs copied between
any required sessions. Copy the
worst-case rollup into PQ-VS-04: window ready ms, first pixel ms, navigation
maximum ms, idle redraws, small RSS MiB, large RSS MiB, folder growth MiB,
large-folder image count, cache-stress entry count and MiB, `viewr` SHA-256,
`viewr-decode` SHA-256, and every report path. A generated failed report remains defect evidence. If the
harness fails before it can create a report, record the console diagnostic as a
Fail observation and do not invent numeric values. A failed or missing report
cannot close the gate.

## Recording a result

Create no result file in the repository until one platform run is complete. To
record as you go, start an unfilled record in a working directory outside the
repository:

```text
python -B scripts/product_quality_evidence.py prepare <working-directory> --platform <platform>
```

It fills the fixed metadata, leaves every other value and result empty, and lists
in a comment the terms each observation must name, so it fails validation until
real evidence is recorded. It never replaces an existing file. Store a completed run at
`docs/release-evidence/product-quality/<version>/<platform>.md`, using `windows`,
`macos`, or `linux` for the platform name. Its first line is
`# Product quality evidence: <platform>`. A two-column metadata table must contain
exactly Version, Candidate commit, Candidate workflow run, Fixture artifact,
Fixture manifest SHA-256, Artifact filename, Artifact SHA-256, Package type,
Operating system, Display scale, Graphics adapter, and Run date. Fixture artifact
is `product-quality-fixtures`; package type is `portable archive`. A second table
contains Check, Result, and Observation. It records every ID above exactly once
with Pass, Fail, or Approved exception. Every observation is substantive and
names what was exercised, what was observed, and which named host or session
produced it. Generic text such as `Observed expected behavior`, `Pass`, or `OK`
is rejected. An approved exception links the reviewed GitHub issue that owns it
and starts with `Low severity:` or `Medium severity:`. Critical and high-severity
exceptions cannot pass. The validator requires each manual row to name its
row-specific controls and outcomes plus the host or session. PQ-FT-04 and
PQ-VS-03 also cite their named candidate-workflow checks. PQ-RC-03 through
PQ-RC-05 are hard prerequisites: all three records repeat the same exact
candidate-run observation, and no exception can close them. PQ-VS-04 is also a
hard prerequisite and cannot close through an exception.

Validate each completed record and then the three-platform gate. The evidence
directory, record Version field, and archive names follow the workspace version
in `Cargo.toml`, which the validator reads directly:

```text
python -B scripts/product_quality_evidence.py check <platform-record.md>
python -B scripts/product_quality_evidence.py gate docs/release-evidence/product-quality/v0.8.15
```

The gate rejects missing or duplicate rows, generic observations, invalid archive
provenance, mixed candidate runs, incomplete performance sessions, and every
recorded failure. It uses GitHub CLI to prove that the recorded URL is a successful
manual `Release artifacts` run on `main` at the recorded commit and downloads that
run into a fresh temporary directory itself. It verifies all four archives with
the canonical archive verifier, including automated Intel macOS coverage, checks
the recorded archive digests, and compares every performance report's two
executable SHA-256 values with `bin/viewr[.exe]` and `bin/viewr-decode[.exe]` in
the applicable archive manifest. It
also recomputes every report summary from its retained raw runs and rejects hidden
playlist, cache, thumbnail, idle, adapter, or budget failures. The software-Mesa
session must prove that the actual viewr adapter is the controlled GL software
adapter, not merely that an unrelated graphics query found one. A caller-supplied
local artifact directory is never treated as run provenance. Manual candidate
runs store retained artifacts without compression so GitHub's reported artifact
sizes bound the bytes extracted by the CLI; the gate checks those sizes before
download and checks file and aggregate limits again afterward. Tag runs may use
normal artifact compression because they are not accepted as candidate evidence.

The check command accepts a complete failing record so a defect can be preserved
honestly before it is fixed. The gate also requires the exact nonempty synthetic
fixture set downloaded from that workflow run, verifies its per-file checksums,
and requires every platform to record the same checksum-manifest digest.

Use only synthetic filenames and fixtures. Do not include a personal image,
private path, raw metadata, or unrelated screen content. If the tested artifact
bytes change, the record no longer closes the gate.

Do not claim representative-hardware acceptance while any required platform row
is unrecorded. A known critical or high-severity product-quality defect still
blocks publication. v0.6.0 through v0.8.13 were tagged without these records,
and the v0.8.14 preview discloses the same gap. Automated gates do not substitute
for the hardware records.

## Trash on mounted volumes

For [#477](https://github.com/blisspixel/viewr/issues/477), use only
disposable synthetic files and scratch volumes. Record the exact candidate
digest, OS, filesystem, provider, Trash availability and outcome. Leave any
unavailable environment open. Never use personal drives.

| Platform | Ordinary control | Additional fixtures | Native qualification |
| --- | --- | --- | --- |
| Linux | Local filesystem | Unlocked LUKS, FUSE, distinct bind mount and removable media | Open |
| Windows | Local NTFS | Unlocked BitLocker, virtual disk, mounted folder and removable media | Open |
| macOS | Local APFS | Mounted encrypted disk image and removable media | Open |

### Linux encrypted FUSE and PDF results

Both checks used the published v0.8.14 Linux x86-64 portable viewer
(SHA-256 `4a0704017c79d83ac30d53bec6177fc67badf9e07df563e9392a5d57962982bc`)
in private headless Sway sessions with synthetic candidate fixtures.

**Trash and Undo** on Linux 7.3.10-5-omarchy with gocryptfs 2.7.0

1. With three JPEG copies in `test/` and no existing Trash, Delete moved
   `1-sun.jpg` to the encrypted mount's `.Trash-$uid/files`. The receipt
   recorded `Path=test/1-sun.jpg`. The hash and inode matched.
2. With the destination directory set to mode 0500, Delete on `2-moon.jpg`
   returned `trash_access_denied`. Moon stayed in the folder and playlist.
3. A copy of Star at Sun's original path blocked Undo. Both hashes survived.
   Moving the copy aside and retrying U restored Sun's original inode.
   All three source hashes matched.
4. After remounting read-only, Delete returned `trash_access_denied`.
   All three hashes still matched. The volume Trash held no files and
   the isolated XDG data directory remained empty.

**Same-device bind mounts** on Linux 7.3.10-5-omarchy x86-64 at
[`d828b49`](https://github.com/blisspixel/viewr/commit/d828b49c3486727c36404972eb332563fc0220ec)

A disposable probe linked to the release library called `move_to_trash`
and `restore_from_trash` inside a private bubblewrap 0.13.1 namespace.
Give the isolated home, five test directories and three redirected Trash
directories separate bind mounts. Confirm matching device numbers and
distinct mount IDs through `/proc/self/fdinfo` before proceeding.

1. With a read handle open, the control move preserved the inode and
   produced one relative receipt in the volume's own Trash.
2. Mounting another directory over the Trash root, `files` or `info`
   returned `trash_unavailable` in all three cases. A read-only source
   mount returned `trash_access_denied`. No file appeared in the isolated
   home or the redirected destinations.
3. Undo refused an occupied original path. Moving the collision aside
   and retrying restored the original inode. All five 2 x 1 PPM files
   retained SHA-256
   `ff88205cfc4a8a121a1c768a87d5cfa43141be7fbf0551f0c4e8790b8b69f265`.

A separate Xvfb run used the release viewer and two synthetic 720 x 480
PNGs with distinct modification times. Opening the newer blue image,
pressing Delete and waiting for the worker showed orange and produced a
relative receipt. U restored blue. For each of the three redirected
destinations, the worker reported one failure and zero moves. Orange
remained visible. Left returned to blue. A pixel sample, original inode,
both file hashes and empty redirected and home Trash locations confirmed
the outcome. Wait for worker completion before inspecting the directory.
One earlier rehearsal stopped during a move and left a receipt without
a payload while the source remained present.

On Linux, run `cargo test --locked -p viewr retry_after_interruption`
to reproduce that leftover state in a temporary directory. A retry must
reserve a different name. Undo with the old receipt must fail, and Undo
with the new receipt must restore the same inode and bytes while leaving
the old receipt intact. This test sets up the state directly.

**Process interruption on Linux Btrfs** used an optimized build at
`f0a31e5aac273a4ff1d33a367ac4aba9abc5aa82` on Linux 7.3.10-5-omarchy
x86-64 with Xvfb and software GL. Each run used a private home and
a fresh copy of the [24 synthetic files](PERFORMANCE.md#whole-loop-rehearsal).
The test delayed entry to or exit from the test viewer's `renameat2`
call, checked the on-disk state, then terminated that viewer with SIGKILL.

| Interruption | Result |
| --- | --- |
| Receipt written, before move | All originals remained. After restart Delete used a new suffix and Undo restored 01. Only the stale receipt remained, unchanged. |
| Move complete, before worker response | 01 stayed in Trash with its receipt. A second Delete advanced the display before exit, but 02 stayed in place. After restart Delete and Undo on 02 left 01 and its receipt unchanged. |
| Undo rename complete, before receipt cleanup | All original files returned. The old receipt remained with no payload. |

All 24 file identities and contents matched across source and Trash in
each case. See [#477](https://github.com/blisspixel/viewr/issues/477)
for build hashes. A separate [queued refusal](https://github.com/blisspixel/viewr/issues/447)
delayed the first rename for eight seconds and returned EACCES. Only one
rename was attempted. Two waiting requests were withdrawn and all 24
files remained in place with no receipts. Power loss, provider
disconnection, LUKS, removable hardware and other platforms still need
qualification.

**Keyboard rating checks** at `d828b49` on Xvfb with software GL

| Local input | SHA-256 |
| --- | --- |
| Release viewer | `563aa043319423db5acd8dc9b97de41c41acbb6c9b4ebd0d4ff8b1adf6451dc3` |
| Decode worker | `914b0ccf1ce43427c985397b58b025b44dcd9d3e2c11446258e53dfbae441da9` |
| Synthetic fixture manifest | `da30ff646d030092c4f1e31ce28933ee1a25925e330b51ffd4fb1d9ddb83e2a6` |

With name sorting, the [two-up sequence](ACCESSIBILITY.md#two-up-culling-with-unrated)
passed the `first` file check under both filters. Moon stayed focused
under All. Under Unrated, Star replaced Moon on the right. Shift+Tab,
Tab and 2 returned to single view on Sun and passed `second`. Selecting
the malformed PNG and pressing 5 left both files unchanged (`blocked`).
Reselecting Sun and confirming 5 passed `recovered`. Reopening all three
working folders preserved their final file checks. This local build
rehearsal covers visible results and XMP bytes. Native screen-reader
speech and candidate qualification remain open.

**PQ-PW-11 PDF export** with the GTK portal

On a copy of `compare/1-sun.jpg`, the run exercised Fit, Fill and Exact
size on 4 x 6 inch landscape stock without marks. Cancelling SaveFile
created no PDF. Retrying succeeded with zero portal Print calls. The
source SHA-256 stayed unchanged. The PDF SHA-256 was
`17bbc32789e5e6684505d03a158882afac0abd86ff32eae1d7a0856004b9e1c2`.

Both `scripts/check_print_pdf.py` and `qpdf --check` passed. The 432 x 288
point page placed the 129.6 point square at (151.2, 79.2) with
`/PrintScaling /None`. The 640 x 640 raster extracted by pdfimages matched
the centered source crop with zero mean absolute error. Ghostscript rendered
a centered 648 pixel square at 360 dpi. Physical scale, printer jobs and
installed sandbox behavior still need independent checks.

### Repeat the Linux redirect test

Run `cargo test --locked -p viewr --lib redirected_trash -- --nocapture`.
The test passes a temporary Trash location directly. Hosted Linux must also
have a separate writable filesystem at `/dev/shm`. On a local host without
one, the test reports the missing cross-device case and still checks a
same-mount symlink, a name collision and the earlier Undo.

On Linux x86-64 at `394a8df76a1724cb860f569f79b55441d5cc4b11`, a local
probe moved a synthetic image to a private Btrfs Trash. Redirecting the
data directory through a parent symlink to tmpfs and redirecting Trash
itself to tmpfs both left a second image unchanged and wrote nothing at
the destination. A collision on Undo preserved both files. Retrying after
clearing the collision restored the original bytes and inode. This
exercised filesystem boundaries without mounting an encrypted volume.

### Native volume checklist

1. Save source hashes and a listing of each disposable Trash. Move a
   control image and verify its sole new receipt, volume and exact Undo.
2. Keep an earlier Undo available. Exercise absent or unwritable Trash,
   read-only storage, a busy file, unstable identity and a redirected
   destination. For a refusal check source bytes, folder membership,
   earlier Undo and absence of copies or receipts outside the volume.
3. Occupy the original name before Undo. Confirm both files survive.
   Remove the disposable collision and retry the exact receipt.
4. Simulate provider loss during a move in a disposable test environment.
   Record any partial outcome. Check the folder refresh, pending queue,
   recovery warning and blocked removals. Verify diagnostics omit paths.
