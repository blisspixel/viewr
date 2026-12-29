#!/usr/bin/env bash
# Install published v0.7.4 with its own installer, then update to the candidate
# archive already packaged in target/release-artifacts. No release is published.
#
# This checks the portable Apple Silicon command. It does not register a file
# type, build the application bundle, or record an original-M1 run. The hosted
# macos-latest image is not that receipt.
set -euo pipefail

repo=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
cd "$repo"

os=$(uname -s)
arch=$(uname -m)
[ "$os" = "Darwin" ] || {
  echo "this update check runs on macOS" >&2
  exit 1
}
case "$arch" in
  arm64|aarch64) ;;
  *)
    echo "this update check runs on Apple Silicon ($arch)" >&2
    exit 1
    ;;
esac

candidate_dir="$repo/target/release-artifacts"
candidate_archive="$candidate_dir/viewr-0.8.14-aarch64-apple-darwin.zip"
candidate_binary="$repo/target/release/viewr"
[ -f "$candidate_archive" ] || {
  echo "missing candidate archive: $candidate_archive" >&2
  exit 1
}
[ -f "$candidate_binary" ] || {
  echo "missing candidate binary: $candidate_binary" >&2
  exit 1
}
python -B scripts/release_artifact.py verify "$candidate_archive"

published=$(mktemp -d)
sandbox=$(mktemp -d)
cleanup() {
  rm -rf -- "$published" "$sandbox"
}
trap cleanup EXIT

gh release download v0.7.4 --repo blisspixel/viewr --clobber \
  --pattern 'viewr-0.7.4-aarch64-apple-darwin.zip' \
  --pattern 'viewr-0.7.4-aarch64-apple-darwin.zip.sha256' \
  --pattern 'install.sh' \
  --dir "$published"

published_archive="$published/viewr-0.7.4-aarch64-apple-darwin.zip"
published_installer="$published/install.sh"
gh release verify v0.7.4 --repo blisspixel/viewr
gh release verify-asset v0.7.4 "$published_archive" --repo blisspixel/viewr
gh release verify-asset v0.7.4 "$published_installer" --repo blisspixel/viewr
gh attestation verify "$published_archive" \
  --repo blisspixel/viewr \
  --signer-workflow blisspixel/viewr/.github/workflows/release.yml \
  --source-ref refs/tags/v0.7.4 \
  --deny-self-hosted-runners
gh attestation verify "$published_installer" \
  --repo blisspixel/viewr \
  --signer-workflow blisspixel/viewr/.github/workflows/release.yml \
  --source-ref refs/tags/v0.7.4 \
  --deny-self-hosted-runners
python -B scripts/release_artifact.py verify "$published_archive"

# Read the toolchain identity while rustup can still find its real home.
toolchain=$(rustc -V)
revision=$(git rev-parse HEAD)
export HOME="$sandbox/home"
export VIEWR_INSTALL_ROOT="$sandbox/install"
export VIEWR_BIN_DIR="$sandbox/bin"
export TMPDIR="$sandbox/tmp"
preference_dir="$HOME/Library/Application Support/viewr"
mkdir -p "$preference_dir" "$VIEWR_BIN_DIR" "$TMPDIR"
printf 'name\n' > "$preference_dir/folder-sort"
printf 'dark\n' > "$preference_dir/appearance"
printf 'en\n' > "$preference_dir/language"

file_sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}

# The published installer defaults to the latest stable release. Pass 0.7.4
# so this job still installs that archive after a newer release exists.
VIEWR_VERSION=0.7.4 sh "$published_installer"

published_release="$VIEWR_INSTALL_ROOT/releases/v0.7.4/viewr"
[ -f "$published_release" ] || {
  echo "published install did not write $published_release" >&2
  exit 1
}
published_version=$("$published_release" --version)
[ "$published_version" = "viewr 0.7.4" ]
[ "$(readlink "$VIEWR_BIN_DIR/viewr")" = "$published_release" ]

VIEWR_VERSION=0.8.14 VIEWR_LOCAL_RELEASE="$candidate_dir" sh "$repo/install.sh"

installed_release="$VIEWR_INSTALL_ROOT/releases/v0.8.14/viewr"
installed_version=$("$installed_release" --version)
[ "$installed_version" = "viewr 0.8.14" ]
[ "$(readlink "$VIEWR_BIN_DIR/viewr")" = "$installed_release" ]
retained_version=$("$published_release" --version)
[ "$retained_version" = "viewr 0.7.4" ]

installed_hash=$(file_sha256 "$installed_release")
candidate_hash=$(file_sha256 "$candidate_binary")
if [ "$installed_hash" != "$candidate_hash" ]; then
  printf 'installed binary %s does not match candidate %s\n' "$installed_hash" "$candidate_hash" >&2
  exit 1
fi

[ "$(cat "$preference_dir/folder-sort")" = "name" ]
[ "$(cat "$preference_dir/appearance")" = "dark" ]
[ "$(cat "$preference_dir/language")" = "en" ]

leftovers=$(find "$VIEWR_INSTALL_ROOT" \( -name '.installing-*' -o -name '.backup-*' \) -print)
[ -z "$leftovers" ]
# Launch Services is outside this sandbox, so this is not a file-association
# acceptance check. It only fails if the portable installer starts writing a
# desktop entry or an application bundle.
associations=$(find "$HOME" "$VIEWR_INSTALL_ROOT" \( -name '*.desktop' -o -name '*.app' \) -print)
[ -z "$associations" ]

# A missing optional worker only warns. Require actual IPC via the installed link.
doctor_report=$(unset VIEWR_DECODE_BIN; "$VIEWR_BIN_DIR/viewr" doctor)
grep -Fq 'worker IPC: bounded in-memory probe passed' <<<"$doctor_report"

# Exercise a file decode through the installed command, distinct from
# doctor's in-memory test. The isolated directory has exactly one image.
worker_hash=$(file_sha256 "$installed_release-decode")
[ "$worker_hash" = "$(file_sha256 "$repo/target/release/viewr-decode")" ]
mkdir "$sandbox/input"
fixture="$sandbox/input/receipt.ppm"
printf 'P6\n2 1\n255\n\377\000\000\000\377\000' > "$fixture"
before=$(file_sha256 "$fixture")
probe=$(unset VIEWR_DECODE_BIN; "$VIEWR_BIN_DIR/viewr" benchmark "$sandbox/input")
grep -Eq '^receipt[.]ppm[[:space:]]+2[[:space:]]' <<<"$probe"
[ "$before" = "$(file_sha256 "$fixture")" ]

# Retain the exact tested machine and build in the job log without filenames
# from the host. This checks the CLI and does not exercise a GUI window.
os_version=$(sw_vers -productVersion)
os_build=$(sw_vers -buildVersion)
chip=$(sysctl -n machdep.cpu.brand_string)
archive_hash=$(file_sha256 "$candidate_archive")
printf 'Portable CLI check: commit=%s macOS=%s build=%s arch=%s chip=%s toolchain=%s\n' \
  "$revision" "$os_version" "$os_build" "$arch" \
  "$chip" "$toolchain"
printf 'SHA-256 archive=%s viewer=%s worker=%s\n' \
  "$archive_hash" "$installed_hash" "$worker_hash"
printf 'Installed %s: doctor and bounded IPC passed, 2-pixel PPM decoded unchanged\n' "$installed_version"

# Same-version reinstall stays idempotent.
VIEWR_VERSION=0.8.14 VIEWR_LOCAL_RELEASE="$candidate_dir" sh "$repo/install.sh"
[ "$(readlink "$VIEWR_BIN_DIR/viewr")" = "$installed_release" ]

# Explicit rollback to verified v0.7.4 restores the prior command cleanly.
VIEWR_VERSION=0.7.4 VIEWR_LOCAL_RELEASE="$published" sh "$repo/install.sh"
[ "$(readlink "$VIEWR_BIN_DIR/viewr")" = "$published_release" ]
[ "$("$VIEWR_BIN_DIR/viewr" --version)" = "viewr 0.7.4" ]

# Re-update returns cleanly to the workspace candidate.
VIEWR_VERSION=0.8.14 VIEWR_LOCAL_RELEASE="$candidate_dir" sh "$repo/install.sh"
[ "$(readlink "$VIEWR_BIN_DIR/viewr")" = "$installed_release" ]
[ "$(file_sha256 "$installed_release")" = "$candidate_hash" ]

# Uninstall removes the owned tree and command symlink while preserving preferences.
sh "$repo/install.sh" uninstall
[ ! -e "$VIEWR_INSTALL_ROOT" ]
[ ! -e "$VIEWR_BIN_DIR/viewr" ] && [ ! -L "$VIEWR_BIN_DIR/viewr" ]
[ "$(cat "$preference_dir/folder-sort")" = "name" ]
[ "$(cat "$preference_dir/appearance")" = "dark" ]
[ "$(cat "$preference_dir/language")" = "en" ]

printf '%s\n' "verified macOS Apple Silicon update, reinstall, rollback, and uninstall; preferences unchanged"
