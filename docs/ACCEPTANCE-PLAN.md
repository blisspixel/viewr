# Desktop acceptance and engineering plan

Research snapshot, 2026-12-29. This covers the 11 open issues and the
remaining product checks in the [roadmap](ROADMAP.md#what-is-next-and-why).
Use the roadmap for milestone decisions. Each experiment below has a reason
to stop. Keep experimental code off the frozen candidate.

## What to do first

1. **Protect the working build.** Verify both locked dependency graphs,
   license inventory, Flatpak sources and the Unix-only D-Bus policy. The
   [zbus advisory](https://rustsec.org/advisories/RUSTSEC-2026-0740)
   applies to the 6.9.0 dependency in v0.8.14. The [v0.8.15 release](PUBLISHING.md#v0815-publication)
   includes 6.11.0. Update installed Linux copies before testing.
2. **Rehearse on disposable data.** Start with volume failure and Undo,
   then measure culling. Run the desktop tests below on practice builds
   to catch regressions cheaply. Fix reproducible problems before freezing.
3. **Qualify one build.** Make the reviewed v0.9.0 version change, pass
   main CI, CodeQL and fuzz, then retain one non-publishing candidate run.
   Record its commit, archive, viewer, worker and fixture digests. Reuse
   that build for every [platform record](PRODUCT-QUALITY.md#recording-a-result)
   and [performance session](PRODUCT-QUALITY.md#candidate-binary-performance-procedure).
   Run `python -B scripts/product_quality_evidence.py gate <candidate-directory>`.
   A rebuild requires new evidence. Repeat on the final 1.0 build with
   no unresolved critical or high defects. Signing, a store and publication
   remain separate decisions.

## Data safety before speed

### Volume-local Trash and Undo [#477](https://github.com/blisspixel/viewr/issues/477)

Start from the [volume checklist](PRODUCT-QUALITY.md#native-volume-checklist).
The Linux rehearsals cover encrypted FUSE, same-device bind mounts and
[interrupted renames](PRODUCT-QUALITY.md#linux-encrypted-fuse-and-pdf-results). Use synthetic copies
on disposable volumes only. Retain a previous successful Undo before each
negative case.

| Trial | Discriminating check |
| --- | --- |
| Linux | Extend the [bind mount rehearsal](PRODUCT-QUALITY.md#linux-encrypted-fuse-and-pdf-results) to provider loss with pending work. Test LUKS and removable storage. [Linux rename](https://man7.org/linux/man-pages/man2/rename.2.html) distinguishes mounts even on one filesystem. Keep cross-mount home fallback disabled even where the [Trash specification](https://specifications.freedesktop.org/trash/latest/) permits it. |
| Windows | Compare NTFS, unlocked BitLocker, VHD, a mounted folder crossing volumes, removable storage and an unavailable bin. [Bin statistics](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shqueryrecyclebinw) cannot prove that [recycling this item](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-itransfersource-recycleitem) succeeded. Check the actual receipt and restored identity. |
| macOS | Compare APFS, an unlocked encrypted disk image and removable media. Test [exclusive rename](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/man/man2/rename.2) and a name collision. Verify in-app Undo independently of Finder Put Back. |

For each provider, test a successful move, denied destination, occupied
restore name and provider loss with work pending. Compare directory entries,
file identity and hashes at the original, local Trash and home Trash. A
confirmed refusal preserves bytes, playlist membership and prior Undo.
Keep any neighbor already displayed and verify navigation back to the
source, as specified in the [interaction design](DESIGN.md). An uncertain
result must reconcile before another removal. Check that unsubmitted work
stops, guidance contains no paths and no permanent retry occurs. Record
unsupported cases. Require fresh review before changing destructive paths.

### Whole-loop culling [#447](https://github.com/blisspixel/viewr/issues/447)

Alternate deliberate and rapid runs in both orders on the same desktop,
binary and [24-file corpus](PERFORMANCE.md#whole-loop-rehearsal). Capture
host load, display refresh, storage and adapter. Check each copy before and
after Undo with `scripts/check_culling.py`, `--require-workers`,
`--require-frames` and either `--serial` or `--require-backlog`. Preserve
zero-backlog attempts and interrupted runs separately. The delayed Linux
trial queued 18 of 20. The [local Btrfs run](PERFORMANCE.md#linux-culling-on-local-btrfs)
queued four without injected delay. Repeat on a physical desktop with
comparable load before tuning concurrency.

- Time the first Delete through the final drain directly. Report first
  frame, full frame, accepted, moved, failed, peak pending, oldest wait,
  sampled RGBA and process peak memory separately. For physical latency use
  synchronized input and display footage and report frame uncertainty.
- Verify pending work never reads as complete. The [Linux fault test](https://github.com/blisspixel/viewr/issues/447)
  withdrew two pending requests after a denial and preserved the earlier
  Undo receipt. Repeat on native desktop storage.
  Undo the latest recoverable identity. On the successful 20-move path,
  reopen to five files with four stars on photo 01 and the restored bytes.
- If navigation exceeds 500 ms, keep the failed result. Separate small,
  50,000-file and cache-stress timings, then compare the same build under
  software GL and Vulkan with a matched load. Keep the [CI limits](PERFORMANCE.md#ci-budgets).
  Queue drain and GUI navigation measure different events.

**Navigation follow-up.** On the [earlier Linux build](https://github.com/blisspixel/viewr/commit/bddbb0d924cbdb429489951c8b6923d29db2c2c8)
a busy-host Xvfb software Vulkan run exceeded the 500 ms gate at 850 ms.
A separate diagnostic run reached 1,633 ms for 16 files, 1,208 ms for
50,000 files and 1,497 ms for cache stress. The later [GL and Vulkan
comparison](PERFORMANCE.md#rgb-conversion-and-large-png-navigation)
passed locally on both builds. The [v0.8.15 candidate](PUBLISHING.md#v0815-candidate)
peaked at 122.37 ms under software Vulkan. Host load varied and the
cause of the earlier outliers remains unresolved.

Repeat on a physical desktop under recorded idle and busy loads. If the
slowdown recurs, time foreground decode, event-loop wait, upload and
presentation separately in the opt-in probe. Compare prefetched hits and
uncached jumps before changing scheduling. Keep every slow sample.

## Desktop sessions

Use fresh synthetic copies per case, including negative controls. Start
with install, same-version repair, associations, upgrade, rollback and
uninstall. Record the observed OS trust prompts. Test both the portable
archive and the installed sandbox where applicable. Keep protections on.

| Session | Work that needs this desktop |
| --- | --- |
| Apple Silicon [#202](https://github.com/blisspixel/viewr/issues/202) | The M5 Max on macOS 27.3.1 covered portable v0.8.14 CLI checks. Log into the desktop for bundle launch, pixels, worker, associations, VoiceOver and a live Retina to external display move. Compare [single-file, folder and export grants](https://developer.apple.com/documentation/security/accessing-files-from-the-macos-app-sandbox). Record macOS 11 portable and 12 sandbox runtime checks separately. Any Apple Silicon generation is acceptable. |
| Windows | Run Narrator, interactive handler selection, installed AppContainer, worker isolation, native printing and a live mixed-DPI move. Capture 100%, 150% and 200% timings. |
| Linux | Test installed Flatpak on Wayland and X11 with Orca. Inspect effective [sandbox permissions](https://docs.flatpak.org/en/latest/sandbox-permissions.html). Cancel a portal request, grant one file, deny an unselected sibling, then explicitly grant a folder and verify navigation. Test network denial. Collect the separate Mesa software report too. |

### Keyboard and speech [#364](https://github.com/blisspixel/viewr/issues/364)

Use the [Unrated script](ACCESSIBILITY.md#two-up-culling-with-unrated).
Confirm the name and side by ear before each rating. Give Moon four stars,
verify Star takes its place, move focus away and back, then give Star two.
Confirm Sun alone and the announced exit. Use [the fixture checker](PRODUCT-QUALITY.md#candidate-fixture-artifact)
at `first` after Moon and `second` after Star. On fresh copies with All
selected, repeat only Moon's rating. Confirm Moon stays visible with four
stars, then check `first`. Recheck the final results after reopening.
On a separate copy open a malformed PNG after Sun, press 5 and verify
`blocked`, then reselect Sun, rate it five and verify `recovered`.

Record actual speech, focus and keyboard recovery for the full matrix.
Pair native review of English, French, German and Spanish with minimum
window size, high contrast, text scaling and error recovery. Preserve the
first failing key sequence and a path-free expected/observed transcript.
Automated accessibility trees cannot establish speech.

### Printing [#397](https://github.com/blisspixel/viewr/issues/397)

1. On Linux and macOS verify the PDF-only notice, cancel without a file,
   then export through the chosen grant. Check the [PQ-PW-11](PRODUCT-QUALITY.md#manual-matrix)
   PDF with `scripts/check_print_pdf.py` and an independent RGB digest.
   Expect a 432 x 288 pt page, a 129.6 pt square at (151.2, 79.2) and the
   central 640 x 640 pixels. Check a denied destination separately.
2. On Windows start a [job monitor](https://learn.microsoft.com/en-us/windows/win32/printdocs/findfirstprinterchangenotification)
   before the [print dialog](https://learn.microsoft.com/en-us/windows/win32/api/commdlg/ns-commdlg-printdlgexw).
   Require zero submissions on Cancel, Apply, unconfirmed geometry changes,
   clipping or uncertain scaling. Record [device offsets and DPI](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-getdevicecaps).
3. With authorization, submit one 100% job on 4 x 6 inch stock. Record
   driver settings, ruler resolution and both measured sides in mm. Report
   each signed difference from 45.72 mm. Keep the zero-gap tile seam check
   separate. Neither PDF bytes nor a spooler receipt measures paper output.

## Experiments outside the candidate

### Color and precision [#406](https://github.com/blisspixel/viewr/issues/406)

First enumerate [surface format and color space pairs](https://docs.rs/wgpu/30.0.2/wgpu/enum.SurfaceColorSpace.html)
using the locked stack. Record selected and available pairs on monitor
changes. Start offscreen with high-precision input before RGBA8 conversion.
Filter linear premultiplied pixels, composite sRGB interface content
separately and apply the display conversion once. Account for doubled
texel storage with RGBA16F inside current byte budgets.

Try SDR Display P3 on Metal, [linear scRGB on DX12](https://learn.microsoft.com/en-us/windows/win32/direct3darticles/high-dynamic-range)
and [Wayland descriptions](https://wayland.freedesktop.org/docs/book/Color.html)
where the compositor agrees. Keep sRGB fallback on ambiguity. Compare the
[display fixtures](PRODUCT-QUALITY.md#display-fidelity) against a reference
for gradients, P3 clipping, transparent edges, fractional zoom, proofing
and A to B to A moves. Record peak memory and p95 zoom and navigation.
Verify gamut, actual panel precision and [extended dynamic range](https://developer.apple.com/videos/play/wwdc2022/110565/)
independently. A screenshot cannot certify the panel.

### JPEG and HEIC [#416](https://github.com/blisspixel/viewr/issues/416) and [#419](https://github.com/blisspixel/viewr/issues/419)

- **JPEG.** Preserve the whole-pixel sizing fix from [#494](https://github.com/blisspixel/viewr/pull/494).
  Compare baseline and progressive encodings of the same synthetic ramps,
  fine detail, grayscale, ICC and rotated scenes at real thumbnail, collage
  and neighbor budgets. [zune-jpeg scaled decoding](https://docs.rs/zune-jpeg/0.5.19/zune_jpeg/struct.JpegDecoder.html#method.decode_scaled_into)
  can replay scans, and [progressive coefficients](https://docs.rs/crate/zune-jpeg/0.5.19/source/src/mcu_prog.rs)
  cost memory even for small output. Compare peak RSS, first and full
  frame times, cancellation and reference pixel error against the
  [existing experiment](PERFORMANCE.md#jpeg-preview-tradeoffs). Stop if
  quality, memory or responsiveness regresses. Keep Compare full resolution
  and preserve full-pixel action guards.
- **HEIC.** Prototype one installed sandbox at a time after design review.
  Pass bounded bytes to the worker, never a source path. On macOS 14.2+
  set [ImageIO allowable types](https://developer.apple.com/documentation/imageio/cgimagesourcesetallowabletypes%28_%3A%29)
  once before decoding. Refuse initialization failure. Select the primary
  image from an in-memory source. On Windows exercise [WIC HEIF](https://learn.microsoft.com/en-us/windows/win32/wic/heif-codec)
  in AppContainer with HEVC available, absent and container-only support.
  Require actual decode of a known synthetic still before advertising the
  capability. Test malformed data, orientation exactly once, ICC and NCLX
  output, memory limits, cancellation and timeout. Stop if the OS codec
  requires broader file or network access or cannot be contained. Leave
  portable defaults alone.

### Dependencies [#235](https://github.com/blisspixel/viewr/issues/235)

Recheck on upstream releases. The locked [egui-wgpu 0.38.1](https://docs.rs/crate/egui-wgpu/0.38.1)
uses wgpu 30 and [epaint 0.38.1](https://docs.rs/crate/epaint/0.38.1)
uses skrifa 0.49. Keep wgpu 31 and skrifa 0.50 out until compatible.
[image 0.25.10](https://docs.rs/crate/image/0.25.10) and
[jxl-oxide 0.12.6](https://docs.rs/crate/jxl-oxide/0.12.6) both use
moxcms 0.8. Move the UI and color groups independently. Inspect duplicate
versions, regenerate both lockfiles and package records, run both audits
and repeat text, surface and color fixtures. Keep the reviewed JXL limits.

### Independent updates [#446](https://github.com/blisspixel/viewr/issues/446)

Run the [offline acceptance matrix](PUBLISHING.md#independent-update-trust-qualification)
with disposable identities before choosing a provider. On refusal, preserve
the working installation and any independently verified metadata advances.
Record the provider, OS build, supported profiles, recovery method and
unresolved cases for each platform. Keep [GitHub release verification](https://docs.github.com/en/code-security/how-tos/secure-your-supply-chain/secure-your-dependencies/verify-release-integrity)
and transport observations separate. Require an independent bootstrap,
counter storage, key recovery and maintained provider on all supported OS
versions before rollout. Use [NIST transition guidance](https://csrc.nist.gov/pubs/ir/8547/final)
when evaluating migration. No production keys or signing are needed here.

### Sensor RAW after 1.0 [#185](https://github.com/blisspixel/viewr/issues/185)

First review the [FlashRaw candidate](https://github.com/ybouane/flashraw/tree/9ddcf126742388078ddd3871a26b3148c78d7115/crates/flashraw),
including transitive licenses and the origin of camera tables. Compare
[format coverage](https://github.com/ybouane/flashraw/blob/9ddcf126742388078ddd3871a26b3148c78d7115/docs/formats.md)
with requested Sony models and compression modes. The maintainer must
approve the license basis before decoder work. Keep labelled embedded
previews in the meantime.

After approval, evaluate the minimum feature set in an isolated worker
using synthetic DNG without a preview, then one documented ARW mode.
Select strict corruption handling, apply limits at open and decode, and
measure total memory including encoded input. Compare orientation, white
balance and reference color. Require cancellation, malformed fixture and
fuzz coverage. Stop if a mode lacks trustworthy test data or exceeds the
worker budget. Never generalize one camera result to an entire family.

## Remaining roadmap work

- Clipboard paste already exists. Before adding touch gestures, test
  accidental activation against pan, pinch, crop and keyboard recovery.
- Keep Spot Heal changes behind synthetic repairs with hidden clean
  references and measured damage outside the mask. Resolve corpus rights
  before extending the tool. Keep [optional local intelligence](LOCAL-INTELLIGENCE.md)
  separate from the shipped viewer.
- For a developer-only Rust task runner, port one read-only check first.
  Compare exit codes and diagnostics on valid and malformed fixtures in CI.
  Keep existing scripts authoritative until parity is independently verified.
