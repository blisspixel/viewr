# Build and artifact verification

This guide explains what can be verified from source and published release records,
and where the evidence stops. Local verification applies to the exact source,
target, toolchain, dependency lockfiles, build environment, and artifacts used.
Published checksums and attestations add release-record and workflow provenance;
they do not replace source review or platform signing.

## What each check establishes

- A Git commit identifies the source tree you reviewed.
- `rust-toolchain.toml` and committed Cargo lockfiles constrain the compiler and
  Rust dependency graph.
- `cargo deny check` verifies that the resolved dependency graph complies with the
  repository's source, license, advisory, and banned-dependency policy. It does not
  prove that arbitrary source code cannot perform networking.
- The privacy check enforces repository-owned dependency and packaging boundaries
  and keeps narrow source tripwires around the reviewed orchestration and ephemeral
  contracts. Rust behavior tests separately prove that absent logging variables and
  unsupported external-only directives construct no logger.
- A SHA-256 checksum identifies one exact artifact. A checksum match proves that
  two byte sequences match; it does not independently prove which source produced
  those bytes.
- The release-artifact verifier checks the archive's internal manifest, expected
  dual-binary contents, and checksum sidecar.
- The committed third-party license inventory is regenerated from the locked default
  release graph. Its verifier compares every package/version, license assignment,
  and license text while ignoring presentation order, line endings, and repository
  link changes that do not alter the shipped license obligations. Host-sensitive
  license detection is resolved only through checksum-backed source-file
  clarifications in `about.toml`. A Dependabot lockfile update also has to refresh
  `packaging/flatpak/cargo-sources.json`. `python -B scripts/refresh_dependency_records.py`
  rewrites those two records. A Dependabot `pull_request` run receives a read-only
  token and no Actions secrets, and GitHub blocks `pull_request_target` by default
  on public repositories from December 2, 2026
  (https://github.blog/changelog/2026-11-02-pull_request_target-blocked-by-default-december-2).
  `.github/workflows/dependabot-trigger.yml` runs on `pull_request` for those
  lockfile and manifest paths. It checks out nothing and runs no pull request
  script. Its completion starts `.github/workflows/dependabot-records.yml` through
  `workflow_run`. That workflow is the copy on the default branch, and GitHub
  gives `workflow_run` a write token even when the triggering run had none.
  The repository Actions policy for `.github/workflows/dependabot-records.yml`
  allows only `workflow_run`. An allowlist that still names
  `pull_request_target` fails that run at startup before any job is created.
  The records run accepts only a successful triggering run whose actor is
  Dependabot, whose event is `pull_request`, whose head repository is this
  repository, and whose head branch starts with `dependabot/cargo/`. It resolves
  the one open pull request for that commit, checks out the pull request base,
  and overlays only the known lockfiles and manifests. The refresh command is
  the base script. The generation job's token stays read-only. A second job
  does not run the refresh command. It commits the two generated files onto
  that Dependabot commit and pushes them with the job token. The records
  commit is authored as the maintainer, so the Actions app is not a commit
  author on that branch. A push with the job token leaves the new pull request
  runs waiting for approval, and those runs are not what satisfies the
  required checks. The same records run passes the new commit to call-only CI and
  fuzz workflows as an input named pin. The pin must be 40 lowercase hex characters.
  Those workflows have no schedule or workflow dispatch trigger. The normal CI and
  fuzz workflows keep those triggers and check out the commit that triggered them.
  The records caller does not run the update jobs and does not grant an identity
  token. It grants contents read and actions read, passes no secrets, does not grant
  contents write, and keeps cache access read-only. The records run then creates these
  required checks on the new commit from the CI job results:
  `fmt / clippy / test (ubuntu-latest)`,
  `fmt / clippy / test (macos-latest)`,
  `fmt / clippy / test (windows-latest)`,
  `coverage (>= 85% on logic)`,
  `C decoders under default-deny seccomp`, `GUI performance budgets`, and
  `deny + audit (privacy invariant)`. A missing, skipped, or unsuccessful job is
  reported as failure. An approval banner for the duplicate runs can remain. The
  next Dependabot lockfile pull request is the proof that the new commit's required
  checks are reported without a manual approval. A Dependabot GitHub Actions
  update does not match the lockfile path filter, so its required checks still
  come from the normal CI workflow. No workflow in this repository uses
  `pull_request_target`.
- A GitHub artifact attestation binds a published asset digest to the repository and
  workflow identity recorded by GitHub. It does not make an unsigned executable a
  platform-signed application.

### macOS checks on pull requests

A pull request that changes only documentation or platform-neutral code listed
in `scripts/macos_ci_changes.py` skips the two macOS CI jobs. The skipped
`fmt / clippy / test (macos-latest)` check still satisfies the required check.
Every push to `main`, every release run, and a nightly run at 10:30 UTC execute
the full macOS jobs. See [macOS lane](ARCHITECTURE.md#macos-lane).

### Repeating the weekly fuzz sweep

Run `gh workflow run fuzz.yml --ref main -f weekly=true` to exercise corpus
minimization and 600 seconds of fuzzing on each of the four targets.
Check that each minimization step ran and each target printed final stats.
The 35-minute job limit includes setup, compilation and minimization.
[Run 52223709429](https://github.com/blisspixel/viewr/actions/runs/52223709429)
spent up to 13 minutes 25 seconds reaching the fuzz step and exhausted
the old 20-minute limit on all four runners. Ordinary manual runs still
use the 60-second smoke profile and skip minimization.

## 1. Pin the source and toolchain

Record the commit you intend to verify and ensure the repository is not silently
using a different toolchain or dependency graph:

```text
git rev-parse HEAD
git status --short
rustup show active-toolchain
cargo metadata --locked --format-version 1
```

A dirty tree is valid for local development, but its output is not evidence for
the unmodified commit alone. Review and record the diff if local changes are part
of the build.

## 2. Run the local trust and quality gates

Use the commands documented in `docs/INSTALL.md` and `docs/STANDARDS.md`. The core
verification set includes formatting, strict Clippy, tests, coverage, privacy,
dependency policy, advisory checks, and the separate fuzz workspace lockfile.

```text
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --all-targets --locked
cargo test --workspace --doc --locked
cargo build --workspace --all-targets --locked
cargo deny --locked check --hide-inclusion-graph -D warnings -A license-not-encountered -A unmatched-skip -A unnecessary-skip
cargo deny --manifest-path fuzz/Cargo.toml --locked check --hide-inclusion-graph -D warnings
cargo audit -D warnings
cargo about generate about.hbs --workspace --locked --offline --fail --output-file target/THIRD_PARTY_LICENSES.txt
python -B scripts/verify_license_inventory.py THIRD_PARTY_LICENSES.txt target/THIRD_PARTY_LICENSES.txt
pwsh -NoProfile -File scripts/privacy-check.ps1
cargo check --manifest-path fuzz/Cargo.toml --locked
python -B -m unittest discover -s scripts/tests
ruff check scripts
ruff format --check scripts
```

The locally patched `jxl-color` and `jxl-render` crates are workspace members, so
the formatting, Clippy, build, and test commands above execute their behavioral
regression suites rather than relying on source-text patch checks. CI excludes
those dependency packages from the owned-logic coverage denominator, preserving
the same application coverage set and 85 percent threshold used before they became
test members.

Platform package and optional C-decoder checks require their documented local
SDKs or system libraries. A skipped platform check is an evidence gap, not a pass.
The Linux performance job also runs `bash scripts/linux-gui-smoke.sh
target/release/viewr` under a private Xvfb display. A synthetic JPEG is rated
without confirming, then closed by Ctrl+Q and by external X11 destruction.
Both routes must exit cleanly, leave stderr empty, and preserve the JPEG bytes.
The harness waits for the synthetic image's center pixel, then requires the
rating disclosure to cover it before exercising either close route.
The frame uses observed resize dimensions, and the confined Xlib hook admits
only BadDrawable from XPutImage to this window on its own connection.
This catches native-window lifetime defects beyond the pure close-policy tests;
it does not replace human Linux desktop or portal acceptance.
The Windows installer smoke test uses disposable files and mocked downloads. It
checks a clean install, reinstall, and a forced activation failure after the old
directory is moved aside. The failure must restore every prior file byte for byte
and leave no staging or backup directory. It then refuses to uninstall a directory
that contains an unexpected file, and uninstalls the owned directory, a disposable
PATH entry, and a shortcut that opens that `viewr.exe` while leaving an unrelated
shortcut. It does not prove associations or the real user Start Menu.
The Unix installer integration tests use disposable files and mocked downloads.
They check failed release and command activation against the previous installation,
and require an explicit retained-backup path if a simulated filesystem failure
also prevents restoration. These tests run on Linux and macOS CI hosts.
They also reject extra visible or hidden files, linked entries, and modified
ownership markers before replacing a release directory, preserving those bytes.
`install.sh uninstall` removes an owned release, its command symlink, and the
Linux launcher and icon when those are regular files. It leaves an unexpected
file, a command outside the install root, and MIME defaults in place, and it
does not contact the network.
The update jobs install the attested published v0.7.4 archive with that
release's installer, then install the workspace candidate. Linux and macOS pass
`VIEWR_VERSION=0.7.4` because the published installer otherwise selects the
latest stable release. Windows passes `-Version 0.7.4` and retries only a
transient release lookup. All three jobs verify the installed candidate's
binary hash and `viewr doctor`, exercise a same-version reinstall, roll back
explicitly to the verified v0.7.4 archive, re-update to the candidate, and
run explicit uninstall while preserving saved preferences. The Linux job also
checks launcher identity migration in both directions and opt-in `xdg-mime`
registration for PNG and JPEG inside its disposable XDG sandbox while leaving
associations untouched on uninstall. The Windows job exercises isolated PATH
and Start Menu shortcut creation and removal while proving
`HKCU\Software\Classes` stays unchanged. The macOS job checks the portable
Apple Silicon command, preserved preferences, and the retained v0.7.4 tree.
The sandbox must not gain a desktop entry or an application bundle. Launch
Services lives outside that sandbox, so this is not file-association
acceptance. The job covers only the reported macOS build.

The Apple Silicon update job compares both installed executables against
the build, requires the installed link to pass the worker IPC probe and
decodes a disposable two-pixel PPM through the CLI benchmark. It checks
the fixture hash after decoding. Search the job log for `Portable CLI check`
and `SHA-256 archive` to recover the checkout, OS build, chip, toolchain
and tested digests. The App Sandbox build separately requires the signed
bundle's worker IPC probe to pass.

For macOS archives from v0.8.14 onward, the verifier reads the deployment
command in both Mach-O executables. It requires exactly one macOS version
record with the expected minimum, including a complete tool list for
`LC_BUILD_VERSION`. Intel also permits `LC_VERSION_MIN_MACOSX`. The
[verified v0.8.15](PUBLISHING.md#v0815-publication) viewer and worker both declare macOS 11.0 on arm64 and 10.12 on
Intel. These are linker settings. The [runtime matrix](PRODUCT-QUALITY.md#manual-matrix)
tracks launch and display checks separately.

## 3. Build the exact target

Build both workspace binaries from locked dependencies:

```text
cargo build --release --workspace --locked
```

Record the target triple, operating-system image, linker and SDK versions, enabled
features, environment variables that affect compilation, and the commit. These
inputs can change executable bytes even when Rust source and Cargo dependencies
are unchanged.

## 4. Build and verify the release archive

Use the target-specific `scripts/release_artifact.py build` and `verify` commands
in `docs/INSTALL.md`. The builder creates a deterministic archive from the binary
inputs it receives; includes LICENSE, NOTICE, third-party licenses, desktop assets,
the security policy, canonical Markdown, and the bounded PNG interface captures used
by the README; writes an internal manifest; and emits a SHA-256 sidecar. The verifier
then checks those exact bytes, the declared archive structure, and local README links
written in the repository's simple inline Markdown form with repository-relative
destinations.
Reference-style links, Markdown images, and raw HTML destinations are not parsed
and must not be used for the README's portable documentation navigation.

The archive process is deterministic for identical inputs. The repository does
not claim that separate operating-system images or linker versions produce
bit-identical executables.

## 5. Verify a published release

Obtain the archive and checksum only from the canonical GitHub release page. Verify
the sidecar before extraction, then verify GitHub provenance when GitHub CLI 2.49
or newer is available. Older `gh` builds have neither `release verify` nor
`attestation`; on those hosts the sidecar and the archive's internal per-file
manifest are the integrity evidence:

```text
python -B scripts/release_artifact.py verify-published --tag <tag> --repo blisspixel/viewr
```

That single command runs `gh release verify`, downloads all 12 published assets
into a temporary directory, checks the exact 12-asset set, verifies the
SHA-256 sidecars of `install.ps1` and `install.sh`, runs `release_artifact.py`
verification on every archive, and checks both `gh release verify-asset` and
`gh attestation verify` against `release.yml@refs/tags/<tag>` with
`--deny-self-hosted-runners` on every asset. Individual fallback commands stay:

```text
gh release verify <tag> --repo blisspixel/viewr
gh attestation verify <archive> --repo blisspixel/viewr
python scripts/release_artifact.py verify <archive>
```

A matching checksum verifies download integrity relative to that release record.
The attestation identifies the GitHub repository and workflow that produced the
asset. Independent source-to-binary reproduction still requires a documented,
controlled build environment and comparison against the unsigned executable
produced there.

Use the [roadmap](ROADMAP.md) to check representative-hardware acceptance.
Both v0.9 and 1.0 can qualify on a non-publishing candidate. Platform signing
and notarization are optional distribution choices. If a release is published,
the [release checks](PUBLISHING.md#release-verification) still apply in full.

Completed v0.6 representative-hardware records have their own local validation.
One record may contain a failure so the observation is preserved honestly; only
the three-platform gate requires every row to pass or have a reviewed exception:

```text
python -B scripts/product_quality_evidence.py check <platform-record.md>
python -B scripts/product_quality_evidence.py gate docs/release-evidence/product-quality/v0.8.15
```

The gate is deliberately online and byte-bound: GitHub CLI confirms the
successful manual release workflow, branch, and commit, then the validator
downloads that exact run into a fresh temporary directory. It applies the
canonical archive verifier to all four archives, checks the record digests,
binds every retained performance report to both applicable archived executables,
and requires the exact synthetic fixture artifact generated by that run,
including its canonical per-file checksum manifest. A prepopulated local
directory is not accepted as workflow provenance.

PQ-VS-04 also requires the extracted candidate binary to pass the complete GUI
performance harness on each named representative host or session. Retain a new,
path-free JSON report for every execution:

```text
python -B scripts/performance_gate.py --binary <extracted-candidate-binary> --no-xvfb --idle-diagnostics --session-label <session> --report-file docs/release-evidence/product-quality/v0.8.15/performance/<session>.json
```

The report binds its numeric runs and result to the SHA-256 values of both shipped
executables, removes any inherited decoder-worker override, runs private copies,
records measured display or Linux session facts plus the actual wgpu adapter used
by every probe, and refuses to overwrite earlier evidence. The complete
eight-report set is committed beside the platform records. The product-quality
record carries the recomputed worst-case rollup. See [Product
quality](PRODUCT-QUALITY.md) for the exact session labels, archive `bin/` paths,
display procedure, and Linux software-renderer controls.
