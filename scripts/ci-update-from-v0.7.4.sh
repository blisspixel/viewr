#!/usr/bin/env bash
# Install published v0.7.4 with its own installer, then update to the candidate
# archive already packaged in target/release-artifacts. No release is published.
set -euo pipefail

repo=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
cd "$repo"

candidate_dir="$repo/target/release-artifacts"
candidate_archive="$candidate_dir/viewr-0.7.11-x86_64-unknown-linux-gnu.zip"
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
  --pattern 'viewr-0.7.4-x86_64-unknown-linux-gnu.zip' \
  --pattern 'viewr-0.7.4-x86_64-unknown-linux-gnu.zip.sha256' \
  --pattern 'install.sh' \
  --dir "$published"

published_archive="$published/viewr-0.7.4-x86_64-unknown-linux-gnu.zip"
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

export HOME="$sandbox/home"
export XDG_CONFIG_HOME="$HOME/.config"
export XDG_DATA_HOME="$HOME/.local/share"
export VIEWR_INSTALL_ROOT="$sandbox/install"
export VIEWR_BIN_DIR="$sandbox/bin"
export TMPDIR="$sandbox/tmp"
mkdir -p "$HOME" "$XDG_CONFIG_HOME/viewr" "$VIEWR_BIN_DIR" "$TMPDIR"
unset DISPLAY || true
unset WAYLAND_DISPLAY || true

printf 'name\n' > "$XDG_CONFIG_HOME/viewr/folder-sort"
printf 'dark\n' > "$XDG_CONFIG_HOME/viewr/appearance"
printf 'en\n' > "$XDG_CONFIG_HOME/viewr/language"
cat > "$XDG_CONFIG_HOME/mimeapps.list" <<'EOF'
[Default Applications]
image/png=org.example.image.desktop
image/webp=org.example.image.desktop
EOF
# xdg-mime keeps a default only when that desktop file's Exec target exists
# as a file. The name "true" is a shell builtin, so the lookup treats it as
# missing and reads mimeinfo.cache instead. update-desktop-database then lists
# the installed viewr entry first, and the query changes even though
# mimeapps.list was not rewritten. An absolute target keeps this association.
[ -x /usr/bin/true ] || {
  echo "PNG default probe needs an executable /usr/bin/true" >&2
  exit 1
}
mkdir -p "$XDG_DATA_HOME/applications"
cat > "$XDG_DATA_HOME/applications/org.example.image.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Example Image
Exec=/usr/bin/true
MimeType=image/png;image/webp;
EOF

mime_query() {
  set +e
  output=$(xdg-mime query default image/png 2>&1)
  status=$?
  set -e
  printf '%s\n%s\n' "$status" "$output"
}
mime_before=$(mime_query)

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

old_desktop="$XDG_DATA_HOME/applications/com.github.blisspixel.viewr.desktop"
new_desktop="$XDG_DATA_HOME/applications/io.github.blisspixel.viewr.desktop"
old_icon="$XDG_DATA_HOME/icons/hicolor/scalable/apps/com.github.blisspixel.viewr.svg"
new_icon="$XDG_DATA_HOME/icons/hicolor/scalable/apps/io.github.blisspixel.viewr.svg"
[ -f "$old_desktop" ] || { echo "published install did not write $old_desktop" >&2; exit 1; }
[ -f "$old_icon" ] || { echo "published install did not write $old_icon" >&2; exit 1; }
[ ! -e "$new_desktop" ] || { echo "published install wrote $new_desktop" >&2; exit 1; }
[ ! -e "$new_icon" ] || { echo "published install wrote $new_icon" >&2; exit 1; }

VIEWR_VERSION=0.7.11 VIEWR_LOCAL_RELEASE="$candidate_dir" sh "$repo/install.sh"

[ -f "$new_desktop" ] || { echo "candidate install did not write $new_desktop" >&2; exit 1; }
[ -f "$new_icon" ] || { echo "candidate install did not write $new_icon" >&2; exit 1; }
[ ! -e "$old_desktop" ] || { echo "candidate install left $old_desktop" >&2; exit 1; }
[ ! -e "$old_icon" ] || { echo "candidate install left $old_icon" >&2; exit 1; }

installed_version=$("$VIEWR_INSTALL_ROOT/releases/v0.7.11/viewr" --version)
[ "$installed_version" = "viewr 0.7.11" ]
[ "$(readlink "$VIEWR_BIN_DIR/viewr")" = "$VIEWR_INSTALL_ROOT/releases/v0.7.11/viewr" ]
retained_version=$("$published_release" --version)
[ "$retained_version" = "viewr 0.7.4" ]

installed_hash=$(sha256sum "$VIEWR_INSTALL_ROOT/releases/v0.7.11/viewr" | awk '{print $1}')
candidate_hash=$(sha256sum "$candidate_binary" | awk '{print $1}')
if [ "$installed_hash" != "$candidate_hash" ]; then
  printf 'installed binary %s does not match candidate %s\n' "$installed_hash" "$candidate_hash" >&2
  exit 1
fi

[ "$(cat "$XDG_CONFIG_HOME/viewr/folder-sort")" = "name" ]
[ "$(cat "$XDG_CONFIG_HOME/viewr/appearance")" = "dark" ]
[ "$(cat "$XDG_CONFIG_HOME/viewr/language")" = "en" ]

leftovers=$(find "$VIEWR_INSTALL_ROOT" \( -name '.installing-*' -o -name '.backup-*' \) -print)
[ -z "$leftovers" ]

mime_after=$(mime_query)
if [ "$mime_before" != "$mime_after" ]; then
  printf 'image/png default changed\nbefore:\n%s\nafter:\n%s\n' "$mime_before" "$mime_after" >&2
  exit 1
fi

"$VIEWR_BIN_DIR/viewr" doctor >/dev/null

# Same-version reinstall stays idempotent and keeps launcher identity intact.
VIEWR_VERSION=0.7.11 VIEWR_LOCAL_RELEASE="$candidate_dir" sh "$repo/install.sh"
[ "$(readlink "$VIEWR_BIN_DIR/viewr")" = "$VIEWR_INSTALL_ROOT/releases/v0.7.11/viewr" ]
[ -f "$new_desktop" ] && [ -f "$new_icon" ]
[ ! -e "$old_desktop" ] && [ ! -e "$old_icon" ]

# Explicit rollback to verified v0.7.4 restores the prior command and desktop identity.
VIEWR_VERSION=0.7.4 VIEWR_LOCAL_RELEASE="$published" sh "$repo/install.sh"
[ "$(readlink "$VIEWR_BIN_DIR/viewr")" = "$published_release" ]
[ "$("$VIEWR_BIN_DIR/viewr" --version)" = "viewr 0.7.4" ]
[ -f "$old_desktop" ] && [ -f "$old_icon" ]
[ ! -e "$new_desktop" ] && [ ! -e "$new_icon" ]
mime_after_rollback=$(mime_query)
[ "$mime_before" = "$mime_after_rollback" ]

# Re-updating returns cleanly to the workspace candidate and its desktop identity.
VIEWR_VERSION=0.7.11 VIEWR_LOCAL_RELEASE="$candidate_dir" sh "$repo/install.sh"
[ "$(readlink "$VIEWR_BIN_DIR/viewr")" = "$VIEWR_INSTALL_ROOT/releases/v0.7.11/viewr" ]
[ -f "$new_desktop" ] && [ -f "$new_icon" ]
[ ! -e "$old_desktop" ] && [ ! -e "$old_icon" ]
grep -Fqx "Icon=io.github.blisspixel.viewr" "$new_desktop"
grep -Fqx "StartupWMClass=io.github.blisspixel.viewr" "$new_desktop"

# Opt-in file association binds only the formats explicitly requested in the sandbox.
export PATH="$VIEWR_BIN_DIR:$PATH"
xdg-mime default io.github.blisspixel.viewr.desktop image/png
xdg-mime default io.github.blisspixel.viewr.desktop image/jpeg
png_default=$(xdg-mime query default image/png)
[ "$png_default" = "io.github.blisspixel.viewr.desktop" ] || {
  echo "unexpected image/png default after opt-in: $png_default" >&2
  exit 1
}
jpeg_default=$(xdg-mime query default image/jpeg)
[ "$jpeg_default" = "io.github.blisspixel.viewr.desktop" ] || {
  echo "unexpected image/jpeg default after opt-in: $jpeg_default" >&2
  exit 1
}
webp_default=$(xdg-mime query default image/webp)
[ "$webp_default" = "org.example.image.desktop" ] || {
  echo "unexpected image/webp default after opt-in: $webp_default" >&2
  exit 1
}
mimeapps_before_uninstall=$(cat "$XDG_CONFIG_HOME/mimeapps.list")

# Uninstall removes the owned tree, symlink, and launcher while preserving user preferences and mimeapps.list.
sh "$repo/install.sh" uninstall
[ ! -e "$VIEWR_INSTALL_ROOT" ]
[ ! -e "$VIEWR_BIN_DIR/viewr" ] && [ ! -L "$VIEWR_BIN_DIR/viewr" ]
[ ! -e "$new_desktop" ] && [ ! -e "$new_icon" ]
[ "$(cat "$XDG_CONFIG_HOME/viewr/folder-sort")" = "name" ]
[ "$(cat "$XDG_CONFIG_HOME/viewr/appearance")" = "dark" ]
[ "$(cat "$XDG_CONFIG_HOME/viewr/language")" = "en" ]
[ "$(cat "$XDG_CONFIG_HOME/mimeapps.list")" = "$mimeapps_before_uninstall" ]

printf '%s\n' "verified Linux update, reinstall, rollback, opt-in associations, and uninstall"
