# viewr

viewr is a fast, focused, local-only desktop image viewer for Windows, macOS,
and Linux. It opens a file or folder, decodes off the UI thread, presents
through a wgpu canvas with egui chrome, and offers ratings, crop, Spot Heal,
Save As, Trash, and a transient full-image collage. It is not a catalog,
cloud library, account product, or general editor.

`CLAUDE.md` only imports this file. Source, tests, lockfiles, and
`docs/ROADMAP.md` outrank stale prose. The Current position table there is the
active milestone. A tagged preview is not a completed product.

## Layout and seams

`App` is the only mutable UI owner. Put domain policy in the covered module,
not in `app.rs`. Coverage excludes `app.rs`, `gpu.rs`, `sandbox.rs`,
`worker_limit.rs`, and the two `main.rs` files. Agent scratch is gitignored
`.agent/`.

| Concern | Module |
| --- | --- |
| One-result background work | `job` |
| Folder catalog, filter, selection | `playlist` |
| Scan purpose and install disposition | `entry_state` |
| Exclusive-work blockers and wait copy | `current_work` |
| External file and folder changes | `file_coherence` |
| Trash, permanent delete, restore | `curate`, `curation_state` |
| Ratings | `ratings`, `rating_state` |
| Save As | `save_state` |
| Lossless JPEG metadata strip | `jpeg_strip` |
| Crop, heal, resize, composition guides, presentation, decode | `crop_state`, `edit_state`, `guides`, `presentation`, `decode`, `color` |
| Optical culling inspection (histogram, clipping, peaking, loupe) | `inspect` |
| Actual-size print preview and exact-point PDF export | `print_layout`, `print_pdf` |
| Neighbor decode | `prefetch` |
| Full-image collage | `mosaic` |
| Two-up compare | `compare` |
| Keyboard routing | `keyboard_route` |
| Generation and stale-work currency | `work_currency` |
| Visible copy and language catalogs | `locale` |
| Shortcut names, Help and About | `shortcuts` |
| User-run release check | `update_offer` |

An open folder refreshes with `Playlist::reconcile`. Do not install a new
playlist for that path. Default builds stay pure Rust. Do not pass
`--all-features`. New `unsafe` stays in the modules that already document a
Safety contract.

<!-- agent-baseline v1. Shared across repositories. Edit the canonical copy, not this block. -->
## Working agreements

### Start tidy, stop tidy
Work here may come from several agent tools, and sessions can end partway through a task.
- **Check first.** Before new work, run `git fetch --prune`, then check `git worktree list`, local and remote branches, and open PRs. Finish, merge or park leftover work instead of starting a parallel attempt. Squash merges hide merged work from ancestry, so check PR state, not only `git branch --merged`.
- **Checkpoint and hand off.** Commit and push at meaningful checkpoints. Before stopping, leave a short handoff note in the PR or commit message saying what is done and what is next.
- **Keep the tree clean.** Fixtures, scratch scripts, logs and generated output go only in the designated test or temp locations or this repository's gitignored agent scratch directory. Remove scratch artifacts before finishing.
- **Leave no orphans.** Merge promptly, delete merged branches, and close finished PRs and issues. Remove a worktree or branch only once its work is merged or pushed, never with `--force`. Run `git worktree prune` for entries whose directories are gone.
- **Goal state.** One `main` with CI passing. Never leave `main` red or work stranded on a side branch.
- **Ask when unclear.** If it is unclear whether leftover work should be finished, kept or removed, stop and ask instead of guessing.

### Evidence over assertion
- Done means the repository's own checks pass on the exact revision and the evidence matches the claim: a test, a smoke run, a measurement. Say which commands ran and what they showed.
- The author of a change never certifies its own work. Tests you wrote or changed are judged by CI or an independent reviewer, not by your summary.
- Never weaken, skip or delete a check, test or lint rule to get green. Fix the root cause, or stop and report.

### Stay current
- Use the latest stable release of dependencies, toolchains, actions and base images. Pins and lockfiles exist for reproducibility and are bumped by automation; they are never a reason to stay on an old version.
- Never downgrade or pin back to make CI pass. A hold needs a reason, a linked upstream issue and an expiry date, and is tracked as debt.
- Fix security advisories by updating.

### Privacy, spend and CI
- Privacy first: no telemetry, analytics or phone-home code. Network calls only for the product's stated purpose.
- No paid service calls, cloud resources or new spend without the owner's explicit approval. Add a dependency only with a stated need.
- Private repositories run CI only on the self-hosted runners, with no hosted fallback. Public repositories never use self-hosted runners.
- Never cancel CI runs, and never set `cancel-in-progress: true`.

### Writing and attribution
- No AI or tool attribution anywhere: no `Co-authored-by` trailer naming a tool, model or bot, no "Generated with" lines, and no tool names as credit in commits, PRs, issues, release notes, comments or docs.
- No em dashes, en dashes or emoji in anything written to the repository or forge.
- Instruction files name no individuals. Say "the owner" or "the maintainer".
<!-- end agent-baseline v1 -->

## Verify

Toolchain: `rust-toolchain.toml`. Do not restate the version here.

```text
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --all-targets --locked
cargo test --workspace --doc --locked
```

After Python tooling changes: `python -B -m unittest discover -s scripts/tests`.
On a host with `scripts/requirements-quality.txt`, also run `ruff check scripts`
and `ruff format --check scripts`. Logic coverage stays at or above 85 percent.
The coverage command lives only in the `coverage` job of
`.github/workflows/ci.yml`.

## Repository gates

These gates narrow the working agreements for this repository.

- This is a public repository. CI uses GitHub-hosted runners. Do not add a
  self-hosted runner.
- No account, telemetry, advertising, cloud library, or activity history.
- No HTTP or TLS crate. `viewr update` may spawn the system HTTPS tool only
  when the user runs that command. The GUI, doctor, and packaged sandboxes
  stay network-denied.
- No catalog, sidecar, rating database, or on-disk thumbnail library. Ratings
  write 0-to-5 XMP into supported JPEG files. Persisted preferences are
  appearance, folder sort, and language only.
- Do not ship a model runtime. Do not operate on real photos. Use synthetic
  fixtures.
- Commit, push, tag, and publish only when the maintainer asked. The
  checkpoint rule applies after that ask. `main` is protected and linear.
  Land through a squash-merged pull request. Do not force-push.
- Workflow concurrency uses `cancel-in-progress: false` and `queue: max`.
  GitHub Actions stay pinned to full commit SHAs.
- Holds. The blocker is upstream or a product gate, so no calendar expiry is
  invented here. Review the hold when its issue changes.
  - An ordinary fix does not bump `rust-toolchain.toml`, the workspace
    version, or the public installer commands. Installers use immutable
    release assets. A toolchain move is its own reviewed change.
  - wgpu stays on 30 while egui-wgpu 0.38 requires it. #235 stays open for
    wgpu 31. image pins moxcms 0.8, so 0.9 stays out. epaint 0.38 requires
    skrifa 0.49, not 0.50. Dependabot stays patch-only because these 0.x
    minors are breaking.
  - `vendor/jxl-color` and `vendor/jxl-render` stay the reviewed patches.
- #185 needs a license decision before any sensor
  RAW decoder. #202 accepts any Apple Silicon generation. Record the actual
  macOS version and package. Do not backfill untested runtime rows.
- Open an issue before a large behavior, dependency, format, or architecture
  change. Security-sensitive and destructive paths need a fresh-context review
  after the author's own checks.

## Deeper docs

| Task | Read |
| --- | --- |
| Shortcut table | `docs/CONTROLS.md` |
| Collage, Trash, Undo, interaction rules | `docs/DESIGN.md` |
| Jobs, playlist, decode, GPU, ownership | `docs/ARCHITECTURE.md` |
| Why this stack, rejected alternatives | `docs/STACK.md` |
| Format support and decoder limits | `docs/FORMATS.md` |
| JPEG XMP ratings and filters | `docs/RATINGS.md` |
| No-network and metadata rules | `docs/PRIVACY.md` |
| What each check proves | `docs/VERIFY.md` |
| Hardware, accessibility, performance | `docs/PRODUCT-QUALITY.md`, `docs/ACCESSIBILITY.md`, `docs/PERFORMANCE.md` |
| Visible copy and language catalogs | `docs/LOCALIZATION.md` |
| Tags, version, public install links | `docs/PUBLISHING.md` |
| Optional models, not shipped | `docs/LOCAL-INTELLIGENCE.md` |
| Engineering bar | `docs/STANDARDS.md` |
| Vulnerability reports | `SECURITY.md` |
