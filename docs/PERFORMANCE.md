# Performance

Performance is a tested property, not a hope. This document records what viewr
measures, how the regression gate works, and which claims the evidence does and
does not support.

## Enforced measurements

The explicit `performance-probe` process exercises the real window, renderer,
image loader, folder scanner, neighbor prefetch, and folder-preview path. Normal
viewer launches never collect these measurements.

- **Window ready:** process entry to the first successful frame presentation
  after the window is made visible.
- **First pixel:** process entry to the first successfully presented image frame.
- **Navigation:** the slowest request-to-present interval across distinct sampled
  positions in the folder.
- **Idle redraws:** delivered redraw events during a settled 500 ms observation
  window.
- **Settled filmstrip:** every visible cell has either its bounded GPU thumbnail
  or a terminal placeholder for the current visible-window generation. A corrupt
  optional thumbnail cannot turn a stable viewer into a probe timeout.
- **Peak resident memory:** the process peak resident set after decode, thumbnail,
  and navigation work has settled.
- **Folder scaling:** resident-memory growth between 16-image and 50,000-image
  folders, plus exact bounds on decoded and GPU thumbnail caches.

Separate unit contracts cap the current base GPU image texture at 64 Mi pixels.
RGBA8 therefore uses at most 256 MiB for level zero and about 341 MiB for its
complete mip chain. Sources above the adapter dimension or pixel budget receive an
aspect-preserving preview; full decoded pixels remain available for export. The
preview worker borrows the source buffer to avoid a second full-resolution
RGBA copy. It uses fallible allocations for the bounded output and a table of
horizontal spans and edge weights. The table takes less than 1 MiB and is
reused across rows. The linear-light, alpha-correct area resampling
can be canceled between output rows. The window thread never performs the
resize. Opacity detection (`has_transparency`)
runs once on the decode worker thread and travels with the decoded frame into
both texture upload selection and UI state, avoiding duplicate full-frame alpha
scans on the UI thread.

Single-image neighbor prefetch uses reduced-IDCT JPEG decoding (`1/2`, `3/8`, `1/4`, or
`1/8`) when a neighboring JPEG's full RGBA buffer would occupy at least 32 MiB and a
smaller IDCT scale still covers the current viewport long edge. Stepping onto a
reduced-IDCT neighbor displays it immediately while the foreground full-resolution
decode upgrades it transparently; pixel-exact actions (100% zoom, hold loupe,
exposure clipping, focus peaking, crop, heal, resize, copy, save, print, and
trash) wait for the full-resolution frame. Two-Up Compare keeps full-resolution
neighbor decodes, and smaller JPEGs remain full resolution on prefetch.

Folder coherence polling skips per-tick `read_dir` walks on folders with more
than 256 entries while directory identity and native version (`mtime`/`ctime`)
are unchanged, recounting every 8th tick to catch coarse-timestamp same-tick
mutations.

Full-Image Collage prepares complete, color-correct display images on background
workers and uses the normal mipmapped texture path. It never calls the Folder
Previews thumbnail generator. The current full decode counts first against a
640 MiB retained decoded-pixel budget. Remaining bytes are divided across up
to 11 other group photos, or 12 when the retained current photo is outside the
group; each is capped at 4 Mi pixels and 4096 pixels on either edge. The
current GPU texture is reused when it belongs to the group. Other textures are
uploaded at most one per redraw, so entering the view does not issue one burst of
12 event-loop uploads. At most two collage jobs decode at once. Eligible
single-scan baseline JPEG slots decode at reduced IDCT scale (`<= 1/2`) via
`zune-jpeg`; non-JPEG or fallback slots briefly hold a full image before
reducing it to their retained display size, so process peak memory can exceed
640 MiB while the group loads. A completion that cannot
fit does not evict an already accepted group photo and trigger decode churn.
Collage cache entries are cleared on exit so selecting a photo loads the
full-resolution source. Level-zero mosaic
texture bytes follow the display-image bound, with the documented mip chain
overhead, while an inactive current texture remains available for returning to
single-photo view.

Spot Heal copies at most 4 Mi working pixels and rejects strokes whose raster work
would exceed 16 Mi pixel visits. Candidate matching retains at most 2,048 boundary
samples and eight distinct sources. Median tone estimation uses fixed histograms,
not one heap allocation per candidate. The refresh job keeps only the bounded
working region so it can try another source without retaining a second full image.
The work remains asynchronous and cancellable. A ground-truth repair corpus and
dedicated heal latency gate are tracked in `ROADMAP.md`; the GUI navigation probe
does not claim to measure repair quality or latency.

The probe exercises rating discovery on the same synthetic folder after sampled
navigation. Its path-free JSON record includes preparation, background worker,
result-application, and total wall times in microseconds. The gate rejects a
report without a completed worker scan. The worker still performs the final
source-identity and header-snapshot checks used by ordinary rating discovery.
The explicit probe also sums the worker time spent opening and checking each
source, reading each of two bounded header snapshots, and verifying final
native identity and pathname. These work sums can exceed wall time because
workers run concurrently. The report records the number of measured paths and
the gate requires it to equal the playlist size. Ordinary viewer scans do not
call the per-file timer.
`--rating-scan-diagnostics` prints the ordered stage times for every process
in a multi-run local gate, including a slow outlier hidden by the median.
Alongside the
enforced delivered-redraw count, that record carries fixed diagnostic counts for
non-redraw window events, event-driven egui repaint requests, and scheduled egui
repaints, plus final window-focus and pointer-inside booleans. These fields identify
correlation, not causation, and carry no event payload, coordinate, path, or input.
The harness preserves every completed run in order when `--idle-diagnostics` is
requested and automatically prints the same fixed evidence when completed reports
violate a gate. Normal viewer launches never emit it. The probe has a one-minute
internal deadline, and the outer harness has a 90-second process timeout. A hang
therefore fails with a bounded diagnostic instead of stalling CI. The timeout
diagnostic reports rating-scan progress and elapsed stage times, whether an
egui repaint was still active, and how much of the idle observation remained.

## Local curation timing evidence

Current-image Trash and Undo use native platform services and are not part of the
GUI performance probe. Trash, permanent delete after confirmation, and restore run
through one typed worker. Repeated Delete submissions for fully presented images
enter a bounded application queue, advance immediately, and drain serially through
that worker. This keeps platform Trash receipt capture ordered while removing the
previous wait between one completed move and acceptance of the next. A selected
image must finish presentation before it can enter the queue. Strong
accepted-source comparison and restored rating inspection remain off the event
loop, allowing it to repaint a fixed operation
status and non-mutating view controls while conflicting playlist, edit, and
destructive actions wait. Trash receipt capture lists system Trash once after the
move and binds by original path plus retained object identity, rather than listing
before and after. After a successful removal, surviving neighbor prefetches stay
in memory so advancing to the next image does not cold-decode by default.

When a developer explicitly enables `RUST_LOG=viewr=info` or
`VIEWR_LOG=info`, Undo reports submitted, restored, failed, and total native
restore values from the local monotonic clock. Fixed worker lifecycle records add
only operation category and submitted count. Normal launches remain silent. These
records are not retained and contain no path, filename, receipt identifier, native
identity, or raw platform error. They are local diagnostic evidence, not telemetry
or a cross-platform latency claim. The active restore state makes no percentage,
estimate, or cancellation claim. No Trash or restore latency release budget is
currently claimed.

With the same explicit log setting, one `trash drain` line covers the first
accepted move through reconciliation of the last result and any queue rollback.
An idle queue starts a new run. The log contains only counts and monotonic
elapsed milliseconds. Normal launches collect no timings for this queue.

| Field | Meaning |
| --- | --- |
| `accepted`, `queued`, `peak_pending` | All admitted requests, those admitted behind another move, and the most waiting at once. The active worker is excluded from the last count. |
| `moved`, `failed` | Successful platform results and explicit errors. Success does not guarantee an in-app Undo receipt. |
| `spawn_failed`, `unknown`, `abandoned` | Worker could not start, result missing or mismatched, and waiting requests withdrawn without a worker. An unknown move needs manual inspection. |
| `max_wait_ms`, `total_ms` | Longest wait until dequeue or withdrawal, and elapsed time from first admission through drain, including user pauses. |

The five outcome counts sum to `accepted`. Refusals during loading or at the
queue limit stay outside these counts. A missing terminal line leaves the
outcome unresolved. This measures when the application has reconciled the
platform result. It cannot prove disk flush, frame presentation or Undo identity.

For a single-image Delete, the same log setting also enables a separate
`trash frame` line. The timer starts at entry to the Trash action, after
input dispatch. It stops at renderer presentation of the selected successor
with its full decoded buffer. The worker can finish before or after that frame.

- `first_us` includes the first reduced preview if one appeared.
  `full_us` counts from the same start through the first frame with the
  full decode. They match when the successor goes directly to full detail.
  A RAF uses its embedded preview as the full decode. Neither number measures
  compositor scanout or guarantees that a GPU-limited texture is full size.
- `peak_rgba_bytes` is the largest sampled sum of the current image and
  neighbor cache at dispatch and presented frames through that full decode.
  A shared current buffer counts once. This excludes worker allocations,
  other caches, GPU textures and peaks between samples.
- No line is emitted for an incomplete pair. Advancing again may supersede
  a pending load. Treat a missing record as missing data, never zero latency.
  The line contains no paths, identifiers or wall-clock timestamps.

### Whole-loop rehearsal

For [#447](https://github.com/blisspixel/viewr/issues/447), keep the candidate
fixture artifact unchanged. Generate a separate local corpus once from the
candidate checkout. Use an existing parent directory with a new child name.

```text
cargo run --release --locked -p viewr --example gen_culling_fixtures -- <original>
python -B scripts/check_culling.py baseline <original>
```

The folder has 24 distinct 3600 by 2400 images. Every fourth file is a
synthetic RAF with a baseline JPEG preview and no sensor samples. Each image
has a different upper-left marker. At full RGBA size the JPEGs exceed the
32 MiB neighbor threshold. Save the printed SHA-256 of the ordered file
names and hashes outside the folder. Keep the originals untouched and make
two independent disposable copies. Do not use links or personal photos.
Capture stderr for each run in a separate UTF-8 log outside those folders.

1. Record OS, session, storage type, candidate commit and executable hashes.
   Enable `VIEWR_LOG=info` for both runs. Start with Name order and All.
   Turn on Advance after rating, rate photo 01 four stars and verify 02
   appears. Switch to Unrated and compare 02 and 03. Exit Compare, return
   to All and verify 04 shows the RAF preview label.
2. Start on 04. In the first copy, wait for each move to settle before
   pressing Delete again. In the second copy, press Delete on each fully
   presented photo as soon as eligible. Stop after submitting photo 23
   (20 moves, photos 04 through 23 inclusive) or at the first
   failure. Never use permanent delete. Record observed refusals and verify
   that pending work is distinct from a successful move.
3. Wait for the queue to drain. Record every summary and the elapsed time
   from first Delete to last drain across runs of the worker. Run the
   first check below before Undo. Press U once when available.
   Verify the restored filename and bytes against the
   latest recoverable move. Reopen and check remaining membership, the
   rating on 01 and the restored marker. Preserve missing receipts or
   unavailable native Trash as outcomes. After a successful Undo, run the
   second check below. Restore prior preferences.
4. On a real desktop record key-to-next-frame and full-resolution readiness
   separately, plus peak decoded memory where measurable. Leave unobserved
   fields open. Process RSS is not decoded memory. Do not infer a native
   latency budget from this rehearsal or the virtual GUI gate.

Use the same copy and its cumulative log at both checkpoints. For the
second check, supply the number of the latest move with a known receipt.
Use 23 only if that was the expected restore.

```text
python -B scripts/check_culling.py check <original> <baseline-sha256> <copy> <log> --require-workers --require-frames
python -B scripts/check_culling.py check <original> <baseline-sha256> <copy> <log> --require-workers --require-frames --restored 23
```

Append `--serial` to both commands for the deliberate run. For a rapid
run intended to demonstrate queue pressure, append `--require-backlog`
at both checkpoints instead. This requires worker and frame events and at
least one queued move. A zero millisecond wait can still reflect a queued
move. A zero-queue run remains useful as a rehearsal.

The strict
options require complete worker lifecycles and 20 successor frame pairs.
The checker reports missing receipt counts, the median of each frame time
in whole microseconds, the highest sampled RGBA total, longest drain,
sum of drain durations and restore time. The sum excludes gaps between drains.
Use `queued_drains`, `largest_batch`, `max_first_us` and `max_full_us` to
distinguish bursts and slow frames from the medians. With worker events,
`latest_recoverable` infers the last move with a receipt in the prescribed
04 through 23 order. The restored photo must match it. Record any departure
from that order separately.
For older logs, omit the flags for unavailable evidence. Worker events are
checked whenever present.

The read-only checker requires 20 confirmed moves across one or more
drains, then one successful restore for the second check. Expect zero
queued moves in the serial run. It compares every surviving file with the
originals, allowing only the four-star XMP insertion on 01. Missing
summaries, failed or unknown moves, extra directory entries and unexpected
bytes stop verification. Preserve the observed results even if a check
cannot finish. Timing logs omit identity, so the checks cannot establish
which native receipt was used or when a physical display showed a frame.

### Linux culling on local Btrfs

The [#447 record](https://github.com/blisspixel/viewr/issues/447) covers
two Xvfb rehearsals at [`d828b49`](https://github.com/blisspixel/viewr/commit/d828b49c3486727c36404972eb332563fc0220ec)
on Linux x86-64 with software GL. Both used the 24-file corpus below,
private bind mounts and the [local release binaries](PRODUCT-QUALITY.md#linux-encrypted-fuse-and-pdf-results).
Both exercised rating with auto-advance, Unrated Compare on 02 and 03,
and the RAF preview label on 04. Each Delete waited for the preceding full
frame and matching visible marker. Only the deliberate run also waited for
worker reconciliation. No storage delays were injected.

| Run | Queued / peak pending | Median first / full frame | Longest wait | First Delete to all moves and full frames observed | Undo |
| --- | ---: | ---: | ---: | ---: | ---: |
| Deliberate | 0 / 0 | 77.164 / 712.568 ms | 0 ms | 12.921 s | 124 ms |
| Rapid | 4 / 4 | 116.651 / 1102.385 ms | 4381 ms | 24.640 s | 175 ms |

Each run recorded 20 moves, 20 successor frame pairs, zero missing receipts
and a peak sample of 88,560,000 RGBA bytes. The rapid run included one
five-move drain. Undo restored 23 byte for byte. The other 19 payloads
matched their originals and had relative receipts. Reopening showed 01
with four stars and 23 at full resolution as photo four of five.

In a separate run, 01 moved and the read-only Trash destination refused
02. After permissions were restored and the successor fully presented,
U restored 01 in 190 ms. All 24 originals matched. One earlier attempt
ended before a restore was recorded. This exercises a single refusal.
Repeat with queued work, reverse run order and matched host load before
drawing performance conclusions. The observations include polling delay
and cannot establish physical display latency.

### Linux culling with delayed Trash moves

A local optimized build of `b1d6017edb815037a3744ed25e6fd23655616855`
(same tree as `de7f2d2`) ran in private headless Sway on Linux x86-64 (7.3.10-5-omarchy).
The viewer SHA-256 was
`f6e2ce0348b2484b89855ecd9291903dca1c858046be98c3576bea6aeb3d29a4`
and the worker SHA-256 was
`914b0ccf1ce43427c985397b58b025b44dcd9d3e2c11446258e53dfbae441da9`.
The synthetic corpus digest was
`ff6ff3b8d9ec9b98dd00742b540a834a55e9c70d733a3188a72e4184ccd7e415`.

Each run used an independent copy on a disposable FUSE loopback mount.
A local test filesystem delayed each photo rename into Trash by 1.7 s.
The viewer had no injected delays. Use the procedure above with
`--serial` or `--require-backlog` at both checkpoints. The rapid driver
waited for each full frame log before pressing Delete again.

| Observation | Serial | Rapid |
| --- | ---: | ---: |
| Moves settled / queued / failed | 20 / 0 / 0 | 20 / 18 / 0 |
| Drains / peak pending | 20 / 0 | 2 / 3 |
| Longest wait (ms) | 0 | 10177 |
| Sum of drain durations (ms) | 36587 | 57097 |
| Median first / full frame (ms) | 23.399 / 362.549 | 218.146 / 2156.978 |
| Peak sampled RGBA bytes | 129600000 | 103680000 |
| Undo (ms) | 160 | 2106 |

Both runs recorded 20 frame pairs and all worker receipts. The rapid
run took 57.401 s from starting the key loop through the observed final
drain. The serial run paused after the first move, so its drain sum is
not an end-to-end measurement. Both restored photo 23 exactly. After
reopening, each folder showed five photos with four stars on 01. The
remaining 19 moves had 19 matching Trash records in each run.

Two earlier attempts were interrupted. Their source and Trash directories
together accounted for all 24 names, with 16 and 17 Trash records
respectively. Neither completed the Undo check. The UI showed pending
moves during the rehearsal. Host load varied substantially, including
a 36.7 s full frame on the incomplete 17-move attempt. These results
exercise backlog and recovery under injected storage delay. They cannot
isolate the cost of queueing or establish physical display latency.

### Linux candidate rehearsal for v0.8.14

On the [candidate](PUBLISHING.md#v0814-candidate), the extracted Linux
x86-64 executable had SHA-256
`4a0704017c79d83ac30d53bec6177fc67badf9e07df563e9392a5d57962982bc`.
The synthetic corpus digest was
`ff6ff3b8d9ec9b98dd00742b540a834a55e9c70d733a3188a72e4184ccd7e415`.
Both runs used a private 1280x800 headless Wayland desktop, separate home
Trash locations and fresh copies of the same 24 files. This focused check
rated 01 four stars and stepped to RAF 04 manually. It did not repeat the
Unrated Compare or auto-advance steps.

| Run | Median first frame | Median full decode frame | Sum of drains | Longest drain | Undo |
| --- | ---: | ---: | ---: | ---: | ---: |
| Wait for drain and full frame | 24.148 ms | 472.298 ms | 1856 ms | 169 ms | 75 ms |
| Wait for full frame and check bytes | 24.557 ms | 498.636 ms | 1799 ms | 164 ms | 81 ms |

Each run checked 20 moves against the original bytes in the private Trash.
Both had 20 complete frame pairs, 20 separate successful worker drains,
zero queued requests, zero missing receipts and a peak sample of 118,260,000
RGBA bytes. Undo restored 23 byte for byte. Reopening the second copy showed
23 as photo four of five and Home showed the four-star rating on 01.
Injected input delays and file checks between moves limit burst pressure.
These measurements establish no physical display, backlog or encrypted
volume result.

### Linux candidate rehearsal for v0.8.13

On the [candidate](PUBLISHING.md#v0813-candidate) at
`b22d9d3ab50d9ebbc5dc46d9865e051640a5d560`, two independent copies
passed the checks before Undo, after Undo and after reopening. The viewer
advanced from 01 to 02 on a four-star rating. Unrated Compare showed 02
and 03 of 23. Returning to All showed the embedded preview label on RAF
04. Each run moved 04 through 23 into an isolated Linux Trash, restored
23 byte for byte, and reopened on its marker with five files left. Home
showed 01 with four stars.

| Run | Median to next marker | Median to marker and 18% zoom | First Delete to final marker and drain check | Undo worker |
| --- | ---: | ---: | ---: | ---: |
| Deliberate | 231 ms | 895 ms | 44.58 s | 150 ms |
| As soon as both indicators appeared | 260 ms | 1109 ms | 23.06 s | 215 ms |

These are observations from a busy Linux x86-64 host on Btrfs, using
640x480 Xvfb and software Vulkan. A local harness sent Delete with xdotool
and sampled the screen with ImageMagick. Each interval starts just before
sending the key. The first observation is the expected color marker. The
second requires that marker and the 18% fit readout for 3600x2400 instead
of the preview's 71%. These are polling times and include capture overhead.
They cannot establish exact presentation or decode completion times.
The deliberate run also checked the previous drain and waited 1.5 seconds
before each key. Each median covers 20 transitions. Elapsed time includes
the final observation of 24 and confirmation of all 20 moves in the log.

Both runs logged 20 single-item drains, zero queued, failed, unknown or
abandoned items and zero queue wait. In setup trials, pressing Delete on
a marker alone sometimes produced no move. The file remained present.
The results leave sustained queue pressure, failure recovery, peak decoded
memory and native desktop latency open in [#447](https://github.com/blisspixel/viewr/issues/447).

| Reproduction input | SHA-256 |
| --- | --- |
| Ordered fixture baseline | `ff6ff3b8d9ec9b98dd00742b540a834a55e9c70d733a3188a72e4184ccd7e415` |
| Candidate viewr | `11fb0616e91f228c8d8d04b0fc4c65e74b8677d97b5abf0c2a1ce716104c15d4` |
| Candidate viewr-decode | `af46019c3d6829dfdddea8c977e080b7e36e8991b71047294f9acbe9ccdafef9` |

## CI budgets

The Ubuntu 26.04 GUI performance job builds the locked release workspace and runs
the probe under Xvfb with Mesa's software GPU. The harness creates deterministic
PNGs, hard-links or copies them into temporary corpora, and deletes the entire
temporary workspace on exit. The 1920x1080 timing and folder-scaling corpora run
three times. Window and first-image timings use the slower of the small-folder and
large-folder medians. Navigation and idle redraws use the worst result across all
six timed runs and the cache-stress process. Folder-growth RSS uses the highest
large-folder peak minus the lowest small-folder peak so a noisy small run cannot
hide growth. A separate eight-image 4096x4096 corpus runs once. Each decoded
neighbor is 64 MiB, so retaining five would require 320 MiB; the gate requires real
neighbor retention, exact byte accounting, and eviction to at most four entries
under the 256 MiB budget. This prevents the byte-limit assertion from passing on a
corpus that only exercises the five-entry limit. Cache-stress RSS is retained as a
diagnostic but is not compared with the 768 MiB limit, which applies to the
50,000-file corpus.

| Measurement | Enforced limit |
|---|---:|
| First presented window frame | 3,000 ms |
| First presented image | 5,000 ms |
| Slowest sampled navigation | 500 ms |
| Settled idle redraws in 500 ms | 2 |
| 50,000-file peak resident set | 768 MiB |
| 16-to-50,000-file resident growth | 96 MiB |
| Retained decoded neighbors | 5 |
| Retained decoded-neighbor pixels | 256 MiB |
| Full-image collage group | Up to 12 complete display images, 640 MiB current plus collage cache |
| Retained folder-preview textures | 9 |
| Current base GPU image texture | 64 Mi pixels |

Use `--navigation-diagnostics` to print the slowest navigation in each
process in microseconds, grouped by small folder, large folder and cache
stress in launch order. Budget failures print these values automatically.
Every run must scan the expected number of images. The gate rejects a
folder count that differs between runs before aggregating their timings.
Candidate evidence is checked against raw timings and byte counts before
rounding the summary. A 500,001 microsecond navigation fails even if the
summary displays 500.00 ms.

These limits are deliberately looser than a fast development machine. They are
stable regression tripwires for a shared virtual runner, not universal latency
promises or a substitute for profiling target hardware.

File decode uses extra cores without growing those memory caps. Concurrent file
decodes are `logical_cpus - 1`, at least two and at most six, fed through 64 KiB
buffered readers and direct RGBA expansion for dense RGB8/Luma8 decodes. Within
that same ceiling, background thumbnails and neighbor prefetches may hold at most
`limit - 1` permits so foreground opens keep one reserved slot instead of
queuing behind busy thumbnails; foreground waiters also outrank background
waiters when slots free up. Unidirectional folder navigation expands the
ranked prefetch lookahead from `+3` ahead / `-1` behind to `+4` ahead / `-1`
behind during burst stepping while staying strictly inside the 5-entry /
256 MiB cache ceiling, and retains outgoing photos by window rank so `-1` never
evicts `+1`. Histogram binning runs lazily only while Image Information is open.
Queued or in-flight filmstrip thumbnails cancel cooperatively on folder switches
and when scrolled outside the visible window, and filmstrip scheduling pauses
in fullscreen, collage, and two-up compare. The GUI probe continues to measure
latency and resident set, not core utilization.

## How to reproduce

On Linux:

```text
cargo build --release --workspace --locked
python -B scripts/performance_gate.py --binary target/release/viewr
```

On Windows, pass `--no-xvfb` and use `target/debug/viewr.exe` when console output
is needed from a local developer build. Add `--idle-diagnostics` to print the
fixed per-run attribution above even when the gate is green. Add
`--session-label <label> --report-file <new-path>.json` to retain a path-free,
binary-digest-bound record of every run, the aggregate values, exact enforced
folder growth, sanitized renderer controls, actual wgpu adapter identity, budgets,
and pass or fail state. The harness copies the verified application and decoder
executables into a private directory, runs only those copies, and rejects any
byte change. The lowercase session label must match the report filename stem, and
the command refuses to overwrite an existing report. The normal release GUI
remains a windowed application without a console. A launch, timeout, or parse
failure can occur before a structured report exists; preserve that diagnostic as
a failed quality observation instead of inventing measurements.

Decode-only measurements remain available separately:

```text
cargo run --release --example gen_corpus -- corpus
cargo run --release --example bench_decode -- corpus
```

`bench_decode` reports median decode milliseconds and megapixels per second. It
and the GUI gate are dependency-free beyond the application itself, keeping the
measurement surface small and auditable.

To qualify selected-photo latency under busy filmstrip thumbnails separately
from deterministic `cargo test` correctness assertions:

```text
cargo run --release --locked --example qualify_busy_latency -- [--mode <mode>] [--warmed]
```

This standalone harness generates temporary local JPEGs with distinct visible
color markers and stable IDs. Choose one mode per invocation from `idle`,
`busy_natural`, `busy_held` (default), `fast_abc` and `folder_switch`.
Run each mode again with `--warmed` to read the new JPEGs before navigation.
The harness removes its temporary corpus on exit.

Both probes count a photo only when the renderer draws it in a presented
frame. The busy probe checks the marker in the decoded CPU image associated
with that draw. It does not read back GPU pixels. On a reduced JPEG the
five sample points scale with the marker patch. A correct preview can stop
the first-visible timer. For fast stepping and folder switches the probe
also verifies the full image once held workers have been released.

## Current evidence

On this Windows development host on 2026-12-14 (Vulkan, discrete NVIDIA
GeForce RTX 4090, 6 concurrent file-decode permits, synthetic 3600x2400 marked
JPEGs), `qualify_busy_latency` baselined the unbounded-background gate
(`background_decode_limit = 6`, uninterruptible thumbnails) against the
reserved-slot gate (`background_decode_limit = 5`, 1 reserved foreground slot,
cooperative thumbnail cancellation) on the exact same fixture. All measurements
below are development-host evidence, not a cross-platform latency guarantee.

- **Idle navigation** (`n = 10` uncached steps, filmstrip closed): first-launch
  input-to-first-correct-visible median 223.1 ms (p95/worst 244.8 ms, decode
  median 161.8 ms, input responsiveness median 1.19 ms) at baseline vs 220.3 ms
  median (p95/worst 261.5 ms, decode median 161.0 ms, responsiveness 1.27 ms)
  tuned; warmed OS page cache 224.3 ms median (p95/worst 240.6 ms) at baseline
  vs 250.0 ms median (p95/worst 267.6 ms, decode median 179.8 ms) tuned.
- **Natural busy filmstrip** (`n = 10`, filmstrip open, no artificial hold):
  first-launch p95/worst input-to-first-correct-visible dropped from 463.1 ms
  (median 275.5 ms) to 287.0 ms (median 258.8 ms); warmed p95/worst dropped
  from 468.5 ms (median 301.2 ms) to 292.9 ms (median 278.4 ms).
- **Rendezvous-held busy filmstrip** (`n = 10`, 150 ms hold saturating the
  background lane): first-launch median dropped from 659.1 ms (p95/worst
  698.7 ms, peak RSS 715.5 MiB) to 247.4 ms (p95/worst 299.8 ms, peak RSS
  611.9 MiB); warmed median dropped from 653.6 ms (p95/worst 683.0 ms, peak RSS
  715.8 MiB) to 251.7 ms (p95/worst 289.5 ms, peak RSS 638.8 MiB). All 87
  background thumbnails still completed in both runs, with input responsiveness
  at 1.23-1.24 ms median.
- **Fast A-to-B-to-C navigation** (`n = 5` triplets with B in flight and
  filmstrip held): first-launch median dropped from 628.9 ms (p95/worst
  670.8 ms) to 210.5 ms (p95/worst 226.9 ms); warmed median dropped from
  615.6 ms (p95/worst 635.7 ms) to 225.5 ms (p95/worst 232.1 ms). All 39
  background thumbnails completed, with zero stale, stalled, or wrong-marker
  frames.
- **Folder switch with held Folder A thumbnails** (`n = 1`, overlapping
  `photo-000.jpg` filename with distinct Folder B marker): saturated
  first-launch switch dropped from 646.5 ms (peak RSS 519.9 MiB) to 239.9 ms
  (peak RSS 463.1 MiB); warmed switch measured 239.1 ms (peak RSS 463.1 MiB)
  with 5 of 5 background permits saturated and zero stale or wrong-marker
  frames. Peak active file decodes remained capped at 6 across every run.

On this Windows development host on 2026-12-07, six additional optimized
50,000-image runs built with Rust 1.100.1 and egui 0.38 passed two consecutive
three-run gates with zero late wakes and zero timeouts. Background worker wall
times measured 20.21, 22.33, and 19.15 seconds in the first gate and 18.38,
23.57, and 23.74 seconds in the second gate. Large-folder peak resident set was
337.86 and 337.47 MiB, slowest sampled navigation was 328.65 and 240.72 ms,
settled idle redraws on all six large-folder runs were zero, and cache stress
held four entries at the exact 256.00 MiB budget. These are development-host
measurements, not candidate-bound release evidence.

On this Windows development host on 2026-09-28, the inner-stage probe measured
93.84 seconds of summed final-verification work in a passing 50,000-image run;
the worker's wall time was 23.84 seconds. One repeat hit the 60-second probe
deadline after its 23.92-second worker had completed. That timeout's older
diagnostic did not distinguish a late idle wake from late scan application, so
it is not evidence of a 60-second rating read. The probe now accepts an idle
observation that completed within the deadline even if the next event arrives
late, and its timeout reports completed scan time, idle overdue time, and idle
resets.

The rating-scan path now skips a preliminary pathname metadata read before
reopening the final path without following links. It still checks the reopened
handle's regular-file type, native identity, and version against the retained
source. Six optimized 50,000-image Windows runs passed with worker wall times
from 13.48 to 17.56 seconds. The first three measured 16.65, 17.56, and
15.98 seconds; the second three measured 15.48, 13.48, and 14.55 seconds.
Summed final-verification work ranged from 45.30 to 58.78 seconds. The
development corpus and host match the baseline,
but operating-system cache and other host load can vary between runs. The
intermittent deadline remains under observation; these passes do not prove it
cannot recur.

On this Windows development host on 2026-09-28, an optimized build of the
corrected probe passed one-run and three-run gates on a synthetic 50,000-image
folder. The three large-folder scans took 24.56, 24.67, and 24.81 seconds;
their background workers took 24.51, 24.63, and 24.77 seconds. The maximum
large-folder peak resident set was 329.27 MiB, slowest sampled navigation was
225.91 ms, and settled idle redraws were zero. These are development-build
measurements, not candidate-bound release evidence. They did not reproduce the
intermittent deadline, but now measure the scan the earlier probe omitted.

On this Windows development host on 2026-09-28, the installed, publicly
verified v0.7.0 binary passed one-run and three-run synthetic 50,000-image
gates. The three-run result measured 344.12 MiB large-folder peak resident set,
151.31 ms slowest sampled navigation, zero settled idle redraws, and the exact
256 MiB decoded-cache budget. The intermittent rating-scan deadline was not
reproduced in these runs. The probe at that commit did not start rating
discovery, so those passes do not test the rating-scan deadline. The corrected
development run above supplies initial scan timings.

On the Windows development host on 2026-08-01, the final three-run optimized
GUI probe met every startup, navigation, memory, folder-scaling, cache,
and idle budget after full accepted-source comparisons were confined to background
work: 866.91 ms median first frame, 918.70 ms median first image, 74.57 ms slowest
sampled navigation, 253.76 MiB small-folder peak resident set, 277.88 MiB large-folder peak
resident set, four decoded cache entries at the exact 256 MiB byte budget, and at
most one delivered redraw in every measured idle window. All completed idle
windows reported zero non-redraw events, zero event-driven repaint requests, and
zero scheduled egui repaints. The synthetic 50,000-image folder included the
folder corpus, but source inspection shows that the probe did not start rating
discovery or apply a rating filter. Its ratings-related acceptance claim is
withdrawn; the measured startup, navigation, memory, cache, and idle values
remain the record of that run.

The probe now treats an outstanding egui repaint deadline as unsettled UI work. A
500 ms idle observation starts or restarts only after delayed hover and activation
work is quiet. This preserves the limit of two delivered redraws and the existing
hard timeout. It does not hide a continuous repaint loop: one prevents the idle
window from settling and fails at the deadline.

A controlled Windows release run reproduced elevated redraws during initial window
activation and exposed an outstanding egui repaint deadline as the missing settled
state. After the probe began waiting for that deadline to become quiet, every
focused and pointer-inside window completed at zero or one measured redraw without
changing application scheduling or weakening the limit of two.

The last audited maintenance baseline passed its release-mode Ubuntu performance
job in [CI run 32419502385](https://github.com/blisspixel/viewr/actions/runs/32419502385)
on 2026-08-20 at commit `8cbe724`: 108.94 ms first window, 257.93 ms first pixel,
199.20 ms slowest sampled navigation, zero settled idle redraws, 313.16 MiB
small-folder peak resident set, 329.70 MiB large-folder peak resident set, 50,000
images, and four decoded cache entries at the exact 256 MiB byte budget. It proves
the regression budgets under the documented Ubuntu, Xvfb, and software-GPU
environment. The README badge and GitHub branch page are the live status. This
immutable baseline does not replace the open target-hardware checks for Windows,
macOS, representative Linux desktops, mixed-DPI displays, or profiled monitors.
The CI software-GL presentation probe also parses the exact performance report
schema and accepts success only when viewr's measured adapter is an identified
OpenGL software renderer, rather than trusting the ambient environment alone.

### RGB conversion and large PNG navigation

The [hosted run on f0a31e5](https://github.com/blisspixel/viewr/actions/runs/52792228632/job/163408155253)
failed the 500 ms limit on cache stress at 500,586 microseconds. The
largest ordinary sample was 186,522 microseconds. The 4096 x 4096 RGB
stress images require over 16 million pixel expansions apiece. The
decoder now batches these writes in a 4 KiB scratch buffer.

Local Linux x86-64 release builds ran the default gate in private
1280 x 800 Xvfb sessions with software rendering. Each cell is the
worst navigation sample in milliseconds for that corpus.

| Build and backend | Small | 50,000 files | Cache stress |
| --- | ---: | ---: | ---: |
| f0a31e5, GL | 89.95 | 105.24 | 181.55 |
| Batched, GL | 80.63 | 89.49 | 144.12 |
| f0a31e5, Vulkan | 75.37 | 83.09 | 151.89 |
| Batched, Vulkan | 74.20 | 85.35 | 139.29 |

All four runs passed with zero idle redraws. The local runs did not
reproduce the hosted outlier. Host load varied, so these observations
cannot isolate a cause or establish a general speedup.

### RAW + JPEG indexing in large folders

With pairing off (the default), opening or updating a folder no longer
groups filenames by parent and stem. Turning pairing on now pays that
cost. Duplicate JPEG or RAW stems still prevent a match.

| In-memory operation, median ms | Before (6a9707f) | On-demand indexing |
| --- | ---: | ---: |
| Construct playlist, pairing off | 16.40 | 0.95 |
| Remove JPEG, pairing off | 17.30 | 4.00 |
| Reinsert JPEG, pairing off | 14.67 | 0.10 |
| Enable pairing after construction | 1.01 | 14.33 |
| Remove JPEG, pairing on | 22.99 | 17.38 |
| Reinsert JPEG, pairing on | 18.85 | 13.99 |

This local Linux x86-64 microbenchmark compiled the playlist methods
from both revisions together with Rust optimization level 3 and thin LTO.
It alternated their order for two warmups and 11 measured runs per mode.
Each run started with 25,000 adjacent JPEG and RAF pairs, selected the
JPEG at index 24,998, applied the setting, removed that JPEG and inserted
it again. With pairing on, the hidden count went from 25,000 to 24,999
and back. Timings exclude input cloning, scanning, file operations,
decoding and drawing. They measure playlist work only. The GUI budget
still applies to the worst navigation sample.

### Large-folder Compare lookups

A local Linux release-build microbenchmark on a Ryzen 7 7840U measured the
playlist operations used by Compare before and after [#463](https://github.com/blisspixel/viewr/pull/463).
The test used 25,000 alternating JPEG and RAF pairs with matching stems,
no ratings, no filter and the selection at index 49,998.

| Pair RAW + JPEG | Before (830340a) | After (#463) |
| --- | ---: | ---: |
| Off | 18.49 ms | 72 ns |
| On | 22.00 ms | 150 ns |

Each value is the median of 11 batches of 100 iterations divided by 100.
Each iteration queried catalog position, rated count and the selected file's
RAW twin, then located indices 49,996 and 49,998 in the visible list and
read their ratings. The old path copied the list and searched for ratings
by path. The new path borrows the list, reads ratings by index and uses
counts and pairing information prepared when the list changes.

Repeated lookups use warm data. These numbers exclude building and updating
the list, disk I/O, decoding, UI layout and rendering. Use the performance
probe and whole-loop rehearsal above to measure interactive behavior.

## Decode reference

Historical release measurements on the same development class of machine used
the pure-Rust decoders:

| Image | Pixels | Median decode |
|---|---:|---:|
| 1920x1080 JPEG | 2.1 MP | about 7 ms |
| 1920x1080 PNG | 2.1 MP | about 8 ms |
| 4000x3000 JPEG | 12 MP | about 38 ms |
| 4000x3000 PNG | 12 MP | about 36 ms |
| 8000x6000 PNG | 48 MP | about 131 ms |

Prefetched navigation can avoid decode latency entirely. A cold cache miss still
depends on storage, decoder, image dimensions, GPU initialization, display stack,
and host load, so viewr does not turn these reference numbers into a blanket
"instant" guarantee.

Focused unit tests cover the immediate reverse decision and shared cache identity.
If the requested pristine source frame is still presented, the runtime path
cancels the abandoned generation and settles without another decode or texture
upload. After a move within two positions completes, the just-left pristine decode
can share its allocation with the existing LRU; its RGBA length still counts
against the same entry and 256 MiB limits. Larger jumps, derived edit results,
animation playback frames, explicit-Reload state, and over-budget or evicted
images use the normal loading path. This is not a measured end-to-end latency
claim.

Save As borrows RGBA pixels directly for alpha-capable encoders. Formats that
require RGB allocate one fallible output buffer rather than cloning RGBA first.
Animated images have independent 256 MiB and 1,000-frame caps and exist only for
the current image.

### JPEG preview tradeoffs

The JPEG marker walk keeps buffered bytes when skipping segments. Run
`cargo test --locked -p viewr --lib speculative_jpeg_reads` to check the
underlying byte count for both scaled and full decoding. This guards
against reloading a buffer per marker. It does not measure elapsed time
or address the fine-detail losses below.

To compare [display-size JPEG decoding](https://github.com/blisspixel/viewr/issues/416)
with full decoding, run this test in a POSIX shell. It creates temporary synthetic JPEGs
with gradients, a repeating blue-channel pattern and a fine-detail chart.
Ordinary test runs exercise 320x208 and 321x208. The opt-in run adds three
larger gradients and a 6000x4000 chart. For each pair the test also reports
the 95th and 99th percentiles and maximum absolute RGB channel error. These
pool the three color channels and exclude alpha.

The same test compares a scanline experiment on generated, untagged
RGB inputs whenever the target is smaller than the source. It asks the
existing JPEG decoder for full-resolution rows, accumulates their
fractional pixel coverage in linear light and checks every result against
the full decoded resize, including alpha. Each timed row experiment
reports its median in-memory decode plus resize time. The two background
loaders report file load and resize medians separately. The streaming
measurement excludes file reads and viewer preflight. Compare those
numbers with that difference in mind.

The experimental output uses four bytes per target pixel. Row storage
is three bytes per source column and sixteen bytes per target column.
These counts exclude decoder internals, encoded input and comparison
buffers. They do not measure process peak memory. This code runs only in
tests. A viewer path would also need cancellation, source verification,
bounded allocations, orientation, color profiles and broader JPEG coverage.

To inspect the reference and reduced results at matching dimensions, add
`VIEWR_TEST_JPEG_PAIRS=1` to the command. This retains lossless PNG pairs
in a new temporary directory and prints its location. Delete the directory
when finished. The viewer itself creates no comparison files.

```sh
VIEWR_TEST_JPEG_BENCH=1 cargo test --release --locked -p viewr --lib jpeg_background_paths -- --nocapture
```

In the Linux x86-64 Ryzen 7 7840U run at `6051b665cdc479620daf3e9011e27a2bbc41f9cf`,
all 15 scanline reductions matched the full reference byte for byte.
The 6000 x 4000 detail chart gave these medians over five iterations.
Each column is timed separately in milliseconds.

| Target | Full file decode | Full resize | Scaled file decode | Scaled resize | In-memory scanlines with resize |
| --- | ---: | ---: | ---: | ---: | ---: |
| Area reference (72 x 48) | 186.17 | 79.71 | 55.74 | 1.53 | 126.43 |
| Collage (2508 x 1672) | 186.17 | 317.15 | 100.31 | 250.97 | 334.20 |
| Neighbor (1920 x 1280) | 186.17 | 301.70 | 96.38 | 143.62 | 295.06 |

The 72 px row uses the same linear-light area filter as the larger rows.
The filmstrip uses a box reduction followed by Triangle resizing when needed.
Measure it separately using the worker comparison below. Collage warrants
a matched file-to-preview comparison on a quieter host before considering
a change. Test decoder working memory separately, including progressive
inputs, before claiming a peak-memory improvement.

#### Filmstrip file-to-thumbnail comparison

The test below times each file open through the final 72 px thumbnail,
including preflight and resize. Its control changes only the decode hint.
Each path warms up once. Six measured pairs alternate which path goes
first. The test checks repeated pixels and requires byte identity on full
fallback. It excludes scheduling, GPU upload and display time.

```sh
VIEWR_TEST_JPEG_BENCH=1 cargo test --release --locked -p viewr --lib jpeg_filmstrip_paths -- --nocapture
```

On Linux with `/usr/bin/jpegtran` installed, optionally add
`VIEWR_TEST_JPEGTRAN=1` to the same command. This converts the synthetic
detail chart to progressive scans before timing and verifies full fallback.
The viewer and the default tests never invoke this tool.

Local release-profile results on Linux x86-64, with libjpeg-turbo 3.2.1
for the optional conversion. Times are medians in milliseconds. Error
columns pool absolute RGB channel differences in the 72 x 48 output.

| Input | Full | Hinted | Mean | p95 | p99 | Max |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Detail 6000x4000 | 285.73 | 77.57 | 0.267 | 1 | 3 | 6 |
| Gradient 6000x4000 | 342.54 | 119.81 | 0.481 | 1 | 2 | 9 |
| Progressive detail 6000x4000 | 429.46 | 457.75 | 0 | 0 | 0 | 0 |
| Detail 6001x4000 | 287.36 | 313.68 | 0 | 0 | 0 | 0 |

Both aligned baseline inputs benefited from scaled decoding. The progressive
and unaligned cases fell back to full decoding with identical thumbnails.
These timings vary with host load. The small errors here apply to the
filmstrip filter only. The larger collage and neighbor errors below still
warrant separate investigation.

#### Background decode measurements

On Linux x86-64 with a Ryzen 7 7840U, each cell below reports median load
time and decoded RGBA size in decimal MB. Each loader ran once to warm up and
five more times for timing. The thumbnail hint requests 144 px for a 72 px
box, collage allows 4096 px and 4,194,304 pixels, and neighbor prefetch
targets a 1920 px viewport.

| Source | Full | Thumbnail | Collage | Neighbor |
| --- | ---: | ---: | ---: | ---: |
| 6000x4000 | 328 ms / 96 MB | 133 ms / 1.5 MB | 303 ms / 24 MB | 188 ms / 13.5 MB |
| 9552x6368 | 878 ms / 243.31 MB | 363 ms / 3.80 MB | 615 ms / 34.22 MB | 563 ms / 15.21 MB |
| 6001x4000 | 406 ms / 96.02 MB | 423 ms / 96.02 MB | 356 ms / 96.02 MB | 368 ms / 96.02 MB |

The 6001x4000 source failed the 16-pixel alignment check. All 15 timed
hinted loads of this file fell back to full resolution. The last output of
each path matched the reference byte for byte. All 30 hinted loads of the
two aligned files decoded at reduced resolution.

For a consistent comparison, the test separately resizes both outputs to
the same bounds using the viewer's linear-light area filter. Mean absolute
RGB error in 8-bit levels for the 72 px area reference, collage and neighbor was
5.31, 2.68 and 2.96 at 6000x4000, and 5.27, 2.53 and 4.32 at 9552x6368.
A repeat on Linux after the [decoder patch update](https://github.com/blisspixel/viewr/pull/474)
at `1aa18fdf40b45837a580a0af33d7e4dfdfa0deb8` with zune-jpeg 0.5.19
and zune-core 0.5.6 reproduced the same six errors to two decimal places,
RGBA sizes and all 15 full-resolution fallbacks. Median full and neighbor
loads on this busy host were 708 and 341 ms at 6000x4000, and 1627 and
846 ms at 9552x6368. The runs used different host loads, so they cannot
isolate a timing change from the dependency update.

The 6000x4000 fine-detail chart includes checkerboards, slanted stripes
and alternating colors with widths of 1, 2, 4 and 8 pixels. A Linux x86-64
release-profile run during [#482](https://github.com/blisspixel/viewr/pull/482)
retained 42 PNGs for 21 comparisons across all sizes. On the large chart,
all 15 hinted loads used reduced decoding. The full buffer was 96 MB.

| Path | Retained RGBA (MB) | Mean absolute error | p95 | p99 | Max |
| --- | ---: | ---: | ---: | ---: | ---: |
| 72 px area reference | 1.5 | 21.573 | 51 | 51 | 51 |
| Collage | 24 | 9.136 | 51 | 56 | 64 |
| Neighbor | 13.5 | 18.223 | 55 | 71 | 102 |

The neighbor's 99th percentile rose from 24 on the gradient to 71 on
the chart. Use the full image for fine-detail decisions. Keep the full
upgrade and check real viewing conditions before extending this optimization.
This deliberately repetitive synthetic chart is a stress case. The run
shared a busy host with builds and supplies no latency budget.

For [#416](https://github.com/blisspixel/viewr/issues/416), the reference
[SSIMULACRA 2 implementation](https://github.com/libjxl/libjxl/tree/5a7da83447212fe4900fc29ce97430b881caa67e/tools)
from libjxl 0.13.0 was built outside the repository. Each of the 21 pairs
was scored with the full-decode resize first and the hinted resize second.
The camera-size scores below use the same comparison sizes as the error
measurements. Higher scores indicate closer agreement with the reference.

| Chart | 72 px area reference | Collage | Neighbor |
| --- | ---: | ---: | ---: |
| Gradient 6000x4000 | 82.63 | 87.25 | 86.22 |
| Gradient 9552x6368 | 83.10 | 87.25 | 82.17 |
| Gradient 6001x4000 | 100.00 | 100.00 | 100.00 |
| Fine detail 6000x4000 | 54.81 | -19.55 | -35.98 |

All three unaligned large-image comparisons scored 100 after falling back
to the full decode. The negative scores on the aligned detail chart show
a substantial difference even at the intended display size. Avoid treating
a reduced preview as equivalent to full detail. Keep first-open, inspection
and export on full decoding. Investigate aliasing before expanding scaling.

These are warm background loads with no UI or competing decode jobs.
Host load varies, so small timing differences are inconclusive. The sizes
exclude temporary buffers, later resizing and GPU storage. The filter
isolates decoder differences and does not reproduce the filmstrip or GPU
renderer. Real storage latency, burst behavior and time to full-resolution
detail still require a culling rehearsal.

## Known limits

- Xvfb and a software GPU make the CI test reproducible but do not represent
  platform compositor or discrete-GPU performance.
- Peak resident set is a process-level high-water mark, not a heap allocation
  profile. The separate small and large processes make folder-growth comparison
  useful while avoiding accumulated state from an earlier run.
- Process resident set does not reliably report dedicated GPU memory. The exact
  texture-shape contract bounds viewr's allocation, but target-hardware GPU traces
  remain part of release acceptance.
- The automated GUI timing probe does not enter Full-Image Collage. Pure collage,
  admission, texture-reuse, and accessibility tests enforce its structural
  bounds. The Windows UI Automation smoke steps Up from four photos to nine
  and then twelve, and waits for all twelve synthetic 6000 by 4000 photos at
  that densest level before Right, Page Down, and Down. It does
  not measure peak memory or representative-GPU latency; PQ-PW-08 remains the
  candidate-binary interaction and visual gate on representative hardware.
- Manual cold-launch and interaction checks on Windows, macOS, and representative
  Linux desktops remain release acceptance work.
