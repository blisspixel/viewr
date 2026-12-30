# viewr documentation

Start with the document that matches the task.

## Using viewr

- [Install and update](INSTALL.md): source builds, immutable v0.8.15
  installer scripts, manual downloads, default-app setup, platform
  integration, and uninstall.
- [Controls](CONTROLS.md): the full keyboard, mouse, and menu shortcut table.
- [Design](DESIGN.md): folder order, full-image collage, editing, Trash and
  Undo, and other interaction rules.
- [Privacy](PRIVACY.md): the local-only product boundary and metadata behavior.
- [Ratings](RATINGS.md): embedded ratings, filters, interoperability, and recovery.
- [Formats](FORMATS.md): supported formats and current format-specific limits.
- [Localization](LOCALIZATION.md): bundled languages, system-locale resolution,
  fallback behavior, and catalog contribution rules.
- [Accessibility](ACCESSIBILITY.md): keyboard behavior, native semantics, and the
  manual release matrix.
- [Product quality](PRODUCT-QUALITY.md): first-time, power-user, admin,
  failure-recovery, and visual-polish matrix plus the candidate-artifact and
  evidence-validation contract for v0.6. Representative hardware evidence is
  still open; the v0.8.15 preview discloses this evidence gap.
- [Performance](PERFORMANCE.md): measured budgets and current evidence.

## Understanding and contributing

- [Architecture](ARCHITECTURE.md): process boundaries, data flow, and ownership.
- [Stack](STACK.md): technology decisions and rejected alternatives.
- [Engineering standards](STANDARDS.md): code, dependency, privacy, and test rules.
- [Verification](VERIFY.md): local and CI checks and what each result proves.
- [Sandbox plan](SANDBOX_PLAN.md): platform confinement profiles and limits.
- [Local intelligence policy](LOCAL-INTELLIGENCE.md): the gate for any optional,
  fully local model capability.
- [Contributing](../CONTRIBUTING.md): contribution workflow and review expectations.

## Planning and release operations

- [Roadmap](ROADMAP.md): the current release dashboard, version update points,
  ordered next steps, completed phases, and explicit non-goals.
- [v0.8.15 release notes](releases/v0.8.15.md) cover the Linux D-Bus
  security update, browsing, Compare and print corrections.
- [v0.8.14 release notes](releases/v0.8.14.md) describe the volume checks
  for Trash, removal after a full frame and more accurate print output.
- [v0.8.13 release notes](releases/v0.8.13.md) cover the Linux D-Bus security
  update and display profile fixes.
- [v0.8.12 release notes](releases/v0.8.12.md) describe the culling and print
  preview, histogram sampling, JPEG prefetch and local timing diagnostics.
- [v0.8.11 release notes](releases/v0.8.11.md) cover the XMP ratings,
  installer, updater, ZIP verification, crop/edit/heal/print, handle-relative
  commit, GPU RGBA16F, loupe, X11 ICC, and Compare-upgrade hardening patch
  now available in the published archives.
- [v0.8.10 release notes](releases/v0.8.10.md) cover the ranged RAW IPC,
  witness, DCF Adobe RGB, opacity, directory watch, reduced preview upgrade,
  Print soft-proofing, and RAW+JPEG pair redirect hardening patch now available
  in the published archives.
- [v0.8.9 release notes](releases/v0.8.9.md) cover the RAW+JPEG pair culling,
  ranged RAW preview IPC, DCF Adobe RGB, prefetch/polling, Print soft-proofing,
  mount-scoped Linux Trash and OpenFile portal, and hardening patch now available
  in the published archives.
- [v0.8.8 release notes](releases/v0.8.8.md) cover the Linux ARM64 archive,
  witness SHA-256, scaled JPEG thumbnail and collage, parsing-hardening, and
  fuzzing patch now available in the published archives.
- [v0.8.7 release notes](releases/v0.8.7.md) cover the expanded camera RAW
  previews, optical culling inspection tools, Horizon Straighten, clipboard
  image paste, lossless JPEG metadata stripping, and burst culling patch now available in the published archives.
- [v0.8.6 release notes](releases/v0.8.6.md) cover the actual-size Print preview,
  Composition Guides, linear-light Resize, and Save As format pill patch now available in the published archives.
- [v0.8.5 release notes](releases/v0.8.5.md) cover the macOS worker, decoder and Compare patch now available in the published archives.
- [v0.8.4 release notes](releases/v0.8.4.md): published security, reliability,
  accessibility, localization, and quality patch notes and explicit preview limits.
- [v0.8.3 release notes](releases/v0.8.3.md): published security, reliability,
  accessibility, localization, and quality patch notes and explicit preview limits.
- [v0.8.2 release notes](releases/v0.8.2.md): published security, concurrency,
  compare-accessibility, and quality patch notes and explicit preview limits.
- [v0.8.1 release notes](releases/v0.8.1.md): published security, two-up
  compare, and quality patch notes and explicit preview limits.
- [v0.8.0 release notes](releases/v0.8.0.md): the release-readiness
  beta notes and explicit preview limits.
- [v0.7.11 release notes](releases/v0.7.11.md): the previous failed-open
  patch and its explicit evidence limits.
- [v0.7.10 release notes](releases/v0.7.10.md): the previous composed-language
  patch, the disclosure and decode corrections, and its explicit evidence limits.
- [v0.7.9 release notes](releases/v0.7.9.md): the previous viewing, collage,
  rating, embedded-preview, Linux-archive, and JPEG XL channel patch and
  its explicit evidence limits.
- [v0.7.8 release notes](releases/v0.7.8.md): the previous missing-format,
  damaged WebP, TIFF, and ICO, JPEG end-marker, version-command, benchmark,
  stable folder order, AppleDouble sidecar, and installer-script patch and
  its explicit evidence limits.
- [v0.7.7 release notes](releases/v0.7.7.md): the previous damaged JPEG, ICO,
  Image Information, CLI help, and Save Path patch and its explicit evidence
  limits.
- [v0.7.6 release notes](releases/v0.7.6.md): the previous transparency,
  local-decode-proof, and installer-uninstall patch and its explicit evidence
  limits.
- [v0.7.5 release notes](releases/v0.7.5.md): the previous copy, open-failure,
  doctor, and Windows path-spelling patch and its explicit evidence limits.
- [v0.7.4 release notes](releases/v0.7.4.md): the previous Linux entry and
  window-loss patch and its explicit evidence limits.
- [v0.7.3 release notes](releases/v0.7.3.md): the previous focused viewer-polish
  patch and its explicit evidence limits.
- [v0.7.2 release notes](releases/v0.7.2.md): the previous launch fallback
  patch.
- [v0.7.1 release notes](releases/v0.7.1.md): the previous rating scan and
  installer recovery patch.
- [v0.7.0 release notes](releases/v0.7.0.md): the accessibility and collage
  preview.
- [v0.6.5 release notes](releases/v0.6.5.md): the earlier shipped-feedback
  patch for page identity, substitution notices, and rating scope.
- [v0.6.4 release notes](releases/v0.6.4.md): the shipped-feedback
  patch for network storage, O(1) playlist indexing, and responsive culling.
- [v0.6.3 release notes](releases/v0.6.3.md): the shipped-feedback
  patch for remaining recovery copy and Image Information.
- [v0.6.2 release notes](releases/v0.6.2.md): the previous shipped-feedback
  patch for folder cull, collage Delete, and catalog-bound localization.
- [v0.6.1 release notes](releases/v0.6.1.md): the shipped-feedback
  patch over the integrated product-quality beta.
- [v0.6.0 release notes](releases/v0.6.0.md): the integrated product-quality beta.
- [v0.5.0 release notes](releases/v0.5.0.md): the closed format-contract
  milestone.
- [v0.4.0 release notes](releases/v0.4.0.md): the file-coherence milestone.
- [v0.3.0 release notes](releases/v0.3.0.md): the display-correct SDR
  milestone.
- [v0.2.0 release notes](releases/v0.2.0.md): the reliability architecture
  milestone.
- [v0.1.5 release notes](releases/v0.1.5.md): the JPEG XL crash fix and folders
  opened from outside the window.
- [v0.1.4 release notes](releases/v0.1.4.md): the monitor-bounded first window.
- [v0.1.3 release notes](releases/v0.1.3.md): the OpenGL presentation fix.
- [v0.1.2 release notes](releases/v0.1.2.md): backend resolution and
  graphics-runtime reporting.
- [v0.1.1 release notes](releases/v0.1.1.md): the launch and command-line fixes
  over the first preview.
- [v0.1.0 release notes](releases/v0.1.0.md): first-preview highlights,
  verification, platform limits, and the known issues that v0.1.1 fixes.
- [Publishing](PUBLISHING.md): public-repository controls, version state policy,
  the repeatable pre-1.0 tag procedure, verification, and the
  stronger 1.0 trust gate.
- [Security policy](../SECURITY.md): supported versions and private reporting.
- [Changelog](../CHANGELOG.md): user-visible changes. Unreleased is the
  current source tree. A version heading is a published tag.

The project overview remains in [README.md](../README.md). Guides describe
the current source tree unless a section is explicitly labeled as proposed,
deferred, or a published preview. Release notes describe the tagged archive.
