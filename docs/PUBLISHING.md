# Publishing viewr

The maintainer can complete v0.9 and 1.0 on a non-publishing candidate
that passes the [roadmap](ROADMAP.md) quality gates. Neither milestone
requires a public tag, a GitHub release, a store listing, publisher
credentials or notarization. If the maintainer chooses to publish, the
full release and verification procedures below apply.

## Current repository state

Any Apple Silicon generation is eligible for desktop validation. References
to original M1 hardware in earlier release records describe the criteria
at the time. The [current matrix](PRODUCT-QUALITY.md#manual-matrix) tracks
the tested OS and package separately.

This checklist describes the current repository controls. Live branch protection,
workflow results, and release assets remain the source of truth:

- [x] The repository is public with `main` as its only long-lived branch and
  Apache-2.0 detected by GitHub.
- [x] The description, issue forms, pull-request template, CODEOWNERS, security
  policy, documentation links, and focused repository topics are present.
- [x] Private vulnerability reporting, Dependabot alerts and security updates,
  secret scanning, and push protection are enabled.
- [x] GitHub Actions uses read-only default token permissions. Only the final
  tag-only publication job receives `contents: write`, `id-token: write`, and
  `attestations: write`; attestation-verification jobs (`update-from-v074-*`,
  `quality`, and `verify-published`) request `attestations: read` with
  `id-token: write`, and `dependabot-records.yml` uses scoped `contents: write`
  and `checks: write` to refresh generated dependency records on Dependabot PRs.
- [x] Merged branches are deleted automatically. Dependabot limits each update lane
  to one grouped patch proposal.
- [x] `main` requires the seven stable CI checks, an up-to-date branch, linear
  history, and conversation resolution. Independent approval is not required.
  Force pushes and deletion are blocked. Administrators retain an
  explicit emergency bypass; path-filtered fuzz remains a release-workflow gate.
- [x] Immutable releases are enabled before the first tag is published.
- [x] Publish and verify annotated tag `v0.1.0`. The release is immutable, contains
  the exact 12 expected assets, and has one GitHub release attestation covering
  every asset.
- [x] Publish and verify annotated tag `v0.1.1`, the patch release that makes a
  failed launch observable, under the same immutable 12-asset contract.
- [x] Publish and verify annotated tag `v0.1.2`, the patch release that resolves
  the windowing backend and reports the graphics runtime, under that same
  contract.
- [x] Publish and verify annotated tag `v0.1.3`, the patch release that restores
  OpenGL presentation, under that same contract.
- [x] Publish and verify annotated tag `v0.1.4`, the patch release that fits the
  first window to the monitor it opens on, under that same contract.
- [x] Publish and verify annotated tag `v0.1.5`, the patch release that stops a
  malformed JPEG XL file from terminating the viewer and opens a folder handed
  to viewr from outside the window, under that same contract.
- [x] Publish and verify annotated tag `v0.2.0`, the reliability architecture
  milestone, under that same contract. Published; see the GitHub release
  [v0.2.0](https://github.com/blisspixel/viewr/releases/tag/v0.2.0).
- [x] Publish and verify annotated tag `v0.3.0`, the display-correct SDR
  milestone, under that same contract. Published; see the GitHub release
  [v0.3.0](https://github.com/blisspixel/viewr/releases/tag/v0.3.0).
- [x] Publish and verify annotated tag `v0.4.0`, the file-coherence
  milestone, under that same contract. Published; see the GitHub release
  [v0.4.0](https://github.com/blisspixel/viewr/releases/tag/v0.4.0).
- [x] Publish and verify annotated tag `v0.5.0`, the format-contract
  milestone, under that same contract. Published; see the GitHub release
  [v0.5.0](https://github.com/blisspixel/viewr/releases/tag/v0.5.0).
- [x] Publish and verify annotated tag `v0.6.0`, the integrated product-quality
  beta, under that same contract. Published; see the GitHub release
  [v0.6.0](https://github.com/blisspixel/viewr/releases/tag/v0.6.0). It was
  published without its required representative-hardware evidence: no such
  record exists for it, and its release notes state that limit.
- [x] Publish and verify annotated tag `v0.6.1`, the shipped-feedback patch for
  rapid Trash curation, folder defaults, editing clarity, initial localization,
  and interface polish. Its release notes carry the same open representative-
  hardware evidence limit without claiming that automated gates replace it.
- [x] Publish and verify annotated tag `v0.6.2`, the shipped-feedback patch for
  folder-cull responsiveness, collage Delete, and catalog-bound localization.
  Published; see the GitHub release
  [v0.6.2](https://github.com/blisspixel/viewr/releases/tag/v0.6.2). Its
  release notes carry the same open representative-hardware evidence limit
  and the remaining English fallback plus native-review gate.
- [x] Publish and verify annotated tag `v0.6.3`, the shipped-feedback patch for
  remaining recovery copy and Image Information. Published; see the GitHub release
  [v0.6.3](https://github.com/blisspixel/viewr/releases/tag/v0.6.3). Its
  release notes carry the same open representative-hardware evidence limit
  and the remaining English fallback plus native-review gate.
- [x] Publish and verify annotated tag `v0.6.4`, the shipped-feedback patch for
  network storage and culling performance. Published; see the GitHub release
  [v0.6.4](https://github.com/blisspixel/viewr/releases/tag/v0.6.4). Its
  release notes carry the same open representative-hardware evidence limit
  and the remaining English fallback plus native-review gate.
- [x] Publish and verify annotated tag `v0.6.5`, the shipped-feedback patch for
  page identity, substitution notices, and rating scope in the top status.
  Published; see the GitHub release
  [v0.6.5](https://github.com/blisspixel/viewr/releases/tag/v0.6.5). Its
  release notes carry the same open representative-hardware evidence limit
  and the remaining English fallback plus native-review gate.
- [x] Publish and verify annotated tag `v0.7.0`, the accessibility and collage
  preview. The immutable [v0.7.0 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.0)
  discloses its unsigned status and uncollected hardware and screen-reader rows.
- [x] Publish and verify annotated tag `v0.7.1`, the rating scan and installer
  recovery patch. The immutable [v0.7.1 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.1)
  discloses the same open acceptance rows and unsigned status.
- [x] Publish and verify annotated tag `v0.7.2`, the in-window path fallback
  patch. The immutable [v0.7.2 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.2)
  discloses the same open acceptance rows and unsigned status.
- [x] Publish and verify annotated tag `v0.7.3`, the focused viewer-polish
  patch. The immutable [v0.7.3 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.3)
  discloses the same open acceptance rows and unsigned status.
- [x] Publish and verify annotated tag `v0.7.4`, the Linux entry and window-loss
  patch. The immutable [v0.7.4 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.4)
  discloses the same open acceptance rows and unsigned status.
- [x] Publish and verify annotated tag `v0.7.5`, the copy, open-failure, doctor,
  and Windows path-spelling patch. The immutable [v0.7.5 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.5)
  discloses the same open acceptance rows and unsigned status.
- [x] Publish and verify annotated tag `v0.7.6`, the transparency,
  local-decode-proof, and installer-uninstall patch. The immutable [v0.7.6 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.6)
  discloses the same open acceptance rows and unsigned status.
- [x] Publish and verify annotated tag `v0.7.7`, the damaged JPEG, ICO,
  Image Information, CLI help, and Save Path patch. The immutable [v0.7.7 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.7)
  discloses the same open acceptance rows and unsigned status.
- [x] Publish and verify annotated tag `v0.7.8`, the missing-format,
  damaged WebP, TIFF, and ICO, JPEG end-marker, command, stable folder
  order, AppleDouble, and installer-script patch. The immutable [v0.7.8 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.8)
  discloses the same open acceptance rows and unsigned status.
- [x] Publish and verify annotated tag `v0.7.9`, the viewing, collage,
  rating, embedded-preview, Linux-archive, and JPEG XL channel patch. The
  immutable [v0.7.9 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.9)
  discloses the same open acceptance rows and unsigned status.
- [x] Publish and verify annotated tag `v0.7.10`, the composed-language
  patch, including the disclosure, decode, and filter corrections. The
  immutable [v0.7.10 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.10)
  discloses the same open acceptance rows and unsigned status.
- [x] Publish and verify annotated tag `v0.7.11`, the failed-open patch.
  The immutable [v0.7.11 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.11)
  discloses the same open acceptance rows and unsigned status.
- [x] Publish and verify annotated tag `v0.8.0`, the release-readiness beta.
  The immutable [v0.8.0 release](https://github.com/blisspixel/viewr/releases/tag/v0.8.0)
  discloses the same open hardware, assistive-technology, original-M1, and
  unsigned-preview limits.
- [x] Publish and verify annotated tag `v0.8.1`, the security, two-up compare,
  and quality patch. The immutable
  [v0.8.1 release](https://github.com/blisspixel/viewr/releases/tag/v0.8.1)
  discloses the same open hardware, assistive-technology, original-M1, and
  unsigned-preview limits.
- [x] Publish and verify annotated tag `v0.8.2`, the security, concurrency,
  compare-accessibility, and quality patch. The immutable
  [v0.8.2 release](https://github.com/blisspixel/viewr/releases/tag/v0.8.2)
  discloses the same open hardware, assistive-technology, original-M1, and
  unsigned-preview limits.
- [x] Publish and verify annotated tag `v0.8.3`, the security, reliability,
  accessibility, localization, and quality patch. The immutable
  [v0.8.3 release](https://github.com/blisspixel/viewr/releases/tag/v0.8.3)
  discloses the same open hardware, assistive-technology, original-M1, and
  unsigned-preview limits.
- [x] Publish and verify annotated tag `v0.8.4`, the security, reliability,
  accessibility, localization, and quality patch. The immutable
  [v0.8.4 release](https://github.com/blisspixel/viewr/releases/tag/v0.8.4)
  discloses the same open hardware, assistive-technology, original-M1, and
  unsigned-preview limits.

- [x] Publish and verify signed tag `v0.8.5` and all 12 assets. The
  [release](https://github.com/blisspixel/viewr/releases/tag/v0.8.5) retains
  the same platform signing and acceptance limits.
- [x] Publish and verify annotated tag `v0.8.6` and all 12 assets. The
  [release](https://github.com/blisspixel/viewr/releases/tag/v0.8.6) retains
  the same platform signing, print, and acceptance limits.
- [x] Publish and verify annotated tag `v0.8.7` and all 12 assets. The
  [release](https://github.com/blisspixel/viewr/releases/tag/v0.8.7) retains
  the same platform signing, print, and acceptance limits.
- [x] Publish and verify annotated tag `v0.8.8` and all 14 assets (including
  `aarch64-unknown-linux-gnu`). The
  [release](https://github.com/blisspixel/viewr/releases/tag/v0.8.8) retains
  the same platform signing, print, and acceptance limits.
- [x] Publish and verify annotated tag `v0.8.9` and all 14 assets (including
  `aarch64-unknown-linux-gnu`). The
  [release](https://github.com/blisspixel/viewr/releases/tag/v0.8.9) retains
  the same platform signing, print, and acceptance limits.
- [x] Publish and verify annotated tag `v0.8.10` and all 14 assets (including
  `aarch64-unknown-linux-gnu`). The
  [release](https://github.com/blisspixel/viewr/releases/tag/v0.8.10) retains
  the same platform signing, print, and acceptance limits.
- [x] Publish and verify annotated tag `v0.8.11` and all 14 assets (including
  `aarch64-unknown-linux-gnu`). The
  [release](https://github.com/blisspixel/viewr/releases/tag/v0.8.11) retains
  the same platform signing, print, and acceptance limits.

- [x] Publish and verify signed tag `v0.8.12` and all 14 assets. The
  [release](https://github.com/blisspixel/viewr/releases/tag/v0.8.12) retains
  the platform signing, print and acceptance limits.

- [x] Publish and verify signed tag `v0.8.13` and all 14 assets. The
  [release](https://github.com/blisspixel/viewr/releases/tag/v0.8.13) retains
  the platform signing, print and acceptance limits.

- [x] Publish and verify signed tag `v0.8.14` and all 14 assets. The
  [release](https://github.com/blisspixel/viewr/releases/tag/v0.8.14) retains
  the platform signing, native volume, print and acceptance limits.

- [x] Publish and verify signed tag `v0.8.15` and all 14 assets. The
  [release](https://github.com/blisspixel/viewr/releases/tag/v0.8.15)
  updates the Linux D-Bus dependency and retains the desktop preview limits.

## Version state policy

Four version states must not be conflated:

1. **Public version:** the newest immutable published tag and its assets. It is
   currently v0.8.15.
2. **Workspace version:** the semantic version compiled into `viewr`, used in
   archive names, and recorded in `Cargo.toml` and `Cargo.lock`. It is currently
   `0.8.15`, published D-Bus and viewer patch.
   Previously `0.8.14`, published Trash and print patch.
   Before that came `0.8.13`, published D-Bus and display patch.
   Before that came `0.8.12`, published culling and print patch.
   Before that came `0.8.11`, the published XMP ratings, installers, updater, ZIP verification, crop/edit/heal/print, handle-relative commits, GPU RGBA16F, loupe, X11 ICC, and Compare-upgrade hardening update.
   Before that came `0.8.10`, the published ranged RAW IPC, witness, DCF Adobe RGB, opacity, directory watch, reduced preview upgrade, Print soft-proofing, and RAW+JPEG pair redirect hardening update.
3. **Candidate identity:** the full commit SHA plus one non-publishing
   `Release artifacts` workflow run. A candidate is not a public release, even
   when its workspace version matches the public version. Never identify it by
   archive name or version string alone.
4. **Intended tag:** the version selected if the maintainer chooses to publish.
   Completing the next minor milestone, v0.9.0, leaves the public version and
   installer links unchanged until a release is prepared for publication.

Advance the workspace version once before collecting milestone evidence.
That change updates `Cargo.toml`, `Cargo.lock`,
compiled version-specific commands, the changelog candidate content,
`docs/releases/v<version>.md`, and every status document that describes the
workspace. Do not use a changing `-dev` suffix or bump the version on ordinary
development commits. For v0.7.0, the update from `0.6.5` precedes the exact-commit
candidate. The carried product-quality and native assistive-technology rows remain
open and must not be described as passing in the release notes.

The v0.6.1, v0.6.2, v0.6.3, v0.6.4, and v0.6.5 patches were narrow exceptions for confirmed shipped
defects and closely related usability fixes. They still required the complete
automated release gate, reviewed notes, immutable assets, checksums, manifests,
and attestations. Their notes disclose the uncollected representative-hardware
rows. Those exceptions did not close the carried v0.6 evidence gate or begin
v0.7 accessibility evidence.

The v0.7.3 patch used the same narrow patch exception for viewing-control,
folder-navigation, and closely related visual fixes. It includes reviewed patch
dependency maintenance, requires the full automated release procedure, and
carries the open hardware, native assistive-technology, and v0.8 acceptance work.
It does not advance or complete a minor milestone.

The v0.7.4 patch uses the same narrow exception for reproduced Linux
window-loss and file-entry defects, with related recovery and control fixes.
It requires the complete automated gate and one exact candidate; it does not
close hardware, native assistive-technology, or v0.8 acceptance work.

The v0.7.5 patch uses the same narrow exception for copying the image
on screen, plain-language open failures, doctor output, Windows path spelling,
and the related recovery fixes already reviewed on main. It includes the
reviewed objc2 0.6.5 retain fix. It requires the complete automated gate and
one exact candidate; it does not close hardware, native assistive-technology,
or v0.8 acceptance work.

The v0.7.6 preparation uses the same narrow exception for transparent-pixel
compositing, the local decode proof, removal of an installer-owned tree, and
the related doctor and README proof already reviewed on main. It includes the
reviewed Rust 1.99.1 pin and the clipboard-win 5.4.3 replacement for the
yanked 5.4.1 release. It requires the complete automated gate and one exact
candidate. It does not close hardware, native assistive-technology, the
repeated 50,000-file rating probe, macOS update, full file-association
acceptance, or the rest of the v0.8 acceptance work.

The v0.7.7 preparation uses the same narrow exception for damaged JPEG opens,
PNG icon entries, localized Image Information values, CLI help alignment, a
typed Save As destination, and the related recovery already reviewed on main.
It includes the reviewed crc32fast 1.5.3 and roxmltree 0.21.2 updates. It
requires the complete automated gate and one exact candidate. It does not
close hardware, native assistive-technology, the repeated 50,000-file rating
probe, macOS update, full file-association acceptance, or the rest of the v0.8
acceptance work.

The v0.7.8 preparation uses the same narrow exception for missing-format
opens, truncated WebP, TIFF, and ICO files, the version command, benchmark path
errors, stable folder order, AppleDouble sidecars, and the installer-script
explanation already reviewed on main. It
includes the reviewed async-executor 1.14.1 replacement for the yanked 1.14.0
release, the rustix 1.1.6 bump for RUSTSEC-2026-0486, and the flate2 1.1.11
lock. It requires the complete automated gate and one exact candidate. It does not
close hardware, native assistive-technology, the repeated 50,000-file rating
probe, macOS update, full file-association acceptance, or the rest of the v0.8
acceptance work.

The v0.7.9 preparation uses the same narrow exception for windowed Fit,
full-image collage density, session advance after rating, the Unrated
filter, labelled DNG and Sony ARW embedded previews, folder entry on the
first showable photo, JPEG rating times, the shortcut list, rating-notice
lifetime, Windows Trash undo, arrow glyphs, and the Linux archive glibc
contract already reviewed on main. It includes the reviewed wgpu 30 and
egui 0.37 lines and the url 2.5.9 advisory fix. The Linux release job links
on Ubuntu 24.04 and refuses a recorded floor above 2.39. The published
v0.7.8 archive still needs glibc 2.43. It requires the complete automated
gate and one exact candidate. It does not close hardware, native
assistive-technology, the repeated 50,000-file rating probe, macOS update,
an original-M1 receipt, full file-association acceptance, or the rest of
the v0.8 acceptance work. This patch is not v0.8.0.

The v0.7.10 preparation uses the same narrow exception for the composed
interface language already reviewed on main, and for the exposure, JPEG
end-marker, rating-disclosure, user-comment, filter-anchor, pasted-path,
and collage-cap corrections. Spanish, French, and German own the status
sentences that join a name, a count, or a measurement to the rest of the
line. English wording stays the same. It requires the
complete automated gate and one exact candidate. It does not close
hardware, native assistive-technology, native catalog review, the repeated
50,000-file rating probe, macOS update, an original-M1 receipt, full
file-association acceptance, or the rest of the v0.8 acceptance work. This
patch is not v0.8.0.

The v0.7.11 preparation uses the same narrow exception for a kept RAW
preview beside a file that cannot open. The preview keeps its filename.
The failed-open status stays a reading gap away from the notice. The
preview does not gain an Unrated or Reading chip. A rating key names the
failed file and says to move to a photo. It requires the complete
automated gate and one exact candidate. It does not close hardware,
native assistive-technology, native catalog review, the repeated
50,000-file rating probe, macOS update, an original-M1 receipt, full
file-association acceptance, or the rest of the v0.8 acceptance work.
This patch is not v0.8.0.

The v0.8.0 preparation advances the workspace version for the release-readiness
beta. It includes user-run `viewr update`, the expanded three-platform CI
lifecycle and rollback probes, the repeatable `scripts/release_artifact.py
verify-published` 12-asset provenance check, failed-open filename readability in
German, French, and Spanish, `egui 0.38` on `wgpu 30`, the pinned Rust 1.100.1
toolchain, and the repeated Windows 50,000-file rating probe runs. It requires
the complete automated gate and one exact candidate. README and INSTALL stayed on
the published v0.7.11 installers until the tag-ready change. Representative
hardware, native assistive technology, native catalog review, macOS
application-bundle installation, Windows and macOS interactive file-association
acceptance, and an original-M1 receipt remain open and are disclosed in
`docs/releases/v0.8.0.md`.

The v0.8.1 preparation advances the workspace version for the security, two-up
compare, and quality patch over v0.8.0. It includes Two-Up Compare at linked
zoom (#232), JPEG XL/OpenEXR/ICO/TIFF/HEIC/spline/DNG/ICC parser hardening,
installer Zip Slip and TLS 1.2+ hardening, preference and Linux x32 seccomp
hardening, SVG straight-alpha rendering, collage/compare/crop/prefetch/UI fixes,
and ES/FR/DE catalog grammar corrections. README and INSTALL stayed on the
published v0.8.0 installers until the tag-ready change. Open representative-
hardware, native assistive-technology, original-M1, and native catalog rows
remain open and are disclosed in `docs/releases/v0.8.1.md`.

The v0.8.2 preparation advances the workspace version for the security,
concurrency, compare-accessibility, and quality patch over v0.8.1. It includes
the reserved foreground file-decode slot and cooperative filmstrip thumbnail
cancellation (#365), Two-Up Compare culling/accessibility and failed-load rating
fixes (#364, #202), WebP Retain-EXIF/ANMF, JPEG XL frame/spline (#371),
EXIF/TIFF, OpenEXR, HDR/PNM, installer, `viewr update`, and Windows rating
backup hardening, dependency and GitHub Actions updates, and full documentation
synchronization. README and INSTALL stayed on the published v0.8.1 installers
until the tag-ready change. Open representative-hardware, native assistive-
technology, original-M1, and native catalog rows remain open and are disclosed
in `docs/releases/v0.8.2.md`.

The v0.8.3 preparation advances the workspace version for the security,
reliability, accessibility, localization, and quality patch over v0.8.2. It
includes decoder/EXIF/ICC/OpenEXR/SVG/JPEG/JXL/ICO, Save As, Unix `unlinkat`,
worker `env_clear()`/seccomp, `TempWorkspace`, and `install.ps1` hardening
(#376), state-machine, concurrency, rename/Trash/Compare/GPU fixes (#377), and
AccessKit list/shortcut metadata, 640x480 five-language layout, localization,
trackpad pinch-to-zoom, Compare shortcut/copy, native dialog parenting, and
benchmark QoL fixes (#378). README and INSTALL stayed on the published v0.8.2
installers until the tag-ready change. Open representative-hardware, native
assistive-technology, original-M1, and native catalog rows remain open and are
disclosed in `docs/releases/v0.8.3.md`.

The v0.8.4 preparation advances the workspace version for the security,
reliability, accessibility, localization, and quality patch over v0.8.3. It
includes the `egui` 0.38.1 family and workflow hardening (#382), OpenEXR, JXL
`patches()`, Classic/BigTIFF, WebP `VP8L`, ICC `curv`, EXIF sub-IFD, Unix
worker PGID, Windows handle-bound fs, and HTTPS-only installer redirect
hardening (#383), Compare/Collage preview and GPU limits, Undo Trash mode
preservation, crop drag/progress, auxiliary sequence, animation/page
pre-validation, RAII wake, and Windows case-rename fixes (#384), and modal
disabling, 640x480 layout, Compare read-only ratings, Tools High Contrast and
shortcuts, macOS Option crop fine-tune and AppleDouble filtering, ES/FR/DE
grammar/calque/typography polish, DNG/ARW format detection, CLI help/`--`
parsing, and sandbox manifest synchronization (#385). README and INSTALL stayed
on the published v0.8.3 installers until the tag-ready change. Open
representative-hardware, native assistive-technology, original-M1, and native
catalog rows remain open and are disclosed in `docs/releases/v0.8.4.md`.

Application source, dependencies, workflows, packaging, or user-facing behavior
instructions changed after a candidate run invalidate that candidate and all
evidence affected by it. Evidence records, actual release dates, public
release-status text, immutable-download links, and tests that pin those public
strings are status-only changes and may follow without resetting the candidate.
No other change is a status-only exception.

The final tag-ready change moves the candidate changelog content under the target
version and the date on which the tag operation is being performed, advances
README and INSTALL from the prior immutable release to the intended fixed-version
URLs, and marks the roadmap tag-ready without claiming publication. Require green
CI and fuzz on that exact commit, then tag that commit. If tagging does not happen
on the recorded date, correct the changelog and revalidate before tagging. This is
an execution record, not a forecast.

After publication, the intended tag becomes the public version. Verify the public
assets, then use a status-only follow-up to record the release link and advance
the roadmap to the next open gate. Planning documents use dependency order and
exit evidence, never calendar forecasts or duration estimates.

The v0.8.5 patch restores embedded JPEG previews through the installed macOS
command. It includes decoder and worker hardening, dependency patches and
Compare fixes. [Release notes](releases/v0.8.5.md) describe the affected
formats and outstanding acceptance rows. Public links advance to the immutable v0.8.5 targets in the tag-ready change.

The v0.8.6 update adds actual-size File > Print... preview and deterministic
`/ICCBased` sRGB PDF export (#397), Composition Guide overlays, linear-light
Image Resize, Save As format pills, and PDF destination hardening.
[Release notes](releases/v0.8.6.md) describe the changes and open verification
receipts. Public links advance to the immutable v0.8.6 targets in the tag-ready change.

The v0.8.7 update adds CR2/CR3/NEF/RAF/ORF/RW2 embedded JPEG previews (#404),
optical culling inspection tools (#402), Horizon Straighten, clipboard image
paste, and lossless JPEG metadata-strip export (#405), and velocity-aware burst
culling speedups and hardening (#403). [Release notes](releases/v0.8.7.md)
describe the changes and open verification receipts. Public links advance to the
immutable v0.8.7 targets in the tag-ready change.

The v0.8.8 update adds Linux ARM64 portable archives (#424, #428),
witness-bracketed auxiliary loading, hardware SHA-256, pending rating guards,
and selection-scoped prefetch deferrals (#430), reduced-IDCT scaled JPEG
decoding for thumbnails and collage slots (#431), CR3/JPEG-strip/crop/XMP
hardening and two new fuzz targets (#432), and CI and dependency maintenance
(#421, #422, #426, #429). [Release notes](releases/v0.8.8.md) describe the
changes and open verification receipts. Public links advance to the immutable
v0.8.8 targets in the tag-ready change.

The v0.8.9 update adds RAW+JPEG pair culling (#438), ranged embedded RAW
preview IPC, DCF 2.0 Adobe RGB color normalization, off-UI opacity and
version-first folder polling, display-size JPEG neighbor prefetch, Print
preview ICC soft-proofing and wide-gamut color foundations, and refreshed
screenshots and documentation (#442), decoder/heal/edit/print/animation
hardening (#443), and the Rust 1.101.0 toolchain update (#434).
[Release notes](releases/v0.8.9.md) describe the changes and open verification
receipts. Public links advance to the immutable v0.8.9 targets in the tag-ready
change.

The v0.8.10 update hardens ranged embedded RAW preview IPC, content witnesses,
directory change stamps, DCF 2.0 Adobe RGB parsing, and opacity/error
propagation (#450), and fixes reduced-IDCT preview upgrades, Print preview ICC
soft-proofing fallback/rollback, and RAW+JPEG pair culling redirects (#451).
[Release notes](releases/v0.8.10.md) describe the changes and open verification
receipts. Public links advance to the immutable v0.8.10 targets in the tag-ready
change.

The v0.8.11 update hardens XMP rating parsing, installers, updater checks, and
canonical ZIP archive verification (#455), fixes crop/straighten geometry, DCF
2.0 Adobe RGB Retain EXIF export, Spot Heal alpha matching, custom paper
margins, clipboard Save As/Print handling, Windows DEVMODE preservation,
handle-relative atomic Unix commits, and golden-triangle math (#456), and
hardens GPU viewport math, `Rgba16Float` linear premultiplication precision,
straighten `discard;`, loupe unwind, secondary X11 screen ICC lookup, wheel
clamping, off-pane Compare zoom, and reduced-IDCT Compare upgrades (#457).
[Release notes](releases/v0.8.11.md) describe the changes and open verification
receipts. Public links advance to the immutable v0.8.11 targets in the tag-ready
change.

### v0.8.12 patch scope

This patch corrects misleading clipping percentages, missing Compare rating
states and exact print bounds. It also removes repeated JPEG reads and
large-folder redraw work. The [release notes](releases/v0.8.12.md) describe
the unsigned preview and remaining acceptance work. Installer links use the immutable v0.8.12 release.

### v0.8.13 patch scope

The [release notes](releases/v0.8.13.md) cover the Linux D-Bus security fix,
desktop portal behavior and display profile handling. Native screen-reader,
monitor and physical print acceptance remain open.

### v0.8.14 patch scope

The [release notes](releases/v0.8.14.md) describe the Linux cross-mount
Trash fix, Windows and macOS volume checks, single-image removal guards
and print corrections. The [volume checklist](PRODUCT-QUALITY.md#trash-on-mounted-volumes)
remains open. The Linux redirect test exercises synthetic files on distinct
filesystems. It cannot qualify encrypted, virtual or removable volumes.
The hardware and accessibility gates carry forward.

### v0.8.15 patch scope

The [release notes](releases/v0.8.15.md) cover the Linux D-Bus update
for [RUSTSEC-2026-0740](https://rustsec.org/advisories/RUSTSEC-2026-0740),
large-folder browsing, rating refresh, Compare, preview decoding and
print corrections. Desktop and assistive-technology acceptance remains
open for v0.9.0.

## Candidate and release procedure

Steps 1 through 6 qualify the candidate. Record the commit, workflow run,
artifact hashes and acceptance results even if the work stops there.
Steps 7 through 10 apply only when publishing, including narrow patch tags.
If the candidate changes before publication, revalidate it under step 6.

v0.7.0 and v0.8.x disclosed uncollected hardware and assistive-technology
evidence. The v0.9 and 1.0 milestones still require that evidence.
At any version, disclose unsigned binaries and expected operating-system
warnings. A signed Git tag or GitHub attestation cannot establish platform
signing, notarization or store review.

1. Check the roadmap's release gate and record any uncollected evidence as a
   release limit. The carried v0.6 product-quality set is still open. Run
   the validator on the applicable candidate directory when all platform
   records are available.

   ```text
   python -B scripts/product_quality_evidence.py gate docs/release-evidence/product-quality/v0.8.15
   ```

2. On a feature branch, make the single version transition described in
   [Version state policy](#version-state-policy). Commit and review
   `docs/releases/v<version>.md` before building a candidate because the tag
   workflow uses that file as its only release body. Generated notes are not
   accepted. Keep README and INSTALL on the prior public release at this stage.
3. Run the complete local checks in [Verification](VERIFY.md). Confirm
   `THIRD_PARTY_LICENSES.txt` matches a fresh offline `cargo-about` render and
   the Flatpak source map matches the lockfile.
4. Integrate the release-preparation change through normal review. Select its
   exact clean `main` commit only after CI and fuzz pass there, and retain both
   run links.
5. Dispatch one non-publishing `Release artifacts` run for that commit. Verify
   all five archives and the fixture as one exact candidate. For v0.9 and 1.0,
   complete the representative-hardware, native assistive technology,
   application-bundle, interactive association and Apple Silicon desktop
   evidence assigned in the [Roadmap](ROADMAP.md). The exact procedures remain in
   [Accessibility](ACCESSIBILITY.md) and [Product quality](PRODUCT-QUALITY.md).
6. If a gate fails, correct the defect, repeat the complete automated validation,
   produce a replacement candidate, and repeat every affected evidence row. If
   the candidate passes, integrate the evidence and other permitted status-only
   changes through normal review.
7. **Only if publishing**, prepare the final tag commit. Move the changelog
   candidate content under the target version and current release-operation
   date, advance README and INSTALL
   to the intended immutable URLs, mark the roadmap tag-ready, confirm the
   candidate remains valid, and require green CI and fuzz on the exact commit.
   The tag workflow rebuilds and verifies archives containing the final public
   documents.
8. Confirm the tag is exactly `v<workspace-version>`, then create and push an
   annotated tag:

   ```text
   git tag -a v0.9.0 -m "viewr 0.9.0"
   git push origin v0.9.0
   ```

   Use `git tag -s` when a configured signing identity is available. Do not weaken
   local Git verification merely to produce a signed tag.

9. Let the tag workflow rerun CI and fuzzing, build the exact five-target archive
   set, verify every archive and SHA-256 sidecar, add the fixed-version installer
   scripts and their sidecars, attest all 14 assets, and verify each attestation
   before the draft is cleared. Publication happens only after that verification
   succeeds, and a following job downloads the public assets and checks them
   again. A manual workflow run is inspection-only and must never publish.
10. Verify the public release and attestations, then land the status-only roadmap
    and documentation update that records the immutable release and advances the
    immediate focus to the next gate.

## Release verification

The tag workflow verifies every attested asset before it clears the draft:

```text
gh attestation verify <asset> --repo blisspixel/viewr \
  --signer-workflow blisspixel/viewr/.github/workflows/release.yml \
  --source-ref refs/tags/<tag> --source-digest <commit> \
  --signer-digest <commit> --deny-self-hosted-runners
```

Both workflow checks use the tag push's full commit SHA for the source and
the workflow that signed the assets. To check against a separately recorded
review decision, take the full lowercase SHA from the approved final tag
commit in step 7 and run:

```sh
python -B scripts/release_artifact.py verify-published --tag "$tag" \
  --repo blisspixel/viewr --expected-commit "$reviewed_commit"
```

Use a trusted checkout of the verifier. Reading the expected SHA back from
the release being checked cannot detect a different revision under that tag.
Omitting the option retains the repository, workflow, tag and hosted-runner
checks. Offline `--dir` rejects the option because it cannot check attestations.
These checks still rely on GitHub provenance. Independent publisher identity
and rollback protection remain open under [#446](https://github.com/blisspixel/viewr/issues/446).

If any asset fails, the job fails and the release stays a draft. After publication,
a separate job downloads the 14 public assets (starting with v0.8.8; 12 for
v0.8.7 and earlier) and runs `gh release verify`,
`gh release verify-asset` on each file, and `scripts/release_artifact.py verify`
on each archive. That job failing does not unpublish the release; fix the asset
set in a new tag.

Manual fallback after publication:

```text
gh release view v0.8.9 --repo blisspixel/viewr
gh release verify v0.8.9 --repo blisspixel/viewr
gh release download v0.8.9 --repo blisspixel/viewr \
  --pattern 'viewr-0.8.9-x86_64-pc-windows-msvc.zip'
gh release verify-asset v0.8.9 viewr-0.8.9-x86_64-pc-windows-msvc.zip \
  --repo blisspixel/viewr
gh attestation verify viewr-0.8.9-x86_64-pc-windows-msvc.zip \
  --repo blisspixel/viewr \
  --signer-workflow blisspixel/viewr/.github/workflows/release.yml \
  --source-ref refs/tags/v0.8.9 --deny-self-hosted-runners
```

`gh release verify` and `gh attestation` need GitHub CLI 2.49 or newer. Older
builds have neither subcommand, and the sidecar plus the archive's internal
per-file manifest remain the available integrity evidence.

Download at least one archive and its sidecar, then run:

```text
python scripts/release_artifact.py verify <archive>
viewr --version
viewr doctor
```

Exercise a clean install, same-version reinstall, update, application launch, file
open, explicit uninstall, and rollback from an injected activation failure. Verify
that the installed main executable and worker belong to the same release.

### Independent update trust qualification

[#446](https://github.com/blisspixel/viewr/issues/446) remains a proposal.
v0.8.14 uses GitHub release attestations, SHA-256 sidecars and archive
manifests. The updater can run a fixed-version installer that selects a newer
archive. A check inside the downloaded script runs too late to authenticate
that script.

**Proposed policy**

1. Provision the verifier and publisher root independently of the release,
   including for first install. A verified platform package could supply
   both. Never trust a new root solely because the download includes it.
2. Before executing installer bytes, verify a bounded signed record binding
   product, channel, release sequence, version, target, commit, filenames,
   lengths and digest algorithms and values. Authenticate the installer
   version and digest separately from the archive version and digest. Pin
   the approved target even if the latest redirect changes.
3. Enforce local policy version, signer roles and signature profile. Require
   current and replacement roots to approve a root change. During migration,
   require **both** signatures in the overlap profile. Never retry a failed
   check under a weaker profile.
4. Preserve sidecar and exact manifest checks before activating the viewer
   and worker together. Qualify Authenticode, Developer ID and notarization,
   and Linux package trust separately.

Reject older release sequences on update. Same-version repair requires
the approved digest. Allow manual downgrade only to an explicitly selected,
authenticated version with consent. Preserve the highest trusted policy and
release sequence across downgrade. Failed activation restores the prior
working pair. Protected counter storage and recovery across reinstall remain
open. An installed version alone cannot detect replay after downgrade.

**Transport evidence**

| Path | HTTPS capability | Negotiated protocol and group |
| --- | --- | --- |
| Linux x86-64 lookup and installer | Supported on the review host. `curl -q --version` listed HTTPS, curl 8.23.0 and OpenSSL 4.1.1. | Unknown |
| macOS system curl | Unknown pending native check | Unknown |
| Windows system curl.exe for lookup | Unknown pending native check | Unknown |
| Windows PowerShell and .NET for installation | Unknown pending native check | Unknown |

Record OS build, tool version and TLS provider. Only record negotiation
from the actual client against a controlled local fixture. Transport
evidence cannot establish publisher identity.

**Offline acceptance matrix (planned)**

Use [TUF sections 4.5 and 5.1 through 5.7](https://theupdateframework.github.io/specification/latest/)
as the reference. Root assigns roles and thresholds. Timestamp pins a fresh
snapshot, which binds the metadata versions. Targets binds installer and
archive paths, lengths and hashes. The verifier must enforce pairing,
channel, target, commit, policy and release sequence itself. TUF treats
the application fields in `custom` as opaque.

Use a fixed test clock, synthetic assets, disposable identities and a
working viewer and worker at release sequence 10. Replace the installer
with a fixture that counts executions. For each case record the inputs,
exit status, count and before/after state in two groups.

- **Installation** includes both executable hashes, active links,
  preferences and highest activated sequence and policy.
- **Trust** includes the independently provisioned root and verified
  metadata versions. TUF sections 5.3 through 5.6 persist verified
  metadata in stages. A later refusal must preserve those advances.
  Never restore old trust data from an installation backup.

Reset the fixture between cases. Vary one input per negative trial.
Refusal means nonzero exit, zero executions and unchanged installation.

| Trial | Expected observation |
| --- | --- |
| Install 11 under the legacy policy, then repair 11 with the identical approved digest | One execution per operation. Both binaries match 11. Refuse a changed digest at the same sequence. |
| Rotate root by one version, then migrate through overlap to successor | Require old and new root approval. Require both profiles during overlap. Refuse skipped roots, wrong or revoked signers, missing signatures, stripped or unknown profiles and earlier policy. |
| Expire each final metadata role, mix snapshots or replay an older role | Refuse. Repeat with a fresh root followed by a bad target. Restart and verify the new root remains trusted. |
| Change product, channel, OS, architecture, version, commit, installer pairing, archive bytes or worker manifest | Refuse before running the fixture. Verify an independently valid installer cannot select an unapproved archive. |
| From 11, request 10 | Refuse automatic rollback. Allow one execution for a consented downgrade explicitly authorized by current metadata. Keep the highest sequence at 11. Refuse replay after restart and reinstall. |
| Interrupt activation after staging 11 | One execution and failure. Restore the complete pair at 10 and its links and preferences. Verify both binaries still run. |
| Remove protected counters and reinstall | Stop pending independently authorized recovery. Never infer freshness from the installed version. |
| Run `--check` or attempt a packaged network request | The advisory check writes neither group and executes nothing. A later explicit update must refresh and verify independently. Packaged sandboxes remain network-denied. |

Independent root distribution, key recovery and a maintained cross-platform
post-quantum verification provider remain unqualified. Require compatible
verification on the oldest supported systems before enabling a new profile.

### Publication history

For v0.1.0, [main CI run 30642307317](https://github.com/blisspixel/viewr/actions/runs/30642307317)
passed all seven jobs and [fuzz run 30642307463](https://github.com/blisspixel/viewr/actions/runs/30642307463)
passed both targets on commit `86d3eef920ec5e523fbc6dbc286c4dcbd68e7f1b`.
[Release run 30643016336](https://github.com/blisspixel/viewr/actions/runs/30643016336)
then repeated the complete gates, built all four archives, verified checksums and
manifests, attested all 12 assets, and published the immutable
[v0.1.0 release](https://github.com/blisspixel/viewr/releases/tag/v0.1.0).

For v0.1.1, [main CI run 31896435500](https://github.com/blisspixel/viewr/actions/runs/31896435500)
passed all seven jobs and [fuzz run 31896435451](https://github.com/blisspixel/viewr/actions/runs/31896435451)
passed both targets on commit `cca11a28d101cb1bc28a903530189adde307d1cb`.
[Release run 31897338683](https://github.com/blisspixel/viewr/actions/runs/31897338683)
repeated the complete gates, built all four archives, verified checksums and
manifests, attested all 12 assets, and published the immutable
[v0.1.1 release](https://github.com/blisspixel/viewr/releases/tag/v0.1.1). The
published Linux archive was then re-verified from the release page: matching
SHA-256 sidecar, 30-file internal manifest, and one attestation binding it to
`release.yml@refs/tags/v0.1.1` at that commit.

For v0.1.2, [main CI run 31902602684](https://github.com/blisspixel/viewr/actions/runs/31902602684)
passed all seven jobs and [fuzz run 31902602696](https://github.com/blisspixel/viewr/actions/runs/31902602696)
passed both targets on commit `0b44b14544ea97a2fb1acae00b597372f1213757`.
[Release run 31903069276](https://github.com/blisspixel/viewr/actions/runs/31903069276)
repeated the complete gates and published the immutable
[v0.1.2 release](https://github.com/blisspixel/viewr/releases/tag/v0.1.2), whose
Linux archive re-verifies from the release page with a matching sidecar and one
attestation bound to `release.yml@refs/tags/v0.1.2` at that commit.

For v0.1.3, [main CI run 31959125360](https://github.com/blisspixel/viewr/actions/runs/31959125360)
passed all seven jobs and [fuzz run 31959125356](https://github.com/blisspixel/viewr/actions/runs/31959125356)
passed both targets on commit `2e3fb5522610cf8e212cc3fe69159d6e71923791`.
[Release run 31959585677](https://github.com/blisspixel/viewr/actions/runs/31959585677)
repeated the complete gates and published the immutable
[v0.1.3 release](https://github.com/blisspixel/viewr/releases/tag/v0.1.3), whose
Linux archive re-verifies from the release page with a matching sidecar and one
attestation bound to `release.yml@refs/tags/v0.1.3` at that commit.

For v0.1.4, [main CI run 32049375756](https://github.com/blisspixel/viewr/actions/runs/32049375756)
passed all seven jobs and [fuzz run 32049375806](https://github.com/blisspixel/viewr/actions/runs/32049375806)
passed both targets on commit `414651b76c7d40f931842cada05faa281bdcb6f8`.
[Release run 32050640235](https://github.com/blisspixel/viewr/actions/runs/32050640235)
repeated the complete gates and published the immutable
[v0.1.4 release](https://github.com/blisspixel/viewr/releases/tag/v0.1.4), whose
Linux archive re-verifies from the release page with a matching sidecar, a
33-file internal manifest, and one attestation bound to
`release.yml@refs/tags/v0.1.4` at that commit.

For v0.1.5, [main CI run 32077320223](https://github.com/blisspixel/viewr/actions/runs/32077320223)
passed all seven jobs and [fuzz run 32077320239](https://github.com/blisspixel/viewr/actions/runs/32077320239)
passed both targets on commit `edc80fd76f230baf7203a4c7002d4e917f7ccbf2`.
[Release run 32077953927](https://github.com/blisspixel/viewr/actions/runs/32077953927)
repeated the complete gates and published the immutable
[v0.1.5 release](https://github.com/blisspixel/viewr/releases/tag/v0.1.5). Its
Linux archive re-verifies from the release page with a matching SHA-256 sidecar,
a 34-file internal manifest, and one attestation bound to
`release.yml@refs/tags/v0.1.5` at that commit. The release rerun of the coverage
job first stalled for one hour and fifty-one minutes inside `apt-get install`
and was cancelled and rerun, completing in two minutes; every CI job now carries
an explicit timeout so a stalled runner fails rather than holding a tag open.

For v0.2.0, [main CI run 32153785138](https://github.com/blisspixel/viewr/actions/runs/32153785138)
passed all seven jobs and [fuzz run 32153785164](https://github.com/blisspixel/viewr/actions/runs/32153785164)
passed both targets on commit `183970282eae7e7698c46e9b4df65384055b2056`.
[Release run 32154781070](https://github.com/blisspixel/viewr/actions/runs/32154781070)
published the immutable [v0.2.0 release](https://github.com/blisspixel/viewr/releases/tag/v0.2.0)
on its second attempt after the first attempt lost three jobs at the apt-get
step. Its Linux archive re-verifies from the release page with a matching
SHA-256 sidecar, a 35-file internal manifest, and one attestation bound to
`release.yml@refs/tags/v0.2.0` at that commit. The official archive verifier
accepts that download.

For v0.3.0, [main CI run 32281431906](https://github.com/blisspixel/viewr/actions/runs/32281431906)
passed all seven jobs and [fuzz run 32281431889](https://github.com/blisspixel/viewr/actions/runs/32281431889)
passed both targets on commit `4cbcca1450f90cdb0061e890c4aa9c2cd9750205`.
[Release run 32282658062](https://github.com/blisspixel/viewr/actions/runs/32282658062)
published the immutable [v0.3.0 release](https://github.com/blisspixel/viewr/releases/tag/v0.3.0)
from that commit. Its Linux archive re-verifies from the release page with a
matching SHA-256 sidecar, a 36-file internal manifest, and one attestation
bound to `release.yml@refs/tags/v0.3.0` at that commit. The official archive
verifier accepts that download.

For v0.4.0, [main CI run 32310138360](https://github.com/blisspixel/viewr/actions/runs/32310138360)
passed all seven jobs and [fuzz run 32310138375](https://github.com/blisspixel/viewr/actions/runs/32310138375)
passed both targets on commit `645edcdcdaa441444cb4e3016b89d7bf19d428b7`.
[Release run 32310142370](https://github.com/blisspixel/viewr/actions/runs/32310142370)
published the immutable [v0.4.0 release](https://github.com/blisspixel/viewr/releases/tag/v0.4.0)
from that commit. Its Linux archive re-verifies from the release page with a
matching SHA-256 sidecar, a 38-file internal manifest, and one attestation
bound to `release.yml@refs/tags/v0.4.0` at that commit. The official archive
verifier accepts that download.

For v0.5.0, [main CI run 32333137825](https://github.com/blisspixel/viewr/actions/runs/32333137825)
passed all seven jobs and [fuzz run 32333137800](https://github.com/blisspixel/viewr/actions/runs/32333137800)
passed both targets on commit `1a1eec191a763c78e863664c38a725ceb57143e4`.
[Release run 32333672485](https://github.com/blisspixel/viewr/actions/runs/32333672485)
published the immutable [v0.5.0 release](https://github.com/blisspixel/viewr/releases/tag/v0.5.0)
from that commit. Its Linux archive re-verifies from the release page with a
matching SHA-256 sidecar, a 38-file internal manifest, and one attestation
bound to `release.yml@refs/tags/v0.5.0` at that commit. The official archive
verifier accepts that download.

For v0.6.1, [main CI run 33651104608](https://github.com/blisspixel/viewr/actions/runs/33651104608)
passed all seven jobs, [fuzz run 33651104622](https://github.com/blisspixel/viewr/actions/runs/33651104622)
passed both targets, and [CodeQL run 33651104042](https://github.com/blisspixel/viewr/actions/runs/33651104042)
passed on commit `203712a712147df556ac45e8e8a89823af4eeb90`.
[Candidate run 33652650045](https://github.com/blisspixel/viewr/actions/runs/33652650045)
completed successfully without publishing. [Release run 33654996620](https://github.com/blisspixel/viewr/actions/runs/33654996620)
then repeated all nine prerequisite jobs, built all four platform archives, and
published the immutable 12-asset [v0.6.1 release](https://github.com/blisspixel/viewr/releases/tag/v0.6.1).
The official Windows archive has SHA-256
`c961578edd54305fe3a01ae5482178324d08ee87942ff99f6961b030e9a74189` and
re-verifies from the release page with its matching sidecar, a 43-file internal
manifest, verified release provenance, and an attestation bound to
`release.yml@refs/tags/v0.6.1` at that commit. The official archive verifier
accepts that download.

For v0.6.2, [main CI run 34350425828](https://github.com/blisspixel/viewr/actions/runs/34350425828)
passed all seven jobs, [fuzz run 34350425680](https://github.com/blisspixel/viewr/actions/runs/34350425680)
passed both targets, and [CodeQL run 34350426613](https://github.com/blisspixel/viewr/actions/runs/34350426613)
passed on commit `d3e036d19c61179bafb8727b0834faf9d6220b4c`.
[Release run 34351452038](https://github.com/blisspixel/viewr/actions/runs/34351452038)
then repeated all nine prerequisite jobs, built all four platform archives, and
published the immutable 12-asset [v0.6.2 release](https://github.com/blisspixel/viewr/releases/tag/v0.6.2).
The official Windows archive has SHA-256
`3a76f0286f99ca119f417ea9937d0a121a159bf69c416877c1adbdbd4f6020fc` and
re-verifies from the release page with its matching sidecar, a 44-file internal
manifest, verified release provenance, and an attestation bound to
`release.yml@refs/tags/v0.6.2` at that commit. The official archive verifier
accepts that download.

For v0.6.3, [main CI run 34372942262](https://github.com/blisspixel/viewr/actions/runs/34372942262)
passed all seven jobs, [fuzz run 34372942213](https://github.com/blisspixel/viewr/actions/runs/34372942213)
passed both targets, and [CodeQL run 34372941778](https://github.com/blisspixel/viewr/actions/runs/34372941778)
passed on commit `43f4a33e343e14b5ea412eae317538d2c3193401`.
[Release run 34374038497](https://github.com/blisspixel/viewr/actions/runs/34374038497)
then repeated all nine prerequisite jobs, built all four platform archives, and
published the immutable 12-asset [v0.6.3 release](https://github.com/blisspixel/viewr/releases/tag/v0.6.3).
The official Windows archive has SHA-256
`2f024d06b6ef87c71cf6ba857c537e3b930a6b052f3f21d1fdc184019709d678` and
re-verifies from the release page with its matching sidecar, a 45-file internal
manifest, verified release provenance, and an attestation bound to
`release.yml@refs/tags/v0.6.3` at that commit. The official archive verifier
accepts that download.

For v0.6.4, [main CI run 36025882658](https://github.com/blisspixel/viewr/actions/runs/36025882658)
passed all seven jobs and [fuzz run 36025882611](https://github.com/blisspixel/viewr/actions/runs/36025882611)
passed both targets on commit `f2a9829bb323c3c1886e48cf6b7dece3cbd73e9d`.
[Release run 36025938406](https://github.com/blisspixel/viewr/actions/runs/36025938406)
then repeated the prerequisite jobs, built all four platform archives, and
published the immutable 12-asset [v0.6.4 release](https://github.com/blisspixel/viewr/releases/tag/v0.6.4).
The official Windows archive has SHA-256
`8d0ea1d530bf4ab661b7ea383c50eb593c3503260c0a187ed0e53489a2875baf` and
re-verifies from the release page with its matching sidecar and a 46-file
internal manifest.

For v0.6.5, [main CI run 36217291329](https://github.com/blisspixel/viewr/actions/runs/36217291329)
passed all seven jobs and [fuzz run 36217291314](https://github.com/blisspixel/viewr/actions/runs/36217291314)
passed both targets on commit `71ebd987fef62157e0f8f1660fd5c8c152acb30a`.
[Release run 36217860486](https://github.com/blisspixel/viewr/actions/runs/36217860486)
then repeated the prerequisite jobs, built all four platform archives, and
published the immutable 12-asset [v0.6.5 release](https://github.com/blisspixel/viewr/releases/tag/v0.6.5).
The official Windows archive has SHA-256
`b15d7a8d9a3dc52798fc41a1d63348605a98a8e8896fd1e6f0dc18de2da909b4` and
re-verifies from the release page with its matching sidecar, a 47-file internal
manifest, verified release provenance, and an attestation bound to
`release.yml@refs/tags/v0.6.5` at that commit. The official archive verifier
accepts that download.

For v0.7.0, [main CI run 36448294480](https://github.com/blisspixel/viewr/actions/runs/36448294480)
passed all seven jobs and [main CodeQL run 36445352111](https://github.com/blisspixel/viewr/actions/runs/36445352111)
passed on commit `390d5b6060b6944e4eb88d45b686e2aa1749cdb9`.
[Candidate run 36445812156](https://github.com/blisspixel/viewr/actions/runs/36445812156)
passed quality, fuzzing, and all four archive builds without publishing. Its
verified Windows archive passed the native accessibility smoke suite, including
12 large-photo collage navigation. [Tag release run 36448288363](https://github.com/blisspixel/viewr/actions/runs/36448288363)
repeated quality and fuzzing, rebuilt all four archives, and published the
immutable 12-asset [v0.7.0 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.0).
The public Windows archive has SHA-256
`e383a34da070d734748405f08142bc466bcb6944d63e99a474b66561d5e06360`.
The downloaded archive passed its sidecar and internal manifest verifier and
its GitHub attestation. The public Windows installer sidecar matched the
downloaded script. Its installed executables matched the public archive by
SHA-256 on Windows. Representative-hardware and native screen-reader acceptance
remain uncollected.

For v0.7.1, [candidate run 36473818735](https://github.com/blisspixel/viewr/actions/runs/36473818735)
passed quality, fuzzing, and all four verified archive builds on commit
`23b8e7819ca4ef7c9461d12ea114e54d62177d3a` without publishing.
[Main CI run 36475806910](https://github.com/blisspixel/viewr/actions/runs/36475806910)
and [fuzz run 36475827577](https://github.com/blisspixel/viewr/actions/runs/36475827577)
passed on tag-ready commit `d23c40fef1e165806abd858c2349276fda3fe7ac`.
[Tag release run 36477015258](https://github.com/blisspixel/viewr/actions/runs/36477015258)
repeated quality and fuzzing, rebuilt all four archives, and published the
immutable 12-asset [v0.7.1 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.1).
Representative-hardware and native screen-reader acceptance remain uncollected.

For v0.7.2, [candidate run 36591189142](https://github.com/blisspixel/viewr/actions/runs/36591189142)
passed quality, fuzzing, and all four verified archive builds on commit
`181573a6a9fae9bb8b8dbdd99971bc391ca3dbe5` without publishing.
[Main CI run 36593078251](https://github.com/blisspixel/viewr/actions/runs/36593078251)
passed on tag-ready commit `64d811f59b33cfbc13c04a9c295117a0f2dab5a9`.
[Tag release run 36594782398](https://github.com/blisspixel/viewr/actions/runs/36594782398)
repeated quality and fuzzing, rebuilt all four archives, and published the
immutable 12-asset [v0.7.2 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.2).
Representative-hardware and native screen-reader acceptance remain uncollected.

For v0.7.3, [main CI run 37109104903](https://github.com/blisspixel/viewr/actions/runs/37109104903),
[fuzz run 37109104889](https://github.com/blisspixel/viewr/actions/runs/37109104889),
and [CodeQL run 37109104533](https://github.com/blisspixel/viewr/actions/runs/37109104533)
passed on commit `4ecac81ba39a01ea905a2c2d30f21363df009cfe`.
One non-publishing [candidate run 37109729410](https://github.com/blisspixel/viewr/actions/runs/37109729410)
passed quality, fuzzing, and all four archive builds on that exact commit. All
four downloaded archives passed the official verifier with 51-file manifests;
the fixture manifest and complete fixture set also verified. The candidate
Windows archive has SHA-256
`39b0e2446fe070bc4b72ec187126d320c0e30131b59cfe8c34ab9e60ecefe01d`
and passed the full native Windows suite, including 319-image navigation,
compact cursor inspection, ratings, Trash and Undo, recovery, and Exit.

[Main CI run 37112203407](https://github.com/blisspixel/viewr/actions/runs/37112203407),
[fuzz run 37112218398](https://github.com/blisspixel/viewr/actions/runs/37112218398),
and [CodeQL run 37112203203](https://github.com/blisspixel/viewr/actions/runs/37112203203)
passed on tag commit `10002a0f8e13de160b41bf95978ab96df2e404a9`.
[Tag release run 37112869774](https://github.com/blisspixel/viewr/actions/runs/37112869774)
repeated quality and fuzzing, rebuilt all four archives, and published the
immutable twelve-asset [v0.7.3 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.3)
on 2026-10-03. All twelve downloaded assets passed checksum and exact-tag
provenance verification; all four archives passed the official manifest verifier.
The public Windows archive has SHA-256
`76980e5cbc8a02b1055c6e2945c1b4aa111401edf6eeb63b46787e6c2e0da5ab`.
Both installed executables matched that archive on Windows. The doctor probe
passed, existing preferences were preserved, and the Start menu and user PATH
continue to point to the installed viewer. Representative-hardware and native
screen-reader acceptance remain uncollected.

For v0.7.4, [main CI run 37148910797](https://github.com/blisspixel/viewr/actions/runs/37148910797),
[fuzz run 37148910824](https://github.com/blisspixel/viewr/actions/runs/37148910824),
and [CodeQL run 37148910801](https://github.com/blisspixel/viewr/actions/runs/37148910801)
passed on candidate commit `884f2d60f241455ca2c7d28d68bee0928b122a8a`.
One non-publishing [candidate run 37149506754](https://github.com/blisspixel/viewr/actions/runs/37149506754)
repeated the complete quality and fuzz gates and built all four archives. All
four downloads passed their sidecars and the official 52-file manifest verifier.
The complete fixture set also verified against manifest SHA-256
`0ca94fd40b372c94fcdf45d7c530829cb2345b597725db7bbbfacc1b07fc12a2`.

| Candidate target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `bf0a19408c612a875217414d3805ca409a27446629fd7cc8c7f08faea8dff1f5` |
| macOS Intel | `4f55a5b7e73580b39f86b6c03ae2b981e1427ef9890040512cb4fb6c42df3d0e` |
| macOS Apple Silicon | `505c96a5d3cf10bef3b943139c247f20b986a5d11b01ea36c962881fb46a44f9` |
| Linux x64 | `10f07ed892c4f253c82b793dc54f014830d1f745286c0d4b113d450fdb2eb95b` |

The verified Windows candidate passed the native accessibility smoke suite,
including rating writes, Trash and Undo, collage, direct-file navigation across
319 images, distinct pan cursors, and clean Exit and Ctrl+Q. The exact Linux
candidate passed typed-path opening and the X11 rating-dialog close regression:
Ctrl+Q and immediate drawable destruction both exited successfully with empty
stderr and a byte-identical unconfirmed JPEG. The Linux checks used software GL
in a private Xvfb display and an isolated Ubuntu 24.04 loader on WSL. They prove
these bounded regressions, not representative desktop or hardware acceptance.
The tag-ready follow-up changes release status, immutable links, and version
assertions only. Application source, dependencies, workflows, and packaging
remain identical to the verified candidate. Native screen-reader and carried
hardware acceptance rows remain uncollected.

[Tag-ready main CI run 37152147115](https://github.com/blisspixel/viewr/actions/runs/37152147115),
[fuzz run 37152149760](https://github.com/blisspixel/viewr/actions/runs/37152149760),
and [CodeQL run 37152147090](https://github.com/blisspixel/viewr/actions/runs/37152147090)
passed on tag commit `e9c12c336da0a8a6cb4284ae94c2739ddcf7cafc`.
[Tag release run 37152808216](https://github.com/blisspixel/viewr/actions/runs/37152808216)
repeated the complete gates, rebuilt all four archives, and published the
immutable twelve-asset [v0.7.4 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.4)
on 2026-10-03. All twelve public assets passed checksum and exact-tag provenance
verification. All four archives passed the official 52-file manifest verifier.
The public Windows archive has SHA-256
`6789b8127438787e8977d80dce6e77c12bccd91e99a5a3662131ebcbdeb7bcf9`.
Both installed Windows executables match the public archive by SHA-256. Version
and doctor probes passed, preferences were preserved, and the existing Start
menu and user PATH point to that installed viewer. This guarded local update
does not claim the still-open v0.8 multi-platform installer acceptance matrix.
Representative-hardware and native screen-reader acceptance remain uncollected.

For v0.7.5, [main CI run 39551372195](https://github.com/blisspixel/viewr/actions/runs/39551372195),
[fuzz run 39551391650](https://github.com/blisspixel/viewr/actions/runs/39551391650),
and [CodeQL run 39551372378](https://github.com/blisspixel/viewr/actions/runs/39551372378)
passed on candidate commit `933e6aa44d961e961b53292306f54c54518d3530`.
One non-publishing [candidate run 39552315440](https://github.com/blisspixel/viewr/actions/runs/39552315440)
repeated the complete quality and fuzz gates and built all four archives.
Publication stayed skipped. All four downloads passed their sidecars and the
official 53-file manifest verifier. The complete fixture set also verified
against manifest SHA-256
`0ca94fd40b372c94fcdf45d7c530829cb2345b597725db7bbbfacc1b07fc12a2`.

| Candidate target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `8081d6c927c92025e91a0f18ef325fce2f93a3fedfcb9a2f6341834e98818e23` |
| macOS Intel | `5534880e17e84bf115a0a79678d3e72ee37dd6150877f60f36d6f83f67dadbf7` |
| macOS Apple Silicon | `0fdbb189910ba1e03bfe1cc2bd3b7fb7a03fef381e66c20cd8317983cac02874` |
| Linux x64 | `953d3b84e925bf562dc606b885dfc63cf7fd2797c64755540a93a7675203e02f` |

The extracted Windows candidate reports `viewr 0.7.5`, and its doctor report
passed every critical check without opening a window. It was not installed
over the published v0.7.4 viewer. The tag-ready follow-up changes release
status, immutable links, and version assertions only. Application source,
dependencies, workflows, and packaging remain identical to the verified
candidate. Native screen-reader and carried hardware acceptance rows remain
uncollected.

[Tag-ready main CI run 39556441072](https://github.com/blisspixel/viewr/actions/runs/39556441072),
[fuzz run 39556495052](https://github.com/blisspixel/viewr/actions/runs/39556495052),
and [CodeQL run 39556440606](https://github.com/blisspixel/viewr/actions/runs/39556440606)
passed on tag commit `653b0a7f5606b1cafb02cf37ad93f1939a946688`.
[Tag release run 39557759631](https://github.com/blisspixel/viewr/actions/runs/39557759631)
repeated the complete gates, rebuilt all four archives, and published the
immutable twelve-asset [v0.7.5 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.5)
on 2026-10-21. All twelve public assets passed checksum and exact-tag provenance
verification. All four archives passed the official 53-file manifest verifier.
The published archives were rebuilt from the tag commit, so their digests differ
from the candidate table above.

| Published target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `e47c94514c1743069cf7658148f1616be2e76119c3aed380f974e7d747231d8c` |
| macOS Intel | `52d3039a586443d7324d57a13bb19c5aa1fd0c3e83b8155f85f8370026ddac76` |
| macOS Apple Silicon | `0385cdba15ca931ae6286f66ad3efb14fa872a0ebf166a5df03b8102c5fb6992` |
| Linux x64 | `fe497a8e0721eb506462406891f52803656384a49d14421af9f4f5fb33aee7cb` |

Both installed Windows executables match the public archive by SHA-256. Version
and doctor probes passed without opening a window. The appearance preference
file was unchanged, and the Start menu shortcut and user PATH point to that
installed viewer. This guarded local update does not claim the still-open v0.8
multi-platform installer acceptance matrix. Representative-hardware and native
screen-reader acceptance remain uncollected.

For v0.7.6, [main CI run 40075881442](https://github.com/blisspixel/viewr/actions/runs/40075881442),
[fuzz run 40075881439](https://github.com/blisspixel/viewr/actions/runs/40075881439),
and [CodeQL run 40075881144](https://github.com/blisspixel/viewr/actions/runs/40075881144)
passed on candidate commit `8a12def388f2a43399fa5bff9ede571ae907729f`.
One non-publishing [candidate run 40076650027](https://github.com/blisspixel/viewr/actions/runs/40076650027)
repeated the complete quality and fuzz gates and built all four archives.
Publication stayed skipped. All four downloads passed their sidecars and the
official 54-file manifest verifier. The complete fixture set also verified
against manifest SHA-256
`0ca94fd40b372c94fcdf45d7c530829cb2345b597725db7bbbfacc1b07fc12a2`.

| Candidate target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `6e98e8b42442f48c0d8672dbe0ce5d40678ce38b4ae0951b0ce9c2b4ef1e738e` |
| macOS Intel | `b0b9e3ff0e2bc40d5c39a6f760671d6922def11bf8381b64592533ac3fd9038a` |
| macOS Apple Silicon | `d8f590c2bc92125371809ebed0832b3bd51d9ca5a2aa6783afcc05f30bebb306` |
| Linux x64 | `1f7a2cd5d941b587880d918258ae1585d6bbbf28549e142508efd8dd8255d6ac` |

The extracted Windows candidate reports `viewr 0.7.6`, and its doctor report
passed every critical check without opening a window. It was not installed
over the published v0.7.5 viewer. The tag-ready follow-up changes release
status, immutable links, and version assertions only. Application source,
dependencies, workflows, and packaging remain identical to the verified
candidate. Native screen-reader and carried hardware acceptance rows remain
uncollected.

[Tag-ready main CI run 40079277743](https://github.com/blisspixel/viewr/actions/runs/40079277743),
[fuzz run 40079292482](https://github.com/blisspixel/viewr/actions/runs/40079292482),
and [CodeQL run 40079277605](https://github.com/blisspixel/viewr/actions/runs/40079277605)
passed on tag commit `349440a1ffab1a6ff0c98d8206277b7798e0fa5c`.
[Tag release run 40080077413](https://github.com/blisspixel/viewr/actions/runs/40080077413)
repeated the complete gates, rebuilt all four archives, and published the
immutable twelve-asset [v0.7.6 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.6)
on 2026-10-24. All twelve public assets passed checksum and exact-tag provenance
verification. All four archives passed the official 54-file manifest verifier.
The published archives were rebuilt from the tag commit, so their digests differ
from the candidate table above.

| Published target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `b3a74e34aa1900d211b3fcca5942475612768c0734a2429c77dc624d0c58cc57` |
| macOS Intel | `826b443e85ff655e7a5b3f854f5c4530a06e187f3c5281a6a7f1a92e48661e0a` |
| macOS Apple Silicon | `0e50189735698dbee19fff2f3bd683bb433684129b80b2bb8baaa91533b05345` |
| Linux x64 | `82b41fe4885ad9eb9e00603ac5e73ba8db99424837d6d50263ea5a1a03a975d6` |

The extracted published Windows archive reports `viewr 0.7.6`, and its doctor
report passed every critical check without opening a window. It was not
installed over the published v0.7.5 viewer, and this check did not change the
user PATH or Start menu. Representative-hardware and native screen-reader
acceptance remain uncollected.

For v0.7.7, [main CI run 41381621272](https://github.com/blisspixel/viewr/actions/runs/41381621272),
[fuzz run 41381621154](https://github.com/blisspixel/viewr/actions/runs/41381621154),
and [CodeQL run 41381620085](https://github.com/blisspixel/viewr/actions/runs/41381620085)
passed on candidate commit `809bc555515488de62eb970a77f941873090f316`.
One non-publishing [candidate run 41383540069](https://github.com/blisspixel/viewr/actions/runs/41383540069)
repeated the complete quality and fuzz gates and built all four archives.
Publication stayed skipped. All four downloads passed their sidecars and the
official 55-file manifest verifier. The complete fixture set also verified
against manifest SHA-256
`0ca94fd40b372c94fcdf45d7c530829cb2345b597725db7bbbfacc1b07fc12a2`.

| Candidate target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `f940f42e67c4a1bd21298b21fbcf7958865e05f5cec572def3d8145e522498ff` |
| macOS Intel | `4e841089ea7f85bd1dd925a5d2f44f3132b53b00ff1be0b5c8d4f2865ec67c7a` |
| macOS Apple Silicon | `cdf2f4685702ce6294f3ffea64c881c2c98ca0e3a876d63c12459ebe696f6873` |
| Linux x64 | `d0ccbc6a49c20d26a5b875454284ccbe751706ac0835820fce0d67b0b4b7f7e2` |

The extracted Windows candidate reports `viewr 0.7.7`, and its doctor report
passed every critical check without opening a window. It was not installed
over the published v0.7.6 viewer. The tag-ready follow-up changes release
status, immutable links, and version assertions only. Application source,
dependencies, workflows, and packaging remain identical to the verified
candidate. Native screen-reader and carried hardware acceptance rows remain
uncollected.

[Tag-ready main CI run 41387878171](https://github.com/blisspixel/viewr/actions/runs/41387878171),
[fuzz run 41387892656](https://github.com/blisspixel/viewr/actions/runs/41387892656),
and [CodeQL run 41387877717](https://github.com/blisspixel/viewr/actions/runs/41387877717)
passed on tag commit `b2aca9940b1c61a8399f254d85c848491f01c1ce`.
The fuzz workflow was dispatched for that commit because a docs-only push does
not start it.
[Tag release run 41389245578](https://github.com/blisspixel/viewr/actions/runs/41389245578)
repeated the complete gates, rebuilt all four archives, and published the
immutable twelve-asset [v0.7.7 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.7)
on 2026-11-01. All twelve public assets passed checksum and exact-tag provenance
verification. All four archives passed the official 55-file manifest verifier.
The published archives were rebuilt from the tag commit, so their digests differ
from the candidate table above.

| Published target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `7adec9a1db524f57201a148875acb74a7614e26c17fdbdca2152a1dadbb97803` |
| macOS Intel | `dc62650dd423415e36b1955c40ce437c6f410d6b2e86acf5faf1498c925bc942` |
| macOS Apple Silicon | `c48360a61dddd8effe8ac63517dcdb87c1563ba7729f4a65947436c10ebe40a8` |
| Linux x64 | `eb086fe6b3c7ee3e77ccfec1f066da5e43c22d846d25d33a515a7a7ed9fd11d1` |

The extracted published Windows archive reports `viewr 0.7.7`, and its doctor
report passed every critical check without opening a window. It was not
installed over the published v0.7.6 viewer, and this check did not change the
user PATH or Start menu. Representative-hardware and native screen-reader
acceptance remain uncollected.

For v0.7.8, [main CI run 43902099041](https://github.com/blisspixel/viewr/actions/runs/43902099041),
[fuzz run 43902222765](https://github.com/blisspixel/viewr/actions/runs/43902222765),
and [CodeQL run 43902097663](https://github.com/blisspixel/viewr/actions/runs/43902097663)
passed on candidate commit `3098ede5c398569c4ae6fe2dc3d086f0549e8d62`.
The fuzz workflow was dispatched for that commit because a docs-only push does
not start it.
One non-publishing [candidate run 43903900271](https://github.com/blisspixel/viewr/actions/runs/43903900271)
repeated the complete quality and fuzz gates and built all four archives.
Publication stayed skipped. All four downloads passed their sidecars and the
official 56-file manifest verifier. Each archive includes the v0.7.8 notes and
the RUSTSEC-2026-0486 wording. The complete fixture set also verified
against manifest SHA-256
`0ca94fd40b372c94fcdf45d7c530829cb2345b597725db7bbbfacc1b07fc12a2`.

| Candidate target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `d717a2fc37bfbc2bf9a4fce704295d9c74bc6861d002912d2eadd0144ef7fa20` |
| macOS Intel | `331872d26a9d714c4d2e32056a1b7e2b2f8c193ccda89a58151a502caad31e11` |
| macOS Apple Silicon | `fcaac4bbc3e0bdefaee81c7849aab03fad9e7c0d6ae14959b71cf1a11e2f1ae0` |
| Linux x64 | `73a574e2ba38de8174150cbaebc51cd452183e8126f6528619388815f8f05355` |

The extracted Linux candidate reports `viewr 0.7.8`, and its doctor report
passed every critical check without opening a window. The decode worker beside
the executable passed its in-memory probe. The archive was not installed.
The tag-ready follow-up changes release status, immutable links, and version
assertions only. Application source, dependencies, workflows, and packaging
remain identical to the verified candidate. Representative-hardware and native
screen-reader acceptance remain uncollected. This candidate is not a public
release.

[Tag-ready main CI run 43915020422](https://github.com/blisspixel/viewr/actions/runs/43915020422),
[fuzz run 43915098414](https://github.com/blisspixel/viewr/actions/runs/43915098414),
and [CodeQL run 43915019982](https://github.com/blisspixel/viewr/actions/runs/43915019982)
passed on tag commit `d4e3f089f9e80d3a6fab9f15bdee6a196dcc304a`.
The fuzz workflow was dispatched for that commit because a docs-only push does
not start it.
[Tag release run 43917419083](https://github.com/blisspixel/viewr/actions/runs/43917419083)
repeated the complete gates, rebuilt all four archives, and published the
immutable twelve-asset [v0.7.8 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.8)
on 2026-11-16. All twelve public assets passed checksum and exact-tag provenance
verification. All four archives passed the official 56-file manifest verifier.
The published archives were rebuilt from the tag commit, so their digests differ
from the candidate table above.

| Published target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `7971752b01ed6a7c4c16ac7571961c4b34e3e2ba48353d78a367ed8c0e8115c4` |
| macOS Intel | `d051de90bfacccd475b48e9c3b5b3855cde57a21e85a3a927bb0b63d2e58792c` |
| macOS Apple Silicon | `42f59eaf7e375c419d0bd1fdcac1c190d65fadc5a931000b7ae9b9e728ea1891` |
| Linux x64 | `c1ac435e15e39765f210b1815b2c561341f3afee2283b29f08cd086a76ae597a` |

The extracted published Linux archive reports `viewr 0.7.8`, and its doctor
report passed every critical check without opening a window. The decode worker
beside the executable passed its in-memory probe. The archive was not installed.
Representative-hardware and native screen-reader acceptance remain uncollected.

For v0.7.9, [main CI run 45930602138](https://github.com/blisspixel/viewr/actions/runs/45930602138),
[fuzz run 45930602168](https://github.com/blisspixel/viewr/actions/runs/45930602168),
and [CodeQL run 45930601545](https://github.com/blisspixel/viewr/actions/runs/45930601545)
passed on candidate commit `c85a59458812648a3dc3a08fb4370e619f557454`.
The push started Fuzz because the commit includes the decoder fix and the corpus.
One non-publishing [candidate run 45931780878](https://github.com/blisspixel/viewr/actions/runs/45931780878)
repeated the complete quality and fuzz gates and built all four archives.
Publication stayed skipped. All four downloads passed their sidecars and the
official 57-file manifest verifier. Each archive includes the v0.7.9 notes and
the RUSTSEC-2026-0486 wording. The Linux manifest records GLIBC floor 2.39, and
that floor was measured again on the extracted `viewr` and `viewr-decode`
binaries. The complete fixture set verified against checksum-manifest SHA-256
`0ca94fd40b372c94fcdf45d7c530829cb2345b597725db7bbbfacc1b07fc12a2`.
The fixture set is unchanged from v0.7.8.

| Candidate target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `f459e4e19717706737820e5a920bf911af979d776965f5e6eeb96c43188e6e80` |
| macOS Intel | `252ad917dd60d9bcbc2bef1a96dc71e973f906921dacaa56e245cd584a181ae1` |
| macOS Apple Silicon | `a02617940f9d30e95567db709d40ecf36af6658dfa9bfc765adf8a1fc823bd50` |
| Linux x64 | `dfb087cafc8e6d71b038ae2c25475a3301cf657b4d02c40cae142129de663837` |

The extracted Linux candidate reports `viewr 0.7.9`, and its doctor report
passed every critical check without opening a window. The decode worker beside
the executable passed its in-memory probe. The archive was not installed.
The tag-ready follow-up changes release status, immutable links, and version
assertions only. Application source, dependencies, workflows, and packaging
remain identical to the verified candidate. Representative-hardware and native
screen-reader acceptance remain uncollected. The original-M1 runtime receipt,
full file-association acceptance, and the 50,000-file rating probe remain
uncollected. Unsigned archives remain unsigned. This candidate is not a public
release. This patch is not v0.8.0.

[Tag-ready main CI run 45936764049](https://github.com/blisspixel/viewr/actions/runs/45936764049),
[fuzz run 45936801146](https://github.com/blisspixel/viewr/actions/runs/45936801146),
and [CodeQL run 45936763745](https://github.com/blisspixel/viewr/actions/runs/45936763745)
passed on tag commit `a0bb2f1bb1217566a3765c62468aa5a9be749a98`.
The fuzz workflow was dispatched for that commit because a docs-only push does
not start it.
[Tag release run 45937983450](https://github.com/blisspixel/viewr/actions/runs/45937983450)
repeated the complete gates, rebuilt all four archives, and published the
immutable twelve-asset [v0.7.9 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.9)
on 2026-11-27. All twelve public assets passed checksum and exact-tag provenance
verification. All four archives passed the official 57-file manifest verifier.
The published archives were rebuilt from the tag commit, so their digests differ
from the candidate table above. The published Linux manifest records GLIBC floor
2.39, and that floor was measured again on the extracted `viewr` and
`viewr-decode` binaries.

| Published target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `bdbb56b1964597eed78872969b5baade6e0db1adf13f9ce9e55b8225699486df` |
| macOS Intel | `2b7cb84fa7c369af64f2aac5ea0668d2baed85b236e991eeefb9ec1ae50ab7b9` |
| macOS Apple Silicon | `8b045965699d6b6c7e881e77e434ef5f89ef7bb30802e7e4305af5dc1c59c8ef` |
| Linux x64 | `e6e6b2ea6b385c06c7658f3615e6208eadd95dc54a016c8fcd3348f607e7d8ca` |

The extracted published Linux archive reports `viewr 0.7.9`, and its doctor
report passed every critical check without opening a window. The decode worker
beside the executable passed its in-memory probe. The archive was not installed.
Representative-hardware and native screen-reader acceptance remain uncollected.

For v0.7.10, [main CI run 46718079002](https://github.com/blisspixel/viewr/actions/runs/46718079002),
[fuzz run 46718078391](https://github.com/blisspixel/viewr/actions/runs/46718078391),
and [CodeQL run 46718078547](https://github.com/blisspixel/viewr/actions/runs/46718078547)
passed on candidate commit `344049641d95aa14030466d904c6a7dbcd2821c1`.
The push started Fuzz because the commit changes `Cargo.toml`, `Cargo.lock`,
and `crates/viewr`.
One non-publishing [candidate run 46725139903](https://github.com/blisspixel/viewr/actions/runs/46725139903)
repeated the complete quality and fuzz gates and built all four archives.
Publication stayed skipped. All four downloads passed their sidecars and the
official 58-file manifest verifier. Each archive includes the v0.7.10 notes.
The Linux manifest records GLIBC floor 2.39, and that floor was measured again
on the extracted `viewr` and `viewr-decode` binaries. The complete fixture set
verified against checksum-manifest SHA-256
`0ca94fd40b372c94fcdf45d7c530829cb2345b597725db7bbbfacc1b07fc12a2`.
The fixture set is unchanged from v0.7.9.

| Candidate target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `07b352904ae7fb0f74e5a105fe30a3b9e748ac660f75743094c22f93a633a56d` |
| macOS Intel | `a9ba9e7816e0ba2bdcf1a291e8d6f4f8512c517a601c855fd369fbf45da7717b` |
| macOS Apple Silicon | `3c34651df985d6667ac5f440e16d8e37043437b80e0e77c1197e7d1bbf83be3f` |
| Linux x64 | `51a5fe6b440aad9a8d6f78575639694afef9acf891b508ab4de1838edce0c17c` |

The extracted Linux candidate reports `viewr 0.7.10`, and its doctor report
passed every critical check without opening a window. The decode worker beside
the executable passed its in-memory probe. The archive was not installed.
The tag-ready follow-up changes release status, immutable links, and version
assertions only. Application source, dependencies, workflows, and packaging
remain identical to the verified candidate. Representative-hardware and native
screen-reader acceptance remain uncollected. The original-M1 runtime receipt,
full file-association acceptance, and the 50,000-file rating probe remain
uncollected. Unsigned archives remain unsigned. This candidate is not a public
release. This patch is not v0.8.0.

[Tag-ready main CI run 46739113345](https://github.com/blisspixel/viewr/actions/runs/46739113345),
[fuzz run 46739200512](https://github.com/blisspixel/viewr/actions/runs/46739200512),
and [CodeQL run 46739112391](https://github.com/blisspixel/viewr/actions/runs/46739112391)
passed on tag commit `ea04ff3a02ffc12ce441e32ccdbf43d65444873a`.
The fuzz workflow was dispatched for that commit because a docs-only push does
not start it.
[Tag release run 46746513189](https://github.com/blisspixel/viewr/actions/runs/46746513189)
repeated the complete gates, rebuilt all four archives, and published the
immutable twelve-asset [v0.7.10 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.10)
on 2026-12-01. All twelve public assets passed checksum and exact-tag provenance
verification. All four archives passed the official 58-file manifest verifier.
The published archives were rebuilt from the tag commit, so their digests differ
from the candidate table above. The published Linux manifest records GLIBC floor
2.39, and that floor was measured again on the extracted `viewr` and
`viewr-decode` binaries.

| Published target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `2825a6bb9a81ac1fa8cc6b50f776d895f954e6ee302ae3dff68964b33e90e890` |
| macOS Intel | `812205fc39cf6572828a0a500a364f8dce864fffa0ac2092c6515ad7c28cd683` |
| macOS Apple Silicon | `006da32ab8eee1fcb04cee6a17bb928da3f9b9746656e6e019285f954f7ca4b1` |
| Linux x64 | `90ff21b0db821167123de30e885ad4875e149818132e6ab9b1f3d1870778b1e0` |

The extracted published Linux archive reports `viewr 0.7.10`, and its doctor
report passed every critical check without opening a window. The decode worker
beside the executable passed its in-memory probe. The archive was not installed.
Representative-hardware and native screen-reader acceptance remain uncollected.

For v0.7.11, [main CI run 46960623849](https://github.com/blisspixel/viewr/actions/runs/46960623849),
[fuzz run 46960625548](https://github.com/blisspixel/viewr/actions/runs/46960625548),
and [CodeQL run 46960622015](https://github.com/blisspixel/viewr/actions/runs/46960622015)
passed on candidate commit `7bb90ee1ba92289d4916ed6ac8e5af7acc2fafe4`.
The push started Fuzz because the commit changes `Cargo.lock` and
`fuzz/Cargo.lock`. CI attempt 1 failed only in the known Windows
accessibility-smoke timeout, and attempt 2 succeeded.
One non-publishing [candidate run 46966947074](https://github.com/blisspixel/viewr/actions/runs/46966947074)
repeated the complete quality and fuzz gates and built all four archives.
Publication stayed skipped. All four downloads passed their sidecars and the
official 59-file manifest verifier. Each archive includes the v0.7.11 notes.
The Linux manifest records GLIBC floor 2.39, and that floor was measured again
on the extracted `viewr` and `viewr-decode` binaries. The complete fixture set
verified against checksum-manifest SHA-256
`0ca94fd40b372c94fcdf45d7c530829cb2345b597725db7bbbfacc1b07fc12a2`.
The fixture set is unchanged from v0.7.10.
Version 0.2.17 of pin-project-lite was yanked on 2026-12-02. Candidate run
46908863197 locked that crate, so those earlier archive digests are not
these archives.
This candidate locks pin-project-lite 0.2.19 in the workspace and fuzz
lockfiles.

| Candidate target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `6fb825952417de3b65b5979e353216bdf90d0d2bbab6cb76017d066ba36278de` |
| macOS Intel | `dc02690787e0821c19b1bcef7fed2f82c296cb8a8020885e8a28f048478a3828` |
| macOS Apple Silicon | `bf9740082493cdbee29d74966a030a048acdc129d2f9523077ca8313a47b1588` |
| Linux x64 | `3e6c97192db3f6c3604a9f91809fe982844dd33b69cb5ad1fe0f271a4d56bbda` |

The extracted Linux candidate reports `viewr 0.7.11`, and its doctor report
passed every critical check without opening a window. The decode worker beside
the executable passed its in-memory probe. The archive was not installed.
The tag-ready follow-up changes release status only. Application source,
dependencies, workflows, packaging, and the public install links remain
identical to the verified candidate. Representative-hardware and native
screen-reader acceptance remain uncollected. The original-M1 runtime receipt,
full file-association acceptance, and the 50,000-file rating probe remain
uncollected. Unsigned archives remain unsigned. This candidate is not a public
release. This patch is not v0.8.0.

[Tag-ready main CI run 46985935004](https://github.com/blisspixel/viewr/actions/runs/46985935004),
[fuzz run 46985969492](https://github.com/blisspixel/viewr/actions/runs/46985969492),
and [CodeQL run 46985933294](https://github.com/blisspixel/viewr/actions/runs/46985933294)
passed on tag commit `ceadb7efbfa2c8244999b1c86f8736a1bf29a227`.
The fuzz workflow was dispatched for that commit because a docs-only push does
not start it.
[Tag release run 46988606610](https://github.com/blisspixel/viewr/actions/runs/46988606610)
repeated the complete gates, rebuilt all four archives, and published the
immutable twelve-asset [v0.7.11 release](https://github.com/blisspixel/viewr/releases/tag/v0.7.11)
on 2026-12-02. All twelve public assets passed checksum and exact-tag provenance
verification. All four archives passed the official 59-file manifest verifier.
The published archives were rebuilt from the tag commit, so their digests differ
from the candidate table above. The published Linux manifest records GLIBC floor
2.39, and that floor was measured again on the extracted `viewr` and
`viewr-decode` binaries.

| Published target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `aa39711fb55b9edea5abd1a24379795196b87802c5da1efc403b93922a497a24` |
| macOS Intel | `fbcef8d6638493878818962259e3ba4d3c8bf5eb076df9c5d3c2090fdda46572` |
| macOS Apple Silicon | `70ce72a67e9b72f876a6a7bb25e5c8eff96b45c563f77dd39ebeaf8c4cfa5e23` |
| Linux x64 | `7bb1ac28730b30ff6e431f51171d9477d3fa9720b1816ad19b8070427243fa1c` |

The extracted published Linux archive reports `viewr 0.7.11`, and its doctor
report passed every critical check without opening a window. The decode worker
beside the executable passed its in-memory probe. The archive was not installed.
Representative-hardware and native screen-reader acceptance remain uncollected.

For v0.8.0, [main CI run 47940642158](https://github.com/blisspixel/viewr/actions/runs/47940642158),
[fuzz run 47940642016](https://github.com/blisspixel/viewr/actions/runs/47940642016),
and [CodeQL run 47940643106](https://github.com/blisspixel/viewr/actions/runs/47940643106)
passed on candidate commit `d23e97f7e6f923fee8ab7aa0e752778b6b366eb1`.
One non-publishing [candidate run 47944252973](https://github.com/blisspixel/viewr/actions/runs/47944252973)
repeated the complete quality and fuzz gates and built all four archives.
Publication stayed skipped. All four downloads passed their sidecars and the
official 60-file manifest verifier. Each archive includes the v0.8.0 notes.
The Linux manifest records GLIBC floor 2.39. The complete fixture set verified
against checksum-manifest SHA-256
`0ca94fd40b372c94fcdf45d7c530829cb2345b597725db7bbbfacc1b07fc12a2`, unchanged
from v0.7.11.

| Candidate target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `2fb60f8094284a31c5921ac978404e57a067877bd227914acf7e9ac0da62424d` |
| macOS Intel | `df8ba652de3fa936f4707af7038cc678b315d71aca3bcc6c4e64849c7f235b7b` |
| macOS Apple Silicon | `85c70af5029b7a129f9fc78b465862efc7d264e19b967be6453f5a903e06c667` |
| Linux x64 | `64f922e85e7c322643a22f8a210b415a9824dafd0a4c9a521379dc2f8e4de94f` |

The extracted Windows candidate reports `viewr 0.8.0`, and its doctor report
passed every critical check without opening a window (64x48 PNG decode self-test
in 0.48 ms, in memory, no network; worker IPC probe passed). The archive was
not installed. The tag-ready follow-up changes release status, changelog dating,
README presentation, immutable links, and doc assertions only. Application
source, dependencies, workflows, and packaging remain identical to the verified
candidate. Representative-hardware and native screen-reader acceptance, macOS
application-bundle installation, interactive Windows and macOS file-association
acceptance, an original-M1 receipt, and native catalog review remain open.
Unsigned archives remain unsigned. This candidate is not yet a public release.

[Tag-ready main CI run 47955738562](https://github.com/blisspixel/viewr/actions/runs/47955738562),
[fuzz run 47955744649](https://github.com/blisspixel/viewr/actions/runs/47955744649),
and [CodeQL run 47955738171](https://github.com/blisspixel/viewr/actions/runs/47955738171)
passed on tag commit `17947495b074da9dc41388289951e84f3d268dbf`.
The fuzz workflow was dispatched for that commit because a docs-and-scripts push
does not start it.
[Tag release run 47957603442](https://github.com/blisspixel/viewr/actions/runs/47957603442)
repeated the complete quality and fuzz gates, rebuilt all four archives,
published the immutable twelve-asset
[v0.8.0 release](https://github.com/blisspixel/viewr/releases/tag/v0.8.0) on
2026-12-07, and passed `Verify the published release`. Local
`python -B scripts/release_artifact.py verify-published --tag v0.8.0 --repo blisspixel/viewr`
also passed on all twelve downloaded assets, confirming SHA-256 sidecars,
60-file archive manifests, Linux GLIBC floor 2.39, `gh release verify`,
`gh release verify-asset`, and exact-tag `gh attestation verify` against
`release.yml@refs/tags/v0.8.0` with `--deny-self-hosted-runners`. The
published archives were rebuilt from the tag commit, so their digests differ
from the candidate table above.

| Published target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `b960851d9475dfafbad79535e2e80c6a39caa39ace14f5e649db3e75d120beab` |
| macOS Intel | `e78fa5298d3a71d6354c5ee36e69b8165c111010c119ed6a0a2cec229b44415b` |
| macOS Apple Silicon | `68e65d6256c6660e751ded675f44863147d7925c759ff202ab2b69e40938f207` |
| Linux x64 | `1db6671b7e8f7b09659d63c2dd740356edb4dcab94357e996262c40ff403ab4d` |

The extracted published Windows archive reports `viewr 0.8.0`, and its doctor
report passed every critical check without opening a window (64x48 PNG decode
self-test in 0.30 ms, in memory, no network; worker IPC probe passed). The
archive was not installed. Representative-hardware, native screen-reader,
macOS bundle, Windows/macOS interactive file-association, original-M1, and
native catalog review rows remain open.

For v0.8.1, [main CI run 48098000460](https://github.com/blisspixel/viewr/actions/runs/48098000460),
[fuzz run 48098000368](https://github.com/blisspixel/viewr/actions/runs/48098000368),
and [CodeQL run 48097999785](https://github.com/blisspixel/viewr/actions/runs/48097999785)
passed on candidate commit `8d93fb4a21568b650b4becadb082ee454e20d48d`.
One non-publishing [candidate run 48098010386](https://github.com/blisspixel/viewr/actions/runs/48098010386)
repeated the complete quality and fuzz gates and built all four archives.
Publication stayed skipped. All four downloads passed their sidecars and the
official manifest verifier (`scripts/release_artifact.py verify`). Each archive
includes the v0.8.1 notes. The Linux manifest records GLIBC floor 2.39. The
complete fixture set verified against checksum-manifest SHA-256
`0ca94fd40b372c94fcdf45d7c530829cb2345b597725db7bbbfacc1b07fc12a2`, unchanged
from v0.8.0.

| Candidate target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `c048e53671d234dca43b358d0cdcc39e4f613c2519788a202c7163b9116833bb` |
| macOS Intel | `2992cbe74d8a822e7e1f5104006418a7a720c859befe6f690d83efb5f0ade201` |
| macOS Apple Silicon | `1f0910e5e93b2e1053703515ff9cf3567cfde2c14368b18859445e3bcc32e271` |
| Linux x64 | `059b7e528dc22279ebf1b12c76e281c4391fbbca58d1663d696a5264c4418b44` |

The extracted Windows candidate reports `viewr 0.8.1`, and its doctor report
passed every critical check without opening a window (64x48 PNG decode self-test
in 0.25 ms, in memory, no network). The archive was not installed. The
tag-ready follow-up changes release status, changelog dating, immutable links,
and doc assertions only. Application source, dependencies, workflows, and
packaging remain identical to the verified candidate. Representative-hardware
and native screen-reader acceptance, macOS application-bundle installation,
interactive Windows and macOS file-association acceptance, an original-M1
receipt, and native catalog review remain open. Unsigned archives remain
unsigned. This candidate is not yet a public release.

[Tag-ready main CI run 48130180996](https://github.com/blisspixel/viewr/actions/runs/48130180996),
[fuzz run 48130191500](https://github.com/blisspixel/viewr/actions/runs/48130191500),
and [CodeQL run 48130180334](https://github.com/blisspixel/viewr/actions/runs/48130180334)
passed on tag commit `20dec71c7537426e84ad201d83c4b28ce736c516`.
The fuzz workflow was dispatched for that commit because a docs-and-scripts push
does not start it.
[Tag release run 48134207940](https://github.com/blisspixel/viewr/actions/runs/48134207940)
on annotated tag `v0.8.1` then repeated the complete quality and fuzz gates,
built all four release targets, verified the twelve release assets, attested
them, published the immutable
[v0.8.1 release](https://github.com/blisspixel/viewr/releases/tag/v0.8.1),
and passed `Verify the published release`. Local
`python -B scripts/release_artifact.py verify-published --tag v0.8.1 --repo blisspixel/viewr`
also passed after publication, checking all twelve public assets, sidecars,
archive manifests, Linux GLIBC floor 2.39, `gh release verify`,
`gh release verify-asset`, and exact-tag `gh attestation verify` against
`release.yml@refs/tags/v0.8.1` with `--deny-self-hosted-runners`. The
published archives were rebuilt from the tag commit, so their digests differ
from the candidate table above.

| Published target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `2fcbbfa19c71df124108ed80cc7b3e7a084419c76fadc31665d641b752a2ec84` |
| macOS Intel | `c4f981db0735cc4f35ae9312b3f3e69e5da75024ff5d2aae689dcb636cc957ad` |
| macOS Apple Silicon | `4f4551f55529ae1a7598aa9b023c2a1ad9383f2d89927bc0a7b845e877a30387` |
| Linux x64 | `ad18060723670c3ece4b22b95bb6688000528e926d19738a793bd8baaf2864a5` |

The extracted published Windows archive reports `viewr 0.8.1`, and its doctor
report passed every critical check without opening a window (64x48 PNG decode
self-test in 0.25 ms, in memory, no network; worker IPC probe passed). The
archive was not installed. Representative-hardware, native screen-reader,
macOS bundle, Windows/macOS interactive file-association, original-M1, and
native catalog review rows remain open.

For v0.8.2, [main CI run 49469980626](https://github.com/blisspixel/viewr/actions/runs/49469980626),
[fuzz run 49469980644](https://github.com/blisspixel/viewr/actions/runs/49469980644),
and [CodeQL run 49469979231](https://github.com/blisspixel/viewr/actions/runs/49469979231)
passed on candidate commit `1ff4d2067e35b3be34cd630ff198c5b2bd386742`.
One non-publishing [candidate run 49472677149](https://github.com/blisspixel/viewr/actions/runs/49472677149)
repeated the complete quality and fuzz gates and built all four archives.
Publication stayed skipped. All four downloads passed their sidecars and the
official manifest verifier (`scripts/release_artifact.py verify`). Each archive
includes the v0.8.2 notes. The Linux manifest records GLIBC floor 2.39. The
complete fixture set verified against checksum-manifest SHA-256
`0ca94fd40b372c94fcdf45d7c530829cb2345b597725db7bbbfacc1b07fc12a2`, unchanged
from v0.8.1.

| Candidate target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `737c7f0f82b38a76afab3bc708887ea8fe274c8af9a00f5c1dd1c76aa0cdc3bc` |
| macOS Intel | `95691affba3f7fe670bc469f87ff23da32d218403de48a623e3e594cd4e9faf1` |
| macOS Apple Silicon | `0817c33ca62f472c121057769d434cb78cb83710f9a1068518860f54f3320b1e` |
| Linux x64 | `505beeb1c9f8a9335a5667614c69713b306d5b426397bd39953644d3708e695b` |

The extracted Windows candidate reports `viewr 0.8.2`, and its doctor report
passed every critical check without opening a window (64x48 PNG decode self-test
in 0.23 ms, in memory, no network; worker IPC probe passed). The archive was
not installed. The tag-ready follow-up changes release status, changelog
dating, immutable links, and doc assertions only. Application source,
dependencies, workflows, and packaging remain identical to the verified
candidate. Representative-hardware and native screen-reader acceptance, macOS
application-bundle installation, interactive Windows and macOS file-association
acceptance, an original-M1 receipt, and native catalog review remain open.
Unsigned archives remain unsigned. This candidate is not yet a public release.

[Tag-ready main CI run 49485568431](https://github.com/blisspixel/viewr/actions/runs/49485568431),
[fuzz run 49485587937](https://github.com/blisspixel/viewr/actions/runs/49485587937),
and [CodeQL run 49485566539](https://github.com/blisspixel/viewr/actions/runs/49485566539)
passed on tag commit `963314726bcb88feb1f8744eedfa78d7b096f9ae`.
The fuzz workflow was dispatched for that commit because a docs-and-scripts push
does not start it.
[Tag release run 49487355356](https://github.com/blisspixel/viewr/actions/runs/49487355356)
on annotated tag `v0.8.2` then repeated the complete quality and fuzz gates,
built all four release targets, verified the twelve release assets, attested
them, published the immutable
[v0.8.2 release](https://github.com/blisspixel/viewr/releases/tag/v0.8.2),
and passed `Verify the published release`. Local
`python -B scripts/release_artifact.py verify-published --tag v0.8.2 --repo blisspixel/viewr`
also passed after publication, checking all twelve public assets, sidecars,
archive manifests, Linux GLIBC floor 2.39, `gh release verify`,
`gh release verify-asset`, and exact-tag `gh attestation verify` against
`release.yml@refs/tags/v0.8.2` with `--deny-self-hosted-runners`. The
published archives were rebuilt from the tag commit, so their digests differ
from the candidate table above.

| Published target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `5020db9bc1b9ddae7aecc6d34e1f57e3e8dc7dffbed9d06381f60095240b097b` |
| macOS Intel | `75175c8308421d217b1d6fee7808cfc25efb3ba0c61fd11d02b1081a9e9e6dc1` |
| macOS Apple Silicon | `e5590ba7182679416b1cafba1890eb4beac5cbe867aed663a23e6817dfcb2261` |
| Linux x64 | `bd2ce0b895da8d2be47116a005a3095658357bde8ce828201792233552b94836` |

The extracted published Windows archive reports `viewr 0.8.2`, and its doctor
report passed every critical check without opening a window (64x48 PNG decode
self-test in 0.23 ms, in memory, no network; worker IPC probe passed). The
archive was not installed. Representative-hardware, native screen-reader,
macOS bundle, Windows/macOS interactive file-association, original-M1, and
native catalog review rows remain open.

For v0.8.3, [main CI run 49557172528](https://github.com/blisspixel/viewr/actions/runs/49557172528),
[fuzz run 49557172543](https://github.com/blisspixel/viewr/actions/runs/49557172543),
and [CodeQL run 49557170004](https://github.com/blisspixel/viewr/actions/runs/49557170004)
passed on candidate commit `275287684cd3097081eab10567251ad0ca62789d`.
One non-publishing [candidate run 49557180436](https://github.com/blisspixel/viewr/actions/runs/49557180436)
repeated the complete quality and fuzz gates and built all four archives.
Publication stayed skipped. All four downloads passed their sidecars and the
official manifest verifier (`scripts/release_artifact.py verify`). Each archive
includes the v0.8.3 notes. The Linux manifest records GLIBC floor 2.39. The
complete 41-file fixture set verified against checksum-manifest SHA-256
`0ca94fd40b372c94fcdf45d7c530829cb2345b597725db7bbbfacc1b07fc12a2`, unchanged
from v0.8.2.

| Candidate target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `01fa3f484cbdf894850a7f580ca31f54c80579efce7c4652c46887e62c52d2b3` |
| macOS Intel | `972504b4fbfc1cfcd46edbf947cf013a84055af52ceec55c092dd0052d29471b` |
| macOS Apple Silicon | `e48d2ae99206140c089a9b4ffcae3e326387fd985462c3d55bbef78695099811` |
| Linux x64 | `7fed89a7f07e3d8cd7a7dd2900299881ec6712dacb544c3184b884c287e43ae0` |

The extracted Windows candidate reports `viewr 0.8.3`, and its doctor report
passed every critical check without opening a window (64x48 PNG decode self-test
in 0.34 ms, in memory, no network; worker IPC probe passed). The archive was
not installed. The tag-ready follow-up changes release status, changelog
dating, immutable links, and doc assertions only. Application source,
dependencies, workflows, and packaging remain identical to the verified
candidate. Representative-hardware and native screen-reader acceptance, macOS
application-bundle installation, interactive Windows and macOS file-association
acceptance, an original-M1 receipt, and native catalog review remain open.
Unsigned archives remain unsigned. This candidate is not yet a public release.

[Tag-ready main CI run 49565608189](https://github.com/blisspixel/viewr/actions/runs/49565608189),
[fuzz run 49565615221](https://github.com/blisspixel/viewr/actions/runs/49565615221),
and [CodeQL run 49565606936](https://github.com/blisspixel/viewr/actions/runs/49565606936)
passed on tag commit `29b1d000230758270378937215654b7377f147ac`.
The fuzz workflow was dispatched for that commit because a docs-and-scripts push
does not start it.
[Tag release run 49567726072](https://github.com/blisspixel/viewr/actions/runs/49567726072)
on annotated tag `v0.8.3` then repeated the complete quality and fuzz gates,
built all four release targets, verified the twelve release assets, attested
them, published the immutable
[v0.8.3 release](https://github.com/blisspixel/viewr/releases/tag/v0.8.3),
and passed `Verify the published release`. Local
`python -B scripts/release_artifact.py verify-published --tag v0.8.3 --repo blisspixel/viewr`
also passed after publication, checking all twelve public assets, sidecars,
archive manifests, Linux GLIBC floor 2.39, `gh release verify`,
`gh release verify-asset`, and exact-tag `gh attestation verify` against
`release.yml@refs/tags/v0.8.3` with `--deny-self-hosted-runners`. The
published archives were rebuilt from the tag commit, so their digests differ
from the candidate table above.

| Published target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `33190ea4a0c14f44c359302340fee93ac9a73d782e5bf12c4436cd62d18e207b` |
| macOS Intel | `df9ce03ea929bcf1cfb2907b64d774ccd515414eaa97a32d72ca2739552d4f5b` |
| macOS Apple Silicon | `a805e0a909d91cb660a5638637bddd57806ba4de88973cfdd20ae493a3381843` |
| Linux x64 | `04f28a3d9b70024ba0f71902869400e7597e5f1b39035a1f3f63ab644fc3add5` |

The extracted published Windows archive reports `viewr 0.8.3`, and its doctor
report passed every critical check without opening a window (64x48 PNG decode
self-test in 0.22 ms, in memory, no network; worker IPC probe passed). The
archive was not installed. Representative-hardware, native screen-reader,
macOS bundle, Windows/macOS interactive file-association, original-M1, and
native catalog review rows remain open.

For v0.8.4, [main CI run 49665764489](https://github.com/blisspixel/viewr/actions/runs/49665764489),
[fuzz run 49665764630](https://github.com/blisspixel/viewr/actions/runs/49665764630),
and [CodeQL run 49665764159](https://github.com/blisspixel/viewr/actions/runs/49665764159)
passed on candidate commit `26ad2a27141456e2cce413ef042dde92e0fe5422`.
One non-publishing [candidate run 49668036546](https://github.com/blisspixel/viewr/actions/runs/49668036546)
repeated the complete quality and fuzz gates and built all four archives
(an earlier dispatch on the same commit,
[run 49665771288](https://github.com/blisspixel/viewr/actions/runs/49665771288),
passed all workspace tests before failing in `quality / coverage` on a
transient `llvm-profdata` profile merge error, so run `49668036546` was
dispatched fresh on the identical commit). Publication stayed skipped. All four
downloads passed their sidecars and the official manifest verifier
(`scripts/release_artifact.py verify`). Each archive includes the v0.8.4 notes.
The Linux manifest records GLIBC floor 2.39. The complete 41-file fixture set
verified against checksum-manifest SHA-256
`0ca94fd40b372c94fcdf45d7c530829cb2345b597725db7bbbfacc1b07fc12a2`, unchanged
from v0.8.3.

| Candidate target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `19d23500687e89a4ea82449834674456f06da66185e2cf8a0f7905d6a358c997` |
| macOS Intel | `0249d4562254623a4d3083ee558f611d671a6ab0e699233258ac552125ac5b51` |
| macOS Apple Silicon | `401dd678a17e845c946ab32171008706be77eea4aae87802f0a2dd6a6a181986` |
| Linux x64 | `fef7a72bfac8c18f06a09b03018c1f57c6f4f4af490198be43c3a85337c0654a` |

The extracted Windows candidate reports `viewr 0.8.4`, and its doctor report
passed every critical check without opening a window (64x48 PNG decode self-test
in 0.37 ms, in memory, no network; worker IPC probe passed). The archive was
not installed. The tag-ready follow-up changes release status, changelog
dating, immutable links, and doc assertions only. Application source,
dependencies, workflows, and packaging remain identical to the verified
candidate. Representative-hardware and native screen-reader acceptance, macOS
application-bundle installation, interactive Windows and macOS file-association
acceptance, an original-M1 receipt, and native catalog review remain open.
Unsigned archives remain unsigned. This candidate is not yet a public release.

[Tag-ready main CI run 49678675125](https://github.com/blisspixel/viewr/actions/runs/49678675125),
[fuzz run 49678678730](https://github.com/blisspixel/viewr/actions/runs/49678678730),
and [CodeQL run 49678674217](https://github.com/blisspixel/viewr/actions/runs/49678674217)
passed on tag commit `c255e4e72b60af651a8e27fde540ae367e083273`.
The fuzz workflow was dispatched for that commit because a docs-and-scripts push
does not start it.
[Tag release run 49680933426](https://github.com/blisspixel/viewr/actions/runs/49680933426)
on annotated tag `v0.8.4` then repeated the complete quality and fuzz gates,
built all four release targets, verified the twelve release assets, attested
them, published the immutable
[v0.8.4 release](https://github.com/blisspixel/viewr/releases/tag/v0.8.4),
and passed `Verify the published release`. Local
`python -B scripts/release_artifact.py verify-published --tag v0.8.4 --repo blisspixel/viewr`
also passed after publication, checking all twelve public assets, sidecars,
archive manifests, Linux GLIBC floor 2.39, `gh release verify`,
`gh release verify-asset`, and exact-tag `gh attestation verify` against
`release.yml@refs/tags/v0.8.4` with `--deny-self-hosted-runners`. The
published archives were rebuilt from the tag commit, so their digests differ
from the candidate table above.

| Published target | Archive SHA-256 |
| --- | --- |
| Windows x64 | `1cf5bcdc5750475b71dd2948894bb23aeedc6918b5c299ac6162b1e4eb1d9c5a` |
| macOS Intel | `cbfdaa1fa252f7cf1e28d6e2568188ad266c628232ac6b7658db94b607d5a22d` |
| macOS Apple Silicon | `861e1390339abc755223b0e874ca4c2c30db64430984414fe883bd46f5ce9d51` |
| Linux x64 | `859368180c9f06fc2d9a0ecdf0eac9802cf6b3c8ff32cc571cb35418ede68f93` |

The extracted published Windows archive reports `viewr 0.8.4`, and its doctor
report passed every critical check without opening a window (64x48 PNG decode
self-test in 0.31 ms, in memory, no network; worker IPC probe passed). The
archive was not installed. Representative-hardware, native screen-reader,
macOS bundle, Windows/macOS interactive file-association, original-M1, and
native catalog review rows remain open.

## Product quality for 1.0

The [version path in the roadmap](ROADMAP.md#order-of-operations-to-10)
owns the dependency order. Alongside the reliability, fidelity, coherence
and release-candidate gates, verify the following on the exact candidate.

- Complete Narrator, VoiceOver, and Orca evidence from
  [Accessibility](ACCESSIBILITY.md), bound to exact artifact hashes.
- Test installation and launch on Windows and macOS, recording Smart App
  Control and Gatekeeper behavior with normal protections enabled.
- Verify a locally built Linux Flatpak or equivalent package on representative Wayland and
  X11 desktops without weakening the network-denied sandbox contract.
- Complete cold-launch, animation, large-image, mixed-DPI, multi-monitor,
  profiled-display, update, and uninstall acceptance on representative hardware.
- Close the integrated product-quality gate in [Roadmap](ROADMAP.md). Wide-gamut and HDR
  may remain later work if their unsupported state is explicit.

## Optional publisher signing

If the maintainer chooses a signed distribution channel, verify the exact
signed deliverables before making platform trust claims.

- Authenticode-sign the Windows executables and installer through a publicly trusted
  path described by [Microsoft's code-signing guidance](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options),
  then test every installed binary under Smart App Control.
- Developer ID-sign the macOS application, enable hardened runtime, follow
  [Apple's notarization workflow](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution),
  staple the ticket, and test Gatekeeper installation.

## Patch candidate and publication records

### v0.8.5 candidate

[Main CI](https://github.com/blisspixel/viewr/actions/runs/50177343581),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/50177343532) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/50177343582)
passed on `afaecf36c008d27f5aeebff8f5e4c26e09670583`.
The non-publishing [candidate run 50179375186](https://github.com/blisspixel/viewr/actions/runs/50179375186)
built four archives and a synthetic fixture set. Local verification checked
all four sidecars, internal manifests, controls guides, release notes and
the complete fixture set. These digests identify the candidate archives
and the fixture checksum manifest. The tag build includes final public docs.

| Candidate | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `016b9ea56e7561adf0d377f8cf23f26ab48da8aac1ac44eb509b1e5f01a2ba68` |
| x86_64-apple-darwin | `1ad6066e9e8ffcac5ad61ed77ff72f98c52693651cce60fdb86a0075b63ba0db` |
| x86_64-pc-windows-msvc | `9a997dfeca5e659ef3af88264174fe79c332adb6d943df56876ba937f20561fb` |
| x86_64-unknown-linux-gnu | `ac198d4399f522cff8f4ac698eedf0a36cd1f13ad6a10d28b2286b511d1e90e5` |
| fixtures | `da30ff646d030092c4f1e31ce28933ee1a25925e330b51ffd4fb1d9ddb83e2a6` |

The extracted Linux viewer reported 0.8.5, passed doctor and decoded the
three Compare JPEGs. On an Apple M6 Mac mini with macOS 27.2.1 the portable
installer used an isolated home and the verified ARM64 candidate archive.
The installed command passed worker IPC and decoded synthetic DNG and ARW
previews at 960 by 640. Uninstall passed. Headless checks leave the display,
screen-reader, original M1 and minimum macOS rows open.

### v0.8.5 publication

[Main CI](https://github.com/blisspixel/viewr/actions/runs/50186142034),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/50186150474) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/50186140624)
passed on `7a835d09423985a51c58d9b830756ab626f5738d`. The signed Git tag
`v0.8.5` points to that commit. [Tag release run 50187734094](https://github.com/blisspixel/viewr/actions/runs/50187734094)
rebuilt, published and verified the [immutable release](https://github.com/blisspixel/viewr/releases/tag/v0.8.5).
Local verification also checked all 12 public assets, SHA-256 sidecars,
archive manifests and attestations against the tag and release workflow,
excluding self-hosted runners.

| Published archive | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `61953e7d3baa299b501116f2d2801eb73602dc56463fe925a7a590b4077b6c1e` |
| x86_64-apple-darwin | `63125910de2ba6e602da8b0ee7019d25605e697c68f6aeed9e8942e08a238d1a` |
| x86_64-pc-windows-msvc | `fee18193706b981842b86dc7b05a565c3f1b28d04631ca826e4c0232b348a8d5` |
| x86_64-unknown-linux-gnu | `5f691bbef9090af0ae68ed315fbd9d3c9b970b3032deebeddabf2240808a01e6` |

The public Linux pair passed doctor, including worker IPC. The public
Apple Silicon archive installed in an isolated home on the M6. Both
installed commands decoded the synthetic DNG and ARW embedded previews.
The Mac test installation was removed. These checks cover the command-line
path only. Git tag signing and artifact attestations do not provide
Authenticode or Apple notarization.

### v0.8.6 candidate

[Main CI](https://github.com/blisspixel/viewr/actions/runs/50899657273),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/50899657161) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/50899656399)
passed on `97586e782a117e1af41adfc69a816f57367d949a`.
The non-publishing [candidate run 50902280328](https://github.com/blisspixel/viewr/actions/runs/50902280328)
built four archives and a synthetic fixture set. Local verification checked
all four sidecars, internal manifests, controls guides, release notes and
the complete fixture set. These digests identify the candidate archives
and the fixture checksum manifest. The tag build includes final public docs.

| Candidate | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `308721a48d46d6b73c518a9471d496d5e84a7ec0302233152fce24c07c1ccf06` |
| x86_64-apple-darwin | `fe5709b8d5834e97ac33a93f1512e03feb38a04dd553624ea9d7dcceea6fffa5` |
| x86_64-pc-windows-msvc | `8134eba4c14fb16896fca537c240731740c499f019f539c7d55936f7567f0ca8` |
| x86_64-unknown-linux-gnu | `694353d134309af59eef15a46a732c7e6826fd0e8552f96833daf8dc2d9b8b78` |
| fixtures | `da30ff646d030092c4f1e31ce28933ee1a25925e330b51ffd4fb1d9ddb83e2a6` |

The extracted Windows candidate viewer reported `viewr 0.8.6` and passed
`viewr doctor`, including `worker IPC: bounded in-memory probe passed` and the
in-memory `64x48` PNG decode self-test. Physical printer output, macOS and
Linux desktop print/PDF receipts, sandbox print confinement checks,
representative-hardware rows, screen readers, and original M1 remain open.

### v0.8.6 publication

[Main CI](https://github.com/blisspixel/viewr/actions/runs/50911881269),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/50911978938) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/50911878694)
passed on `5123a2fef88c347797e7afc2e001626320cbd97d`. The annotated Git tag
`v0.8.6` points to that commit. [Tag release run 50914208448](https://github.com/blisspixel/viewr/actions/runs/50914208448)
rebuilt, published, and verified the [immutable release](https://github.com/blisspixel/viewr/releases/tag/v0.8.6).
Local verification also checked all 12 public assets, SHA-256 sidecars,
archive manifests, and attestations against the tag and release workflow,
excluding self-hosted runners.

| Published archive | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `6ea4e533baae840132807365ae7cfd6e58109dae2babd4b5be5acc3fc2862def` |
| x86_64-apple-darwin | `1277a17ecd3180be905bd4afa5ca97cb6cce08266a33c5fc191a248b45e06ade` |
| x86_64-pc-windows-msvc | `a42de7734913ae930df0a2939c891a1cc0e651c85404a32a7f1317409476cf21` |
| x86_64-unknown-linux-gnu | `688bd2122673d753a336bb6110cdaa95175847a0892cdb5294179df887aa2431` |

The published Windows binary reported `viewr 0.8.6` and passed `viewr doctor`,
including `worker IPC: bounded in-memory probe passed` and the `64x48` PNG
decode self-test (`0.39 ms`). Physical printer output, macOS and Linux
desktop print/PDF receipts, sandbox print confinement, representative-hardware
rows, screen readers, and original M1 remain open. Git tag annotations and
artifact attestations do not provide Authenticode or Apple notarization.

### v0.8.7 candidate

[Main CI](https://github.com/blisspixel/viewr/actions/runs/50967130078),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/50967130123) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/50967130139)
passed on `4de6d3180b9350f54e2c330fa7fd4dcba2c68872`.
The non-publishing [candidate run 50967141310](https://github.com/blisspixel/viewr/actions/runs/50967141310)
built four archives and a synthetic fixture set. Local verification checked
all four sidecars, internal manifests, controls guides, release notes and
the complete 44-file fixture set (`fixture-sha256.txt`). These digests
identify the candidate archives and the fixture checksum manifest. The tag
build includes final public docs.

| Candidate | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `cace73f920ef66047ce7b3b719f09fae43e54069ef7b2e58d9b5d4c3821eebd9` |
| x86_64-apple-darwin | `9a8706f055bbab452e3a241c632d48e89592f53496fcd469557d5c6871a7dd6c` |
| x86_64-pc-windows-msvc | `6cde8516fb3a9ca451083a1a7b944d3b2c41b82baa39fe52ab3a2e887a42f3a9` |
| x86_64-unknown-linux-gnu | `3306d29aa7e88dc276c51a2a36d2e00f4605651bb8146b865fad50e1ca6df629` |
| fixtures | `da30ff646d030092c4f1e31ce28933ee1a25925e330b51ffd4fb1d9ddb83e2a6` |

The extracted Windows candidate viewer reported `viewr 0.8.7` and passed
`viewr doctor`, including `worker IPC: bounded in-memory probe passed` and the
in-memory `64x48` PNG decode self-test (`0.36 ms`). Physical printer output,
macOS and Linux desktop print/PDF receipts, sandbox print confinement checks,
representative-hardware rows, screen readers, and original M1 remain open.

### v0.8.7 publication

[Main CI](https://github.com/blisspixel/viewr/actions/runs/50973870011),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/50973949233) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/50973868904)
passed on `da0bf456c942ade74caf343c7f77522034fae0f3`. The annotated Git tag
`v0.8.7` points to that commit. [Tag release run 50975954730](https://github.com/blisspixel/viewr/actions/runs/50975954730)
rebuilt, published, and verified the [immutable release](https://github.com/blisspixel/viewr/releases/tag/v0.8.7).
Local verification also checked all 12 public assets, SHA-256 sidecars,
archive manifests, and attestations against the tag and release workflow,
excluding self-hosted runners.

| Published archive | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `38dd0dc2cf4132d10577bf3a38ce19903e97d9d3eb5b75bdc6205b5092ff9280` |
| x86_64-apple-darwin | `c6e7d3f26aa95cda287b28a53a0c52ba113badd61104a21cb73f37a588c4757a` |
| x86_64-pc-windows-msvc | `d8d4d099ec8bcbe01a7a8c5b4032877a1063b39d1b016c1d9f5bf021dd5d7084` |
| x86_64-unknown-linux-gnu | `69fc1eb61bdf195913bdc49165033e0b90ecc1d625773e2ab264e8fa3a6d37f5` |

The published Windows binary reported `viewr 0.8.7` and passed `viewr doctor`,
including `worker IPC: bounded in-memory probe passed` and the `64x48` PNG
decode self-test (`0.48 ms`). Physical printer output, macOS and Linux
desktop print/PDF receipts, sandbox print confinement, representative-hardware
rows, screen readers, and original M1 remain open. Git tag annotations and
artifact attestations do not provide Authenticode or Apple notarization.

### v0.8.8 candidate

[Main CI](https://github.com/blisspixel/viewr/actions/runs/51739153662),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/51739153581) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/51739153029)
passed on `4cddf1a8b1e3288d83e1055ae5d9e2cc9ea5db09`.
The non-publishing [candidate run 51739159438](https://github.com/blisspixel/viewr/actions/runs/51739159438)
built five archives (including `aarch64-unknown-linux-gnu`) and a synthetic
fixture set. Local verification checked all five sidecars, internal manifests,
controls guides, release notes, the release set, and the complete 44-file
fixture set (`fixture-sha256.txt`). Both Linux x86-64 and ARM64 binaries have
a measured GLIBC floor of `2.39`. These digests identify the candidate archives
and the fixture checksum manifest. The tag build includes final public docs.

| Candidate | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `18f11275bd6709686dc61f54bcfc07fc28110d632cd66224e1f3f4d1ba391bcb` |
| aarch64-unknown-linux-gnu | `b8ac347324af1464d71f6f072423a6ac3d7f2b8015240be420d273c80e2360b7` |
| x86_64-apple-darwin | `39e8c1de3ad917079a3db355ca24d8cc36e0f4d58a81d27a8a43c0743d2a0b74` |
| x86_64-pc-windows-msvc | `88ba3e38ebc7c765d2ea74a0fac84eeca3edf8268b906004d0f2d4577c16bdee` |
| x86_64-unknown-linux-gnu | `e22b2ec816e2578b32b79b6b96bbad1388fb8c902cfae64d074826d54767f7fd` |
| fixtures | `da30ff646d030092c4f1e31ce28933ee1a25925e330b51ffd4fb1d9ddb83e2a6` |

The extracted Linux x86-64 candidate viewer reported `viewr 0.8.8` and passed
`viewr doctor`, including `worker IPC: bounded in-memory probe passed` and the
in-memory `64x48` PNG decode self-test (`0.08 ms`). Physical printer output,
macOS and Linux desktop print/PDF receipts, sandbox print confinement checks,
representative-hardware rows, screen readers, and original M1 remain open.

### v0.8.8 publication

[Main CI](https://github.com/blisspixel/viewr/actions/runs/51747158687),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/51747164158) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/51747157911)
passed on `471dc78ebcd213400e2a90ba620a79f4950f6164`. The annotated Git tag
`v0.8.8` points to that commit. [Tag release run 51749346263](https://github.com/blisspixel/viewr/actions/runs/51749346263)
rebuilt, published, and verified the [immutable release](https://github.com/blisspixel/viewr/releases/tag/v0.8.8).
Local verification via `python -B scripts/release_artifact.py verify-published --tag v0.8.8`
checked all 14 public assets (including `aarch64-unknown-linux-gnu`), SHA-256
sidecars, archive manifests, and attestations against the tag and release
workflow, excluding self-hosted runners.

| Published archive | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `adad56fe57d805d89bf5918433362a57d6453df9c74ca66e9f8d023f7da1c870` |
| aarch64-unknown-linux-gnu | `bc7d102a06e1e8ba94ab6b95f5549ee196abaf1debf1e1f2ad9353bdb9146676` |
| x86_64-apple-darwin | `16ea236443efc1b476ba04307928727a34589d9076430cfed58c1a11161db233` |
| x86_64-pc-windows-msvc | `33673bb10769c95f05db851bd54ca2972e2d33f1c6859644f2534c0b7e2aa287` |
| x86_64-unknown-linux-gnu | `4c7162b3474212d6028aecc353dbcfdaa9d482dfe6bc6679d72324dd51112cd6` |

The published Linux x86-64 binary reported `viewr 0.8.8` and passed
`viewr doctor`, including `worker IPC: bounded in-memory probe passed` and the
`64x48` PNG decode self-test (`0.07 ms`). Physical printer output, macOS and
Linux desktop print/PDF receipts, sandbox print confinement,
representative-hardware rows, screen readers, and original M1 remain open. Git
tag annotations and artifact attestations do not provide Authenticode or Apple
notarization.

### v0.8.9 candidate

[Main CI](https://github.com/blisspixel/viewr/actions/runs/51842950568),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/51842950673) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/51842949184)
passed on `5378450246acc72daf90b98ab49b905ccffbaef3`.
The non-publishing [candidate run 51843074841](https://github.com/blisspixel/viewr/actions/runs/51843074841)
built five archives (including `aarch64-unknown-linux-gnu`) and a synthetic
fixture set. Local verification checked all five sidecars, internal manifests,
controls guides, release notes, the release set, and the complete 44-file
fixture set (`fixture-sha256.txt`). Both Linux x86-64 and ARM64 binaries have
a measured GLIBC floor of `2.39`. These digests identify the candidate archives
and the fixture checksum manifest. The tag build includes final public docs.

| Candidate | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `950ad5bab10b9248a48fc0e1a04d572b4a73e5d59b53e2a4084e7c3a0bd87520` |
| aarch64-unknown-linux-gnu | `9bd7337d7fd874e7ef4738984e7072004f643debe6b1786b6025dbb3dd924e69` |
| x86_64-apple-darwin | `59f7b3388c39705f1a1f32b463e730320559b9f5c516531c2ffd6d5ac08a533e` |
| x86_64-pc-windows-msvc | `215b9ed710dde924992e4d63803a0262f50db328d596182030acb84f79db3785` |
| x86_64-unknown-linux-gnu | `b965a9396c704aea97791112c4ec46ff45fa3b7f6a615852e8599fe49eb936cb` |
| fixtures | `da30ff646d030092c4f1e31ce28933ee1a25925e330b51ffd4fb1d9ddb83e2a6` |

The extracted Linux ARM64 candidate viewer reported `viewr 0.8.9` and passed
`viewr doctor`, including `worker IPC: bounded in-memory probe passed` and the
in-memory `64x48` PNG decode self-test (`0.06 ms`). Physical printer output,
macOS and Linux desktop print/PDF receipts, sandbox print confinement checks,
representative-hardware rows, screen readers, and original M1 remain open.

### v0.8.9 publication

[Main CI](https://github.com/blisspixel/viewr/actions/runs/51856866452),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/51856902621) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/51856865757)
passed on `537ade50921c35f0e4276252409ff8c4763aeedc`. The annotated Git tag
`v0.8.9` points to that commit. [Tag release run 51864202509](https://github.com/blisspixel/viewr/actions/runs/51864202509)
rebuilt, published, and verified the [immutable release](https://github.com/blisspixel/viewr/releases/tag/v0.8.9).
Local verification via `python -B scripts/release_artifact.py verify-published --tag v0.8.9`
checked all 14 public assets (including `aarch64-unknown-linux-gnu`), SHA-256
sidecars, archive manifests, and attestations against the tag and release
workflow, excluding self-hosted runners.

| Published archive | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `1414edb881196cf9934f6857196d6f3e836f446489e2040d38629e2b822cd867` |
| aarch64-unknown-linux-gnu | `11dccb3d24c0ceaf622f4e986d8e513fb3fd2a7a8cf5e8f8aa5fa189a2ce9f5d` |
| x86_64-apple-darwin | `ad1edaf5aec9816e350e2da86b0f5f20ddcc76397f7d57f19491b3095a045d0a` |
| x86_64-pc-windows-msvc | `a359c88c7cde6514ae75f7a3df07963f4963385a708a8e42743f18c17ef3fa82` |
| x86_64-unknown-linux-gnu | `1d89f1e914a300a6b67f93a8e490f76675b8e50c7ba5788d14be1b3a7867bfd8` |

The published Linux x86-64 binary reported `viewr 0.8.9` and passed
`viewr doctor`, including `worker IPC: bounded in-memory probe passed` and the
`64x48` PNG decode self-test (`0.11 ms`). Physical printer output, macOS and
Linux desktop print/PDF receipts, sandbox print confinement,
representative-hardware rows, screen readers, and original M1 remain open. Git
tag annotations and artifact attestations do not provide Authenticode or Apple
notarization.

### v0.8.10 candidate

[Main CI](https://github.com/blisspixel/viewr/actions/runs/51910651220),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/51910651270) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/51910651038)
passed on `f83fa8e7f8e55cf4f97046913c4a7d2b6880c766` (manual fuzz dispatch
[51910660849](https://github.com/blisspixel/viewr/actions/runs/51910660849)
also passed). The non-publishing
[candidate run 51910657944](https://github.com/blisspixel/viewr/actions/runs/51910657944)
built five archives (including `aarch64-unknown-linux-gnu`) and a synthetic
fixture set. Local verification checked all five sidecars, internal manifests,
controls guides, release notes, the release set, and the complete 44-file
fixture set (`fixture-sha256.txt`). Both Linux x86-64 and ARM64 binaries have
a measured GLIBC floor of `2.39`. These digests identify the candidate archives
and the fixture checksum manifest. The tag build includes final public docs.

| Candidate | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `41806b2a1ab67a0496b57e8d9f82841de0e46e172c4380077f1e0fc4979ab252` |
| aarch64-unknown-linux-gnu | `76e0a607cdecf4792070fd89e71dd269ebfa6247084b28e5193f99fbd7bd2d16` |
| x86_64-apple-darwin | `117be58e1570427fbdf714fce6f8044e78e68bc517209d54ced3959634642cd7` |
| x86_64-pc-windows-msvc | `5f69a33057b5e5279835b0949619433e0713def45a3ee4ecd819dca1209229c2` |
| x86_64-unknown-linux-gnu | `20e61839f4ba9a68c6c9cb080b0265c17fef04443dd968f0b4df38961f447ba7` |
| fixtures | `da30ff646d030092c4f1e31ce28933ee1a25925e330b51ffd4fb1d9ddb83e2a6` |

The extracted Linux x86-64 candidate viewer reported `viewr 0.8.10` and passed
`viewr doctor`, including `worker IPC: bounded in-memory probe passed` and the
in-memory `64x48` PNG decode self-test (`0.10 ms`). Physical printer output,
macOS and Linux desktop print/PDF receipts, sandbox print confinement checks,
representative-hardware rows, screen readers, and original M1 remain open.

### v0.8.10 publication

[Main CI](https://github.com/blisspixel/viewr/actions/runs/51918258887),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/51918274867) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/51918258477)
passed on `c4f4a95d203d329e428a32814d9634753acdc7ea`. The annotated Git tag
`v0.8.10` points to that commit. [Tag release run 51919888693](https://github.com/blisspixel/viewr/actions/runs/51919888693)
rebuilt, published, and verified the [immutable release](https://github.com/blisspixel/viewr/releases/tag/v0.8.10).
Local verification via `python -B scripts/release_artifact.py verify-published --tag v0.8.10`
checked all 14 public assets (including `aarch64-unknown-linux-gnu`), SHA-256
sidecars, archive manifests, and attestations against the tag and release
workflow, excluding self-hosted runners.

| Published archive | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `1e8f33c62cc9d3452304ac59c6747fc557b27e9de62ae3ab30fab308735025ed` |
| aarch64-unknown-linux-gnu | `1221cab05b429a32d58bd5a1440b2c7712aa731850b8e12a2a55458f89502f59` |
| x86_64-apple-darwin | `b39bec79298fee78cc9a3e9227a9908a0dd15fb6a590044d8ccc24c815312a25` |
| x86_64-pc-windows-msvc | `fb118de30b7897228a8de1744244cc73c5cd3e0d33bb66209537cc18232979cd` |
| x86_64-unknown-linux-gnu | `328d3184e5c8a773e34282e1363c4d4dcd5b4df12633ff90a0a3c1db61d6fbf5` |

The published Linux x86-64 binary reported `viewr 0.8.10` and passed
`viewr doctor`, including `worker IPC: bounded in-memory probe passed` and the
`64x48` PNG decode self-test (`0.08 ms`). Physical printer output, macOS and
Linux desktop print/PDF receipts, sandbox print confinement,
representative-hardware rows, screen readers, and original M1 remain open. Git
tag annotations and artifact attestations do not provide Authenticode or Apple
notarization.

### v0.8.11 candidate

[Main CI](https://github.com/blisspixel/viewr/actions/runs/51976295559),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/51976295679) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/51976294941)
passed on `6c4d78435da9f81c8048259ac81aa9599b55a128`. The non-publishing
[candidate run 51976303760](https://github.com/blisspixel/viewr/actions/runs/51976303760)
built five archives (including `aarch64-unknown-linux-gnu`) and a synthetic
fixture set. Local verification checked all five sidecars, internal manifests,
controls guides, release notes, the release set, and the complete 44-file
fixture set (`fixture-sha256.txt`). Both Linux x86-64 and ARM64 binaries have
a measured GLIBC floor of `2.39`. These digests identify the candidate archives
and the fixture checksum manifest. The tag build includes final public docs.

| Candidate | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `0bed4da10c2100034a5f2508509df0912648f650551d6ac14530d34d7d97debd` |
| aarch64-unknown-linux-gnu | `0d28bc71c807695035b06a547fdbfcc01579905264ed6bb0797fd3d5af402cc6` |
| x86_64-apple-darwin | `d910504e3b5e360f96775987084734e64ab0f1422d098838bfedc3f5d5bc0683` |
| x86_64-pc-windows-msvc | `6afeb80f63e53a1dfcb11c377e9c58dc2ba73f211ecc5858bbc30c414a6a9098` |
| x86_64-unknown-linux-gnu | `b3d60039f04721fc29f77e92e04f1603e000e765797186bedeb88ac822e0e1d9` |
| fixtures | `da30ff646d030092c4f1e31ce28933ee1a25925e330b51ffd4fb1d9ddb83e2a6` |

The extracted Linux x86-64 candidate viewer reported `viewr 0.8.11` and passed
`viewr doctor`, including `worker IPC: bounded in-memory probe passed` and the
in-memory `64x48` PNG decode self-test (`0.10 ms`). Physical printer output,
macOS and Linux desktop print/PDF receipts, sandbox print confinement checks,
representative-hardware rows, screen readers, and original M1 remain open.

### v0.8.11 publication

[Main CI](https://github.com/blisspixel/viewr/actions/runs/51992916175),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/51992945079) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/51992915976)
passed on `ee7caa46fb3be409576cab0ed98ae985455a15a6`. The annotated Git tag
`v0.8.11` points to that commit. [Tag release run 51999063566](https://github.com/blisspixel/viewr/actions/runs/51999063566)
(attempt 2 after a transient hosted Windows `HKCU\Software\Classes` runner
flake on attempt 1) rebuilt, published, and verified the
[immutable release](https://github.com/blisspixel/viewr/releases/tag/v0.8.11).
Local verification via `python -B scripts/release_artifact.py verify-published --tag v0.8.11 --repo blisspixel/viewr`
checked all 14 public assets (including `aarch64-unknown-linux-gnu`), SHA-256
sidecars, archive manifests, and attestations against the tag and release
workflow, excluding self-hosted runners.

| Published archive | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `8eabdea75b0c95d98b196d3107d9d8f7d82b105281521148799f0b7c71605789` |
| aarch64-unknown-linux-gnu | `1407a74d481a89b66e28bcaf92a1cacdc1aa0b43634b0ae87812294bd06cdb1d` |
| x86_64-apple-darwin | `bfeb23eeb68e3ca9a3628595a2027e53d2a59bc208e1167a732a7076ebcc1544` |
| x86_64-pc-windows-msvc | `c23c833abb7b9ec4ce87678708da9ce294742fefbd9c2f741e1c3e606265b311` |
| x86_64-unknown-linux-gnu | `45ad8aa01db2a93f7d560fa84e7b9e21735f7d3123eb04249061deb00f6955ee` |

The published Linux x86-64 binary reported `viewr 0.8.11` and passed
`viewr doctor`, including `worker IPC: bounded in-memory probe passed` and the
`64x48` PNG decode self-test (`0.08 ms`). Physical printer output, macOS and
Linux desktop print/PDF receipts, sandbox print confinement,
representative-hardware rows, screen readers, and original M1 remain open. Git
tag annotations and artifact attestations do not provide Authenticode or Apple
notarization.

### v0.8.12 candidate

[Main CI](https://github.com/blisspixel/viewr/actions/runs/52053947624), [fuzz](https://github.com/blisspixel/viewr/actions/runs/52053947521)
and [CodeQL](https://github.com/blisspixel/viewr/actions/runs/52053947504) passed on
`d7b4787a6e80761b7ba653786a3219a26087cf23`.
The non-publishing [candidate run 52058502956](https://github.com/blisspixel/viewr/actions/runs/52058502956)
built all five portable archives and the synthetic corpus. Local verification
checked each archive, the complete set, the fixture manifest and all 44 files.
Both Linux targets passed the glibc 2.39 ceiling (2.39 on each).

| Target | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `30c7358d62589d007adb8d1964f273361dcb8328f52847065cc0947b64a3c3b9` |
| aarch64-unknown-linux-gnu | `1aeeafc9e6716cc2757abc034b3b18b346f440069f2cfe8f1f5c6f93fa0c9ed1` |
| x86_64-apple-darwin | `4da1fc8c0f36074d45b0cda27225ec4cc8b32f1cd4786cefca52fc9db92f1c34` |
| x86_64-pc-windows-msvc | `b7d50fc9f5e1248da53a0b4f072a0ebdfa2f30aa2584009da0dc45b0e059724b` |
| x86_64-unknown-linux-gnu | `405844388992b07b0c3d0edcd96d99d8bf239ad381849e495d465221f7324569` |
| fixtures | `da30ff646d030092c4f1e31ce28933ee1a25925e330b51ffd4fb1d9ddb83e2a6` |

The extracted Linux x86-64 viewer reported `viewr 0.8.12` and passed
`viewr doctor`, including bounded worker IPC and the in-memory 64x48 PNG
decode (0.30 ms). The hardware, speech and physical print rows remain open.

### v0.8.12 publication

[Main CI](https://github.com/blisspixel/viewr/actions/runs/52069929529), [fuzz](https://github.com/blisspixel/viewr/actions/runs/52069933099)
and [CodeQL](https://github.com/blisspixel/viewr/actions/runs/52069928580) passed on
`09babb2949339f46b3ecb74bcd718c17d5b43429`.
The tag `v0.8.12` points to that commit.
[Tag release run 52074512375](https://github.com/blisspixel/viewr/actions/runs/52074512375) verified and published
[14 immutable assets](https://github.com/blisspixel/viewr/releases/tag/v0.8.12).
Local `verify-published` checked the public assets and attestations.

| Target | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `0b4c23494fd7d4c8de078a2bb7d56107b7ed2c10f6d6c0744f20e1d29e11114f` |
| aarch64-unknown-linux-gnu | `4467fd883984f089f5b1f1c75addb4921eed8b50413ccb47b782c06215677bbc` |
| x86_64-apple-darwin | `e194deabf6b6f078334085fdb7039df1fa0aa221a915b3e36f3ef65132dd67e9` |
| x86_64-pc-windows-msvc | `de812c260e436bd9035c1c9f5e61b9cd928b28ca877cdca75ba6c631fece6e57` |
| x86_64-unknown-linux-gnu | `5e0303ba789bfd32282264d467733a819edc223fedd24ee5b28c3bbfc7ac6218` |

The extracted Linux x86-64 viewer reported `viewr 0.8.12` and passed
`viewr doctor`, including bounded worker IPC and the in-memory 64x48 PNG
decode (0.17 ms). The hardware, speech and physical print rows remain open.

### v0.8.13 candidate

[Main CI](https://github.com/blisspixel/viewr/actions/runs/52198870571), [fuzz](https://github.com/blisspixel/viewr/actions/runs/52198870557)
and [CodeQL](https://github.com/blisspixel/viewr/actions/runs/52198869930) passed on
`b22d9d3ab50d9ebbc5dc46d9865e051640a5d560`.
The non-publishing [candidate run 52201956629](https://github.com/blisspixel/viewr/actions/runs/52201956629)
built all five portable archives and the synthetic corpus. Local verification
checked each archive, the complete set, the fixture manifest and all 44 files.
Both Linux targets passed the glibc 2.39 ceiling.

| Target | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `ef72a4eaa9202652925565ead1d928dc111d6393e4047076e65373ba7ade0b5d` |
| aarch64-unknown-linux-gnu | `615caef5da0c7e4ce47247a1b192aa8f76b99cb415e162d54089704543a44185` |
| x86_64-apple-darwin | `2e2fc559f86452b9e5cf89205c118c8ef4e91ddb43fef3d6cd6e2f59f516da4a` |
| x86_64-pc-windows-msvc | `334e5fc56091c29c6f61c2e8b6b0e7de41e797c6ce1be005416cf4635a18e9da` |
| x86_64-unknown-linux-gnu | `c3e4d0ae525c72be19c191484a4c5cc274891e96a71c466d3a8bfac02f933139` |
| fixtures | `da30ff646d030092c4f1e31ce28933ee1a25925e330b51ffd4fb1d9ddb83e2a6` |

The extracted Linux x86-64 viewer reported `viewr 0.8.13` and passed
`viewr doctor`, including bounded worker IPC and the in-memory 64x48 PNG
decode (0.51 ms). An isolated AT-SPI cache query returned the app and
synthetic image names. Speech, physical monitor and print checks remain open.

Additional Linux probes used the alpha and Display P3 fixtures from
[Display fidelity](PRODUCT-QUALITY.md#display-fidelity). On the native
Wayland session with the sole output powered off, navigation timed out
waiting for a presented frame. Both probes completed on an isolated Wayland
compositor with Vulkan and software GL, and via X11. The Vulkan runs used
a premultiplied RGBA16F texture for alpha and an 8-bit sRGB texture for
the P3 image after conversion. Both used a BGRA8 sRGB surface. The six
source hashes stayed unchanged. These observations establish neither
physical panel behavior nor recovery on wake.

The [first GUI check](https://github.com/blisspixel/viewr/actions/runs/52211885685/job/161457466784)
on the tag preparation measured 519.92 ms against the 500 ms navigation
limit. The [unchanged rerun](https://github.com/blisspixel/viewr/actions/runs/52211885685/job/161461985991)
measured 216.41 ms. Main and release checks passed with the same limit.
In a separate local Xvfb experiment, 16 alternating cache-stress trials per
version on a busy software Vulkan host exceeded 500 ms nine times each for
the v0.8.12 release and v0.8.13 candidate. Median per-trial maxima were
505 and 522 ms respectively. The candidate's full probe on an isolated
Wayland compositor with integrated graphics passed at 382.22 ms. Keep
software-renderer variability visible when comparing native results.

### v0.8.13 publication

[Main CI](https://github.com/blisspixel/viewr/actions/runs/52213909182), [fuzz](https://github.com/blisspixel/viewr/actions/runs/52213914215)
and [CodeQL](https://github.com/blisspixel/viewr/actions/runs/52213907836) passed on
`4b7a6b81bc35fca0594e8c30d98429f6164aa9b0`.
The signed Git tag `v0.8.13` points to that commit.
[Tag release run 52216769012](https://github.com/blisspixel/viewr/actions/runs/52216769012) verified and published
[14 immutable assets](https://github.com/blisspixel/viewr/releases/tag/v0.8.13).
Local `verify-published` checked the public assets and attestations.

| Target | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `37d66b9f79b782faaffcf2a2374c7d03bda511528bb31ab31856cd9833e91ad2` |
| aarch64-unknown-linux-gnu | `164050960541a14c844d7df70ffa0cbf05549ae5648ed789ed4b62bfd108d7ae` |
| x86_64-apple-darwin | `6676515f43bc5ed96e63d4a48760371b519c1bddf726494fcf2280470fa02708` |
| x86_64-pc-windows-msvc | `fed8c120252ea6be0b9586752d1703a66e0fdd17ac3dae5b1a3830589115425b` |
| x86_64-unknown-linux-gnu | `f3a60e90fbe870a592b69ca596deaf90cda5091642c6d7f945d78bbcb41df2a9` |

The extracted Linux x86-64 viewer reported `viewr 0.8.13` and passed
`viewr doctor`, including bounded worker IPC and the in-memory 64x48 PNG
decode (0.43 ms). An isolated AT-SPI cache query returned the app and
synthetic image names. The downloaded Linux viewer presented the alpha and
Display P3 fixtures on an isolated Wayland compositor with integrated Vulkan
graphics. Speech, physical monitor and print checks remain open.

### v0.8.14 candidate

[Main CI](https://github.com/blisspixel/viewr/actions/runs/52399601753),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/52399601361) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/52399600536) passed on
`4fbcbbf47e1aec65901706c31cb5e73f6e81e3c8`.
The non-publishing [candidate run 52402457278](https://github.com/blisspixel/viewr/actions/runs/52402457278)
built five portable archives. Local verification covered the complete set,
archive manifests, sidecars and all 44 entries in the synthetic fixture manifest.

| Target | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `2338fb2754a8c3a4c4dc4d1e80e158eb2de5df4ba02309758586102380533f9e` |
| aarch64-unknown-linux-gnu | `fe944d70929938b72db9af41a54b2444e6e81eb90e443a71026e5ed0c7394110` |
| x86_64-apple-darwin | `a4b70bc948b41e6aa73cbbf85691ed56cc5adcff4edbeaf471654f07b5b2cbdf` |
| x86_64-pc-windows-msvc | `64ed6bd57b97da87cbeda03b41dd54b3bdfb69dbdd0da41cd37667794a4831bf` |
| x86_64-unknown-linux-gnu | `5459741b2f095a1258380af580627d216a08e99b42d663adea963de490dfc67c` |
| fixtures | `da30ff646d030092c4f1e31ce28933ee1a25925e330b51ffd4fb1d9ddb83e2a6` |

The extracted Linux x86-64 viewer reported 0.8.14. Doctor passed bounded
worker IPC and its in-memory PNG check (0.12 ms). Two [culling runs](PERFORMANCE.md#linux-candidate-rehearsal-for-v0814)
verified exact moves and Undo on disposable copies. Neither run exercised a
queue backlog or an encrypted volume.

### v0.8.14 publication

[Main CI](https://github.com/blisspixel/viewr/actions/runs/52412500364),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/52412506975) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/52412498974) passed on
`492bb0b2f03de4def78f7c93268c7ca04e150550`. The [initial Windows upgrade job](https://github.com/blisspixel/viewr/actions/runs/52412500364/job/162127748491)
failed when the published v0.7.4 installer could not resolve the GitHub
release. The same job passed on an unchanged rerun.

[Tag release run 52416731197](https://github.com/blisspixel/viewr/actions/runs/52416731197)
published the [immutable release](https://github.com/blisspixel/viewr/releases/tag/v0.8.14).
Local `verify-published` verified all 14 assets and their attestations with
`--expected-commit` set to the signed tag's commit. Both the source and
workflow digests matched. The final archive SHA-256 values were:

| Target | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `84add27ef57f38f9ef08713533a999f9ec40d6e7b484fa5de4e8dc8914b11784` |
| aarch64-unknown-linux-gnu | `5f49dd399a4ba1451f03619dfa58975db61ec7a965a12fda16ef94d38216b0ea` |
| x86_64-apple-darwin | `e4a9c103c5ca05f77b5545c0baa3a7d1155f9ed516a7671a56b285263e4078c9` |
| x86_64-pc-windows-msvc | `2620b95a44bd14c22e7f3939960d04444a7b3beed6ee4fc0f91d74c870c6d38c` |
| x86_64-unknown-linux-gnu | `ff8659982008bacd86c72019af7df918dc8389309d53b4d42518c23c92ae2ce9` |

The public Linux x86-64 viewer executable matched the candidate SHA-256
`4a0704017c79d83ac30d53bec6177fc67badf9e07df563e9392a5d57962982bc`.
It reported `viewr 0.8.14` and passed `viewr doctor`, including bounded worker
IPC and a 64x48 PNG decode in 0.13 ms. The archives include the final public
documentation. Platform signing and native acceptance remain open.

### v0.8.15 candidate

[Main CI](https://github.com/blisspixel/viewr/actions/runs/52803812947),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/52803812784) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/52803812982) passed on
`60643f1173c82a5377de452443735e1952407868`.
The non-publishing [candidate run 52806010924](https://github.com/blisspixel/viewr/actions/runs/52806010924)
built five portable archives. Local checks verified the entire set,
the manifests, checksum sidecars and 44 synthetic fixture entries.

| Target | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `b04b9b4ff519e7dcdde68ea3d579437eed1a4ded6593f9c1e06ebfcbcb3c7e4e` |
| aarch64-unknown-linux-gnu | `16bea13e0f6c26a1359d1e5ae47840849addcda48c3b0caf27705284d5aa8b7f` |
| x86_64-apple-darwin | `d903cfaafae0ac8bb79d64f38e57c31fcc7ed0bb44dd5dffd43cf07a19ccc33e` |
| x86_64-pc-windows-msvc | `39b630d928e013fa127a0ab982408b000f65660ad40d16e7ddeac68c743b6411` |
| x86_64-unknown-linux-gnu | `ec68a3268a63818a18709d361cb59a16e551754e96723fd936cad69a1efa82f8` |
| Fixture manifest | `da30ff646d030092c4f1e31ce28933ee1a25925e330b51ffd4fb1d9ddb83e2a6` |

The extracted Linux x86-64 viewer reported `viewr 0.8.15` and passed
`viewr doctor`, including bounded worker IPC and in-memory PNG decode.
The default GUI gate on that binary passed under 1280 x 800 Xvfb with
software Vulkan. First pixel took 146.24 ms. Worst navigation was 65.44 ms
in the small folder, 75.57 ms across 50,000 files and 122.37 ms in cache
stress. Idle redraws were zero. Native desktop, physical display, print
and screen-reader checks remain open.

### v0.8.15 publication

[Main CI](https://github.com/blisspixel/viewr/actions/runs/52812480912),
[fuzz](https://github.com/blisspixel/viewr/actions/runs/52812512645) and
[CodeQL](https://github.com/blisspixel/viewr/actions/runs/52812480634) passed on
`79c40be0e521990c3f706311a3f1895616798267`.
[Tag release run 52814447095](https://github.com/blisspixel/viewr/actions/runs/52814447095)
published the [immutable release](https://github.com/blisspixel/viewr/releases/tag/v0.8.15).
Local `verify-published` checked all 14 assets and their attestations
with `--expected-commit` set to the signed tag's commit.

| Target | SHA-256 |
| --- | --- |
| aarch64-apple-darwin | `f6567e00b2bf50699f65f544ecdfe7db69224c32164612c69b75af8888d3f756` |
| aarch64-unknown-linux-gnu | `b05ca9fa4301430fe92c148aa4eec39434899dd4e7a2cb31cdd437fea46c2f7e` |
| x86_64-apple-darwin | `844fb755dd6a640787ac26b690e1640a56be5bade556fefc2c08a6a4ee14f526` |
| x86_64-pc-windows-msvc | `0f04e8b67077ed6ac02ccf77e4226d1c0556c7dfa0fdfcbc2ef8a2aff49d2367` |
| x86_64-unknown-linux-gnu | `ee12db2b29a77b42bf05d23127fc267a4476cb5c6d6f2a16376892d801816337` |

The downloaded Linux x86-64 viewer and worker matched the candidate
byte for byte. The viewer reported `viewr 0.8.15` and passed `viewr doctor`,
including bounded worker IPC and a 64x48 PNG decode in 0.08 ms.
The viewer SHA-256 was
`80a2930899590c6b2dc268e40d4a3d7901fe868258083c23d2890f7ac0b46854`
and the worker SHA-256 was
`042f91b784e055b60cb2922c8961289d9cee54fa7e8117dfb68d4b17c87d2506`.

## Current limits

- v0.8.15 is public, immutable, checksummed, and attested, and v0.8.14, v0.8.13, v0.8.12, v0.8.11, v0.8.10, v0.8.9, v0.8.8, v0.8.7, v0.8.6, v0.8.5, v0.8.4, v0.8.3, v0.8.2, v0.8.1, v0.8.0, v0.7.11, v0.7.10, v0.7.9, v0.7.8, v0.7.7, v0.7.6, v0.7.5, v0.7.4, v0.7.3, v0.7.2, v0.7.1, v0.7.0, v0.6.5, v0.6.4, v0.6.3, v0.6.2, v0.6.1, v0.6.0, v0.5.0, v0.4.0, v0.3.0, v0.2.0, v0.1.5, v0.1.4,
  v0.1.3, v0.1.2, v0.1.1, and v0.1.0 remain published, the first preview with a
  known-issues note. v0.8.15, v0.8.14, v0.8.13, v0.8.12, v0.8.11, v0.8.10, v0.8.9, v0.8.8, v0.8.7, v0.8.6, v0.8.5, v0.8.4, v0.8.3, v0.8.2, v0.8.1, v0.8.0, v0.7.11, v0.7.10, v0.7.9, v0.7.8, v0.7.7, v0.7.6, v0.7.5, v0.7.4, v0.7.3, v0.7.2, v0.7.1, v0.7.0, and v0.6.5 through v0.6.0 carry no representative-hardware
  acceptance evidence, which their release notes state. Their executable archives
  are not Authenticode-signed or Apple-notarized, so each release remains an
  explicitly unsigned pre-1.0 preview.
- The foreground installer tools contact only the official GitHub repository after
  the user runs them. They do not create an updater service or add network access
  to viewr.
- Human Narrator, VoiceOver, and Orca evidence remains governed by
  [Accessibility](ACCESSIBILITY.md).
