"""Integration tests for the public installer contracts."""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import stat
import subprocess
import tempfile
import unittest
import zipfile
from pathlib import Path

REPOSITORY_ROOT = Path(__file__).resolve().parents[2]
INSTALLER = REPOSITORY_ROOT / "install.sh"
VERSION = "1.2.3"
TARGET = "x86_64-unknown-linux-gnu"


@unittest.skipIf(os.name == "nt", "the POSIX installer runs on Unix CI hosts")
class UnixInstallerTests(unittest.TestCase):
    """Run the real shell installer against a hermetic fake GitHub release."""

    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.root = Path(self.temporary.name)
        self.home = self.root / "home"
        self.install_root = self.root / "install"
        self.bin_dir = self.root / "bin"
        self.temp_dir = self.root / "tmp"
        self.fake_bin = self.root / "fake-bin"
        for directory in (
            self.home,
            self.bin_dir,
            self.temp_dir,
            self.fake_bin,
        ):
            directory.mkdir()
        self.archive, self.sidecar = self.make_release()
        self.write_fake_commands()

    def tearDown(self) -> None:
        self.temporary.cleanup()

    @staticmethod
    def executable(contents: str) -> bytes:
        return contents.encode("utf-8")

    def make_release(
        self,
        *,
        doctor_passes: bool = True,
        extra_member: bool = False,
        desktop_id: str = "io.github.blisspixel.viewr",
        glibc_floor: str | None = None,
        viewr_body: str | None = None,
    ) -> tuple[Path, Path]:
        prefix = f"viewr-{VERSION}-{TARGET}"
        if viewr_body is None:
            viewr = """#!/bin/sh
case "${1:-}" in
    --version) printf 'viewr 1.2.3\\n' ;;
    doctor) exit DOCTOR_EXIT ;;
    *) exit 1 ;;
esac
""".replace("DOCTOR_EXIT", "0" if doctor_passes else "1")
        else:
            viewr = viewr_body
        payloads = {
            "LICENSE": b"test license\n",
            "NOTICE": b"test notice\n",
            "README.md": b"# test release\n",
            "THIRD_PARTY_LICENSES.txt": b"viewr third-party licenses\n",
            "assets/icon.svg": b"<svg xmlns='http://www.w3.org/2000/svg'/>\n",
            "assets/linux/viewr.desktop": (
                REPOSITORY_ROOT / "assets" / "linux" / "viewr.desktop"
            )
            .read_bytes()
            .replace(b"io.github.blisspixel.viewr", desktop_id.encode("ascii")),
            "bin/viewr": self.executable(viewr),
            "bin/viewr-decode": self.executable("#!/bin/sh\nexit 0\n"),
        }
        files = []
        for path, payload in sorted(payloads.items()):
            files.append(
                {
                    "mode": "0755" if path.startswith("bin/") else "0644",
                    "path": path,
                    "sha256": hashlib.sha256(payload).hexdigest(),
                    "size": len(payload),
                }
            )
        manifest = {
            "archive_format": "zip-stored-v1",
            "files": files,
            "package_name": "viewr",
            "rust_toolchain": "1.96.0",
            "schema_version": 1,
            "source_date_epoch": 1_700_000_000,
            "target": TARGET,
            "version": VERSION,
        }
        if glibc_floor is not None:
            manifest["linux_glibc_floor"] = glibc_floor
        payloads["release-manifest.json"] = (
            json.dumps(manifest, indent=2, sort_keys=True) + "\n"
        ).encode()
        if extra_member:
            payloads["unexpected.txt"] = b"not in the manifest\n"

        archive = self.root / f"{prefix}.zip"
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_STORED) as output:
            for path, payload in sorted(payloads.items()):
                info = zipfile.ZipInfo(f"{prefix}/{path}")
                mode = 0o755 if path.startswith("bin/") else 0o644
                info.create_system = 3
                info.external_attr = (stat.S_IFREG | mode) << 16
                output.writestr(info, payload)
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        sidecar = archive.with_suffix(".zip.sha256")
        sidecar.write_text(f"{digest}  {archive.name}\n", encoding="ascii")
        return archive, sidecar

    def write_fake_commands(self) -> None:
        curl = self.fake_bin / "curl"
        curl.write_text(
            """#!/bin/sh
output=
effective=0
while [ "$#" -gt 0 ]; do
    case "$1" in
        -o) output=$2; shift 2 ;;
        -w) effective=1; shift 2 ;;
        *) shift ;;
    esac
done
if [ "$effective" -eq 1 ]; then
    printf 'https://github.com/blisspixel/viewr/releases/tag/v1.2.3'
elif [ "${output##*.}" = "sha256" ]; then
    cp "$FAKE_SIDECAR" "$output"
else
    cp "$FAKE_ARCHIVE" "$output"
fi
""",
            encoding="utf-8",
        )
        uname = self.fake_bin / "uname"
        uname.write_text(
            """#!/bin/sh
case "${1:-}" in
    -s) printf 'Linux\\n' ;;
    -m) printf 'x86_64\\n' ;;
    *) exit 1 ;;
esac
""",
            encoding="utf-8",
        )
        unzip = self.fake_bin / "unzip"
        unzip.write_text(
            """#!/usr/bin/env python3
import pathlib
import sys
import zipfile

if len(sys.argv) == 3 and sys.argv[1] == "-Z1":
    with zipfile.ZipFile(sys.argv[2]) as archive:
        for name in archive.namelist():
            print(name)
elif len(sys.argv) == 3 and sys.argv[1] == "-Zl":
    import stat

    with zipfile.ZipFile(sys.argv[2]) as archive:
        infos = archive.infolist()
        archive_size = pathlib.Path(sys.argv[2]).stat().st_size
        print(f"Archive:  {sys.argv[2]}")
        print(f"Zip file size: {archive_size} bytes, number of entries: {len(infos)}")
        total_uncomp = 0
        total_comp = 0
        for info in infos:
            mode_bits = (info.external_attr >> 16) or 0o100644
            mode = stat.filemode(mode_bits)
            total_uncomp += info.file_size
            total_comp += info.compress_size
            method = "stor" if info.compress_type == zipfile.ZIP_STORED else "defN"
            print(
                f"{mode}  2.0 unx {info.file_size:8d} b- {info.compress_size:8d} "
                f"{method} 26-Dec-07 00:00 {info.filename}"
            )
        noun = "file" if len(infos) == 1 else "files"
        print(
            f"{len(infos)} {noun}, {total_uncomp} bytes uncompressed, "
            f"{total_comp} bytes compressed:  0.0%"
        )
elif len(sys.argv) == 5 and sys.argv[1] == "-q" and sys.argv[3] == "-d":
    destination = pathlib.Path(sys.argv[4])
    with zipfile.ZipFile(sys.argv[2]) as archive:
        archive.extractall(destination)
else:
    raise SystemExit(2)
""",
            encoding="utf-8",
        )
        move = self.fake_bin / "mv"
        move.write_text(
            """#!/bin/sh
case "${FAKE_FAIL_MOVE:-}" in
    release|restore)
        case "$1:$2" in
            */.installing-*:*/releases/v1.2.3) exit 1 ;;
        esac
        if [ "$FAKE_FAIL_MOVE" = restore ]; then
            case "$1:$2" in
                */.backup-*:*/releases/v1.2.3) exit 1 ;;
            esac
        fi
        ;;
    command|command_restore)
        if [ "${1:-}" = -f ] && [ "${2:-}" = -- ]; then
            case "$3:$4" in
                */.viewr-link-*:*/bin/viewr) exit 1 ;;
            esac
        fi
        if [ "$FAKE_FAIL_MOVE" = command_restore ]; then
            case "$1:$2" in
                */.backup-*:*/releases/v1.2.3) exit 1 ;;
            esac
        fi
        ;;
esac
exec /bin/mv "$@"
""",
            encoding="utf-8",
        )
        curl.chmod(0o755)
        uname.chmod(0o755)
        unzip.chmod(0o755)
        move.chmod(0o755)

    def run_installer(
        self,
        *,
        archive: Path | None = None,
        sidecar: Path | None = None,
        fail_move: str | None = None,
        check: bool = True,
        extra_env: dict[str, str] | None = None,
        args: list[str] | None = None,
    ) -> subprocess.CompletedProcess[str]:
        environment = os.environ.copy()
        environment.update(
            {
                "FAKE_ARCHIVE": str(archive or self.archive),
                "FAKE_SIDECAR": str(sidecar or self.sidecar),
                "FAKE_FAIL_MOVE": fail_move or "",
                "HOME": str(self.home),
                "PATH": f"{self.fake_bin}{os.pathsep}{environment['PATH']}",
                "TMPDIR": str(self.temp_dir),
                "VIEWR_BIN_DIR": str(self.bin_dir),
                "VIEWR_INSTALL_ROOT": str(self.install_root),
                "XDG_DATA_HOME": str(self.home / "custom-data"),
            }
        )
        if extra_env:
            environment.update(extra_env)
        return subprocess.run(
            ["sh", str(INSTALLER), *(args or [])],
            check=check,
            capture_output=True,
            env=environment,
            text=True,
        )

    def write_getconf(self, version: str) -> None:
        getconf = self.fake_bin / "getconf"
        getconf.write_text(
            f"#!/bin/sh\nprintf 'glibc {version}\\n'\n",
            encoding="utf-8",
        )
        getconf.chmod(0o755)

    def test_v078_glibc_floor_is_checked_before_download(self) -> None:
        self.write_getconf("2.41")

        result = self.run_installer(
            check=False,
            extra_env={"VIEWR_VERSION": "0.7.8"},
        )

        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            "viewr 0.7.8 needs glibc 2.43 or newer; this system has glibc 2.41.",
            result.stderr,
        )
        self.assertIn("VIEWR_VERSION=0.7.7", result.stderr)
        self.assertNotIn("Downloading", result.stdout)
        self.assertFalse((self.install_root / "releases" / "v0.7.8").exists())

    def test_manifest_glibc_floor_stops_before_the_binary_runs(self) -> None:
        self.write_getconf("2.41")
        archive, sidecar = self.make_release(glibc_floor="2.43")

        result = self.run_installer(archive=archive, sidecar=sidecar, check=False)

        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            "viewr 1.2.3 needs glibc 2.43 or newer; this system has glibc 2.41.",
            result.stderr,
        )
        self.assertFalse((self.install_root / "releases" / "v1.2.3").exists())

    def test_staged_binary_glibc_failure_names_the_loader_reason(self) -> None:
        self.write_getconf("2.41")
        archive, sidecar = self.make_release(
            viewr_body=(
                "#!/bin/sh\n"
                "printf '%s\\n' \"viewr: /lib/x86_64-linux-gnu/libm.so.6: "
                "version \\`GLIBC_2.43' not found\" >&2\n"
                "exit 1\n"
            )
        )

        result = self.run_installer(archive=archive, sidecar=sidecar, check=False)

        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            "viewr 1.2.3 needs glibc 2.43 or newer; this system has glibc 2.41.",
            result.stderr,
        )
        self.assertIn("VIEWR_VERSION=0.7.7", result.stderr)

    def test_installs_and_replaces_only_a_verified_release(self) -> None:
        first = self.run_installer()
        self.assertIn("Installed viewr 1.2.3", first.stdout)
        release = self.install_root / "releases" / "v1.2.3"
        self.assertEqual(
            (release / ".viewr-install").read_text(encoding="utf-8"),
            "repository=blisspixel/viewr\n"
            "version=1.2.3\n"
            "target=x86_64-unknown-linux-gnu\n",
        )
        self.assertEqual(
            (self.bin_dir / "viewr").resolve(), (release / "viewr").resolve()
        )

        second = self.run_installer()
        self.assertIn("Installed viewr 1.2.3", second.stdout)
        self.assertEqual(list((self.install_root / "releases").glob(".backup-*")), [])
        self.assertEqual(
            list((self.install_root / "releases").glob(".installing-*")), []
        )

    def test_local_release_skips_the_network(self) -> None:
        release_dir = self.root / "local-release"
        release_dir.mkdir()
        (release_dir / self.archive.name).write_bytes(self.archive.read_bytes())
        (release_dir / self.sidecar.name).write_bytes(self.sidecar.read_bytes())
        curl = self.fake_bin / "curl"
        curl.write_text(
            "#!/bin/sh\necho curl-called >&2\nexit 1\n",
            encoding="utf-8",
        )
        curl.chmod(0o755)

        result = self.run_installer(
            extra_env={
                "VIEWR_LOCAL_RELEASE": str(release_dir),
                "VIEWR_VERSION": VERSION,
            }
        )

        self.assertIn("Installed viewr 1.2.3", result.stdout)
        self.assertNotIn("curl-called", result.stderr)
        self.assertIn("Reading local viewr 1.2.3", result.stdout)

    def test_relative_local_release_is_rejected_before_download(self) -> None:
        curl = self.fake_bin / "curl"
        curl.write_text(
            "#!/bin/sh\necho curl-called >&2\nexit 1\n",
            encoding="utf-8",
        )
        curl.chmod(0o755)

        result = self.run_installer(
            check=False,
            extra_env={
                "VIEWR_LOCAL_RELEASE": "relative/release",
                "VIEWR_VERSION": VERSION,
            },
        )

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("VIEWR_LOCAL_RELEASE must be an absolute path", result.stderr)
        self.assertNotIn("curl-called", result.stderr)

    def test_reinstall_preserves_an_unexpected_file(self) -> None:
        self.run_installer()
        release = self.install_root / "releases" / "v1.2.3"
        notes = release / "user-notes.txt"
        notes.write_bytes(b"keep these notes")
        command_target = os.readlink(self.bin_dir / "viewr")

        result = self.run_installer(check=False)

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("unexpected path", result.stderr)
        self.assertEqual(notes.read_bytes(), b"keep these notes")
        self.assertEqual(os.readlink(self.bin_dir / "viewr"), command_target)
        self.assertEqual(list((self.install_root / "releases").glob(".backup-*")), [])

    def test_identity_migration_replaces_only_previous_viewr_launcher_and_icon(
        self,
    ) -> None:
        data = self.home / "custom-data"
        applications = data / "applications"
        icons = data / "icons" / "hicolor" / "scalable" / "apps"
        for directory in (applications, icons):
            directory.mkdir(parents=True)
        old_desktop = applications / "com.github.blisspixel.viewr.desktop"
        old_icon = icons / "com.github.blisspixel.viewr.svg"
        old_desktop.write_bytes(b"previous launcher")
        old_icon.write_bytes(b"previous icon")
        unrelated = applications / "other.desktop"
        unrelated.write_bytes(b"keep another application")
        defaults = applications / "mimeapps.list"
        defaults.write_bytes(
            b"[Default Applications]\nimage/png=com.github.blisspixel.viewr.desktop\n"
        )

        result = self.run_installer()

        self.assertIn("Installed viewr 1.2.3", result.stdout)
        self.assertFalse(old_desktop.exists())
        self.assertFalse(old_icon.exists())
        self.assertEqual(
            (applications / "io.github.blisspixel.viewr.desktop").read_bytes(),
            (REPOSITORY_ROOT / "assets" / "linux" / "viewr.desktop").read_bytes(),
        )
        self.assertEqual(
            (icons / "io.github.blisspixel.viewr.svg").read_bytes(),
            b"<svg xmlns='http://www.w3.org/2000/svg'/>\n",
        )
        self.assertEqual(unrelated.read_bytes(), b"keep another application")
        self.assertEqual(
            defaults.read_bytes(),
            b"[Default Applications]\nimage/png=com.github.blisspixel.viewr.desktop\n",
        )

    def test_explicit_rollback_keeps_the_archived_desktop_identity(self) -> None:
        self.run_installer()
        archive, sidecar = self.make_release(desktop_id="com.github.blisspixel.viewr")

        self.run_installer(archive=archive, sidecar=sidecar)

        data = self.home / "custom-data"
        applications = data / "applications"
        icons = data / "icons" / "hicolor" / "scalable" / "apps"
        self.assertTrue(
            (applications / "com.github.blisspixel.viewr.desktop").is_file()
        )
        self.assertTrue((icons / "com.github.blisspixel.viewr.svg").is_file())
        self.assertFalse((applications / "io.github.blisspixel.viewr.desktop").exists())
        self.assertFalse((icons / "io.github.blisspixel.viewr.svg").exists())

    def test_unsupported_desktop_identity_preserves_the_previous_install(self) -> None:
        self.run_installer()
        release = self.install_root / "releases" / "v1.2.3"
        previous = {path.name: path.read_bytes() for path in release.iterdir()}
        command_target = os.readlink(self.bin_dir / "viewr")
        archive, sidecar = self.make_release(desktop_id="unrelated.application")

        result = self.run_installer(archive=archive, sidecar=sidecar, check=False)

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("unsupported application identity", result.stderr)
        self.assertEqual(
            {path.name: path.read_bytes() for path in release.iterdir()}, previous
        )
        self.assertEqual(os.readlink(self.bin_dir / "viewr"), command_target)

    def test_reinstall_preserves_an_unexpected_hidden_directory(self) -> None:
        self.run_installer()
        release = self.install_root / "releases" / "v1.2.3"
        private = release / ".private"
        private.mkdir()
        (private / "photo.jpg").write_bytes(b"personal file")

        result = self.run_installer(check=False)

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("unexpected path", result.stderr)
        self.assertEqual((private / "photo.jpg").read_bytes(), b"personal file")
        self.assertEqual(list((self.install_root / "releases").glob(".backup-*")), [])

    def test_reinstall_rejects_a_linked_managed_file(self) -> None:
        self.run_installer()
        release = self.install_root / "releases" / "v1.2.3"
        outside = self.root / "outside-readme"
        outside.write_bytes(b"external content")
        readme = release / "README.md"
        readme.unlink()
        readme.symlink_to(outside)

        result = self.run_installer(check=False)

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("linked or non-file entry", result.stderr)
        self.assertTrue(readme.is_symlink())
        self.assertEqual(outside.read_bytes(), b"external content")
        self.assertEqual(list((self.install_root / "releases").glob(".backup-*")), [])

    def test_reinstall_rejects_a_linked_release_directory(self) -> None:
        self.run_installer()
        release = self.install_root / "releases" / "v1.2.3"
        outside = self.root / "outside-release"
        release.rename(outside)
        release.symlink_to(outside, target_is_directory=True)

        result = self.run_installer(check=False)

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("not a regular directory", result.stderr)
        self.assertTrue(release.is_symlink())
        self.assertTrue((outside / "viewr").is_file())
        self.assertEqual(list((self.install_root / "releases").glob(".backup-*")), [])

    def test_reinstall_rejects_a_modified_ownership_marker(self) -> None:
        self.run_installer()
        release = self.install_root / "releases" / "v1.2.3"
        marker = release / ".viewr-install"
        marker.write_text(marker.read_text(encoding="utf-8") + "note=keep\n")

        result = self.run_installer(check=False)

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("invalid ownership marker", result.stderr)
        self.assertIn("note=keep", marker.read_text(encoding="utf-8"))
        self.assertEqual(list((self.install_root / "releases").glob(".backup-*")), [])

    def test_rejects_an_archive_member_outside_the_manifest(self) -> None:
        archive, sidecar = self.make_release(extra_member=True)
        result = self.run_installer(archive=archive, sidecar=sidecar, check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("file set does not match its manifest", result.stderr)
        self.assertFalse(self.install_root.exists())

    def test_failed_staged_doctor_preserves_the_installed_release(self) -> None:
        self.run_installer()
        release = self.install_root / "releases" / "v1.2.3"
        original = (release / "viewr").read_bytes()
        archive, sidecar = self.make_release(doctor_passes=False)

        result = self.run_installer(archive=archive, sidecar=sidecar, check=False)

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("did not pass viewr doctor", result.stderr)
        self.assertEqual((release / "viewr").read_bytes(), original)
        self.assertEqual(
            list((self.install_root / "releases").glob(".installing-*")), []
        )

    def test_failed_release_activation_restores_every_previous_file(self) -> None:
        self.run_installer()
        releases = self.install_root / "releases"
        release = releases / "v1.2.3"
        previous = {path.name: path.read_bytes() for path in release.iterdir()}
        command_target = os.readlink(self.bin_dir / "viewr")

        result = self.run_installer(fail_move="release", check=False)

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("previous release was restored", result.stderr)
        self.assertEqual(
            {path.name: path.read_bytes() for path in release.iterdir()}, previous
        )
        self.assertEqual(os.readlink(self.bin_dir / "viewr"), command_target)
        self.assertEqual(list(releases.glob(".backup-*")), [])
        self.assertEqual(list(releases.glob(".installing-*")), [])
        self.assertEqual(list(self.bin_dir.glob(".viewr-link-*")), [])

    def test_failed_restore_reports_and_retains_the_previous_release(self) -> None:
        self.run_installer()
        releases = self.install_root / "releases"
        release = releases / "v1.2.3"
        previous = {path.name: path.read_bytes() for path in release.iterdir()}

        result = self.run_installer(fail_move="restore", check=False)

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("could not activate the new release or restore", result.stderr)
        self.assertFalse(release.exists())
        backups = list(releases.glob(".backup-*"))
        self.assertEqual(len(backups), 1)
        self.assertIn(str(backups[0]), result.stderr)
        self.assertEqual(
            {path.name: path.read_bytes() for path in backups[0].iterdir()}, previous
        )
        self.assertEqual(list(releases.glob(".installing-*")), [])
        self.assertEqual(list(self.bin_dir.glob(".viewr-link-*")), [])

    def test_failed_command_activation_restores_every_previous_file(self) -> None:
        self.run_installer()
        releases = self.install_root / "releases"
        release = releases / "v1.2.3"
        previous = {path.name: path.read_bytes() for path in release.iterdir()}
        command_target = os.readlink(self.bin_dir / "viewr")

        result = self.run_installer(fail_move="command", check=False)

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("previous release was restored", result.stderr)
        self.assertEqual(
            {path.name: path.read_bytes() for path in release.iterdir()}, previous
        )
        self.assertEqual(os.readlink(self.bin_dir / "viewr"), command_target)
        self.assertEqual(list(releases.glob(".backup-*")), [])
        self.assertEqual(list(releases.glob(".installing-*")), [])
        self.assertEqual(list(self.bin_dir.glob(".viewr-link-*")), [])

    def test_failed_command_restore_reports_and_retains_backup(self) -> None:
        self.run_installer()
        releases = self.install_root / "releases"
        release = releases / "v1.2.3"
        previous = {path.name: path.read_bytes() for path in release.iterdir()}

        result = self.run_installer(fail_move="command_restore", check=False)

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("could not activate the viewr command or restore", result.stderr)
        self.assertFalse(release.exists())
        backups = list(releases.glob(".backup-*"))
        self.assertEqual(len(backups), 1)
        self.assertIn(str(backups[0]), result.stderr)
        self.assertEqual(
            {path.name: path.read_bytes() for path in backups[0].iterdir()}, previous
        )
        self.assertEqual(list(releases.glob(".installing-*")), [])
        self.assertEqual(list(self.bin_dir.glob(".viewr-link-*")), [])

    def test_uninstall_removes_only_the_owned_release_and_launcher(self) -> None:
        data = self.home / "custom-data"
        applications = data / "applications"
        icons = data / "icons" / "hicolor" / "scalable" / "apps"
        for directory in (applications, icons):
            directory.mkdir(parents=True)
        unrelated = applications / "other.desktop"
        unrelated.write_bytes(b"keep another application")
        defaults = applications / "mimeapps.list"
        defaults.write_bytes(
            b"[Default Applications]\nimage/png=io.github.blisspixel.viewr.desktop\n"
        )
        self.run_installer()
        curl = self.fake_bin / "curl"
        curl.write_text(
            "#!/bin/sh\necho curl-called >&2\nexit 1\n",
            encoding="utf-8",
        )
        curl.chmod(0o755)

        result = self.run_installer(args=["uninstall"])

        self.assertEqual(result.returncode, 0)
        self.assertIn("Removed viewr", result.stdout)
        self.assertNotIn("curl-called", result.stderr)
        self.assertFalse(self.install_root.exists())
        self.assertFalse((self.bin_dir / "viewr").exists())
        self.assertFalse((applications / "io.github.blisspixel.viewr.desktop").exists())
        self.assertFalse((icons / "io.github.blisspixel.viewr.svg").exists())
        self.assertEqual(unrelated.read_bytes(), b"keep another application")
        self.assertEqual(
            defaults.read_bytes(),
            b"[Default Applications]\nimage/png=io.github.blisspixel.viewr.desktop\n",
        )

        again = self.run_installer(args=["uninstall"])
        self.assertEqual(again.returncode, 0)
        self.assertIn("viewr is not installed", again.stdout)

    def test_uninstall_keeps_an_unexpected_file_and_the_command(self) -> None:
        self.run_installer()
        release = self.install_root / "releases" / "v1.2.3"
        notes = release / "user-notes.txt"
        notes.write_bytes(b"keep these notes")
        command_target = os.readlink(self.bin_dir / "viewr")

        result = self.run_installer(args=["uninstall"], check=False)

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("unexpected path", result.stderr)
        self.assertEqual(notes.read_bytes(), b"keep these notes")
        self.assertEqual(os.readlink(self.bin_dir / "viewr"), command_target)

    def test_uninstall_refuses_a_command_outside_the_install_root(self) -> None:
        outside = self.root / "outside-viewr"
        outside.write_bytes(b"#!/bin/sh\nexit 0\n")
        (self.bin_dir / "viewr").symlink_to(outside)

        result = self.run_installer(args=["uninstall"], check=False)

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("not owned by the viewr installer", result.stderr)
        self.assertTrue((self.bin_dir / "viewr").is_symlink())
        self.assertFalse(self.install_root.exists())

    def test_help_prints_usage_and_names_viewr_update(self) -> None:
        for flag in ("--help", "-h"):
            with self.subTest(flag=flag):
                result = self.run_installer(args=[flag], extra_env={"HOME": ""})
                self.assertEqual(result.returncode, 0)
                self.assertIn("Usage: sh install.sh", result.stdout)
                self.assertIn("viewr update", result.stdout)
                self.assertIn("uninstall", result.stdout)

        extra_arg = self.run_installer(args=["--help", "extra"], check=False)
        self.assertNotEqual(extra_arg.returncode, 0)

    def test_install_closing_line_names_viewr_update_and_validates_xdg_data_home(
        self,
    ) -> None:
        bad_xdg = self.run_installer(
            check=False, extra_env={"XDG_DATA_HOME": "relative/data"}
        )
        self.assertNotEqual(bad_xdg.returncode, 0)
        self.assertIn("XDG_DATA_HOME must be an absolute path", bad_xdg.stderr)

        installed = self.run_installer()
        self.assertIn("run viewr update", installed.stdout)

    def test_install_preserves_symlink_at_previous_desktop_id(self) -> None:
        data = self.home / "custom-data"
        applications = data / "applications"
        applications.mkdir(parents=True)
        outside = self.root / "keep.txt"
        outside.write_text("keep", encoding="utf-8")
        legacy_link = applications / "com.github.blisspixel.viewr.desktop"
        legacy_link.symlink_to(outside)

        self.run_installer()

        self.assertTrue(legacy_link.is_symlink())
        self.assertEqual(outside.read_text(encoding="utf-8"), "keep")


class WindowsUpgradeTests(unittest.TestCase):
    """Exercise the upgrade checks with synthetic registry exports only."""

    @unittest.skipUnless(shutil.which("pwsh"), "PowerShell is required")
    def test_registry_drift_reports_only_affected_stages(self) -> None:
        script = (REPOSITORY_ROOT / "scripts" / "ci-update-from-v0.7.4.ps1").read_text(
            encoding="utf-8"
        )
        setup = script[
            script.index("$classesBefore =") : script.index("# The published")
        ]
        final = script[script.index('Compare-ClassesSnapshot "uninstall"') :]
        stages = [
            line
            for line in script.splitlines()
            if line.startswith("Compare-ClassesSnapshot ")
        ]
        self.assertEqual(len(stages), 7)
        with tempfile.TemporaryDirectory() as temp:
            fixture = Path(temp) / "registry.ps1"
            fixture.write_text(
                """
$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest
$root = $PSScriptRoot
function reg.exe($command, $key, $file, $overwrite) {
    [IO.File]::WriteAllText($file, "private fixture: $data")
    $global:LASTEXITCODE = 0
}
$data = "original"
"""
                + setup
                + '\n$data = "changed"\n'
                + stages[0]
                + '\n$data = "original"\n'
                + stages[1]
                + '\n$data = "changed"\ntry {\n'
                + final
                + "\n} catch { Write-Output $_.Exception.Message; exit 1 }\n",
                encoding="utf-8",
            )
            result = subprocess.run(
                ["pwsh", "-NoProfile", "-NonInteractive", "-File", str(fixture)],
                capture_output=True,
                text=True,
                timeout=30,
                check=False,
            )
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertEqual(result.stderr, "")
        self.assertEqual(
            result.stdout.strip(),
            r"HKCU\Software\Classes changed at checkpoints: published install, uninstall",
        )


class WindowsInstallerContractTests(unittest.TestCase):
    """Static safety checks on install.ps1 that run on every OS."""

    def test_uninstall_guards_null_or_empty_user_path_before_writing_registry(
        self,
    ) -> None:
        ps1 = (REPOSITORY_ROOT / "install.ps1").read_text(encoding="utf-8")
        marker = '$userPath = [Environment]::GetEnvironmentVariable("Path", "User")'
        start = ps1.index(marker)
        snippet = ps1[start : start + 420]
        self.assertIn("IsNullOrEmpty($userPath)", snippet)

    def test_network_requests_enforce_https_redirects_and_extraction_counts_real_bytes(
        self,
    ) -> None:
        ps1 = (REPOSITORY_ROOT / "install.ps1").read_text(encoding="utf-8")
        self.assertIn("function Invoke-HttpsRequest", ps1)
        self.assertIn("$request.AllowAutoRedirect = $false", ps1)
        self.assertIn("$request.Timeout = $TimeoutMs", ps1)
        self.assertIn("$request.ReadWriteTimeout = $TimeoutMs", ps1)
        self.assertIn('$nextUri.Scheme -cne "https"', ps1)
        self.assertNotIn("Invoke-RestMethod", ps1)
        self.assertNotIn("Invoke-WebRequest", ps1)
        self.assertNotIn("ExtractToDirectory(", ps1)
        self.assertIn("$extractedBytes += [int64]$read", ps1)
        self.assertIn("$extractedBytes -gt $maxUncompressedBytes", ps1)

    def test_unix_installer_hardens_ifs_staging_and_stored_zip_check(self) -> None:
        sh = INSTALLER.read_text(encoding="utf-8")
        self.assertIn("IFS=$(printf ' \\t\\nx')", sh)
        self.assertIn("IFS=${IFS%x}", sh)
        self.assertIn('mktemp -d "$releases_dir/.installing-$tag-XXXXXX"', sh)
        self.assertNotIn(".installing-$tag-$$", sh)
        self.assertNotIn(".backup-$tag-$$", sh)
        self.assertNotIn(".viewr-link-$$", sh)
        self.assertIn('$7 != "stor"', sh)

    def test_directory_deletes_retry_transient_windows_file_locks(self) -> None:
        ps1 = (REPOSITORY_ROOT / "install.ps1").read_text(encoding="utf-8")
        self.assertIn("function Remove-DirectoryWithRetry(", ps1)
        self.assertEqual(ps1.count("[IO.Directory]::Delete("), 1)
        self.assertIn("Remove-DirectoryWithRetry $stage", ps1)
        self.assertIn("Remove-DirectoryWithRetry $backup", ps1)
        self.assertIn("Remove-DirectoryWithRetry $temporary", ps1)
        self.assertIn("Remove-DirectoryWithRetry $InstallDir", ps1)

    def test_windows_installer_smoke_runs_offline_via_local_release(self) -> None:
        smoke = (REPOSITORY_ROOT / "scripts" / "install-windows-smoke.ps1").read_text(
            encoding="utf-8"
        )
        self.assertGreaterEqual(smoke.count("-LocalRelease $testRoot"), 4)
        self.assertNotIn("function Invoke-RestMethod", smoke)
        self.assertNotIn("function Invoke-WebRequest", smoke)

    def test_installers_scrub_viewr_decode_bin_before_staged_probes(self) -> None:
        ps1 = (REPOSITORY_ROOT / "install.ps1").read_text(encoding="utf-8")
        sh = INSTALLER.read_text(encoding="utf-8")
        self.assertIn('$startInfo.EnvironmentVariables.Remove("VIEWR_DECODE_BIN")', ps1)
        self.assertIn('unset VIEWR_DECODE_BIN; "$stage_dir/viewr" --version', sh)
        self.assertIn('unset VIEWR_DECODE_BIN; "$stage_dir/viewr" doctor', sh)


if __name__ == "__main__":
    unittest.main()
