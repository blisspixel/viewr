#!/bin/sh

set -efu
umask 077
LC_ALL=C
export LC_ALL
unset VIEWR_DECODE_BIN
IFS=$(printf ' \t\nx')
IFS=${IFS%x}

REPOSITORY="blisspixel/viewr"
RELEASES_URL="https://github.com/$REPOSITORY/releases"
REQUESTED_VERSION="${VIEWR_VERSION:-latest}"
INSTALL_ROOT="${VIEWR_INSTALL_ROOT:-${XDG_DATA_HOME:-$HOME/.local/share}/viewr}"
BIN_DIR="${VIEWR_BIN_DIR:-$HOME/.local/bin}"

fail() {
    printf 'viewr installer: %s\n' "$*" >&2
    exit 1
}

system_glibc() {
    raw=$(getconf GNU_LIBC_VERSION 2>/dev/null || true)
    case "$raw" in
        "glibc "[0-9]*) printf '%s\n' "${raw#glibc }" ;;
        *) printf '\n' ;;
    esac
}

glibc_is_older() {
    have=$1
    need=$2
    awk -v have="$have" -v need="$need" 'BEGIN {
        split(have, a, ".")
        split(need, b, ".")
        ah = a[1] + 0
        am = a[2] + 0
        bh = b[1] + 0
        bm = b[2] + 0
        if (ah < bh || (ah == bh && am < bm)) exit 0
        exit 1
    }'
}

published_linux_glibc_floor() {
    # v0.7.8 was linked on Ubuntu 26.04. Later release jobs refuse a floor
    # above 2.39, which is what this script assumes for every other tag.
    case "$1" in
        v0.7.8) printf '%s\n' 2.43 ;;
        *) printf '%s\n' 2.39 ;;
    esac
}

explain_glibc_floor() {
    version=$1
    need=$2
    have=$3
    if [ "$need" = "2.43" ]; then
        next="Install an earlier release with VIEWR_VERSION=0.7.7, or build from source (docs/INSTALL.md#build-from-source)."
    else
        next="Build from source (docs/INSTALL.md#build-from-source), or install a release this system can run."
    fi
    fail "viewr $version needs glibc $need or newer; this system has glibc $have.
$next"
}

explain_staged_version_failure() {
    version=$1
    err_file=$2
    glibc_line=$(sed -n 's/.*version `GLIBC_\([0-9][0-9]*\.[0-9][0-9]*\)'"'"' not found.*/\1/p' "$err_file" | head -n 1)
    if [ -n "$glibc_line" ]; then
        have=$(system_glibc || true)
        explain_glibc_floor "$version" "$glibc_line" "${have:-unknown}"
    fi
    first=$(head -n 1 "$err_file" || true)
    if [ -n "$first" ]; then
        fail "staged binary did not report its version: $first"
    fi
    fail "staged binary did not report its version"
}

need() {
    command -v "$1" >/dev/null 2>&1 || fail "required command not found: $1"
}

usage() {
    cat <<'EOF'
Usage: sh install.sh [uninstall|--help|-h]

Install or remove an official GitHub release of viewr for Linux or macOS.

Actions:
  (none)      Download, verify, and install viewr
  uninstall   Remove an installer-owned viewr installation
  --help, -h  Show this help message and exit

Environment:
  VIEWR_VERSION         Release tag or version to install (default: latest)
  VIEWR_INSTALL_ROOT    Absolute install directory (default: ${XDG_DATA_HOME:-$HOME/.local/share}/viewr)
  VIEWR_BIN_DIR         Absolute command directory (default: $HOME/.local/bin)
  VIEWR_LOCAL_RELEASE   Absolute local directory with a release archive and .sha256 sidecar

Updates are explicit: run viewr update (or rerun this installer).
viewr performs no background checks.
EOF
}

reject_newline() {
    nl=$(printf '\nx')
    nl=${nl%x}
    case "$1" in
        *"$nl"*) fail "$2" ;;
    esac
}

main() {
action=install
if [ $# -gt 0 ]; then
    case "$1" in
        -h|--help)
            shift
            [ $# -eq 0 ] || fail "unsupported installer action: $1"
            usage
            exit 0
            ;;
        uninstall) action=uninstall ;;
        *) fail "unsupported installer action: $1" ;;
    esac
    shift
fi
[ $# -eq 0 ] || fail "unsupported installer action: $1"

[ -n "${HOME:-}" ] || fail "HOME is not set"
if [ -n "${XDG_DATA_HOME:-}" ]; then
    case "$XDG_DATA_HOME" in
        /*) ;;
        *) fail "XDG_DATA_HOME must be an absolute path" ;;
    esac
    [ "$XDG_DATA_HOME" != "/" ] || fail "XDG_DATA_HOME must not be the filesystem root"
fi
case "$INSTALL_ROOT" in
    /*) ;;
    *) fail "VIEWR_INSTALL_ROOT must be an absolute path" ;;
esac
case "$BIN_DIR" in
    /*) ;;
    *) fail "VIEWR_BIN_DIR must be an absolute path" ;;
esac
[ "$INSTALL_ROOT" != "/" ] || fail "VIEWR_INSTALL_ROOT must not be the filesystem root"
[ "$BIN_DIR" != "/" ] || fail "VIEWR_BIN_DIR must not be the filesystem root"

release_is_owned() {
    release_dir=$1
    [ -d "$release_dir" ] && [ ! -L "$release_dir" ] || return 1
    marker="$release_dir/.viewr-install"
    [ -f "$marker" ] && [ ! -L "$marker" ] || return 1
    grep -Fqx "repository=$REPOSITORY" "$marker"
}

release_entries_are_owned() {
    release_dir=$1
    set +f
    for entry in "$release_dir"/* "$release_dir"/.[!.]* "$release_dir"/..?*; do
        [ -e "$entry" ] || [ -L "$entry" ] || continue
        case "${entry##*/}" in
            .viewr-install|viewr|viewr-decode|LICENSE|NOTICE|README.md|THIRD_PARTY_LICENSES.txt|release-manifest.json)
                if [ ! -f "$entry" ] || [ -L "$entry" ]; then
                    set -f
                    return 1
                fi
                ;;
            *)
                set -f
                return 1
                ;;
        esac
    done
    set -f
    return 0
}

is_single_release_subdir() {
    base_dir=$1
    candidate_dir=$2
    case "$candidate_dir" in
        "$base_dir/"*) ;;
        *) return 1 ;;
    esac
    rel=${candidate_dir#"$base_dir/"}
    case "$rel" in
        ""|"."|".."|*/*) return 1 ;;
    esac
    return 0
}

remove_regular_file() {
    target=$1
    if [ -f "$target" ] && [ ! -L "$target" ]; then
        rm -f -- "$target"
        removed=1
    fi
}

uninstall_viewr() {
    need grep
    need readlink
    need rm
    need uname
    releases_dir="$INSTALL_ROOT/releases"
    command_link="$BIN_DIR/viewr"
    removed=0

    if [ -e "$command_link" ] || [ -L "$command_link" ]; then
        [ -L "$command_link" ] ||
            fail "refusing to remove a non-symlink command: $command_link"
        link_target=$(readlink "$command_link" || true)
        link_release=${link_target%/viewr}
        [ "$link_release" != "$link_target" ] &&
            is_single_release_subdir "$releases_dir" "$link_release" ||
            fail "refusing to remove a symlink not owned by the viewr installer: $command_link"
        release_is_owned "$link_release" ||
            fail "refusing to remove a symlink without a valid viewr ownership marker: $command_link"
        release_entries_are_owned "$link_release" ||
            fail "refusing to remove an installation with an unexpected path: $link_release"
    fi

    if [ -e "$releases_dir" ] || [ -L "$releases_dir" ]; then
        [ -d "$releases_dir" ] && [ ! -L "$releases_dir" ] ||
            fail "refusing to remove an installation that is not a regular directory: $releases_dir"
        set +f
        for child in "$releases_dir"/* "$releases_dir"/.[!.]* "$releases_dir"/..?*; do
            [ -e "$child" ] || [ -L "$child" ] || continue
            release_is_owned "$child" ||
                fail "refusing to remove an installation with an unexpected path: $child"
            release_entries_are_owned "$child" ||
                fail "refusing to remove an installation with an unexpected path: $child"
        done
        set -f
    fi

    if [ -L "$command_link" ]; then
        rm -f -- "$command_link"
        removed=1
    fi
    if [ -d "$releases_dir" ] && [ ! -L "$releases_dir" ]; then
        set +f
        for child in "$releases_dir"/* "$releases_dir"/.[!.]* "$releases_dir"/..?*; do
            [ -e "$child" ] || [ -L "$child" ] || continue
            rm -rf -- "$child"
            removed=1
        done
        set -f
        rmdir "$releases_dir" 2>/dev/null || true
    fi
    if [ -d "$INSTALL_ROOT" ] && [ ! -L "$INSTALL_ROOT" ]; then
        rmdir "$INSTALL_ROOT" 2>/dev/null || true
    fi

    os=$(uname -s)
    if [ "$os" = "Linux" ]; then
        applications_dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
        icons_dir="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps"
        for desktop_id in io.github.blisspixel.viewr com.github.blisspixel.viewr; do
            remove_regular_file "$applications_dir/$desktop_id.desktop"
            remove_regular_file "$icons_dir/$desktop_id.svg"
        done
    fi

    if [ "$removed" -eq 1 ]; then
        printf '%s\n' "Removed viewr from $INSTALL_ROOT"
    else
        printf '%s\n' "viewr is not installed"
    fi
}

if [ "$action" = "uninstall" ]; then
    uninstall_viewr
    exit 0
fi

need curl
need awk
need cmp
need cp
need grep
need head
need install
need ln
need mktemp
need mkdir
need mv
need readlink
need rm
need sed
need sort
need tr
need uname
need unzip
need wc

os=$(uname -s)
arch=$(uname -m)
case "$os:$arch" in
    Linux:x86_64|Linux:amd64)
        target="x86_64-unknown-linux-gnu"
        ;;
    Darwin:x86_64|Darwin:amd64)
        target="x86_64-apple-darwin"
        ;;
    Darwin:arm64|Darwin:aarch64)
        target="aarch64-apple-darwin"
        ;;
    Linux:arm64|Linux:aarch64)
        target="aarch64-unknown-linux-gnu"
        ;;
    *)
        fail "unsupported platform: $os $arch"
        ;;
esac

# Maintainers and CI set VIEWR_LOCAL_RELEASE to an absolute directory that already
# holds one verified archive and its sidecar. The checksum, manifest, version, and
# doctor checks below still run. An unset variable keeps the public download.
local_release=${VIEWR_LOCAL_RELEASE:-}
if [ -n "$local_release" ]; then
    case "$local_release" in
        /*) ;;
        *) fail "VIEWR_LOCAL_RELEASE must be an absolute path" ;;
    esac
    [ -d "$local_release" ] && [ ! -L "$local_release" ] ||
        fail "VIEWR_LOCAL_RELEASE is not a regular directory"
    [ "$REQUESTED_VERSION" != "latest" ] ||
        fail "VIEWR_LOCAL_RELEASE requires an explicit VIEWR_VERSION"
    tag=$REQUESTED_VERSION
    case "$tag" in
        v*) ;;
        *) tag="v$tag" ;;
    esac
elif [ "$REQUESTED_VERSION" = "latest" ]; then
    latest_url=$(curl -q --proto '=https' --proto-redir '=https' --tlsv1.2 -fsSL \
        --connect-timeout 15 --max-time 60 --max-redirs 5 \
        -o /dev/null -w '%{url_effective}' "$RELEASES_URL/latest") ||
        fail "could not resolve the latest official GitHub release"
    case "$latest_url" in
        "$RELEASES_URL/tag/"*) ;;
        *) fail "latest release redirect left the official repository: $latest_url" ;;
    esac
    tag=${latest_url#"$RELEASES_URL/tag/"}
    reject_newline "$tag" "latest release tag is not a stable semantic version"
    printf '%s\n' "$tag" | grep -Eq '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' ||
        fail "latest release tag is not a stable semantic version: $tag"
else
    tag=$REQUESTED_VERSION
    case "$tag" in
        v*) ;;
        *) tag="v$tag" ;;
    esac
fi

reject_newline "$tag" "release tag is not a supported semantic version"
printf '%s\n' "$tag" | grep -Eq '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)([-+][0-9A-Za-z.-]+)?$' ||
    fail "release tag is not a supported semantic version: $tag"
version=${tag#v}
if [ "$os" = "Linux" ] && [ -z "$local_release" ]; then
    have=$(system_glibc || true)
    if [ -n "$have" ]; then
        need_floor=$(published_linux_glibc_floor "$tag")
        if glibc_is_older "$have" "$need_floor"; then
            explain_glibc_floor "$version" "$need_floor" "$have"
        fi
    fi
fi
archive="viewr-$version-$target.zip"
download_base="$RELEASES_URL/download/$tag"

temporary=$(mktemp -d "${TMPDIR:-/tmp}/viewr-install.XXXXXX") ||
    fail "could not create a temporary directory"
stage_dir=
temporary_link=
cleanup() {
    case "$stage_dir" in
        "$INSTALL_ROOT/releases/.installing-"*) rm -rf -- "$stage_dir" ;;
    esac
    case "$temporary_link" in
        "$BIN_DIR/.viewr-link-"*) rm -f -- "$temporary_link" ;;
    esac
    rm -rf -- "$temporary"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

archive_path="$temporary/$archive"
checksum_path="$temporary/$archive.sha256"
if [ -n "$local_release" ]; then
    printf 'Reading local viewr %s for %s...\n' "$version" "$target"
    [ -f "$local_release/$archive" ] && [ ! -L "$local_release/$archive" ] ||
        fail "local release archive was not found: $local_release/$archive"
    [ -f "$local_release/$archive.sha256" ] && [ ! -L "$local_release/$archive.sha256" ] ||
        fail "local release checksum was not found: $local_release/$archive.sha256"
    cp "$local_release/$archive" "$archive_path" ||
        fail "could not read the local release archive"
    cp "$local_release/$archive.sha256" "$checksum_path" ||
        fail "could not read the local release checksum"
else
    printf 'Downloading viewr %s for %s...\n' "$version" "$target"
    curl -q --proto '=https' --proto-redir '=https' --tlsv1.2 -fL \
        --connect-timeout 15 --max-time 60 --max-redirs 5 --retry 3 \
        -o "$archive_path" "$download_base/$archive" || {
        [ "$target" != "aarch64-unknown-linux-gnu" ] ||
            fail "release archive download failed; Linux ARM64 archives start after 0.8.7, so build older versions from source"
        fail "release archive download failed"
    }
    curl -q --proto '=https' --proto-redir '=https' --tlsv1.2 -fL \
        --connect-timeout 15 --max-time 60 --max-redirs 5 --retry 3 \
        -o "$checksum_path" "$download_base/$archive.sha256" ||
        fail "release checksum download failed"
fi

checksum_line=$(tr -d '\r' < "$checksum_path")
set -- $checksum_line
[ "$#" -eq 2 ] || fail "release checksum has an invalid format"
expected_hash=$1
[ "$2" = "$archive" ] || fail "release checksum names a different archive"
reject_newline "$expected_hash" "release checksum is not a lowercase SHA-256 digest"
printf '%s\n' "$expected_hash" | grep -Eq '^[0-9a-f]{64}$' ||
    fail "release checksum is not a lowercase SHA-256 digest"

if command -v sha256sum >/dev/null 2>&1; then
    sha256_tool=sha256sum
elif command -v shasum >/dev/null 2>&1; then
    sha256_tool=shasum
else
    fail "sha256sum or shasum is required to verify the release"
fi
file_sha256() {
    if [ "$sha256_tool" = "sha256sum" ]; then
        sha256sum "$1" | awk '{print $1}'
    else
        shasum -a 256 "$1" | awk '{print $1}'
    fi
}
actual_hash=$(file_sha256 "$archive_path")
[ "$actual_hash" = "$expected_hash" ] || fail "release archive checksum mismatch"

prefix="viewr-$version-$target"
entries="$temporary/entries.txt"
unzip -Z1 "$archive_path" > "$entries" || fail "could not inspect the release archive"
[ -s "$entries" ] || fail "release archive is empty"
if awk 'seen[$0]++ { duplicate = 1 } END { exit !duplicate }' "$entries"; then
    fail "release archive contains a duplicate path"
fi
expected_entry_count=0
while IFS= read -r entry; do
    expected_entry_count=$((expected_entry_count + 1))
    case "$entry" in
        "$prefix/"*) ;;
        *) fail "release archive contains an unexpected top-level path" ;;
    esac
    case "$entry" in
        *\\*|*:*|*//*|*/../*|*/./*|../*|/*|*/..|*/.|*/ )
            fail "release archive contains an unsafe path"
            ;;
    esac
done < "$entries"
# Reject symlinks, directories, special entries, and oversized uncompressed
# payloads before unzip touches the filesystem.
zip_meta="$temporary/entries-meta.txt"
unzip -Zl "$archive_path" > "$zip_meta" || fail "could not inspect release archive metadata"
if ! awk -v expected="$expected_entry_count" -v max_bytes="268435456" '
    /^Archive:/ || /^Zip file size:/ { next }
    /^[0-9]+ files?,/ { next }
    {
        if (length($1) != 10 || $1 !~ /^-[rwx-]+$/) { failed = 1; exit 1 }
        if ($4 !~ /^[0-9]+$/ || $6 !~ /^[0-9]+$/) { failed = 1; exit 1 }
        if ($7 != "stor" || ($6 + 0) != ($4 + 0)) { failed = 1; exit 1 }
        total += $4 + 0
        if (total > max_bytes) { failed = 1; exit 1 }
        count += 1
    }
    END { if (failed || count != expected) { exit 1 } }
' "$zip_meta"; then
    fail "release archive contains a non-regular entry or exceeds size limits"
fi

extract_root="$temporary/extract"
mkdir -p "$extract_root"
unzip -q "$archive_path" -d "$extract_root" || fail "could not extract the release archive"
source_root="$extract_root/$prefix"
manifest="$source_root/release-manifest.json"
[ -f "$manifest" ] && [ ! -L "$manifest" ] ||
    fail "release archive is missing a regular release manifest"
if [ "$os" = "Linux" ]; then
    manifest_floor=$(sed -n 's/^  "linux_glibc_floor": "\([0-9][0-9]*\.[0-9][0-9]*\)",$/\1/p' "$manifest")
    if [ -n "$manifest_floor" ]; then
        have=$(system_glibc || true)
        if [ -n "$have" ] && glibc_is_older "$have" "$manifest_floor"; then
            explain_glibc_floor "$version" "$manifest_floor" "$have"
        fi
    fi
fi

manifest_records="$temporary/manifest-records.txt"
awk '
    BEGIN { in_files = 0; finished = 0; state = 0; count = 0; failed = 0 }
    $0 == "  \"files\": [" {
        if (in_files || finished || state != 0) failed = 1
        in_files = 1
        next
    }
    in_files && $0 == "  ]," {
        if (state != 0 || count == 0) failed = 1
        in_files = 0
        finished = 1
        next
    }
    !in_files { next }
    state == 0 {
        if ($0 != "    {") { failed = 1; next }
        state = 1
        next
    }
    state == 1 {
        value = $0
        if (sub(/^      \"mode\": \"/, "", value) != 1 ||
            sub(/\",$/, "", value) != 1 ||
            value !~ /^[0-7][0-7][0-7][0-7]$/) {
            failed = 1
        }
        mode = value
        state = 2
        next
    }
    state == 2 {
        value = $0
        if (sub(/^      \"path\": \"/, "", value) != 1 ||
            sub(/\",$/, "", value) != 1 ||
            value !~ /^[A-Za-z0-9._\/-]+$/) {
            failed = 1
        }
        path = value
        state = 3
        next
    }
    state == 3 {
        value = $0
        if (sub(/^      \"sha256\": \"/, "", value) != 1 ||
            sub(/\",$/, "", value) != 1 ||
            length(value) != 64 || value !~ /^[0-9a-f]+$/) {
            failed = 1
        }
        digest = value
        state = 4
        next
    }
    state == 4 {
        value = $0
        if (sub(/^      \"size\": /, "", value) != 1 ||
            value !~ /^(0|[1-9][0-9]*)$/) {
            failed = 1
        }
        size = value
        state = 5
        next
    }
    state == 5 {
        if ($0 != "    }," && $0 != "    }") failed = 1
        print mode "\t" path "\t" digest "\t" size
        count++
        state = 0
        next
    }
    END {
        if (failed || in_files || !finished || state != 0 || count == 0) exit 1
    }
' "$manifest" > "$manifest_records" || fail "release manifest has an invalid file list"

[ "$(grep -Fxc '  "package_name": "viewr",' "$manifest")" -eq 1 ] ||
    fail "release manifest has the wrong package name"
[ "$(grep -Fxc "  \"version\": \"$version\"" "$manifest")" -eq 1 ] ||
    fail "release manifest has the wrong version"
[ "$(grep -Fxc "  \"target\": \"$target\"," "$manifest")" -eq 1 ] ||
    fail "release manifest has the wrong target"

tab=$(printf '\t')
expected_entries="$temporary/expected-entries.txt"
printf '%s/release-manifest.json\n' "$prefix" > "$expected_entries"
while IFS="$tab" read -r record_mode relative record_hash record_size; do
    case "$relative" in
        ''|*\\*|*:*|*//*|../*|*/../*|*/..|./*|*/./*|*/.)
            fail "release manifest contains an unsafe path"
            ;;
        bin/*) required_mode=0755 ;;
        *) required_mode=0644 ;;
    esac
    [ "$record_mode" = "$required_mode" ] ||
        fail "release manifest has the wrong mode for $relative"
    printf '%s/%s\n' "$prefix" "$relative" >> "$expected_entries"
done < "$manifest_records"
sort "$entries" > "$temporary/entries.sorted"
sort "$expected_entries" > "$temporary/expected-entries.sorted"
cmp -s "$temporary/entries.sorted" "$temporary/expected-entries.sorted" ||
    fail "release archive file set does not match its manifest"

while IFS="$tab" read -r _ relative record_hash record_size; do
    payload="$source_root/$relative"
    [ -f "$payload" ] && [ ! -L "$payload" ] ||
        fail "release manifest names a missing regular file: $relative"
    actual_size=$(wc -c < "$payload" | tr -d '[:space:]')
    [ "$actual_size" = "$record_size" ] ||
        fail "release manifest size does not match $relative"
    [ "$(file_sha256 "$payload")" = "$record_hash" ] ||
        fail "release manifest checksum does not match $relative"
done < "$manifest_records"

for required in \
    "bin/viewr" \
    "bin/viewr-decode" \
    "LICENSE" \
    "NOTICE" \
    "README.md" \
    "THIRD_PARTY_LICENSES.txt" \
    "release-manifest.json"
do
    [ -f "$source_root/$required" ] && [ ! -L "$source_root/$required" ] ||
        fail "release archive is missing a required regular file: $required"
done
if [ "$os" = "Linux" ]; then
    for required in "assets/icon.svg" "assets/linux/viewr.desktop"; do
        [ -f "$source_root/$required" ] && [ ! -L "$source_root/$required" ] ||
            fail "release archive is missing a required regular file: $required"
    done
    # Older verified archives retain their identity when explicitly rolled back.
    desktop_id=$(sed -n 's/^Icon=//p' "$source_root/assets/linux/viewr.desktop")
    case "$desktop_id" in
        io.github.blisspixel.viewr) previous_id=com.github.blisspixel.viewr ;;
        com.github.blisspixel.viewr) previous_id=io.github.blisspixel.viewr ;;
        *) fail "release desktop entry has an unsupported application identity" ;;
    esac
fi

releases_dir="$INSTALL_ROOT/releases"
release_dir="$releases_dir/$tag"
mkdir -p "$releases_dir" "$BIN_DIR"
stage_dir=$(mktemp -d "$releases_dir/.installing-$tag-XXXXXX") ||
    fail "could not create installer staging directory"
stage_suffix=${stage_dir##*-}
install -m 0755 "$source_root/bin/viewr" "$stage_dir/viewr"
install -m 0755 "$source_root/bin/viewr-decode" "$stage_dir/viewr-decode"
install -m 0644 "$source_root/LICENSE" "$stage_dir/LICENSE"
install -m 0644 "$source_root/NOTICE" "$stage_dir/NOTICE"
install -m 0644 "$source_root/README.md" "$stage_dir/README.md"
install -m 0644 "$source_root/THIRD_PARTY_LICENSES.txt" "$stage_dir/THIRD_PARTY_LICENSES.txt"
install -m 0644 "$source_root/release-manifest.json" "$stage_dir/release-manifest.json"
printf 'repository=%s\nversion=%s\ntarget=%s\n' "$REPOSITORY" "$version" "$target" > "$stage_dir/.viewr-install"
staged_err="$temporary/staged-version.err"
staged_version=$(unset VIEWR_DECODE_BIN; "$stage_dir/viewr" --version 2>"$staged_err") ||
    explain_staged_version_failure "$version" "$staged_err"
[ "$staged_version" = "viewr $version" ] ||
    fail "staged binary version does not match the selected release"
# Keep the report: doctor names the missing desktop library when a session
# cannot open a window, and a hidden reason leaves the user guessing.
doctor_report=$(unset VIEWR_DECODE_BIN; "$stage_dir/viewr" doctor 2>&1) || {
    printf '%s\n' "$doctor_report" >&2
    fail "staged binaries did not pass viewr doctor"
}

command_link="$BIN_DIR/viewr"
if [ -e "$command_link" ] || [ -L "$command_link" ]; then
    [ -L "$command_link" ] || fail "refusing to replace a non-symlink command: $command_link"
    existing_target=$(readlink "$command_link" || true)
    existing_release=${existing_target%/viewr}
    [ "$existing_release" != "$existing_target" ] &&
        is_single_release_subdir "$releases_dir" "$existing_release" ||
        fail "refusing to replace a symlink not owned by the viewr installer: $command_link"
    [ -f "$existing_release/.viewr-install" ] &&
        [ ! -L "$existing_release/.viewr-install" ] &&
        grep -Fqx "repository=$REPOSITORY" "$existing_release/.viewr-install" ||
        fail "refusing to replace a symlink without a valid viewr ownership marker"
fi
temporary_link="$BIN_DIR/.viewr-link-$tag-$stage_suffix"
[ ! -e "$temporary_link" ] && [ ! -L "$temporary_link" ] ||
    fail "installer command staging path already exists"
ln -s "$release_dir/viewr" "$temporary_link" ||
    fail "could not stage the viewr command"

backup_dir=
if [ -e "$release_dir" ] || [ -L "$release_dir" ]; then
    [ -d "$release_dir" ] && [ ! -L "$release_dir" ] ||
        fail "refusing to replace an installation that is not a regular directory: $release_dir"
    [ -f "$release_dir/.viewr-install" ] && [ ! -L "$release_dir/.viewr-install" ] ||
        fail "refusing to replace an installation not owned by the viewr installer: $release_dir"
    printf 'repository=%s\nversion=%s\ntarget=%s\n' "$REPOSITORY" "$version" "$target" |
        cmp -s - "$release_dir/.viewr-install" ||
        fail "refusing to replace an installation with an invalid ownership marker"
    # The installer normally disables globbing. Enable it only to inspect every
    # existing entry, including hidden names, before replacing this directory.
    set +f
    for child in "$release_dir"/* "$release_dir"/.[!.]* "$release_dir"/..?*; do
        [ -e "$child" ] || [ -L "$child" ] || continue
        case "${child##*/}" in
            .viewr-install|viewr|viewr-decode|LICENSE|NOTICE|README.md|THIRD_PARTY_LICENSES.txt|release-manifest.json)
                [ -f "$child" ] && [ ! -L "$child" ] ||
                    fail "refusing to replace an installation with a linked or non-file entry: $child"
                ;;
            *) fail "refusing to replace an installation with an unexpected path: $child" ;;
        esac
    done
    set -f
    backup_dir="$releases_dir/.backup-$tag-$stage_suffix"
    [ ! -e "$backup_dir" ] && [ ! -L "$backup_dir" ] ||
        fail "installer backup path already exists"
    mv "$release_dir" "$backup_dir" || fail "could not stage the previous installation"
    if ! mv "$stage_dir" "$release_dir"; then
        rm -f -- "$temporary_link"
        mv "$backup_dir" "$release_dir" ||
            fail "could not activate the new release or restore the previous one; the previous release remains at $backup_dir"
        fail "could not activate the new release; the previous release was restored"
    fi
else
    if ! mv "$stage_dir" "$release_dir"; then
        rm -f -- "$temporary_link"
        fail "could not activate the installed release"
    fi
fi

if ! mv -f -- "$temporary_link" "$command_link"; then
    rm -rf -- "$release_dir" || {
        if [ -n "$backup_dir" ]; then
            fail "could not activate the viewr command or remove the new release; the previous release remains at $backup_dir"
        fi
        fail "could not activate the viewr command or remove the new release"
    }
    if [ -n "$backup_dir" ]; then
        mv "$backup_dir" "$release_dir" ||
            fail "could not activate the viewr command or restore the previous release; the previous release remains at $backup_dir"
    fi
    fail "could not activate the viewr command; the previous release was restored when available"
fi
if [ -n "$backup_dir" ]; then
    rm -rf -- "$backup_dir"
fi

if [ "$os" = "Linux" ] && [ -f "$source_root/assets/linux/viewr.desktop" ]; then
    applications_dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
    icons_dir="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps"
    mkdir -p "$applications_dir" "$icons_dir"
    install -m 0644 "$source_root/assets/linux/viewr.desktop" \
        "$applications_dir/$desktop_id.desktop"
    install -m 0644 "$source_root/assets/icon.svg" \
        "$icons_dir/$desktop_id.svg"
    remove_regular_file "$applications_dir/$previous_id.desktop"
    remove_regular_file "$icons_dir/$previous_id.svg"
    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database "$applications_dir" >/dev/null 2>&1 || true
    fi
fi

installed_version=$(unset VIEWR_DECODE_BIN; "$release_dir/viewr" --version) || fail "installed binary did not report its version"
[ "$installed_version" = "viewr $version" ] ||
    fail "installed binary version does not match the selected release"
printf '%s\n' "Installed $installed_version in $release_dir"
if ! command -v viewr >/dev/null 2>&1; then
    printf '%s\n' "Add $BIN_DIR to PATH, then run: viewr"
else
    printf '%s\n' "Run: viewr"
fi
printf '%s\n' "Updates are explicit: run viewr update (or rerun this installer). viewr performs no background checks."
}

main "$@"
