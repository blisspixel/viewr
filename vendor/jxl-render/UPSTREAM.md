# jxl-render local hardening patch

This directory contains the published `jxl-render` 0.12.4 crate used by
`jxl-oxide` 0.12.6. The upstream source is licensed under MIT or Apache-2.0;
both license texts are preserved beside the source. The crates.io package
checksum for the unmodified source archive is
`d34386bfdb6a19b5a30cc9beb4d475d537422c31ae8c39bb69640fcce3fcaf19`.

The local deviations are deliberately narrow:

- `src/lib.rs` bounds `RenderContext::load_frame_header` at `MAX_LOADED_FRAMES`
  (1024) before parsing additional frames so a minimal multi-frame codestream
  cannot exhaust untracked per-frame metadata memory during `JxlImage::read`,
  and checks whether a progressive frame actually references an LF
  frame before indexing the four-entry LF-frame table. A malformed stream can
  legally carry an otherwise-unused out-of-range level, which upstream 0.12.4
  indexed before checking the reference flag and therefore panicked.
- `src/image.rs` publishes `ErrTaken` and notifies render waiters when frame
  composition fails after the shared state has entered `Rendering`. This keeps
  malformed input or allocation failure from stranding later callers in a
  condition-variable wait.
- `src/state.rs` centralizes terminal-state publication and waiter notification in
  one `RenderState` boundary, with an executable regression test proving that an
  error wakes a blocked caller. The crate manifest delegates workspace resolver
  selection to viewr's root manifest.
- Constant-size lane groups in the architecture DCT paths use `as_chunks` so
  the current Clippy warning stays fixed. The groups and their scalar tails are
  unchanged.
- `src/blend.rs` skips compositing a channel whose clipped frame region has zero
  area, while still appending the channel so the output keeps its shape. A
  malformed stream can clip a channel to nothing, and upstream 0.12.4 then
  borrowed a subgrid of the zero-width source grid, which asserts inside
  `jxl-grid`. Because the release profile aborts on panic, that turned one
  hostile JPEG XL file into a terminated viewer.
- `src/vardct/generic/mod.rs` rejects adaptive low-frequency smoothing when the
  three channel buffers do not share one grid, including when `width * height`
  overflows. Upstream 0.12.4 asserts on that mismatch. A chroma-subsampled or
  malformed stream can reach this routine with different channel lengths, and
  a release build would abort the process.
- `src/features/spline.rs` bounds `Spline::get_samples` against empty splines,
  excessive control-point counts (`MAX_SPLINE_CONTROL_POINTS = MAX_SPLINE_SAMPLES / 16`)
  before `get_upsampled_points` allocates, non-finite
  coordinates, non-advancing `f32` steps at large `start_point` values (where
  `prev + 1.0 == prev` loops forever until OOM), and excessive sample counts
  (`MAX_SPLINE_SAMPLES = 1 << 20`) that bypass zero-width `estimate_area`.
  `render_spline` also bounds total splines per frame (`MAX_SPLINES_PER_FRAME`),
  per-spline control points before `Spline::dequant`,
  cumulative samples across splines, non-finite `sigma`/`max_distance`, and
  cumulative pixel-channel evaluations (`MAX_SPLINE_PIXEL_WORK`).

The hosted fuzz inputs that exposed these issues are retained as
`fuzz/corpus/decode_memory/regression-jxl-unused-lf-level`,
`fuzz/corpus/decode_memory/regression-jxl-empty-blend-region`, and
`fuzz/corpus/decode_memory/regression-jxl-lf-channel-lengths`, and all are
replayed by normal integration tests as well as future fuzz runs.

When updating `jxl-oxide`, replace this directory from the matching published
`jxl-render` crate, determine whether upstream now checks the reference flag
before indexing and publishes a terminal state on composition errors, and remove
each local patch that is present upstream. Otherwise reapply those corrections,
update the version and crates.io checksum in this file, diff every source file
against the new published archive, and run the complete offline test, coverage,
dependency, privacy, fuzz, and packaging gates.
