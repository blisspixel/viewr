# Roadmap

The plan from an empty repository to a viewer people install to escape the bloat.
Phases are ordered by dependency, so each one builds on what came before. There are
no dates and no time estimates here on purpose. The order is the plan, and a phase
or version is finished when its Definition of done is true, not when a calendar
says so.

Two rules hold across every phase:

1. A feature ships only if it earns its place. When in doubt, leave it out. The
   restraint is the product.
2. The quality bar in STANDARDS.md applies from the first commit. Coverage target
   is 85 percent or higher on logic, the privacy invariant is enforced in CI, and
   the decode path is fuzzed. Quality is not a later phase, it is the baseline.

## Current position

| Item | State |
| --- | --- |
| Published install target | Immutable [v0.8.15](https://github.com/blisspixel/viewr/releases/tag/v0.8.15) with the [Linux D-Bus fix and viewer improvements](releases/v0.8.15.md) |
| Workspace version | `0.8.15`, published D-Bus and viewer patch |
| Source after that tag | [Publication evidence](PUBLISHING.md#v0815-publication) and status updates. The [desktop acceptance plan](ACCEPTANCE-PLAN.md) tracks remaining checks. |
| Active milestone | **v0.9.0** desktop validation on representative hardware, including assistive technology, installation, rollback and sandbox checks |
| Next version update | Advance to v0.9.0 in a reviewed change before collecting evidence on the frozen candidate |
| Next tag allowed | **v0.9.0** once the product gates pass, if the maintainer chooses to publish. Narrow patches for shipped defects follow the same verification process. |
| Later tags | Blocked until every earlier minor gate is closed |

Phases 0 through 5 and Phase 7 are complete for their local repository scope.
Phase 6 has broad core-format coverage, isolated optional AVIF/HEIC decoding,
honest capability reporting, and bounded TIFF/ICO page navigation. Camera RAW
sensor data is explicitly deferred from 1.0. A DNG or Sony ARW embedded
baseline JPEG is a labelled preview.
Phase 8 has local install paths, accessibility automation, native AccessKit,
performance budgets, hosted multi-OS CI, and the current checksummed and attested
but publisher-unsigned v0.8.15 archives. The v0.8.14, v0.8.13, v0.8.12, v0.8.11, v0.8.10, v0.8.9, v0.8.8, v0.8.7, v0.8.6, v0.8.5, v0.8.4, v0.8.3, v0.8.2, v0.8.1, v0.8.0, v0.7.11, v0.7.10, v0.7.9, v0.7.8, v0.7.7, v0.7.6, v0.7.5, v0.7.4, v0.7.3, v0.7.2, v0.7.1, v0.7.0, v0.6.5, v0.6.4, v0.6.3, v0.6.2, v0.6.1, v0.6.0, v0.5.0, v0.4.0, v0.3.0,
v0.2.0, and v0.1.x archives remain published history.
Human assistive-technology evidence, representative-hardware acceptance and
display fidelity remain open. Platform signing and notarization are deferred.

The shipped product already includes bounded GIF/WebP/APNG playback, bounded
TIFF page and ICO frame navigation, eight-way
EXIF orientation, RGB ICC-to-sRGB normalization, trilinear GPU mips, GPU-limited
previews with full-resolution export, last-good-frame navigation, async crop and
Save As, image information, Reload (`F5`), Spot Heal, About, and System, Light,
Dark, and Console appearances. It also includes a transient full-image collage
(Up steps from 4 to 9 to 12 aspect-aware tiles without a catalog or thumbnail
substitution), transient Two-Up Compare at linked zoom (`Shift+C`), and user-run
`viewr update`. View can open the next photo after an accepted rating for this session, and the
rating filter can show only unrated photos. Neither choice is saved. Opening a
folder starts on the first photo it can show, newest-modified by default, retains
a saved natural-name alternative, keeps routine Trash outcomes in top chrome,
makes Spot Heal persistence explicit, provides an opt-in platform association
guide for PNG, JPEG, and other selected types, accepts repeated fully presented
images through one bounded serialized Trash queue, and bundles English, Spanish,
French, and German interface catalogs covering first-run, About, Trash, wait
copy, rating failures, every top-chrome toast and navigation notice, and every
dialog, panel, and control including accessible names, enforced by a
pseudo-language render test. Camera RAW containers (`DNG`, `ARW`, `CR2`, `CR3`,
`NEF`, `RAF`, `ORF`, `RW2`) with an embedded baseline JPEG display that
labelled preview with its pixel size while sensor data stays unread.

Since v0.8.6, main also adds optical culling inspection (Image Information
RGB/luminance histogram, clipping zebras with `E`, GPU focus peaking with `P`,
and cursor-anchored Hold-to-Inspect 100%/200% loupe with `Z`), Horizon
Straighten in Crop (`C`), clipboard image paste (`Ctrl/Cmd+V`), zero-recompression
JPEG metadata-strip export (`jpeg_strip`), and unidirectional velocity-aware
burst prefetch within the 5-entry / 256 MiB neighbor cache budget.
File > Save Path types a destination when the
native Save As chooser returns no path. Appearance, default folder sort,
and language are the only persistent UI preferences. Each stores one validated
word and contains no image path or activity data.

v0.7.4 addresses the v0.7.3 Linux entry and window-loss feedback:
an always-available typed path, visible chooser recovery guidance, and retiring
a destroyed native drawable while accepted file work finishes. Issue
[137](https://github.com/blisspixel/viewr/issues/137) records this shipped patch;
the published v0.7.3 assets retain their original behavior.

v0.7.5 addresses copying the image on screen, plain-language open failures,
doctor output, and Windows path spelling. It also ships the Linux window
identity, two-line top-bar notices, and same-length rewrite rejection. The
published v0.7.4 assets retain their original behavior.

## Order of operations to 1.0

Work is a single dependency chain. Do not tag a later version while an earlier
gate remains incomplete. Patch releases such as v0.1.1 may fix shipped bugs or
security issues without pulling later milestone scope forward.

```text
v0.1.0  Public foundation          [released]
v0.1.1  Observable launch patch    [released]
v0.1.2  Backend and runtime patch  [released]
v0.1.3  OpenGL presentation patch  [released]
v0.1.4  Window fit patch           [released]
v0.1.5  Folder entry patch         [released]
   |
   v
v0.2.0  Reliability architecture   [released]
   |
   v
v0.3.0  Display-correct SDR preview  [released]
   |
   v
v0.4.0  File-coherence preview  [released]
   |
   v
v0.5.0  Format-contract preview  [released]
   |
   v
v0.6.0  Integrated product-quality beta  [released, hardware matrix open]
   |
   v
v0.6.1  Shipped-feedback patch           [released, same matrix open]
   |
   v
v0.6.2  Curation and localization patch  [released, same matrix open]
   |
   v
v0.6.3  Localization coverage patch      [released, same matrix open]
   |
   v
v0.6.4  Network storage & culling patch  [released, same matrix open]
   |
   v
v0.6.5  Status discoverability patch     [released, same matrix open]
   |
   v
v0.7.0  Accessibility and collage preview [released, acceptance rows open]

v0.7.1  Rating scan and installer recovery patch [released, acceptance rows open]

v0.7.2  Launch fallback patch             [released, acceptance rows open]

v0.7.3  Focused viewer polish patch       [released, acceptance rows open]
v0.7.4  Linux entry and window-loss patch [released, acceptance rows open]
v0.7.5  Copy and recovery patch           [released, acceptance rows open]
v0.7.6  Transparency patch                [released, acceptance rows open]
v0.7.7  Damaged-file and Save Path patch  [released, acceptance rows open]
   |
   v
v0.7.8  Format and command patch          [released, acceptance rows open]
   |
   v
v0.7.9  Viewing and Linux-archive patch   [released, acceptance rows open]
   |
   v
v0.7.10 Composed-language patch           [released, acceptance rows open]
   |
   v
v0.7.11 Failed-open patch                 [released, acceptance rows open]
   |
   v
v0.8.0  Release-readiness beta            [released, acceptance rows open]
   |
   v
v0.8.1  Security and compare patch        [released, acceptance rows open]
   |
   v
v0.8.2  Security, concurrency, QoL patch  [released, acceptance rows open]
   |
   v
v0.8.3  Security, a11y, l10n, QoL patch   [released, acceptance rows open]
   |
   v
v0.8.4  Security, a11y, l10n, QoL patch   [released, acceptance rows open]
   |
   v
v0.8.5  macOS worker, decoder and Compare patch [released, acceptance rows open]
   |
   v
v0.8.6  Print preview, guides, resize, Save As [released, acceptance rows open]
   |
   v
v0.8.7  RAW previews, culling, straighten, paste [released, acceptance rows open]
   |
   v
v0.8.8  Linux ARM64, speed, hardening, fuzz [released, acceptance rows open]
   |
   v
v0.8.9  RAW pairs/IPC, color, soft-proof, Linux Trash [released, acceptance rows open]
v0.8.10 RAW IPC, soft-proof, preview/pair hardening [released, acceptance rows open]
v0.8.11 Ratings, edit/print, commits, GPU hardening [released, acceptance rows open]
v0.8.12 Compare, JPEG, histogram and print corrections [released, acceptance rows open]
v0.8.13 D-Bus and display corrections [released, acceptance rows open]
v0.8.14 Volume-local Trash and print corrections [released, acceptance rows open]
v0.8.15 Linux D-Bus and viewer corrections [released, acceptance rows open]
   |
   v
v0.9.0  Product-quality release candidate [next minor]
   |
   v
v1.0.0  Stable viewer
   |
   +--> optional post-1.0 candidates (below)
```

| Version | Role | Why this order | Required outcome |
| --- | --- | --- | --- |
| **v0.1.0** | Public foundation, released | Ship a usable, honest baseline | Released: fast file and folder viewing, bounded decoding, ratings and filters, Source Privacy, Trash and Undo, Open With on Windows, focused editing, privacy invariants, coverage floor, immutable checksummed archives, attestations, and explicit unsigned-preview limits. |
| **v0.2.0** | Reliability architecture beta | Later features must not deepen unowned async races | Background details, animation, crop, save, thumbnails, and prefetch have one bounded job owner. Stale work cannot mutate a newer selection or edit. Failure paths are observable and recoverable. Native glue is thin. Race contracts are tested. Logic coverage stays at least 85 percent. |
| **v0.3.0** | Display-correct SDR preview | Wrong color fails the primary job even if the app is fast | Tagged SDR output matches reference conversions. Display profile refreshes when the window moves between monitors. Worker-decoded images preserve color status. Deterministic sRGB fallback stays visible. Wide-gamut and HDR stay off until a higher-precision path is proven. |
| **v0.4.0** | File-coherence preview | Viewers sit beside editors and downloaders | External edits, replacement, rename, deletion, and noisy watcher events produce deterministic visible states without blanking the last good frame or discarding unsaved edits. Open With reaches supported user-mediated chooser APIs on all three platforms. |
| **v0.5.0** | Format-contract preview | Format breadth without honest page and color contracts misleads users | Multi-page and multi-frame containers expose bounded, identifiable navigation. The format table distinguishes decode, animation, page, metadata, and color behavior. Camera RAW either meets the isolated-worker bar or is explicitly deferred from 1.0. |
| **v0.6.0** | Integrated product-quality beta | Isolated green checks do not prove the product feels right | Primary first-time, power-user, admin, failure-recovery, and visual-polish paths pass on representative Windows, macOS, and Linux hardware. Startup, navigation, memory, mixed-DPI, multi-monitor, empty, loading, and error states meet budgets with no unresolved high-severity product-quality issue. |
| **v0.7.0** | Accessibility preview | Implementation can be green while real AT fails | Automated semantic, contrast, keyboard, native Windows UI Automation, and cross-platform build checks pass. Release notes disclose missing Narrator, VoiceOver, Orca, and representative-hardware evidence. A known critical or high-severity defect still blocks publication. |
| **v0.8.0** | Release-readiness beta | Install and update must be boring before trust theater | The release workflow verifies attestations before a draft is published, `scripts/release_artifact.py verify-published` repeats the 12-asset provenance and manifest check, and CI installs published v0.7.4, updates to the workspace candidate, verifies `viewr doctor`, reinstalls, rolls back to verified v0.7.4, re-updates, and uninstalls on Linux, Windows, and the portable Apple Silicon command (with Linux opt-in XDG associations and Windows isolated PATH/shortcut lifecycle checks). Application-bundle install, interactive Windows/macOS association acceptance, and Apple Silicon desktop validation remain open. Keep missing representative-hardware and assistive-technology rows visible without claiming acceptance. Unsigned candidates remain acceptable only with an explicit trust boundary. |
| **v0.9.0** | Product-quality release candidate | Freeze scope to measure one build across all desktops | Full security, dependency, fuzz, coverage, performance, privacy, accessibility, packaging, upgrade, rollback, documentation and hardware matrices pass on the exact candidate. |
| **v1.0.0** | Stable viewer | Confirm that the v0.9 results hold | Repeat the product checks on the final build. Docs match artifacts. Normal workflows need no developer tools. No known critical or high-severity defect remains. |

### Immediate focus

**Immediate focus: v0.9 desktop validation** on Windows, macOS and Linux.
Use [validation by environment](PRODUCT-QUALITY.md#validation-by-environment)
to identify the machine, fixtures and observations each check needs.

Both v0.9 and 1.0 can be completed with a non-publishing candidate run.
Neither milestone requires a public tag, binary publication, a store listing,
publisher credentials, platform signing or notarization. Any public release
must still pass [release verification](PUBLISHING.md#release-verification).

The product scope for v0.6.0 through v0.8.15 is public, but its artifact-bound
Windows, macOS, and Linux acceptance rows and eight performance reports were not
collected. That missing evidence is carried forward as open acceptance work. It
is not a claim attached retroactively to the immutable published releases.

#### What is next and why

Use the [desktop acceptance and engineering plan](ACCEPTANCE-PLAN.md)
for the next experiment, required equipment and stop conditions for each
open issue. Start with data safety and rehearse the desktop checks before
freezing a candidate.

| Next work | Issue | Gate / Timing | Why this order |
| --- | --- | --- | --- |
| Native installation, sandbox and file-association acceptance | [Installation](INSTALL.md) | v0.9.0 gate | Validate the macOS bundle, interactive Windows and macOS association choices, and a local Linux package on Wayland and X11. Test the installed sandboxes. |
| Apple Silicon desktop validation | [#202](https://github.com/blisspixel/viewr/issues/202) | v0.9.0 gate | [Archive verification](VERIFY.md) checks both Mach-O deployment records. Any Apple Silicon generation can cover desktop testing. Record [minimum OS evidence](PRODUCT-QUALITY.md#manual-matrix) separately. |
| Screen-reader qualification of keyboard two-up culling with Unrated filter | [#364](https://github.com/blisspixel/viewr/issues/364) | v0.9.0 gate | [AccessKit checks](ACCESSIBILITY.md#two-up-culling-with-unrated) cover focused right-pane replacement as the list shrinks. [Local keyboard and XMP checks](PRODUCT-QUALITY.md#linux-encrypted-fuse-and-pdf-results) passed. Narrator, VoiceOver, Orca and translated catalogs still need native checks. |
| Physical print output, desktop print/PDF receipts, and sandbox confinement checks | [#397](https://github.com/blisspixel/viewr/issues/397) | v0.9.0 gate | [Linux PDF export](PRODUCT-QUALITY.md#linux-encrypted-fuse-and-pdf-results) matched the source crop. Native driver, physical output and installed sandbox checks remain open. |
| Volume-local Trash and Undo | [#477](https://github.com/blisspixel/viewr/issues/477) | Patch qualification | [v0.8.14 guards](DESIGN.md#volume-local-trash) cover normal moves, rejection and uncertain outcomes. [Linux rehearsals](PRODUCT-QUALITY.md#linux-encrypted-fuse-and-pdf-results) covered encrypted FUSE, bind mounts and interruptions before and after rename. Test provider disconnection with work pending, LUKS, removable media and native Windows and macOS volumes. |
| Whole-culling-loop qualification beyond first-pixel speed | [#447](https://github.com/blisspixel/viewr/issues/447) | Isolated pre-1.0 or post-0.9 track | The [local Btrfs run](PERFORMANCE.md#linux-culling-on-local-btrfs) queued four moves without injected delay and restored the intended photo. A [separate Linux refusal](https://github.com/blisspixel/viewr/issues/447) withdrew two queued requests and preserved the prior Undo. Repeat on physical desktops and measure input to display latency. |
| Algorithm-agile long-horizon update trust | [#446](https://github.com/blisspixel/viewr/issues/446) | Isolated pre-1.0 or post-0.9 track | [Release verification](PUBLISHING.md#release-verification) can require a reviewed source and signer commit. The [independent trust plan](PUBLISHING.md#independent-update-trust-qualification) still needs a provider and rollback tests. |
| True 10-bit and Display P3 wide-gamut GPU presentation | [#406](https://github.com/blisspixel/viewr/issues/406) | Isolated pre-1.0 or post-0.9 track | Run the [display checks](PRODUCT-QUALITY.md#display-fidelity) on each native path. Live wide-gamut output needs a supported surface, verified compositor color space and physical display results. |
| Scaled JPEG quality and latency | [#416](https://github.com/blisspixel/viewr/issues/416) | Isolated pre-1.0 or post-0.9 track | Thumbnails, collage and single-image neighbor prefetch already use scaled JPEGs. Compare [filmstrip, scanline, full and scaled results](PERFORMANCE.md#jpeg-preview-tradeoffs) before changing the production decoder. |
| System-decoder HEIC evaluation inside the isolated decode worker | [#419](https://github.com/blisspixel/viewr/issues/419) | Isolated pre-1.0 or post-0.9 track | Evaluates OS decoders on macOS and Windows without bundling C codecs in default pure-Rust archives or weakening worker confinement. |
| Upstream GPU, UI, and rendering crate alignment (`wgpu 31`, `skrifa`, `moxcms`) | [#235](https://github.com/blisspixel/viewr/issues/235) | Isolated dependency gate | Held on upstream compatibility (`egui-wgpu`, `epaint`, `image`); move as one compatible graph with refreshed licenses and passing GPU/color tests. |
| Camera RAW sensor decoding beyond embedded baseline JPEG previews | [#185](https://github.com/blisspixel/viewr/issues/185) | Post-1.0 | Blocked on a decoder licensing decision and bounded isolated-worker qualification; embedded previews stay clearly labelled in the meantime. |

### Next steps to v0.9.0

1. Retain and carry forward the Windows 50,000-file rating evidence and three-OS
   lifecycle checks already shipped in v0.8.0: six optimized Windows 50,000-file
   runs on
   2026-12-07 passed with 18.38 to 23.74 second worker wall times, zero settled
   idle redraws, and zero late wakes; CI verifies clean install, reinstall,
   update from published v0.7.4, explicit rollback, uninstall, Linux identity
   migration and opt-in `xdg-mime` registration, isolated Windows PATH and Start
   menu lifecycle, and the repeatable 14-asset `scripts/release_artifact.py
   verify-published` provenance check.
2. Check application-bundle installation on macOS, interactive file associations
   on Windows and macOS, and startup on Apple Silicon. Exercise a locally built
   Linux Flatpak or equivalent package on Wayland and X11.
3. Continue the three representative-platform rows and eight performance
   sessions in [PRODUCT-QUALITY.md](PRODUCT-QUALITY.md) against one exact
   candidate. Run the validator when all rows exist. Published v0.6 through v0.8
   tags cannot acquire this evidence retroactively.
4. Continue the Narrator, VoiceOver, and Orca rows in
   [ACCESSIBILITY.md](ACCESSIBILITY.md), including translated names, focus,
   loading, crop, ratings, high contrast, and text size. Record and fix defects.
   These rows are required to claim native assistive-technology acceptance,
   but their absence does not stop preview development or publication.

### Execution waves and exit criteria

1. **Stabilize main.** Run CI, fuzzing and the dependency audit. Check
   [#235](https://github.com/blisspixel/viewr/issues/235) against the resolved
   graph on each upstream change. Move wgpu with egui-wgpu, skrifa with
   epaint, and moxcms with image and jxl-oxide. Require one compatible graph,
   refreshed license and Flatpak records, and passing GPU and color tests.
   Keep unrelated upgrades out of a frozen candidate.
2. **Rehearse acceptance.** Generate the checksummed fixture set. Rehearse
   [filtered compare](ACCESSIBILITY.md#two-up-culling-with-unrated) for
   [#364](https://github.com/blisspixel/viewr/issues/364), including the All
   control. Use the [fixture rating check](PRODUCT-QUALITY.md#candidate-fixture-artifact)
   for PQ-PW-10 and failed-load recovery (PQ-RC-06). Check print and PDF
   geometry in PQ-PW-11 separately from physical and sandbox receipts.
   Check layout, keyboard recovery and translated speech in each
   catalog. Fix failures before freezing. Use any available Apple Silicon Mac.
   Keep minimum OS checks under
   [#202](https://github.com/blisspixel/viewr/issues/202) separate from
   performance testing. Record the actual chip, OS, architecture, binary
   hash, launch, decode, rating and failure recovery for each run.
   Keep the declared deployment floor until the runtime evidence supports it.
3. **Verify the frozen build.** Record the commit, candidate run and hashes
   of the final archives and executables. On clean desktops, record actual
   OS trust prompts and verify installation, launch and worker confinement.
   Exercise Linux package isolation, portals and file associations on Wayland
   and X11. Keep system protections enabled.
4. **Qualify one candidate.** Collect all three platform records and eight
   performance reports, including mixed DPI, display profiles and large
   folders. Bind Narrator, VoiceOver, Orca and Apple Silicon results to that build.
   Check upgrade, rollback, uninstall and default handlers. Run the evidence
   validator and full candidate checks. Rebuild and repeat on changed artifacts.
   Complete v0.9 only when the rows pass. For 1.0 repeat the gate, reconcile
   installation docs and resolve all critical and high findings.
5. **Keep separate investigations isolated.** Before changing Trash, compare
   platform handle guarantees with staging, crash recovery and Undo behavior
   using synthetic races and fresh review. For Rust tooling, port one check
   at a time with equivalent positive and negative fixtures before replacing
   its existing gate. Require a licensed repair corpus before extending Spot
   Heal and a high-precision display path before HDR. Measure clipboard and
   touch demand before expanding scope.
6. **After 1.0.** For [#185](https://github.com/blisspixel/viewr/issues/185)
   first resolve decoder licensing. Then require a bounded isolated worker,
   approved fixtures, orientation and color checks, fuzz seeds and resource
   tests before claiming sensor support. Keep the preview label throughout.
   Revisit the remaining candidates under the scope rules below.

### Focused viewer polish

Small usability and security fixes support the existing viewer scope while
v0.9 desktop validation remains open. Hardware and accessibility checks still
require evidence from the candidate.

| Item | State | Acceptance |
| --- | --- | --- |
| Default hand interaction | Shipped v0.7.3 | Image view shows a distinct open hand and drags directly to pan, closing the hand during a drag. Windows uses a compact DPI-scaled bitmap rather than its four-way native fallback. Space temporarily pans in Crop and Spot Heal without moving a crop handle or painting. Release restores the edit tool. Chrome retains its own gestures. |
| Platform typography and Console restraint | Shipped v0.7.3 | Installed platform sans and monospace fonts load once through bounded local reads with validated bundled fallbacks. Localized menus stay reachable. Console uses softer phosphor colors, themed controls, a thinner collage selection border, and smaller crop visuals with unchanged drag targets. |
| Quiet rating status | Shipped v0.7.3 | Unsupported formats keep their JPEG-only scope note in the rating menu. The viewing strip keeps actionable JPEG ratings and errors. |
| Explicit Exit | Shipped v0.7.3 | File exposes Exit or Quit viewr and Ctrl+Q or Cmd+Q. Menu, shortcut, and native window close share pending-write completion behavior. |
| Fullscreen Fit | Shipped v0.7.3 | Entering fullscreen fits the complete image to the available viewport, including small sources. Returning refits the window. Actual Size remains exact and subsequent wheel zoom remains continuous. Rotation, flips, and crop selection survive fitting. |
| Direct-file folder navigation | Shipped v0.7.3 | Windows folder scan and decode agree on child identity and version evidence after a legacy directory probe. An unchanged scanned neighbor opens; changed or substituted sources remain rejected. Synthetic direct-file navigation is checked with 319 images. |
| Mouse-control discoverability | Shipped v0.7.3 | Localized Help lists drag-to-pan, wheel/trackpad zoom, double-click Fit/Actual Size, and Back/Forward navigation. |
| Canvas background accuracy | Shipped v0.7.3 | Theme and inspection backgrounds decode sRGB once before clearing the sRGB surface. Displayed Dark, Light, Console, and high-contrast colors match their specified palette values. |
| Pan recovery and bounds | Shipped v0.7.3 | Keep at least 32 logical pixels of each image axis reachable, or the complete axis when smaller. Recheck after zoom, rotation, resize, and dock changes. Preserve direct motion within bounds. Fit remains a one-action recovery. Tests cover rotated and tiny images and docked viewports. |
| Zoom readout as a control | Shipped v0.7.3 | The existing percentage opens Fit, Actual Size, Zoom In, and Zoom Out. It remains visible at 640 by 480, supports keyboard focus and activation, and exposes translated accessible names. |
| Reliable path entry | Shipped v0.7.4 | Keep the editable Image or folder path field on the empty card and File > Open Path while viewing. Enter opens without consuming viewer shortcuts. Native chooser cancellation or unavailability points to path entry, Paste Path, and drop. |
| Linux desktop identity | Shipped v0.7.5 | Wayland app_id and X11 WM_CLASS use `io.github.blisspixel.viewr`, matching the desktop entry and icon. Optional source-install instructions add a per-user launcher without changing default handlers. The native X11 smoke check verifies both class names. |
| Recovery notice readability | Shipped v0.7.5 | Top-bar notices use up to two lines within the existing height. Render tests use platform fonts, inspect painted text for clipping, and cover long filenames, page and rating controls, and translated recovery copy. Complete hover and accessible text remain available for longer messages. |
| Copy the viewed image | Shipped v0.7.5 | Right-click, Edit > Copy, and Ctrl/Cmd+C copy the on-screen pixels, including unsaved rotation, flips, applied crop, and Spot Heal. Images larger than 33554432 pixels are refused with an explanation. Opening an image from clipboard pixels stays a candidate. |
| Doctor report readability | Shipped v0.7.5 | `viewr doctor` colors only the status tag on a terminal, uses one lowercase tag case, and wraps doctor rows and help to the terminal width while keeping the hanging indent. A failed report counts critical checks and warnings, and the install sentence matches the number of failed window rows. Piped output, `NO_COLOR`, and `TERM=dumb` stay plain. |
| Plain-language failed opens | Shipped v0.7.5 | A failed open shows one catalog sentence. Retry appears only when a later try can succeed. Image Information keeps the decoder's own line. `viewr benchmark` prints that sentence, and `--verbose` adds the decoder line. |
| Windows catalog spelling | Shipped v0.7.5 | On Windows, a file dialog and a folder listing that differ only in capitalization name the same file. The catalog keeps its rating, Trash and a folder refresh cannot bring that file back under the other spelling, and the session stores the listing's spelling. Other platforms stay case-sensitive. |
| Same-length rewrite rejection | Shipped v0.7.5 | A same-length in-place rewrite is rejected when the filesystem leaves the change time unchanged. Accepted sources keep an in-memory SHA-256 witness on every platform and fail closed before a rating or metadata write. The digest is not stored or logged. |
| Transparency inspection | Shipped v0.7.6 | Checkerboard is the last View > Image Background choice and is session-only. Any alpha below 255 composites in premultiplied linear light over the background; opaque images stay on the sRGB replace path. Stored pixels and Save As are unchanged. Image Information shows `Transparency: yes` only for those images. Tests prove detection, premultiply, checker colors and cell size, menu order, and the information line. A hardware screenshot, collage upload capture, and animation frame were not collected. |
| Local decode proof | Shipped v0.7.6 | Image Information ends with the measured local decode time for a successful file open, rounded to 0.1 ms, and whether the sandboxed worker or the in-process decoder produced it. The line states that decoding used no network. A crop does not clear it. In-memory diagnostics do not show it. |
| Doctor decode self-test | Shipped v0.7.6 | `viewr doctor` names the in-memory PNG decode self-test and that it used no network. |
| Damaged JPEG open | Shipped v0.7.7 | A JPEG missing its end-of-image marker whose decoded image ends in the grey fill used for a missing scan fails to open. The sentence is that the file is damaged or incomplete. `viewr benchmark` skips that file with the same sentence. A complete JPEG is unchanged. |
| RGB PNG icons | Shipped v0.7.7 | ICO entries stored as PNG, including 24-bit RGB PNG, decode through the PNG decoder. BMP icon entries stay on the ICO decoder. |
| Localized Image Information values | Shipped v0.7.7 | File size, aperture, focal length, and exposure use the active language's decimal separator. English keeps a period. Spanish, French, and German use a comma. Counts below 1 KiB stay whole numbers. |
| CLI help columns | Shipped v0.7.7 | `viewr help` keeps the command and description columns aligned. A narrower terminal wraps the description under that column. |
| Typed Save Path | Shipped v0.7.7 | File > Save Path types a destination when the native chooser returns no path. The field starts with the suggested JPEG name beside the open file. An existing destination still asks before replacement, and an invalid path reports Save failed. The path is not persisted. |
| Named missing formats | Shipped v0.7.8 | A failed open names AVIF, HEIC, and camera RAW and does not offer Retry. The worker error carries a stable format token. Camera RAW stays deferred. |
| Damaged WebP and TIFF | Shipped v0.7.8 | Truncated WebP and TIFF files report that the file is damaged or incomplete, the same sentence truncated JPEG, PNG, and GIF use. |
| Damaged ICO | Shipped v0.7.8 | A truncated ICO whose image data lies outside the file reports that the file is damaged or incomplete and does not offer Retry. An empty ICO directory and an overflowing image offset use that same sentence. |
| JPEG end marker | Shipped v0.7.8 | A JPEG whose final 4 KiB contains no end-of-image marker fails to open as damaged and does not offer Retry. A cut-off scan can decode as a full image that does not end in the grey fill, so those pixels are not shown. A JPEG that still has the marker is unchanged. The shipped v0.7.7 row above records the narrower grey-fill rule. |
| Version command contract | Shipped v0.7.8 | `viewr version --help` and `viewr help version` print help. An extra argument exits 2. `--version` and `-V` still print the version. |
| Benchmark path errors | Shipped v0.7.8 | A missing directory and a file are different errors, the path is included as typed, and no table header is printed until the path is a directory. |
| Installer script scope | Shipped v0.7.8 | The install command downloads one immutable installer script. The script installs the newest stable release unless a version is set. |
| Stable folder order | Shipped v0.7.8 | Digit runs of equal value keep the shorter run first, so `img2` stays before `img02` and `img10`. Names that differ only by case stay adjacent in byte order. A folder refresh does not follow directory read order. |
| AppleDouble sidecars | Shipped v0.7.8 | Folder scans and `viewr benchmark` skip files whose names start with `._`. Opening that path explicitly still attempts to decode it. |
| Windowed Fit | Shipped v0.7.9 | Windowed Fit fills the frame. View > Cap Fit at actual size restores the previous cap for this session and is not saved. Actual Size stays one source pixel per display pixel. Fullscreen Fit still fills. |
| Collage density | Shipped v0.7.9 | Up steps from 4 to 9 to 12 photos around the selection. Down steps back one level and then opens the focused photo. Page Up and Page Down move by the current level. |
| Advance after rating | Shipped v0.7.9 | View > Advance after rating is off at launch and lasts for the session. An accepted rating opens the next photo in the active filter and does not wrap. A failed write and the first-rating disclosure stay put. The choice is not saved. |
| Unrated filter | Shipped v0.7.9 | Rating Filter > Unrated keeps rejected, conflicting, unsupported, unreadable, and still-loading photos out. The menu shows how many numeric ratings are already known. The choice is not saved. |
| Embedded RAW preview | Shipped v0.7.9 | A DNG or Sony ARW file shows its largest decodable embedded baseline JPEG and labels that size as a preview. The sensor image is not decoded. Opening that preview does not say that container pages are unavailable. |
| First showable photo | Shipped v0.7.9 | Opening a folder starts on the first photo viewr can show. A camera RAW file stays in the folder. |
| JPEG rating time | Shipped v0.7.9 | Rating a JPEG puts that file's previous modification time back. Latest First keeps the photo in place. |
| Shortcut list | Shipped v0.7.9 | Help > Keyboard Shortcuts, `?`, and F1 open the same shortcut list as About. |
| Rating notice lifetime | Shipped v0.7.9 | A saved or cleared rating message leaves the top bar when the visible photo changes. |
| Windows Trash undo | Shipped v0.7.9 | Undo Trash on Windows restores a photo after Delete, including when the listing hides the file extension. A JPEG rating stays in the file. |
| Arrow glyphs | Shipped v0.7.9 | Interface arrows stay drawable when the selected sans has no arrow glyphs. The bundled Hack face supplies those symbols. |
| Linux archive floor | Shipped v0.7.9 | The v0.7.9 Linux archive was linked on Ubuntu 24.04. Its measured GLIBC floor is 2.39. The published v0.7.8 archive still needs glibc 2.43. |
| JPEG XL LF channel lengths | Shipped v0.7.9 | Adaptive low-frequency smoothing rejects channel buffers that do not share one grid instead of asserting. A release build no longer aborts on that malformed stream. |
| Composed interface language | Shipped v0.7.10 | Spanish, French, and German own the status sentences that join a name, a count, or a measurement to the rest of the line. English wording stays the same. Native review of the whole catalog remains open. |
| Failed open beside a preview | Shipped v0.7.11 | A kept RAW preview beside a file that cannot open keeps its filename. The failed-open status stays a reading gap away from the notice. The preview does not gain an Unrated or Reading chip. A rating key names the failed file and says to move to a photo. |
| Failed-open filename slice | Shipped v0.8.0 | A failed open in the default 1000 by 720 window keeps the 120px filename slice in German, French, Spanish, and English. The rating notice uses the shorter move-to-a-photo sentence when the full sentence does not fit in two lines beside that slice. When the shorter sentence also does not fit, it truncates and the open status yields until the notice clears. The full sentence stays the tooltip and the accessible value. A wider window keeps the full sentence. |
| Two-up compare at linked zoom | Shipped v0.8.1 | `Shift+C` or View > Two-Up Compare compares two photos side by side inside the existing 640 MiB transient budget with linked zoom and pan, pixel-aligned or relative alignment status, `Tab` pane focus, rating/Trash/Undo support on the focused pane, and `Enter`/`Escape` exit to single photo or collage. |

Touch gestures and slideshow remain separately tracked candidates. The
viewing-control changes add no preference, catalog, or activity history.

### Version state and update points

| State | Version shown by builds | Durable identity | What changes next |
| --- | --- | --- | --- |
| Public release | `0.8.15` | Immutable tag and release assets | Never rewritten; a shipped correction uses a new patch tag |
| Focused patch released | `0.7.3` | Candidate commit `4ecac81ba39a01ea905a2c2d30f21363df009cfe`, [candidate run 37109729410](https://github.com/blisspixel/viewr/actions/runs/37109729410), and tag commit `10002a0f8e13de160b41bf95978ab96df2e404a9` | [Release run 37112869774](https://github.com/blisspixel/viewr/actions/runs/37112869774) passed and published twelve immutable assets. Public archives, checksums, manifests, and provenance verified; v0.8 remains open |
| Linux entry patch released | `0.7.4` | Candidate commit `884f2d60f241455ca2c7d28d68bee0928b122a8a`, [candidate run 37149506754](https://github.com/blisspixel/viewr/actions/runs/37149506754), and tag commit `e9c12c336da0a8a6cb4284ae94c2739ddcf7cafc` | [Release run 37152808216](https://github.com/blisspixel/viewr/actions/runs/37152808216) passed and published twelve immutable assets. Public archives, checksums, manifests, and provenance verified; installed Windows binaries match. v0.8 remains open |
| Copy and recovery patch released | `0.7.5` | Candidate commit `933e6aa44d961e961b53292306f54c54518d3530`, [candidate run 39552315440](https://github.com/blisspixel/viewr/actions/runs/39552315440), and tag commit `653b0a7f5606b1cafb02cf37ad93f1939a946688` | [Release run 39557759631](https://github.com/blisspixel/viewr/actions/runs/39557759631) passed and published twelve immutable assets. Public archives, checksums, manifests, and provenance verified; installed Windows binaries match. v0.8 remains open |
| Transparency patch released | `0.7.6` | Candidate commit `8a12def388f2a43399fa5bff9ede571ae907729f`, [candidate run 40076650027](https://github.com/blisspixel/viewr/actions/runs/40076650027), and tag commit `349440a1ffab1a6ff0c98d8206277b7798e0fa5c` | [Release run 40080077413](https://github.com/blisspixel/viewr/actions/runs/40080077413) passed and published twelve immutable assets. Public archives, checksums, manifests, and provenance verified; extracted Windows doctor passed. v0.8 remains open |
| Damaged-file patch released | `0.7.7` | Candidate commit `809bc555515488de62eb970a77f941873090f316`, [candidate run 41383540069](https://github.com/blisspixel/viewr/actions/runs/41383540069), and tag commit `b2aca9940b1c61a8399f254d85c848491f01c1ce` | [Release run 41389245578](https://github.com/blisspixel/viewr/actions/runs/41389245578) passed and published twelve immutable assets. Public archives, checksums, manifests, and provenance verified; extracted Windows doctor passed. v0.8 remains open |
| Format and command patch released | `0.7.8` | Candidate commit `3098ede5c398569c4ae6fe2dc3d086f0549e8d62`, [candidate run 43903900271](https://github.com/blisspixel/viewr/actions/runs/43903900271), and tag commit `d4e3f089f9e80d3a6fab9f15bdee6a196dcc304a` | [Release run 43917419083](https://github.com/blisspixel/viewr/actions/runs/43917419083) passed and published twelve immutable assets. Public archives, checksums, manifests, and provenance verified; extracted Linux doctor passed. v0.8 remains open |
| Viewing and Linux-archive patch released | `0.7.9` | Candidate commit `c85a59458812648a3dc3a08fb4370e619f557454`, [candidate run 45931780878](https://github.com/blisspixel/viewr/actions/runs/45931780878), and tag commit `a0bb2f1bb1217566a3765c62468aa5a9be749a98` | [Release run 45937983450](https://github.com/blisspixel/viewr/actions/runs/45937983450) passed and published twelve immutable assets. Public archives, checksums, manifests, and provenance verified; extracted Linux doctor passed and the measured GLIBC floor is 2.39. Hardware, screen-reader, and file-association rows were open at release. This is not v0.8.0 |
| Composed-language patch released | `0.7.10` | Candidate commit `344049641d95aa14030466d904c6a7dbcd2821c1`, [candidate run 46725139903](https://github.com/blisspixel/viewr/actions/runs/46725139903), and tag commit `ea04ff3a02ffc12ce441e32ccdbf43d65444873a` | [Release run 46746513189](https://github.com/blisspixel/viewr/actions/runs/46746513189) passed and published twelve immutable assets. Public archives, checksums, manifests, and provenance verified; extracted Linux doctor passed and the measured GLIBC floor is 2.39. Hardware, screen-reader, and file-association rows were open at release. This is not v0.8.0 |
| Failed-open patch released | `0.7.11` | Candidate commit `7bb90ee1ba92289d4916ed6ac8e5af7acc2fafe4`, [candidate run 46966947074](https://github.com/blisspixel/viewr/actions/runs/46966947074), and tag commit `ceadb7efbfa2c8244999b1c86f8736a1bf29a227`. Earlier candidate run 46908863197 was invalidated by the pin-project-lite 0.2.19 refresh | [Release run 46988606610](https://github.com/blisspixel/viewr/actions/runs/46988606610) passed and published twelve immutable assets. Public archives, checksums, manifests, and provenance verified; extracted Linux doctor passed and the measured GLIBC floor is 2.39. Hardware, screen-reader, and file-association rows were open at release. This is not v0.8.0 |
| Carried acceptance work | `0.9.0` after its version update | Full commit SHA plus one non-publishing candidate run | Collect open hardware and assistive-technology rows on a new candidate; never backfill a published tag |
| v0.8 release line | `0.8.0` | Candidate commit `d23e97f7e6f923fee8ab7aa0e752778b6b366eb1`, [candidate run 47944252973](https://github.com/blisspixel/viewr/actions/runs/47944252973), and tag commit `17947495b074da9dc41388289951e84f3d268dbf` | [Release run 47957603442](https://github.com/blisspixel/viewr/actions/runs/47957603442) passed and published twelve immutable assets. Local `verify-published` and extracted Windows `viewr doctor` passed; Linux GLIBC floor is 2.39. Hardware, screen-reader, macOS bundle, Windows/macOS interactive association, and native catalog rows were open at release |
| Security and compare patch released | `0.8.1` | Candidate commit `8d93fb4a21568b650b4becadb082ee454e20d48d`, [candidate run 48098010386](https://github.com/blisspixel/viewr/actions/runs/48098010386), and tag commit `20dec71c7537426e84ad201d83c4b28ce736c516` | [Release run 48134207940](https://github.com/blisspixel/viewr/actions/runs/48134207940) passed and published twelve immutable assets. Local `verify-published` and extracted Windows `viewr doctor` passed; Linux GLIBC floor is 2.39. Hardware, screen-reader, macOS bundle, Windows/macOS interactive association, and native catalog rows were open at release |
| Security, concurrency, and quality patch released | `0.8.2` | Candidate commit `1ff4d2067e35b3be34cd630ff198c5b2bd386742`, [candidate run 49472677149](https://github.com/blisspixel/viewr/actions/runs/49472677149), and tag commit `963314726bcb88feb1f8744eedfa78d7b096f9ae` | [Release run 49487355356](https://github.com/blisspixel/viewr/actions/runs/49487355356) passed and published twelve immutable assets. Local `verify-published` and extracted Windows `viewr doctor` passed; Linux GLIBC floor is 2.39. Hardware, screen-reader, macOS bundle, Windows/macOS interactive association, and native catalog rows were open at release |
| Security, reliability, accessibility, and QoL patch released | `0.8.3` | Candidate commit `275287684cd3097081eab10567251ad0ca62789d`, [candidate run 49557180436](https://github.com/blisspixel/viewr/actions/runs/49557180436), and tag commit `29b1d000230758270378937215654b7377f147ac` | [Release run 49567726072](https://github.com/blisspixel/viewr/actions/runs/49567726072) passed and published twelve immutable assets. Local `verify-published` and extracted Windows `viewr doctor` passed; Linux GLIBC floor is 2.39. Hardware, screen-reader, macOS bundle, Windows/macOS interactive association, and native catalog rows were open at release |
| Security, reliability, accessibility, and QoL patch released | `0.8.4` | Candidate commit `26ad2a27141456e2cce413ef042dde92e0fe5422`, [candidate run 49668036546](https://github.com/blisspixel/viewr/actions/runs/49668036546), and tag commit `c255e4e72b60af651a8e27fde540ae367e083273` | [Release run 49680933426](https://github.com/blisspixel/viewr/actions/runs/49680933426) passed and published twelve immutable assets. Local `verify-published` and extracted Windows `viewr doctor` passed; Linux GLIBC floor is 2.39. Hardware, screen-reader, macOS bundle, Windows/macOS interactive association, and native catalog rows were open at release |
| macOS worker, decoder and Compare patch | `0.8.5` | Candidate commit `afaecf36c008d27f5aeebff8f5e4c26e09670583`, [candidate run 50179375186](https://github.com/blisspixel/viewr/actions/runs/50179375186) | All four archives and synthetic fixtures verified. Headless M6 worker and preview checks passed. [Release run 50187734094](https://github.com/blisspixel/viewr/actions/runs/50187734094) published 12 verified assets from the signed tag on commit `7a835d09423985a51c58d9b830756ab626f5738d`. Hardware and screen-reader acceptance remain open. |
| Print preview, guides, resize, and Save As | `0.8.6` | Candidate commit `97586e782a117e1af41adfc69a816f57367d949a`, [candidate run 50902280328](https://github.com/blisspixel/viewr/actions/runs/50902280328) | All four archives and synthetic fixtures verified. [Release run 50914208448](https://github.com/blisspixel/viewr/actions/runs/50914208448) published 12 verified assets from the annotated tag on commit `5123a2fef88c347797e7afc2e001626320cbd97d`; extracted published Windows `viewr doctor` passed. Print/PDF, hardware, and screen-reader acceptance remain open. |
| RAW previews, optical culling, straighten, paste, and culling speed | `0.8.7` | Candidate commit `4de6d3180b9350f54e2c330fa7fd4dcba2c68872`, [candidate run 50967141310](https://github.com/blisspixel/viewr/actions/runs/50967141310) | All four archives and synthetic fixtures verified. [Release run 50975954730](https://github.com/blisspixel/viewr/actions/runs/50975954730) published 12 verified assets from the annotated tag on commit `da0bf456c942ade74caf343c7f77522034fae0f3`; extracted published Windows `viewr doctor` passed. Print/PDF, hardware, and screen-reader acceptance remain open. |
| Linux ARM64, witness SHA-256, scaled JPEG thumbs/collage, hardening, and fuzzing | `0.8.8` | Candidate commit `4cddf1a8b1e3288d83e1055ae5d9e2cc9ea5db09`, [candidate run 51739159438](https://github.com/blisspixel/viewr/actions/runs/51739159438) | All five archives (including `aarch64-unknown-linux-gnu`) and synthetic fixtures verified; Linux x86-64 and ARM64 GLIBC floor is 2.39. [Release run 51749346263](https://github.com/blisspixel/viewr/actions/runs/51749346263) published 14 verified assets from the annotated tag on commit `471dc78ebcd213400e2a90ba620a79f4950f6164`; extracted published Linux x86-64 `viewr doctor` passed (`0.07 ms`). Print/PDF, hardware, and screen-reader acceptance remain open. |
| RAW pair culling, ranged RAW IPC, DCF Adobe RGB, prefetch/polling, Print soft-proofing, Linux Trash/portal, and hardening | `0.8.9` | Candidate commit `5378450246acc72daf90b98ab49b905ccffbaef3`, [candidate run 51843074841](https://github.com/blisspixel/viewr/actions/runs/51843074841) | All five archives (including `aarch64-unknown-linux-gnu`) and 44 synthetic fixtures verified; Linux x86-64 and ARM64 GLIBC floor is 2.39. [Release run 51864202509](https://github.com/blisspixel/viewr/actions/runs/51864202509) published 14 verified assets from the annotated tag on commit `537ade50921c35f0e4276252409ff8c4763aeedc`; extracted published Linux x86-64 `viewr doctor` passed (`0.11 ms`). Print/PDF, hardware, and screen-reader acceptance remain open. |
| Ranged RAW IPC, witness, DCF Adobe RGB, opacity, directory watch, reduced preview upgrades, Print soft-proofing, and RAW+JPEG pair redirects | `0.8.10` | Candidate commit `f83fa8e7f8e55cf4f97046913c4a7d2b6880c766`, [candidate run 51910657944](https://github.com/blisspixel/viewr/actions/runs/51910657944) | All five archives (including `aarch64-unknown-linux-gnu`) and 44 synthetic fixtures verified; Linux x86-64 and ARM64 GLIBC floor is 2.39. [Release run 51919888693](https://github.com/blisspixel/viewr/actions/runs/51919888693) published 14 verified assets from the annotated tag on commit `c4f4a95d203d329e428a32814d9634753acdc7ea`; extracted published Linux x86-64 `viewr doctor` passed (`0.08 ms`). Print/PDF, hardware, and screen-reader acceptance remain open. |
| XMP ratings, installers, updater, ZIP verification, crop/edit/heal/print, handle-relative commits, GPU RGBA16F, loupe, X11 ICC, and Compare upgrades | `0.8.11` | Candidate commit `6c4d78435da9f81c8048259ac81aa9599b55a128`, [candidate run 51976303760](https://github.com/blisspixel/viewr/actions/runs/51976303760) | All five archives (including `aarch64-unknown-linux-gnu`) and 44 synthetic fixtures verified; Linux x86-64 and ARM64 GLIBC floor is 2.39. [Release run 51999063566](https://github.com/blisspixel/viewr/actions/runs/51999063566) (attempt 2) published 14 verified assets from the annotated tag on commit `ee7caa46fb3be409576cab0ed98ae985455a15a6`; extracted published Linux x86-64 `viewr doctor` passed (`0.08 ms`). Print/PDF, hardware, and screen-reader acceptance remain open. |
| Compare ratings, playlist lookups, JPEG prefetch, histogram sampling and print bounds | `0.8.12` | Candidate commit `d7b4787a6e80761b7ba653786a3219a26087cf23`, [candidate run 52058502956](https://github.com/blisspixel/viewr/actions/runs/52058502956) | Verified all five archives and 44 fixtures. [Release run 52074512375](https://github.com/blisspixel/viewr/actions/runs/52074512375) published 14 verified assets from `09babb2949339f46b3ecb74bcd718c17d5b43429`. Published Linux x86-64 `viewr doctor` passed (0.17 ms). Native acceptance remains open. |
| Linux D-Bus and display profiles | `0.8.13` | Candidate commit `b22d9d3ab50d9ebbc5dc46d9865e051640a5d560`, [candidate run 52201956629](https://github.com/blisspixel/viewr/actions/runs/52201956629) | Verified all five archives and 44 fixtures. [Release run 52216769012](https://github.com/blisspixel/viewr/actions/runs/52216769012) published 14 verified assets from `4b7a6b81bc35fca0594e8c30d98429f6164aa9b0`. Published Linux x86-64 `viewr doctor` passed (0.43 ms). Native acceptance remains open. |
| Volume-local Trash, culling and print corrections | `0.8.14` | Candidate commit `4fbcbbf47e1aec65901706c31cb5e73f6e81e3c8`, [candidate run 52402457278](https://github.com/blisspixel/viewr/actions/runs/52402457278) | Verified all five archives and 44 fixtures. [Release run 52416731197](https://github.com/blisspixel/viewr/actions/runs/52416731197) published 14 verified assets from `492bb0b2f03de4def78f7c93268c7ca04e150550`. Published Linux x86-64 `viewr doctor` passed its PNG check in 0.13 ms. Native acceptance remains open. |
| Linux D-Bus and viewer patch | `0.8.15` | Candidate commit `60643f1173c82a5377de452443735e1952407868`, [candidate run 52806010924](https://github.com/blisspixel/viewr/actions/runs/52806010924) | Verified all five archives, 44 fixtures and the Linux GUI gate. [Publication](PUBLISHING.md#v0815-publication) verified all 14 assets. |

The semantic version is not changed on every development commit. Before a
milestone evidence cycle starts, it is advanced once to the target version so the
binary, archives, release notes, and records agree. Until that update, a manual
candidate remains an exact-commit build of the current workspace version. The
complete invalidation and status-only exception rules live in
[PUBLISHING.md](PUBLISHING.md#version-state-policy).

### Release rules

1. Patch releases such as v0.1.1 fix shipped behavior or security issues only.
2. A later milestone cannot compensate for an earlier failed gate.
3. Scope may be removed or explicitly deferred when evidence says it does not
   belong in 1.0. Acceptance criteria are not weakened to preserve a version label.
4. There are no calendar promises or duration estimates.
5. v1.0 is earned when the v0.9 evidence holds on the final candidate.

## Release gate

This table is the operational front door. Detailed phase history remains below,
but completed history does not override an open gate here.

| Gate | Status | Evidence or next action |
| --- | --- | --- |
| Public repository and hosted quality | Complete | `main` is public and protected. The README badge and [GitHub Actions](https://github.com/blisspixel/viewr/actions) are the live status. Exact candidate identities belong in their evidence records rather than this durable planning summary. |
| Security intake and release integrity | Complete | Private vulnerability reporting, Dependabot alerts and security updates, secret scanning, push protection, and immutable releases are enabled. |
| First public pre-1.0 release | Complete | [v0.1.0](https://github.com/blisspixel/viewr/releases/tag/v0.1.0) is immutable. [Release run 30643016336](https://github.com/blisspixel/viewr/actions/runs/30643016336) published the exact 12-asset set with attestations. Public installer commands use fixed-version release URLs. |
| First-run failure is observable | Complete | [v0.1.1](https://github.com/blisspixel/viewr/releases/tag/v0.1.1) makes a missing windowing library, a missing session, and a failed GPU surface print an actionable message and exit non-zero, and `doctor` reports window presentation instead of implying it. [Release run 31897338683](https://github.com/blisspixel/viewr/actions/runs/31897338683) published the exact 12-asset set with attestations from `cca11a2`. [v0.1.2](https://github.com/blisspixel/viewr/releases/tag/v0.1.2) then resolved the windowing backend itself and made a session with no Vulkan or OpenGL runtime a named, critical doctor failure. [v0.1.3](https://github.com/blisspixel/viewr/releases/tag/v0.1.3) restored OpenGL presentation by handing the display connection to the graphics instance, and CI now presents a frame through that backend on a virtual X session. An independent playtest of the published v0.1.3 Linux archive then opened a window on a software-Mesa virtual X session with no Vulkan driver, after `doctor` named `libxkbcommon-x11-0`, `libegl1`, and `libegl-mesa0` and stayed red until they were installed. That playtest also found the window opening under a 137px dock, which [v0.1.4](https://github.com/blisspixel/viewr/releases/tag/v0.1.4) fixed by bounding and placing the first window inside its monitor. An independent playtest of the published v0.1.4 Linux archive then measured that window at 1000 by 560 logical pixels at +140+40 on the same 1280 by 800 session, 29 physical pixels clear of the dock, matching the published bound and placement arithmetic. That round found the command line rejecting a folder while `viewr help` promised that a folder opens its first naturally sorted image, which [v0.1.5](https://github.com/blisspixel/viewr/releases/tag/v0.1.5) fixed by classifying every externally supplied path once. |
| Protected `main` policy | Complete | Seven always-running CI checks, linear history, and conversation resolution are required; force pushes and deletion are blocked. Pull requests do not require an independent approval. |
| Reliability architecture | Complete | Released as [v0.2.0](https://github.com/blisspixel/viewr/releases/tag/v0.2.0) from [CI run 32153785138](https://github.com/blisspixel/viewr/actions/runs/32153785138), [fuzz run 32153785164](https://github.com/blisspixel/viewr/actions/runs/32153785164), and [release run 32154781070](https://github.com/blisspixel/viewr/actions/runs/32154781070) on commit `1839702`. Every background operation has one bounded event-loop-owned job, stale work cannot mutate a newer selection or edit, failure paths are observable including a decode worker that dies, native glue is limited to five named integration surfaces, race contracts are tested, and owned-logic line coverage is 90.59 percent against an 85 percent floor. |
| Display correctness | Complete for tagged SDR | Released as [v0.3.0](https://github.com/blisspixel/viewr/releases/tag/v0.3.0) from [CI run 32281431906](https://github.com/blisspixel/viewr/actions/runs/32281431906), [fuzz run 32281431889](https://github.com/blisspixel/viewr/actions/runs/32281431889), and [release run 32282658062](https://github.com/blisspixel/viewr/actions/runs/32282658062) on commit `4cbcca1`. Tagged SDR output matches published reference conversions; unmanaged Windows-legacy and real X11 apply the admitted display ICC and refresh it when the window changes monitor; worker-decoded images keep an explicit color status; managed compositors stay tagged sRGB; wide-gamut and HDR remain off. |
| File coherence | Complete for v0.4 | Released as [v0.4.0](https://github.com/blisspixel/viewr/releases/tag/v0.4.0) from [CI run 32310138360](https://github.com/blisspixel/viewr/actions/runs/32310138360), [fuzz run 32310138375](https://github.com/blisspixel/viewr/actions/runs/32310138375), and [release run 32310142370](https://github.com/blisspixel/viewr/actions/runs/32310142370) on commit `645edcd`. External replacement reloads when edits are safe, reminds with F5 when they are not, keeps a durable last-good-frame status when the path is gone, follows a rename by object identity, and rescans folder membership; Open With uses native user-mediated choosers on Windows, macOS, and Linux. |
| Format contract | Complete for v0.5 | Released as [v0.5.0](https://github.com/blisspixel/viewr/releases/tag/v0.5.0) from [CI run 32333137825](https://github.com/blisspixel/viewr/actions/runs/32333137825), [fuzz run 32333137800](https://github.com/blisspixel/viewr/actions/runs/32333137800), and [release run 32333672485](https://github.com/blisspixel/viewr/actions/runs/32333672485) on commit `1a1eec1`. Multi-page TIFF and ICO expose bounded identifiable navigation without auto-play. The format table distinguishes decode, animation, page, metadata, and color. Camera RAW is explicitly deferred from 1.0. |
| Integrated product quality | Shipped through v0.8.8; hardware matrix open | The representative-hardware acceptance evidence was not collected for the published tags. The matrix and candidate-artifact contract remain in [PRODUCT-QUALITY.md](PRODUCT-QUALITY.md). Three platform records, eight performance reports, and an accepted validator result are still needed to claim that evidence. This claim does not gate preview development. |
| Human accessibility evidence | Automated coverage shipped; manual acceptance open | Automated semantics, contrast, and Windows UI Automation checks cover the preview. Narrator, VoiceOver, and Orca records need a new exact candidate before claiming native assistive-technology acceptance. Their absence does not gate preview publication. |
| Release readiness | Shipped in v0.8.0; manual rows open | [v0.8.0](https://github.com/blisspixel/viewr/releases/tag/v0.8.0) published twelve checksummed, attested immutable assets verified locally and in `release.yml` via `scripts/release_artifact.py verify-published`. Linux, Windows, and macOS Apple Silicon CI jobs exercise install, update from v0.7.4, `viewr doctor`, reinstall, explicit rollback, and uninstall while preserving preferences and leaving default associations untouched. Linux CI also checks desktop-ID migration and disposable XDG opt-in PNG/JPEG associations, and Windows CI checks isolated PATH and Start menu shortcut lifecycle. Application-bundle install, interactive Windows/macOS association acceptance, representative-hardware, and screen-reader rows remain explicitly open. |
| Native platform trust | Optional distribution work | Defer Authenticode and Developer ID signing and notarization. Disclose the actual trust status of every artifact. |

v1.0 requires human accessibility, native installation, sandbox,
representative-hardware and tagged-SDR display-correctness checks. RAW, HDR,
advanced Spot Heal controls, clipboard image open, and touch gestures do not block
that milestone unless evidence shows a core workflow depends on them.

## What keeps viewr from exceptional

This is a bounded product plan, not a request to copy every feature from a larger
viewer. The research signal is consistent:

- Minimal qView treats fast preloading and animation as baseline, while recent
  releases added Reload File and fixed embedded-profile, CMYK, and per-display ICC
  failures. Its public downloads cover a Windows installer, macOS disk image,
  AppImage, Flatpak, and native repositories. See the official
  [feature page](https://interversehq.com/qview/),
  [qView 7.0 release](https://github.com/jurplel/qView/releases/tag/7.0), and
  [downloads](https://interversehq.com/qview/download/).
- ImageGlass treats live file-change refresh, multi-frame navigation, animation,
  color management, thumbnails, and touch input as viewer capabilities rather
  than editor bloat. See its official
  [feature matrix](https://imageglass.org/docs/features).
- nomacs demonstrates the remaining format-depth bar with optional RAW and
  multi-page TIFF support. See its official
  [repository and build options](https://github.com/nomacs/nomacs).

viewr already has a stronger privacy and hostile-input story than those references.
What is missing is not another toolbar. It is end-to-end fidelity, complete edge
behavior, installability, and maintainable proof of correctness. Decode already
leaves the UI thread; concurrent file work and folder rating discovery now follow
the machine's cores with a RAM-safe ceiling instead of a hard dual-decoder gate.
That is preload quality, not a thread-pool product. JPEG rating writes now
cover Windows, macOS, and Linux for ordinary identity-bound files. Extra Unix
hard links stay read-only.

### Release-close gates, v0.7 through v0.9: accessibility and desktop installation

Collect human accessibility and installation evidence on a stable product
candidate. The current unsigned attested preview is
v0.8.15. v0.1.0 remains the first immutable preview. Reliability, fidelity,
coherence, and formats are complete. Integrated product quality is released as
code but still owes its representative-hardware evidence.

- [x] Run the complete hosted Linux, macOS, and Windows workflow for one pinned
  commit and retain the [green CI run](https://github.com/blisspixel/viewr/actions/runs/30642307317)
  and [green fuzz run](https://github.com/blisspixel/viewr/actions/runs/30642307463).
- [x] Enable private vulnerability reporting, Dependabot alerts and security
  updates, secret scanning, push protection, and immutable releases in the public
  repository.
- [x] Protect `main` with the seven stable CI checks, linear history, and
  conversation resolution, blocked force pushes and deletion, and administrator
  emergency bypass. Path-filtered fuzz remains mandatory in the release workflow.
- [ ] Complete Narrator, VoiceOver, and Orca acceptance using
  `docs/ACCESSIBILITY.md`, including crop, reload, animation, errors, and busy
  states.
- [x] Before the v0.7 candidate, follow the operating-system high-contrast and
  text-size settings (Windows contrast themes and text size, macOS Increase
  Contrast, GNOME text scaling through the desktop portal).
  [#98](https://github.com/blisspixel/viewr/issues/98) Target-OS acceptance is
  part of the Narrator, VoiceOver, and Orca matrices above.
- [x] Publish [v0.1.0](https://github.com/blisspixel/viewr/releases/tag/v0.1.0)
  as checksummed dual-binary archives from the green commit with reviewed notes,
  GitHub build provenance, and clear optional file-association guidance.
- [x] Make the release-state and quality-gate contract executable: canonical
  documentation now agrees on the public unsigned v0.7.0 state, CI runs the exact
  locked all-target commands, and cargo-deny rejects unreviewed duplicate versions
  against an explicit transitive baseline without unexplained warnings.
- [ ] For v0.9, verify the Windows installation, macOS application bundle and
  a Linux Flatpak or equivalent package, including installed confinement checks.

Users must be able to verify, install, exercise, update and remove the
candidate without compiling it or silently changing defaults. Record human
accessibility results for that exact build on all three platforms.

### Priority 1, v0.2: make correctness easier to preserve

Why now: later milestones add monitor transitions, file watchers, page state,
and optional worker formats. `app.rs` and `ui.rs` already own too many independent
state transitions, so those capabilities should not deepen concentrated async
state before job ownership and test seams are explicit.

- [x] Extract pure crop/output geometry and its keyboard/pointer transitions into
  a covered module.
- [x] Extract selected path, presented path, generation, receiver, and load-error
  transitions into a covered `Session` owner. Native scheduling and retry remain
  in `App` until bounded job coordination is extracted.
- [x] Extract `Playlist` folder list, index, and scan-purpose data into its own
  module without introducing a second mutable store.
- [x] Extract explicit `PerformanceProbe` state and transitions into a covered
  module.
- [x] Extract bounded job coordination for image details, animation, crop, save,
  folder scans, thumbnails, and prefetch, leaving `App` responsible for platform
  events. The first covered slice now owns the one-result image-details, animation-discovery,
  and rating-observation lifecycle, including closed-completion wakeup and exact
  path/generation rejection. The second slice gives Save As a one-item consuming
  completion, fail-closed terminal disconnect handling, and success-only close
  reconciliation; its captured output transaction cannot overlap rating mutation
  or mutate foreground image state. A captured existing destination receives an
  app-owned overwrite confirmation and identity revalidation before the job can
  start, so native-dialog timing cannot adopt an unconfirmed file. The third
  slice gives crop the same bounded,
  consuming completion owner, retains cooperative cancellation and exact
  generation/path/pixel-allocation recovery checks, rejects late publication,
  restores retryable typed failures, and persistently blocks another crop after
  indeterminate endpoint loss. The fourth slice gives replace-latest over-limit
  display previews one bounded consuming completion, retains exact path,
  generation, presentation kind, source, and crop recovery context on the event
  loop, rejects late publication, and leaves typed failures retryable. Endpoint
  loss closes the presentation queue, drops pending work even after owner
  replacement, restores a current crop selection when possible, disables load
  retry only for the affected selection, and persistently blocks work that needs
  the lost executor instead of queuing forever. Later ordinary decode failures
  remain retryable. The fifth slice moves filmstrip thumbnails behind a
  nine-owner maximum with event-loop-owned path and generation context. Thumbnail
  pixels are structurally validated and path-free, stale or off-window results
  cannot upload, executor saturation remains retryable without a wake loop, and a
  typed or disconnected failure is attempted once until the path leaves the
  visible window or its generation resets. Every replace-latest decode queue is
  now supervised by a live-worker count: a worker that stops, including one that
  unwinds, decrements it, and the last one out closes its queue. A queue with
  workers left keeps serving, and a queue with none rejects further work so the
  scheduling call reports a named error instead of accepting jobs no thread will
  run and leaving the event loop waiting for a completion that cannot arrive.
  Release builds still do not claim general recovery from an in-process thread
  panic: the affected operation reports the loss and the interface asks for a
  restart.
  The sixth slice replaces prefetch's shared unbounded completion channel with
  at most four event-loop-owned one-result jobs across current and cancelled
  generations. Owner context supplies the only publishable path and generation,
  cancellation remains cooperative, a successful foreground open wins the
  same-path race, stale pixels cannot publish, and fixed path-free failures retain
  the existing terminal-retry policy. A shared acceptance-armed wake contract
  makes fast completion and accepted endpoint loss observable while rejected work
  owns nothing and remains retryable.
  The seventh slice gives each folder scan one event-loop-owned result endpoint
  and context-owned cancellation. Replacing or dropping the owner stops obsolete
  enumeration cooperatively, including cancellation observation during natural
  sorting. Endpoint loss is visible, and more than 100,000 supported regular files
  or 64 MiB of cumulative encoded path storage produces an explicit safe failure
  instead of unbounded allocation or a silently truncated playlist. Enumeration
  and nonblocking child opens are bound to one retained directory identity;
  identity-plus-version provenance now reaches foreground decode, prefetch,
  thumbnails, ratings, restore, and explicit F5 replacement refresh. Accepted
  decode, animation, details, and rating results reject an in-place rewrite before
  publication. The eighth slice keeps full Windows content-witness comparisons
  off the event loop: Open With owns one generation-cancellable job; Trash,
  permanent delete, and restored-file inspection use the single typed curation
  worker; replace-latest animation, details, and rating inspection propagates
  generation cancellation through every full witness comparison; Save As
  destination consent retains only native identity and version. Failed or partial
  curation cancels deferred close so recovery remains visible.
- [x] Make first-run launch failure observable and recoverable. The GUI entry
  point checks the windowing libraries its Linux session loads dynamically and
  reports a missing one with its package name; a failed window or GPU surface
  now returns a complete stderr message and a non-zero exit instead of a
  developer-only log line and exit 0. `doctor` reports window presentation as
  its own section, fails when the session cannot load those libraries, and
  states that a GPU surface is proven only when a window opens. The CLI reserves
  `--help` on every subcommand, rejects arguments a subcommand does not accept,
  refuses to open the GUI on a mistyped command, and the decode worker explains
  itself instead of hanging when a person runs it by hand. Session detection,
  the required-library table, and every message live in the covered `startup`
  seam; only the dynamic-library probe touches the platform.
- [x] Move dock/menu view models out of paint code so enablement and accessibility
  state can be exhaustively tested without a window. One immutable projection now
  derives dock layout, control readiness, selected state, labels, shortcuts, and
  accessibility copy from a single raw frame snapshot. Covered blocker matrices
  include recovery ownership, concurrent work, unavailable Spot Heal, and the
  requirement that an active tool always remains closable.
- [x] Narrow the coverage exclusion as each seam becomes pure. The first
  enforcement step now includes the egui/AccessKit `ui.rs` adapter after chrome
  policy moved to its pure projection, while the measured floor remains above 85
  percent. The exclusion is exact-path scoped so it cannot hide similarly named
  integration tests or vendored source. The second step moves GPU image sizing,
  mip planning, linear-light preview preparation, and upload selection into the
  covered CPU-only `gpu_image` seam at 95.76 percent line coverage; the complete
  measured floor was 89.20 percent. The third step moves first-supported sRGB
  surface selection, patch upload geometry, placement packing, and clear-color
  mapping into the 100 percent covered private `gpu_policy` seam. The complete
  measured floor was 89.30 percent. The fourth step moves pristine-pixel reuse,
  selected-versus-presented navigation planning, opening-state classification,
  durable load errors, and exact preview identity into the 100 percent covered
  private `presentation` seam. The complete measured floor was 89.36 percent.
  The fifth step moves curation operation identity, recovery priority and copy,
  source-removal preflight, count grammar, status, and deferred-close decisions
  into the 100 percent covered private `curation_state` seam. `App` remains the
  only worker, path, receipt, playlist, and recovery-application owner. The sixth
  step moves presented-rating, recovery, discovery, terminal-write, and deferred-
  close decisions into the 100 percent covered private `rating_state` seam.
  `App` remains the only accepted-source, path, worker, disclosure, playlist,
  recovery-application, UI-dispatch, and close owner. The seventh step moves
  Save As start blockers, folder-scan save gates, terminal close disposition,
  and app close wait coordination into the 100 percent covered private
  `save_state` seam. `App` remains the only destination, worker, image, dialog,
  and close-application owner. The eighth step moves concurrent-work preflight
  (`current_work`), crop recovery identity (`crop_state`), keyboard routing
  (`keyboard_route`), folder-scan dispositions (`entry_state`), generation-path
  currency (`work_currency`), edit presentation failure copy (`edit_state`),
  expanded curation outcome and permanent-delete confirmation copy
  (`curation_state`), rating write and auxiliary disconnect guidance
  (`rating_state`), prefetch destination routing (`prefetch`), and filter
  source-change gates (`playlist`) behind pure unit-tested seams. `App` remains
  the only event-loop, worker, dialog, playlist-mutation, toast, and
  UI-dispatch owner. Owned-logic line coverage remeasured with the CI
  `cargo-llvm-cov` contract (workspace, locked, exact-path exclusions for
  `app`/`gpu`/`sandbox`/`worker_limit`/`error`/`main`, jxl vendor packages
  outside the owned-logic denominator, `--fail-under-lines 85`) at **90.18
  percent** lines (summary report), above the 85 percent floor. Workspace
  `cargo fmt --check`, Clippy `-D warnings`, and
  `cargo test --workspace --all-targets --locked` remain green. Preserve the
  bounded job, thumbnail, prefetch, chrome, preview, presentation, curation,
  rating, save, and GPU upload contracts. The ninth step closes the residual
  judgment: the typed `error` set left the exclusion list for the measured floor
  at 100 percent lines, with every launch category it reports directly tested.
  The five remaining whole-file exclusions are exactly the native integration
  surfaces named in `docs/STANDARDS.md`, the winit event loop (`app`), the wgpu
  device and surface (`gpu`), the worker sandbox and its OS process limits
  (`sandbox`, `worker_limit`), and the two binary entry points (`main`), and each
  keeps its decisions in a covered seam beside it. The complete measured floor
  was **90.60 percent** lines.
- [x] Bound the first window to the monitor it opens on. winit reports monitor
  extents but not the work area a taskbar, dock, or panel leaves behind, so the
  covered `startup` seam caps the requested logical size at 90 percent of the
  monitor width and 70 percent of its height without going below the 640 by 480
  minimum, and places the window 5 percent below the top edge so the bottom fifth
  of the monitor stays free for asymmetric furniture. `app` supplies only the
  monitor extent, origin, and scale. A small display now opens a smaller, fully
  reachable window instead of one whose lower edge sits behind a dock.

Definition of done: important state transitions have one owner and one pure test
surface, native glue is thin, and a late worker result cannot mutate a newer image,
edit, or panel state.

### Priority 2, v0.3: color that is correct on the actual display

Why next: a viewer that renders the wrong color is failing its primary job, even
when it is fast. The current RGB ICC-to-sRGB normalization prevents the most common
embedded-profile error, but an RGBA8 sRGB working path cannot preserve wide-gamut
or HDR source values, and the output is not transformed for the monitor that owns
the window. Apple exposes display profiles and transforms through
[ColorSync](https://developer.apple.com/documentation/colorsync), while Windows
exposes device profile associations and transforms through the
[Windows Color System](https://learn.microsoft.com/en-us/windows/win32/api/_wcs/).
wgpu 30 adds explicit surface color spaces and display HDR information. viewr
is on that line and configures the surface with `SurfaceColorSpace::Auto`,
the historical sRGB default. See the official
[`SurfaceConfiguration`](https://docs.rs/wgpu/latest/wgpu/type.SurfaceConfiguration.html)
and [`Surface`](https://docs.rs/wgpu/latest/wgpu/struct.Surface.html) APIs.

- [x] Read bounded embedded RGB ICC data and convert it into the current sRGB
  path, including animated frames, with an explicit fallback status.
- [x] Generate the full GPU mip chain in the sRGB texture pipeline so minification
  is stable and linear-light filtered.
- [x] Carry trustworthy color metadata through the optional worker protocol rather
  than silently treating AVIF/HEIC output as untagged sRGB. Protocol V2 bounds
  ICC to 10 MiB, types CICP fields, and makes unknown output explicit; optional
  release tests compare AVIF/HEIC worker pixels with decoder references, exercise
  both the Ubuntu system-libheif floor and an embedded libheif 1.23 dual-profile
  path, and pair with parent IPC-normalization tests. HEIC ICC extraction is
  size-first and fallible; newer libheif output is explicitly held to the source
  NCLX contract, version-10 bitstream-profile passthrough is enabled, and decoded
  output evidence supersedes ICC only after a demonstrated encoding change. ICC
  remains authoritative under no-transform passthrough, including matching
  bitstream-only NCLX. The latest-codec lane enforces the libde265
  VUI-propagation floor before exercising both container NCLX and HEVC-VUI-only
  fixtures.
- [x] Separate source pixels, working color space, and output transform so future
  wide-gamut values are not clipped by the current RGBA8 sRGB intermediate.
  Decoder-owned pixels now cross one consuming normalization boundary into a
  typed RGBA8 sRGB working encoding. Edits preserve that encoding; preview
  generation, thumbnails, export, and the renderer explicitly reject an
  incompatible working encoding instead of clipping or relabeling it. The
  renderer owns the matching output transform and requires an sRGB surface. Unit
  and integration tests cover core, animation, worker, edit, preview, thumbnail,
  export, upload, and surface-selection paths.
- [x] Move the wgpu and egui-wgpu integration to wgpu 30. The surface color
  space is `SurfaceColorSpace::Auto`, the historical sRGB default, and limit
  buckets stay off.
- [x] Resolve and refresh the profile for the display that currently contains the
  window, including a move between differently profiled monitors. Monitor
  identity is now observed through a covered `display_state` seam. Linux
  window-system class is the same backend launch already resolved, so
  unmanaged X11 reports the deterministic sRGB fallback instead of claiming
  compositor management. A policy table admits a display ICC only on unmanaged
  Windows-legacy and real X11 paths, and Image Information reports
  operating-system managed, applied, or fallback sRGB. Windows ICM profile
  bytes are read when Advanced Color is off; real X11 reads the root-window
  `_ICC_PROFILE` atom. Unmanaged paths convert working sRGB into that
  admitted encoding before GPU upload and refresh the presented pixels when
  the window changes monitor. Managed compositors stay tagged sRGB so their
  transform is not applied twice.
- [x] Add CMYK/profile fallback fixtures plus sRGB, Display P3, and Adobe RGB
  reference-vector tests. Expected values are derived from the published
  matrices and transfer functions rather than recorded from the library, so a
  changed matrix, transfer function, or white point fails the gate; the
  saturated cases move by tens of code values against a one-value tolerance. A
  CMYK profile keeps its decoded pixels and reports the bounded sRGB fallback
  instead of reinterpreting four ink channels as RGB, both as a parsed profile
  and as the encoded bytes an embedded profile actually arrives in. Keep a
  deterministic sRGB fallback when platform profile information is unavailable.
- [ ] Enable wide-gamut and HDR presentation only after a higher-precision working
  path, tone mapping, capability checks, and real-display acceptance tests exist.

Definition of done: tagged SDR images match reference conversions, moving the
window between profiled displays updates output without a restart, worker-decoded
images never lose color status silently, and HDR or wide-gamut modes cannot engage
without an end-to-end higher-precision path.

### Priority 3, v0.4 and v0.5: file and format coherence

Why after color: image viewers commonly sit beside editors, exporters, scanners,
and download tools. A stale view or a container that exposes only its first page
makes the application feel unreliable even when the decoder technically succeeded.

- [x] Keep the last good image visible during a cache miss or failed replacement.
- [x] Add File > Reload File (`F5`) with cache bypass and no blank frame.
- [x] Add a Windows-native Open With handoff in File and the image context surface.
  A generation-cancellable background job first verifies the exact accepted
  current source, then passes it through `SHOpenWithDialog`. Navigation discards
  obsolete work. The handoff persists no editor or history, exposes the external-
  app privacy boundary, and keeps a path-private `F5` reminder after successful
  delegation.
- [x] Add equivalent user-mediated chooser behavior on macOS and Linux only
  through supported workspace or desktop-portal APIs, with package-sandbox and
  native accessibility evidence. Do not substitute a shell command or silently
  launch the default application. macOS uses an application picker plus
  NSWorkspace. Linux uses the desktop-portal OpenURI chooser with `ask`.
  cargo-deny confines zbus to AT-SPI, Open With and read-only portal Settings.
- [x] Add a session-scoped file watcher for the current image and folder. Coalesce
  noisy events, preserve the old frame until a successful refresh, update the
  playlist deterministically, and write no history or database. A covered
  `file_coherence` policy decides reload, F5 reminder, current-gone, and folder
  rescan. Unsaved crop, heal, rotate, or flip blocks silent reload. The last
  good frame stays visible.
- [x] Add first-class frame/page navigation for multi-page TIFF and ICO, reusing
  the bounded animation/page model without auto-playing documents.
- [x] Decide camera RAW for 1.0: sensor decode stays explicitly deferred.
  Shipping it still requires the isolated-worker bar below. The `raw` feature
  stays reserved and continues to return the documented error for sensor data.
  A DNG or Sony ARW embedded baseline JPEG is a labelled preview, not that
  decode.
  Post-1.0 may reopen sensor decode if a backend meets that bar.
- [ ] Ship camera RAW only through the path-free bounded worker, with orientation,
  color metadata, representative camera fixtures, fuzz seeds, and the same memory
  and deadline contracts as AVIF/HEIC. This remains a post-1.0 candidate.
- [ ] Decide clipboard image open and touch gestures from measured user workflows,
  not from feature-count pressure. Copying the on-screen image is implemented.
  Opening pixels from the clipboard and touch gestures remain behind the work
  above.

Definition of done: external edits appear predictably, every selected page/frame
is identifiable and bounded, and the format table distinguishes container support
from page, animation, metadata, and color behavior.

### Priority 4, v0.6 through v0.9: integrated product and release proof

Why last: individual capabilities can pass in isolation while the complete product
still feels rough or fails under real platform conditions. These releases add no
broad feature category. They prove and refine the accumulated viewer.

- [ ] Exercise first-time, fast-path, admin, failure-recovery, keyboard-only, and
  visual-polish workflows on the Windows, macOS, and Linux archives retained by
  one non-publishing candidate workflow run.
  [PRODUCT-QUALITY.md](PRODUCT-QUALITY.md) is the matrix. In-process tests now
  cover Help, first-run drop copy, and bounded empty-state errors. Stable check
  identifiers and `scripts/product_quality_evidence.py` reject incomplete,
  placeholder, mixed-provenance, or failing gate records. The hardware rows and
  eight performance reports remain unrecorded and must use one fresh exact-head
  candidate set from the current release line. v0.6.0 through v0.8.15 were
  tagged and published before this box could be checked, so the
  shipped archives carry no representative-hardware evidence and the release
  notes say so.
- [x] Make About, the empty card, and README essential controls quote one covered
  shortcut catalog. Help lists pages, reload, panels, Space-to-fit, Save As, and
  Undo Trash. The first-run card names drop. Long decoder errors stay one short
  line. `A` / `D` are not claimed as navigation keys.
- [x] Recover when an enumerated sibling disappears before first presentation.
  The worker and event loop must both observe absence before removing an
  unpresented selection. Recovery advances by canonical folder position or
  performs a fresh bounded parent scan, retains the last good frame, keeps scan
  failures actionable, and never takes ownership from the presented-file
  watcher. Empty playlists publish no invented catalog selection and do not
  masquerade as a clearable rating-filter result. Missing-file Retry preserves
  the folder-recovery fact until a settled outcome. A disconnected foreground
  decode result channel also leaves loading with a durable Retry error instead
  of waiting forever.
- [x] Add a transient full-image collage for seeing context without turning viewr
  into a library. It presents up to 12 complete, uncropped photos from the
  active rating projection through the normal decode, color, and mipmapped GPU
  path, never the thumbnail generator. Actual aspect ratios drive dense justified
  rows with narrow gutters instead of equal blank cells. Group navigation, Up and
  Down hierarchy, keyboard and native accessibility selection, exact-current
  texture reuse, and a 640 MiB aggregate current plus bounded collage display
  image budget are covered. Opening a selected photo loads its full-resolution
  source. When the full group still cannot fit, fewer complete photos reflow and
  the interface states the limit.
- [ ] Close remaining evidence-backed layout, spacing, copy, loading, empty, error,
  recovery, and diagnostic issues without adding decorative controls or unrelated
  features.
- [x] Decide the resting zoom for a source smaller than the viewport. Windowed
  Fit fills the frame, enlarging a small photo without cropping it. View can
  cap that Fit at actual size for the current session, and the choice is not
  saved. Actual Size stays one source pixel per display pixel. Fullscreen Fit
  still fills. The v0.2.0 cap, which left a small source at 100 percent, remains
  available through that session control.
- [x] Keep high-frequency review feedback out of the photo. Folder scans default
  to newest-modified first with a saved natural-name option, 12-photo collage
  groups keep individual images useful, routine Trash outcomes use top chrome
  outside immersive surfaces, Spot Heal success and its
  save boundary remain visible, and File > Default Image Viewer provides explicit
  per-format Windows, macOS, and Linux guidance without changing a default.
- [ ] Repeat startup, animation, large-image, 50,000-file, mixed-DPI,
  multi-monitor, and profiled-display acceptance on representative hardware.
- [ ] Prove clean install, same-version reinstall, update from each supported
  pre-1.0 line, file-association opt-in and injected rollback on the exact
  candidate. CI installs published v0.7.4 and updates it to the
  workspace candidate on Linux, Windows, and the portable Apple Silicon
  command. Those jobs check the Linux launcher migration, preserved
  preferences, staging cleanup, an unchanged Linux image handler, an unchanged
  Windows `HKCU\Software\Classes` tree, and the retained v0.7.4 macOS command.
  The macOS job does not accept a file association or an application bundle.
  Uninstall of an installer-owned tree is covered by the disposable Unix tests
  and Windows smoke check. The interactive desktop checks remain open.
- [x] Evaluate launcher-provided neighboring-file order without inventing a
  cross-platform promise. Current public builds do not consume a launcher
  order. A file-manager launch supplies the selected file, and viewr keeps
  its saved Latest First or Name order. [DESIGN.md](DESIGN.md) and
  [INSTALL.md](INSTALL.md) record that boundary. A future Windows packaged
  delivery may consume the documented neighboring-files query. macOS and
  Linux may preserve an explicit ordered file list only when their launcher
  supplies one.
- [ ] Freeze scope for v0.9 and rerun the complete security, privacy, dependency,
  fuzz, coverage, performance, accessibility, packaging, documentation, and
  provenance checks against the exact candidate artifacts. If publishing,
  also verify the public assets and attestations.
- [ ] Enter v1.0 with no known critical or high-severity product, security,
  accessibility, reliability, or distribution defect and no essential workflow
  that depends on developer tools.

Definition of done: the release candidate proves the complete product on real
platforms, every remaining limitation is explicit and non-essential, and v1.0 can
ship without adding another feature tranche.

### Completed track: durable ratings without a photo-library database

Why it shipped: the product owner selected the Lightroom-style workflow
of rating the current image from 0 through 5 and narrowing a folder to a minimum
rating. This is useful curation, but only if it stays local, interoperable, and
durable without becoming an activity index or risking source corruption. The full
approved behavior and safety contract is in `docs/RATINGS.md`.

- [x] Choose standard embedded metadata as the only persistence model:
  `xmp:Rating` with the 0-to-5 IFD0 `0x4746` SimpleRating mirror where supported.
  Reject sidecars, manifests, databases, alternate streams, extended attributes,
  timestamps, and viewing history.
- [x] Define Unrated, ratings 1 through 5, Rejected, Conflict, Unsupported, and
  Unreadable without silently rounding or repairing external metadata.
- [x] Define first-write disclosure, bare `0` through `5` assignment guards,
  modifier-based Fit and Actual Size, visible current state, minimum filters,
  no-match recovery, and accessible names and selected state. Bind pending
  first-write intent to the selected and presented source, cancel it on source
  changes, and repeat the full foreground preflight at confirmation.
- [x] Replace the advisory-affected XMP path with a bounded parser and writer that
  can consume hostile metadata without an ignored runtime vulnerability.
- [x] Prove failure-atomic ordinary-JPEG replacement, exact source-version checks,
  permission and security-metadata preservation, rollback, unrelated-metadata
  preservation, and cross-tool interoperability. Windows uses ReplaceFileW and
  source ACLs. Unix preserves mode, refuses extra hard links, and replaces by
  rename after a same-directory backup.
- [x] Refactor Playlist to retain one canonical catalog and a tested filtered
  index projection. Prove deterministic navigation, prefetch, Trash, and Undo
  against canonical positions before adding UI state.
- [x] Add the write worker, session-only folder scan and cache, Edit and View
  surfaces, numeric shortcuts, persistent active-filter status, filtered-empty
  state, and native accessibility coverage.
- [x] Keep the existing 85 percent logic-coverage floor and 50,000-file memory,
  startup, navigation, and idle budgets green. Six optimized Windows 50,000-file
  rating-discovery runs passed on 2026-12-07 (see [PERFORMANCE.md](PERFORMANCE.md));
  cross-platform representative-hardware rating runs remain carried into v0.9.

Definition of done: ratings survive restart and ordinary rename, other compliant
software sees the same value, filters govern every navigation surface, unsupported
files remain untouched, and no database, sidecar, history, or silent source write
exists.

## Phase 0 through Phase 8

The numbered phases below are historical build order. They remain for audit and
contributor orientation. **Version gates above override phase narrative** when
deciding what may be tagged next.

### Phase 0: Foundations

Establish the ground truth so quality is enforced from the very first commit.

- Cargo workspace and the module skeleton described in ARCHITECTURE.md.
- Apache 2.0 LICENSE in place.
- Pinned toolchain (rust-toolchain.toml), committed Cargo.lock, declared MSRV.
- CI on Linux, macOS, and Windows running: fmt check, clippy at pedantic with
  warnings as errors, nextest, and coverage via cargo-llvm-cov.
- The privacy invariant as CI and runtime gates: cargo-deny bans remote-service
  client stacks and constrains Linux D-Bus to AccessKit, while Linux startup denies
  Internet socket creation before application threads. This lands before features.
- cargo-audit and cargo-deny wired for supply-chain and license checks.

Definition of done: an empty window builds and runs on all three platforms in CI,
every quality gate is green, and adding an HTTP crate would fail the build.

### Phase 1: It opens an image

The smallest thing that is genuinely useful and genuinely fast.

- Open from a command-line argument, a native Open dialog (`rfd`), and the operating
  system "open with" association.
- Decode the common baseline formats (JPEG, PNG, GIF, WebP, BMP) via image-rs.
- Display through our own winit and wgpu pipeline, fit to window by default, large images scaled
  correctly on first paint.
- [x] Keep application-window dimensions independent of image dimensions. Opening
  the first image fits it inside the existing viewport without moving or resizing
  the window.
- First-pixel latency tracked as a metric from day one.

Definition of done: double-clicking a JPEG or PNG opens it near-instantly and
scaled correctly on Linux, macOS, and Windows, with tests covering the open path.

### Phase 2: Folder navigation that feels instant

The core experience, which is flipping through a folder with no perceptible lag.

- Scan the containing folder off-thread. Latest First uses descending modification
  time with natural filename ties; the saved Name option puts img2 before img10.
- Left and right arrows, Home and End, navigate the folder.
- Neighbor prefetch into a bounded decoded-image RAM cache, so the next image is
  usually decoded before it is requested and needs only a GPU upload. Immediate
  reversal settles on a pristine frame that is still presented; after a move
  within two positions completes, the just-left pristine decode is eligible for
  the same bounded cache without a pixel copy. Genuine misses name the selected
  target by a path-free filename while presented metadata remains tied to the
  visible pixels; immediate reuse and full-resolution cache hits stay quiet.
- Animated GIF, WebP, and APNG playback with bounded frames, correct frame timing,
  pause/resume, and container loop behavior.

Definition of done: holding the arrow key through a folder of 4K images is smooth
with no stutter, memory stays flat on a folder of 50,000 images, and property tests
cover ordering and cache eviction.

### Phase 3: Look at it properly

Make viewing excellent, not merely functional.

- [x] GPU pan by dragging in image view, temporary Space pan in editing tools,
  focal-point scroll zoom, and explicit keyboard
  commands for fit (`Ctrl/Cmd+0`), actual pixels (`Ctrl/Cmd+1`), zoom in (`+`),
  and zoom out (`-`). A Space tap fits; double-click toggles fit and actual pixels.
- [x] Rotate 90 degrees either direction, and flip.
- [x] Fullscreen and a frameless immersive mode that is just the picture.
- [x] System-driven default image background via winit, updating live when the
  operating-system setting changes, with explicit black, neutral-gray, and white
  alternatives.
- [x] Complete System, Light, Dark, and Console appearances covering native
  decoration, GPU canvas, standard widgets, custom controls, overlays, and
  typography. All resolved palettes have automated AA contrast checks and the
  one-word selection persists locally.
- [x] Descriptive, accessible Appearance rows explain all four outcomes, identify
  Console as the green-screen look, report System's effective mode while active,
  and distinguish app appearance from image pixels and independent background
  overrides. The parent View entry summarizes the current preference. Native UI
  Automation selects every option and verifies restart.
- [x] Appearance persistence assembles and syncs the validated word beside its
  destination before atomic replacement, preserving the previous choice if
  assembly fails.
- [x] Appearance loading distinguishes quiet missing state from invalid,
  oversized, unreadable, and unavailable state. Abnormal fallback uses System,
  announces one path-free recovery status, emits only a fixed category to opt-in
  diagnostics, and leaves repair to an explicit appearance choice.
- [x] Compact docked `egui` controls with keyboard shortcuts and explicit
  disclosure rails. Persistent chrome reserves viewport space and never covers
  the image.
- [x] Stable resting chrome: unchanged first-run content retains fixed geometry,
  and filename, dimensions, and physical zoom have distinct reading gaps in the
  top status.
- [x] Offline language preference: System resolves through the bounded platform
  locale path, English, Spanish, French, and German can be selected live, and one
  validated preference word persists without network access. Primary navigation
  and preference surfaces use one catalog boundary with explicit English fallback.
- [ ] Complete localization evidence: catalog every remaining advanced status,
  recovery, metadata, and editing explanation, then pass the native language and
  assistive-technology matrix without clipped copy, missing glyphs, unstable
  shortcuts, or mismatched accessible names. Native review of the whole catalog
  remains a gate before the v0.7 language row. The first-run card, open and
  failed-open status, Retry, About shortcuts, Trash and restore copy,
  concurrent-work wait sentences, rating write failures, the dock, rating, and
  Undo Trash chrome including accessible names, crop and Save As recovery,
  reload wait reasons, edit-presentation failures, Image Information, folder
  sort, Update, and Save As overwrite confirmation are now cataloged. One
  sentence has one owner across the empty-state card and the status line, an
  uncataloged interface literal fails the build, and a composed wait sentence is
  one frame per language rather than English word order. File-association
  guidance is cataloged. The external-edit badge, its short status, and the
  sentence that joins the F5 reminder to another top-bar status are cataloged,
  and each language owns that joined sentence. Quick-tool context labels join
  a translated name to its shortcut with one catalog frame, and the context
  Open With label uses that catalog. Page and frame step hover uses the same
  frame. The accessible name of a step stays the control name. File > Exit
  speaks its accelerator from a catalog frame. A successful Save As joins the
  saved-copy phrase to its metadata result with one catalog frame. When the
  current photo is outside the active rating filter, the top status joins
  the match count to the folder total with one catalog frame. The rating
  menu joins each translated choice to its digit shortcut with one catalog
  frame, keeping four spaces before the shortcut. Image Information joins
  the megapixel count to the aspect ratio with one catalog frame. Ordinary
  pixel dimensions use one catalog frame, and preview dimensions keep their
  existing sentence. A file size uses one catalog frame per binary unit.
  An aperture uses one catalog frame. A focal length uses one catalog frame.
  An exposure uses one catalog frame for a fraction of a second and one for a
  longer time. The crop overlay uses one catalog frame for its pixel size.
  The zoom control uses one catalog frame for its percent. The panel position
  menu translates its section headings. An ISO sensitivity uses one catalog
  frame. A folder position uses one catalog frame, and an in-progress scan
  whose total is still unknown uses another. Image Information joins a format
  name to its file size with one catalog frame. The animation position fills
  its existing catalog frame once. The color-profile line and the
  display-status line each fill their existing catalog frame once. A supported
  EXIF count fills its singular or plural catalog frame once. A present
  privacy category fills its catalog frame once. The View menu fills its
  folder-sort label once. The update dialog fills its current-version line
  once. A blocked action fills its wait sentence once. A dock side choice
  fills its accessible name once. Undo Trash fills its accessible name once.
  A rating choice fills its accessible name once. A curation count fills its
  singular or plural phrase once, and the status sentence inserts that phrase
  once. A rating filter choice fills its accessible name once. The rating
  filter menu fills its current-threshold status once. The rated status fills
  its sentence once. A rating value fills its phrase once. An edit failure
  fills its sentence once. A Trash or delete failure fills its sentence once.
  A permanent-delete sentence fills its privacy-safe file name once. An
  open-status heading fills its file name once. A dock section label uses its
  cataloged display text. A clean restore outside the open folder fills its
  sentence once. A mixed restore summary joins its clauses with one catalog
  separator. An About shortcut row joins its key chord to the cataloged
  action once. Image Information joins a camera make to its model once.
  Capture settings join with one catalog separator. An icon identity joins
  its cataloged position to the pixel size once. The About platform line
  joins the operating system to the architecture once. A fixed crop ratio
  joins its two numbers once. Image Information reduces a pixel aspect
  through that same ratio frame. The custom crop ratio row names width and
  height in the active language. The crop ratio menu's numeric choices use
  that same ratio frame. A rating key for a file that could not be opened
  names that file and says to move to a photo, in one catalog sentence. The
  shorter move-to-a-photo sentence is cataloged for a failed-open rating
  notice that does not fit in two lines beside the filename slice. The
  default window keeps that slice in German, French, Spanish, and English,
  and the full sentence stays the accessible value. The
  remaining intentional leftovers are key chords,
  the shortcut-table rewrite, heal unit suffixes, language-neutral theme
  words, and English doctor output. Native review of the whole catalog
  remains open. Coverage for each landed seam is named in
  `docs/LOCALIZATION.md`.

Definition of done: viewing feels polished and obvious, the default image
background follows the operating system live, persistent chrome stays compact and
collapsible, and no control or preview covers the photo.

### Phase 4: Curation, delete and cull

The feature that makes viewr a daily tool, done carefully.

- [x] Current-image Trash: `Delete` and File > Move to Trash move only the visible
  image through the supported platform Trash API, preserve playlist position, and
  begin presenting the image that replaces it as soon as the background action is
  accepted rather than waiting for the operating-system move or jumping to the
  top. Permanent delete uses the same immediate neighbor handoff after confirmation.
- [x] Repeated-delete queue: while one platform Trash move and receipt capture are
  active, another fully presented image can be accepted and advanced immediately.
  The bounded queue drains through the same serialized worker, rebases playlist
  indices after each result, blocks every conflicting mutation, and never accepts
  a selected image before presentation completes.
- [x] Conventional destructive input: the former bare `B` mark/review/batch-trash
  workflow was removed after product review. `B` and `M` are unassigned, and `X`
  swaps crop-ratio orientation only while Crop is active. There is no hidden mark
  state or batch action behind the simplified surface.
- [x] Exact Undo (`U`): Windows and Linux accept a new Trash identifier only when
  its native identity matches the retained accepted-source handle; macOS keeps the
  exact resulting URL with that handle. Restore repeats the identity check and has
  no pathname fallback. Receiptless moves preserve a prior valid action, and only
  transient or resolvable failures remain retryable. Cross-folder Undo restores on
  disk without inserting the source-folder path into an unrelated current view.
- [x] Nonblocking curation ownership: Trash, permanent delete after confirmation,
  and native restore run through one typed worker and one-result wake channel.
  The worker owns final strong source validation, platform operations, and
  restored rating/provenance inspection. The event loop retains playlist scope,
  indices, prior Undo ownership, and the only commit. Conflicting mutations wait
  while view controls repaint. Fixed operation status avoids false percentage,
  estimate, or cancellation claims. Normal close exits only after successful
  reconciliation and join; failure stays visible; spawn failure changes no state;
  worker loss retains durable guidance; indeterminate Trash or permanent delete
  requires a process restart after filesystem inspection, while indeterminate
  restore retains `U`; new Trash waits for uncertain ownership to settle.
- [x] Source-bound single destructive actions: the displayed image retains the
  handle that supplied accepted pixels. Delete verifies matching no-follow
  identity, version, and available content evidence on its worker immediately
  before Trash. Missing, replaced, linked, and unverifiable entries fail closed
  with fixed path-free categories and do not mutate playlist or Undo state.
- [x] `Shift+Delete` permanent delete with an explicit bounded confirmation.
  Native source identity and version are checked before confirmation. After
  acceptance, the worker repeats the full check immediately before removal.
  Cancel performs no filesystem action, and permanent delete preserves any prior
  valid Trash action.
- [x] Destructive-action readiness: foreground load and preview work, Crop, Save
  As, active Spot Heal strokes, and heal workers block Trash, permanent delete,
  and restore with a specific visible reason. External platform errors cross a
  fixed path-free boundary before interface copy or diagnostics.
- [ ] Security and reliability debt: investigate platform-specific staged or
  handle-relative Trash and restore operations that can close the remaining races
  between the final worker comparison and later pathname or Trash-identifier
  consumption by the operating system. Do not describe the current portable
  preflight as atomic.

Definition of done: a user can move through a folder deleting junk quickly,
source-bound preflights reject stale, replaced, linked, or unverifiable intent,
normal Trash never opens a modal, and tests cover delete, undo, input routing, and
index preservation. The later platform handoff remains the explicit security and
reliability debt above.

### Phase 5: Basic tools, save, convert, crop

The simple tools people actually reach for, and nothing beyond them.

- [x] Crop with a GPU preview, eight pointer handles, keyboard movement/resizing,
  output-oriented Free, Original, 1:1, 3:2, 2:3, 4:3, 3:4, 5:4, 4:5, 5:3,
  3:5, 16:9, and 9:16 presets, reversible orientation, numeric custom ratios,
  exact dimensions, and direct full-resolution application.
- [x] Crop transaction hardening: exact selection, view, paused animation,
  generation, and decoded-image identity survive through renderer commit;
  current-source failure restores immediate retry; navigation cancels obsolete
  row copying; disconnected preview work cannot retain a permanent busy state;
  and every positive selection retains exact accessible bounds.
- [x] Focused Spot Heal for small blemishes: sparse image-space brush input,
  bounded deterministic edge-aware ranking of up to eight distinct sources off
  the UI thread, robust boundary tone adaptation, adjustable feathering,
  directional fallback inpainting, Refresh Source (`/`), in-memory undo/redo,
  bounded GPU texture-region updates, and a temporary docked inspector that never
  covers the photo. It adds no model or native dependency, refuses ambiguous
  GPU-clamped source mappings, commits pixels and history only after successful
  presentation, rolls both back on presentation failure, and never changes the
  source file.
- [x] Save As and convert between supported output formats off the UI thread,
  applying the visible rotation and flips exactly.
- [x] Metadata strip on export, presented prominently, with location and
  identifying fields stripped by default. Explicit session-only retention
  normalizes orientation, dimensions, and stale thumbnail offsets while retaining
  descriptive, camera, and GPS tags.
- [x] Bind Image Information inspection to the accepted source handle and add a
  bounded Source Privacy summary for EXIF tag count plus location, authorship,
  identifiers, comments, software history, embedded thumbnails, and maker data.
  Keep sensitive values off-screen and state that absent supported EXIF does not
  prove other metadata or hidden pixel data is absent.

Definition of done: a user can crop or spot-heal an image, export it to another
format, and be confident their location data did not ride along, with tests over
the edit, undo/redo, export, and metadata-strip paths.

### Spot Heal quality residuals

The current refinement follows the size, feather, and resample controls in the
official [Adobe Lightroom Heal documentation](https://helpx.adobe.com/lightroom/desktop/using/heal-tool.html)
and uses a bounded deterministic candidate set rather than a global synthesis
pass. The research basis for later work is the primary
[PatchMatch paper](https://gfx.cs.princeton.edu/pubs/Barnes_2009_PAR/index.php),
[exemplar-based structure propagation](https://www.microsoft.com/en-us/research/wp-content/uploads/2016/02/criminisi_tip2004.pdf),
and [Poisson image editing](https://legacy.sites.fas.harvard.edu/~cs278/papers/poisson.pdf).

- [x] Add defect fixtures for edge agreement, tone-shift seam reduction, ranked
  source determinism and wrapping, zero feather, and directional ramp
  continuation.
- [x] Expose adjustable feather and deterministic alternate-source refresh while
  preserving one undo step for the repair.
- [ ] Add an explicit manual source anchor only after pointer and keyboard
  interaction can expose its source-to-target relationship accessibly.
- [ ] Add a high-contrast Visualize Spots inspection mode only with real dust and
  low-contrast blemish fixtures that prove it improves discovery without changing
  pixels.
- [ ] Build a licensed small-repair corpus with hidden clean references and gate
  seam error, edge continuity, defect removal, latency, and peak memory. Do this
  before considering multi-patch synthesis or a gradient-domain blend.

Why these remain after display fidelity and release proof: automatic healing is
already useful and bounded, while manual sourcing and inspection add interaction
surface. They should land only when objective fixtures prove a quality gain and
the controls work equally with pointer, keyboard, and assistive technology.

### Phase 6: Support every format, the VLC of image viewers

The goal here is simple to state: if it is an image, viewr opens it, and the user
never has to think about which app handles which file. Formats are added in order
of how many people they serve and how safely they can be decoded.

- Pure-Rust formats covered by image-rs and friends: JPEG, PNG, GIF, WebP, BMP,
  TIFF, ICO, PNM, TGA, QOI, DDS, HDR, OpenEXR, farbfeld.
- Modern formats: AVIF, and JPEG XL via jxl-oxide.
- Vector: SVG via a pure-Rust renderer (resvg).
- High-value formats that need care: HEIC and HEIF, and camera RAW (Canon, Nikon,
  Sony, Fujifilm, and the rest), all decoded inside the sandboxed worker rather than
  linked into the main process.
- A clear, honest capability list in the docs stating exactly which formats are
  supported and which are decoded in isolation, so there are no surprises.

Every format added ships with golden-file decode tests and is added to the fuzz
corpus. Breadth never lowers the safety or coverage bar.

Definition of done: the supported-format list covers what ordinary people and
photographers actually have on disk, each format has decode tests, and opening any
of them just works.

### Phase 6 residuals (tracked)

- [x] SVG via pure-Rust `resvg` (shapes/paths; text shaping feature intentionally off to keep the trusted core lean).
- [x] Add `viewr-decode` as a workspace member with feature-gated C deps (`avif` / `heic` / `raw`; default empty for CI).
- [x] List AVIF/HEIC/RAW extensions in `fs` for browsing; decode routes through the worker.
- [x] RAW sensor data returns a stable, documented unsupported error instead of
  a false success claim. A DNG or Sony ARW embedded baseline JPEG is a labelled
  preview.
- [x] Explicitly defer camera RAW from 1.0. Representative families remain a
  post-1.0 isolated-worker candidate, not a reserved silent feature.
- [x] Add multi-page TIFF and ICO navigation instead of exposing only one decoded
  image.
- [x] Carry worker color metadata into the main process and test both sides of
  the boundary (`viewr-protocol` V2, release C-worker pixel/profile comparisons,
  and parent IPC-normalization/cancellation tests).
- [x] Honest format capability table: `docs/FORMATS.md`.

### Phase 7: Hardening and the privacy proof

Turn "we designed it to be private and safe" into something a third party can
verify **locally** (build, run, inspect). This phase is **not** about app-store
submission.

- [x] Sandbox *profiles* on all three platforms with the network denied (local
  profiles and runtime limits, not store listing).
- [x] Continuous fuzzing of every decoder, with any crash a release blocker.
- [x] Neighbor full-decode prefetch into a bounded in-memory LRU (no disk cache).
- [x] Default-silent logger configuration is isolated behind pure filter selection
  and construction seams.
- [x] Pristine reverse-navigation reuse and accepted-source integrity hardening.
- [x] Reproducibly buildable local/CI release artifacts.
- [x] Deletes use the system Trash with [volume checks](DESIGN.md#volume-local-trash).
- [x] Local-first network storage: photos on home and studio network-attached storage
  (NAS), SMB shares, CIFS mounts, and NFS volumes are accessed as ordinary files
  through standard operating-system filesystem APIs without linking an application
  network stack, preserving the zero-network privacy invariant.

Definition of done: the app runs correctly with network denied by packaging
profile and/or process policy where implemented, fuzzing finds no crashes at the
decode boundary, and a release binary can be built and verified from this repo
without requiring third-party store accounts.

### Phase 8: 1.0, the viewer people recommend

Polish and **local-first** distribution so switching costs nothing for people who
install from source or a simple GitHub-style release artifact.

- [x] Local/CI install paths, exact opt-in file-association declarations and an
  in-app platform guide, documentation, release plumbing.
- [x] Performance budget locked in CI.
- [x] Public, checksummed, manifest-verified, and attested v0.1.0 artifacts.
- [ ] Manual screen-reader validation on Windows, macOS, and Linux with artifact-bound records.
- [ ] Display-fidelity acceptance from Priority 2 remains open.
- [ ] Complete native installation, sandbox and file-association acceptance
  for the exact candidate on all three desktops.
- [ ] Pure-Rust developer tooling: transition repository quality validation, privacy
  checking, license auditing, and release packaging scripts from Python and PowerShell
  into a standalone companion Cargo workspace (`xtask`), keeping the runtime `viewr`
  binary lean and dependency-minimal while removing non-Rust scripting dependencies.

A user can install a verified local build, choose viewr as their image viewer,
and complete normal workflows without developer tools.
**Store shelves are not required for 1.0.**

## Distribution scope

The maintainer decides separately whether to publish. Test the artifacts
from the non-publishing workflow locally. Keep public download links on the last verified
immutable release until another one passes [Publishing](PUBLISHING.md).

Optional future distribution work includes Windows Authenticode, macOS
Developer ID signing and notarization, Microsoft Store, Mac App Store and
Flathub listings. Test any new delivery path before recommending it. Record
what was actually signed and the prompts users can expect. Recheck final
hashes and repeat affected acceptance tests if packaging changes the bytes.

## Beyond 1.0, candidates held to the same bar

Listed so the answer to "will you add X" is "it is tracked and weighed," not
silence, and so that scope creep stays visible and deliberate.

- Camera RAW through the path-free bounded worker once orientation, color
  metadata, representative fixtures, fuzz seeds, and AVIF/HEIC memory and
  deadline contracts all hold. libraw-rs remains pre-1.0, licensed camera
  samples are not in tree, and default CI cannot carry LibRaw.
- Simple non-destructive adjustments (lossless rotate, straighten, basic exposure),
  only if they stay simple and never turn viewr into an editor.
- A simple slideshow.
- Additional interface languages after native review of the bundled English,
  Spanish, French, and German catalogs. Localization is already implemented.
- Optional **Describe Image** after the offline bake-off and process-level privacy
  proof in `docs/LOCAL-INTELLIGENCE.md` pass on Windows, Linux, and macOS. It must
  be absent without a separately installed model pack, run **only** on explicit
  manual activation, receive decoded pixels rather than a source path, retain no
  result after navigation, and produce no app-owned logs or files. **Under no
  circumstances will it write descriptions to the file's EXIF data or a
  background database.** Built-in speech and model-assisted large-area removal
  remain separate later decisions.

Help > Get latest release already provides an explicit browser handoff to the
official release page. That modal does not check the network when it opens.
`viewr update` checks the official release page only when the user runs it,
and it installs only after confirmation on an installer-owned copy. A failed
download is a failed install and leaves the current files in place. The GUI,
doctor, and packaged sandboxes do not make that request.
Recent folders are excluded by the rule against activity history; saved UI
preferences remain limited to appearance, folder sort, and language, with no
image paths.

## Explicit non-goals, the anti-bloat charter

viewr will not add, now or later: accounts, cloud sync, sharing services, ads,
activity history, discover or feed surfaces, face or AI grouping, background services, automatic or
background update checks, telemetry or analytics of any kind, or a plugin marketplace. These
are the features that turned every big-company photo app into the thing we are
replacing. Leaving them out is a permanent part of the product, not a stage of it.

An explicit one-image local model action does not relax this charter. Optional
models may not become a library scanner, automatic classifier, required runtime,
background process, download client, or reason to retain user data. **Adding
generated metadata to a user's files without explicit intent is spyware and is
an absolute non-starter.**
