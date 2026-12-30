from __future__ import annotations

import contextlib
import hashlib
import io
import json
import os
import re
import shutil
import struct
import subprocess
import tempfile
import unittest
import zipfile
import zlib
from pathlib import Path
from unittest import mock

from scripts import release_artifact

SOURCE_DATE_EPOCH = 1_788_000_000
PROJECT_ROOT = Path(__file__).resolve().parents[2]
TEST_WORKSPACE_VERSION = "1.2.3"
EXPECTED_DOCUMENTATION_PATHS = {
    "CHANGELOG.md",
    "CONTRIBUTING.md",
    "NOTICE",
    "README.md",
    "SECURITY.md",
    "THIRD_PARTY_LICENSES.txt",
    "assets/icon.svg",
    "assets/linux/viewr.desktop",
    "docs/ACCESSIBILITY.md",
    "docs/ARCHITECTURE.md",
    "docs/DESIGN.md",
    "docs/FORMATS.md",
    "docs/INSTALL.md",
    "docs/LOCAL-INTELLIGENCE.md",
    "docs/LOCALIZATION.md",
    "docs/PERFORMANCE.md",
    "docs/PUBLISHING.md",
    "docs/PRIVACY.md",
    "docs/PRODUCT-QUALITY.md",
    "docs/README.md",
    "docs/RATINGS.md",
    "docs/releases/v0.1.0.md",
    "docs/releases/v0.1.1.md",
    "docs/releases/v0.1.2.md",
    "docs/releases/v0.1.3.md",
    "docs/releases/v0.1.4.md",
    "docs/releases/v0.1.5.md",
    "docs/releases/v0.2.0.md",
    "docs/releases/v0.3.0.md",
    "docs/releases/v0.4.0.md",
    "docs/releases/v0.5.0.md",
    "docs/releases/v0.6.0.md",
    "docs/releases/v0.6.1.md",
    "docs/releases/v0.6.2.md",
    "docs/releases/v0.6.3.md",
    "docs/releases/v0.6.4.md",
    "docs/releases/v0.6.5.md",
    "docs/releases/v0.7.0.md",
    "docs/releases/v0.7.1.md",
    "docs/releases/v0.7.2.md",
    "docs/releases/v0.7.3.md",
    "docs/releases/v0.7.4.md",
    "docs/ROADMAP.md",
    "docs/SANDBOX_PLAN.md",
    "docs/screenshots/viewr-dark-example.png",
    "docs/screenshots/viewr-tools-example.png",
    "docs/STACK.md",
    "docs/STANDARDS.md",
    "docs/VERIFY.md",
}


class ReleaseArtifactTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary_directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary_directory.cleanup)
        self.repository = Path(self.temporary_directory.name)
        (self.repository / "target" / "release").mkdir(parents=True)
        (self.repository / "Cargo.toml").write_text(
            f'[workspace.package]\nversion = "{TEST_WORKSPACE_VERSION}"\n',
            encoding="utf-8",
        )
        (self.repository / "rust-toolchain.toml").write_text(
            '[toolchain]\nchannel = "1.96.0"\n',
            encoding="utf-8",
        )
        for relative_path in {
            *EXPECTED_DOCUMENTATION_PATHS,
            f"docs/releases/v{TEST_WORKSPACE_VERSION}.md",
        }:
            documentation = self.repository / relative_path
            documentation.parent.mkdir(parents=True, exist_ok=True)
            if relative_path in release_artifact.BINARY_DOCUMENTATION_PATHS:
                documentation.write_bytes(self.png_bytes())
            else:
                documentation.write_text(
                    (
                        "# viewr\n\n"
                        "[Security](SECURITY.md)\n"
                        "[Design](docs/DESIGN.md)\n"
                        "[License](LICENSE)\n"
                        "[Section](#supported)\n"
                        "[Website](https://example.invalid/viewr)\n"
                        if relative_path == "README.md"
                        else f"# {documentation.stem}\n"
                    ),
                    encoding="utf-8",
                )
        (self.repository / "LICENSE").write_bytes(b"license\n")

    @staticmethod
    def png_bytes() -> bytes:
        def chunk(kind: bytes, data: bytes) -> bytes:
            checksum = zlib.crc32(kind + data) & 0xFFFFFFFF
            return (
                struct.pack(">I", len(data)) + kind + data + struct.pack(">I", checksum)
            )

        header = struct.pack(">IIBBBBB", 1, 1, 8, 6, 0, 0, 0)
        pixels = zlib.compress(b"\x00\x00\x00\x00\xff")
        return (
            b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", header)
            + chunk(b"IDAT", pixels)
            + chunk(b"IEND", b"")
        )

    def write_binaries(self, target: str) -> Path:
        binary_directory = self.repository / "target" / "release"
        suffix = ".exe" if target.endswith("-windows-msvc") else ""
        (binary_directory / f"viewr{suffix}").write_bytes(
            self.binary_bytes(target, b"main")
        )
        (binary_directory / f"viewr-decode{suffix}").write_bytes(
            self.binary_bytes(target, b"worker")
        )
        return binary_directory

    @staticmethod
    def binary_bytes(target: str, payload: bytes) -> bytes:
        if target == "x86_64-pc-windows-msvc":
            header = bytearray(512)
            header[:2] = b"MZ"
            header[60:64] = (64).to_bytes(4, "little")
            header[64:70] = b"PE\0\0\x64\x86"
            header[70:72] = (1).to_bytes(2, "little")
            header[84:86] = (112).to_bytes(2, "little")
            header[86:88] = (2).to_bytes(2, "little")
            header[88:90] = (0x020B).to_bytes(2, "little")
            header[104:108] = (0x1000).to_bytes(4, "little")
            header[200:208] = b".text\0\0\0"
            header[208:212] = len(payload).to_bytes(4, "little")
            header[212:216] = (0x1000).to_bytes(4, "little")
            header[216:220] = len(payload).to_bytes(4, "little")
            header[220:224] = len(header).to_bytes(4, "little")
            header[236:240] = (0x60000020).to_bytes(4, "little")
            return bytes(header) + payload
        if target in release_artifact.LINUX_MACHINES:
            header = bytearray(120)
            header[:7] = b"\x7fELF\x02\x01\x01"
            header[16:18] = (3).to_bytes(2, "little")
            machine = release_artifact.LINUX_MACHINES[target][0]
            header[18:20] = machine.to_bytes(2, "little")
            header[20:24] = (1).to_bytes(4, "little")
            header[24:32] = (0x400078).to_bytes(8, "little")
            header[32:40] = (64).to_bytes(8, "little")
            header[52:54] = (64).to_bytes(2, "little")
            header[54:56] = (56).to_bytes(2, "little")
            header[56:58] = (1).to_bytes(2, "little")
            header[64:68] = (1).to_bytes(4, "little")
            header[68:72] = (5).to_bytes(4, "little")
            header[72:80] = (0).to_bytes(8, "little")
            header[80:88] = (0x400000).to_bytes(8, "little")
            file_size = len(header) + len(payload)
            header[96:104] = file_size.to_bytes(8, "little")
            header[104:112] = file_size.to_bytes(8, "little")
            header[112:120] = (0x1000).to_bytes(8, "little")
            return bytes(header) + payload
        cpu = 0x0100000C if target == "aarch64-apple-darwin" else 0x01000007
        deployment = (
            struct.pack("<8I", 0x32, 32, 1, 0xB0000, 0x1A0500, 1, 3, 1)
            if target == "aarch64-apple-darwin"
            else struct.pack("<4I", 0x24, 16, 0xA0C00, 0x1A0500)
        )
        header = bytearray(128) + deployment
        header[:4] = b"\xcf\xfa\xed\xfe"
        header[4:8] = cpu.to_bytes(4, "little")
        header[12:16] = (2).to_bytes(4, "little")
        header[16:20] = (3).to_bytes(4, "little")
        header[20:24] = (96 + len(deployment)).to_bytes(4, "little")
        header[32:36] = (0x19).to_bytes(4, "little")
        header[36:40] = (72).to_bytes(4, "little")
        header[40:56] = b"__TEXT".ljust(16, b"\0")
        header[56:64] = (0x100000000).to_bytes(8, "little")
        file_size = len(header) + len(payload)
        header[64:72] = file_size.to_bytes(8, "little")
        header[72:80] = (0).to_bytes(8, "little")
        header[80:88] = file_size.to_bytes(8, "little")
        header[88:92] = (7).to_bytes(4, "little")
        header[92:96] = (5).to_bytes(4, "little")
        header[104:108] = (0x80000028).to_bytes(4, "little")
        header[108:112] = (24).to_bytes(4, "little")
        header[112:120] = len(header).to_bytes(8, "little")
        return bytes(header) + payload

    def build(self, target: str = "x86_64-pc-windows-msvc") -> Path:
        return release_artifact.build_release_artifact(
            repository_root=self.repository,
            target=target,
            binary_directory=self.write_binaries(target),
            source_date_epoch=SOURCE_DATE_EPOCH,
        )

    def make_directory_symlink(self, link: Path, target: Path) -> None:
        try:
            link.symlink_to(target, target_is_directory=True)
        except (NotImplementedError, OSError) as error:
            self.skipTest(f"directory symlinks are unavailable: {error}")
        self.addCleanup(link.unlink)

    def test_binary_directory_allows_a_host_alias_above_target(self) -> None:
        alias = self.repository.parent / f"{self.repository.name}-alias"
        self.make_directory_symlink(alias, self.repository)

        resolved = release_artifact._require_directory_below_target(
            self.repository.resolve(), alias / "target" / "release"
        )

        self.assertEqual(resolved, (self.repository / "target" / "release").resolve())

    def test_binary_directory_rejects_a_link_inside_target(self) -> None:
        linked_release = self.repository / "target" / "linked-release"
        self.make_directory_symlink(
            linked_release, self.repository / "target" / "release"
        )

        with self.assertRaisesRegex(
            release_artifact.ReleaseError, "link or reparse point"
        ):
            release_artifact._require_directory_below_target(
                self.repository.resolve(), linked_release
            )

    def test_build_is_deterministic_and_archive_contract_verifies(self) -> None:
        archive = self.build()
        first_bytes = archive.read_bytes()
        first_sidecar = archive.with_suffix(archive.suffix + ".sha256").read_bytes()

        os.utime(self.repository / "target" / "release" / "viewr.exe", None)
        rebuilt = self.build()

        self.assertEqual(rebuilt, archive)
        self.assertEqual(rebuilt.read_bytes(), first_bytes)
        self.assertEqual(
            rebuilt.with_suffix(rebuilt.suffix + ".sha256").read_bytes(),
            first_sidecar,
        )
        manifest = release_artifact.verify_release_artifact(rebuilt)
        self.assertEqual(manifest["version"], TEST_WORKSPACE_VERSION)
        self.assertEqual(manifest["target"], "x86_64-pc-windows-msvc")
        self.assertEqual(manifest["rust_toolchain"], "1.96.0")
        self.assertEqual(manifest["source_date_epoch"], SOURCE_DATE_EPOCH)

        prefix = f"viewr-{TEST_WORKSPACE_VERSION}-x86_64-pc-windows-msvc"
        expected_documentation_paths = {
            *EXPECTED_DOCUMENTATION_PATHS,
            f"docs/releases/v{TEST_WORKSPACE_VERSION}.md",
        }
        with zipfile.ZipFile(rebuilt) as archive_file:
            self.assertEqual(
                set(archive_file.namelist()),
                {
                    f"{prefix}/LICENSE",
                    f"{prefix}/bin/viewr-decode.exe",
                    f"{prefix}/bin/viewr.exe",
                    f"{prefix}/release-manifest.json",
                    *(f"{prefix}/{path}" for path in expected_documentation_paths),
                },
            )
            manifest_bytes = archive_file.read(f"{prefix}/release-manifest.json")
            self.assertTrue(manifest_bytes.endswith(b"\n"))
            self.assertEqual(json.loads(manifest_bytes), manifest)

    def test_build_requires_release_notes_for_the_workspace_version(self) -> None:
        current_notes = (
            self.repository / "docs" / "releases" / f"v{TEST_WORKSPACE_VERSION}.md"
        )
        current_notes.unlink()

        with self.assertRaisesRegex(
            release_artifact.ReleaseError,
            rf"docs/releases/v{re.escape(TEST_WORKSPACE_VERSION)}\.md",
        ):
            self.build()

    def test_build_rejects_an_unresolved_local_readme_link(self) -> None:
        (self.repository / "README.md").write_text(
            "# viewr\n\n[Missing](docs/MISSING.md)\n", encoding="utf-8"
        )
        with self.assertRaisesRegex(
            release_artifact.ReleaseError, "unresolved local link"
        ):
            self.build()

    def test_build_rejects_an_invalid_documentation_asset(self) -> None:
        screenshot = self.repository / "docs/screenshots/viewr-tools-example.png"
        screenshot.write_bytes(b"not a PNG")
        with self.assertRaisesRegex(release_artifact.ReleaseError, "valid PNG"):
            self.build()

    def test_build_rejects_a_corrupt_documentation_asset(self) -> None:
        screenshot = self.repository / "docs/screenshots/viewr-tools-example.png"
        corrupt = bytearray(self.png_bytes())
        corrupt[24] ^= 1
        screenshot.write_bytes(corrupt)
        with self.assertRaisesRegex(release_artifact.ReleaseError, "PNG checksum"):
            self.build()

    def test_build_rejects_an_oversized_documentation_asset(self) -> None:
        screenshot = self.repository / "docs/screenshots/viewr-tools-example.png"
        with screenshot.open("wb") as output:
            output.seek(release_artifact.MAX_DOCUMENTATION_ASSET_BYTES)
            output.write(b"\0")
        with self.assertRaisesRegex(release_artifact.ReleaseError, "size limit"):
            self.build()

    def test_verify_release_set_requires_every_supported_target_and_no_extras(
        self,
    ) -> None:
        for target in release_artifact.SUPPORTED_TARGETS:
            self.build(target)
        release_directory = self.repository / "target" / "release-artifacts"

        manifests = release_artifact.verify_release_set(release_directory, "v1.2.3")
        self.assertEqual(set(manifests), release_artifact.SUPPORTED_TARGETS)

        extra = release_directory / "unexpected.txt"
        extra.write_text("unexpected\n", encoding="utf-8")
        with self.assertRaisesRegex(
            release_artifact.ReleaseError, "release asset set mismatch"
        ):
            release_artifact.verify_release_set(release_directory, "v1.2.3")
        extra.unlink()

        missing_sidecar = next(release_directory.glob("*.zip.sha256"))
        missing_sidecar.unlink()
        with self.assertRaisesRegex(
            release_artifact.ReleaseError, "release asset set mismatch"
        ):
            release_artifact.verify_release_set(release_directory, "v1.2.3")

        with self.assertRaisesRegex(release_artifact.ReleaseError, "semantic version"):
            release_artifact.verify_release_set(release_directory, "1.2.3")

    def test_build_rejects_missing_worker_and_mismatched_tag(self) -> None:
        binary_directory = self.repository / "target" / "release"
        (binary_directory / "viewr.exe").write_bytes(
            self.binary_bytes("x86_64-pc-windows-msvc", b"main")
        )
        with self.assertRaisesRegex(release_artifact.ReleaseError, "viewr-decode.exe"):
            release_artifact.build_release_artifact(
                repository_root=self.repository,
                target="x86_64-pc-windows-msvc",
                binary_directory=binary_directory,
                source_date_epoch=SOURCE_DATE_EPOCH,
            )

        (binary_directory / "viewr-decode.exe").write_bytes(
            self.binary_bytes("x86_64-pc-windows-msvc", b"worker")
        )
        with self.assertRaisesRegex(release_artifact.ReleaseError, "v1.2.3"):
            release_artifact.build_release_artifact(
                repository_root=self.repository,
                target="x86_64-pc-windows-msvc",
                binary_directory=binary_directory,
                source_date_epoch=SOURCE_DATE_EPOCH,
                expected_tag="v1.2.4",
            )

    def test_build_rejects_binary_directory_outside_target(self) -> None:
        external = self.repository / "external"
        external.mkdir()
        with self.assertRaisesRegex(release_artifact.ReleaseError, "target directory"):
            release_artifact.build_release_artifact(
                repository_root=self.repository,
                target="x86_64-unknown-linux-gnu",
                binary_directory=external,
                source_date_epoch=SOURCE_DATE_EPOCH,
            )

    def test_build_rejects_binary_format_that_disagrees_with_target(self) -> None:
        binary_directory = self.repository / "target" / "release"
        linux_binary = self.binary_bytes("x86_64-unknown-linux-gnu", b"mislabeled")
        (binary_directory / "viewr").write_bytes(linux_binary)
        (binary_directory / "viewr-decode").write_bytes(linux_binary)

        with self.assertRaisesRegex(release_artifact.ReleaseError, "Mach-O"):
            release_artifact.build_release_artifact(
                repository_root=self.repository,
                target="x86_64-apple-darwin",
                binary_directory=binary_directory,
                source_date_epoch=SOURCE_DATE_EPOCH,
            )

    def test_target_validation_requires_executable_mapped_entry_points(self) -> None:
        cases = (
            ("x86_64-pc-windows-msvc", 236, 0x40000020, 4),
            ("x86_64-unknown-linux-gnu", 68, 4, 4),
            ("aarch64-unknown-linux-gnu", 68, 4, 4),
            ("x86_64-apple-darwin", 92, 1, 4),
            ("aarch64-apple-darwin", 92, 1, 4),
        )
        for target, protection_offset, non_executable, width in cases:
            with self.subTest(target=target, failure="non-executable segment"):
                binary = bytearray(self.binary_bytes(target, b"payload"))
                binary[protection_offset : protection_offset + width] = (
                    non_executable.to_bytes(width, "little")
                )
                with self.assertRaisesRegex(
                    release_artifact.ReleaseError, "entry point"
                ):
                    release_artifact._require_binary_target_bytes(
                        bytes(binary), len(binary), target, "test binary"
                    )

            with self.subTest(target=target, failure="unmapped entry point"):
                binary = bytearray(self.binary_bytes(target, b"payload"))
                if target == "x86_64-pc-windows-msvc":
                    binary[104:108] = (0x2000).to_bytes(4, "little")
                elif target in release_artifact.LINUX_MACHINES:
                    binary[24:32] = (0x500000).to_bytes(8, "little")
                else:
                    binary[112:120] = len(binary).to_bytes(8, "little")
                with self.assertRaisesRegex(
                    release_artifact.ReleaseError, "entry point"
                ):
                    release_artifact._require_binary_target_bytes(
                        bytes(binary), len(binary), target, "test binary"
                    )

    def test_target_validation_rejects_malformed_executable_structures(self) -> None:
        def assert_invalid(
            target: str,
            binary: bytes | bytearray,
            message: str,
            *,
            file_size: int | None = None,
        ) -> None:
            payload = bytes(binary)
            with self.assertRaisesRegex(release_artifact.ReleaseError, message):
                release_artifact._require_binary_target_bytes(
                    payload,
                    len(payload) if file_size is None else file_size,
                    target,
                    "test binary",
                )

        windows = "x86_64-pc-windows-msvc"
        assert_invalid(windows, b"MZ", "Windows PE executable")
        invalid_offset = bytearray(64)
        invalid_offset[:2] = b"MZ"
        invalid_offset[60:64] = (1024 * 1024 + 1).to_bytes(4, "little")
        assert_invalid(windows, invalid_offset, "header offset")
        invalid_machine = bytearray(self.binary_bytes(windows, b"payload"))
        invalid_machine[68:70] = (0x014C).to_bytes(2, "little")
        assert_invalid(windows, invalid_machine, "structurally valid")
        invalid_section = bytearray(self.binary_bytes(windows, b"payload"))
        invalid_section[220:224] = len(invalid_section).to_bytes(4, "little")
        assert_invalid(windows, invalid_section, "out-of-bounds")

        linux = "x86_64-unknown-linux-gnu"
        assert_invalid(linux, b"\x7fELF", "complete x86-64 ELF")
        invalid_machine = bytearray(self.binary_bytes(linux, b"payload"))
        invalid_machine[18:20] = (0xB7).to_bytes(2, "little")
        assert_invalid(linux, invalid_machine, "structurally valid x86-64")
        linux_arm = "aarch64-unknown-linux-gnu"
        assert_invalid(linux_arm, b"\x7fELF", "complete AArch64 ELF")
        assert_invalid(
            linux_arm,
            self.binary_bytes(linux, b"payload"),
            "structurally valid AArch64",
        )
        invalid_segment = bytearray(self.binary_bytes(linux, b"payload"))
        invalid_size = len(invalid_segment) + 1
        invalid_segment[96:104] = invalid_size.to_bytes(8, "little")
        invalid_segment[104:112] = invalid_size.to_bytes(8, "little")
        assert_invalid(linux, invalid_segment, "out-of-bounds")

        macos = "x86_64-apple-darwin"
        assert_invalid(macos, b"", "thin 64-bit Mach-O")
        invalid_command = bytearray(self.binary_bytes(macos, b"payload"))
        invalid_command[36:40] = (4).to_bytes(4, "little")
        assert_invalid(macos, invalid_command, "invalid Mach-O load command")
        truncated_segment = bytearray(self.binary_bytes(macos, b"payload"))
        truncated_segment[36:40] = (64).to_bytes(4, "little")
        assert_invalid(macos, truncated_segment, "truncated Mach-O segment")
        invalid_segment = bytearray(self.binary_bytes(macos, b"payload"))
        invalid_segment[96:100] = (1).to_bytes(4, "little")
        assert_invalid(macos, invalid_segment, "invalid Mach-O segment")
        truncated_entry = bytearray(self.binary_bytes(macos, b"payload"))
        truncated_entry[108:112] = (16).to_bytes(4, "little")
        assert_invalid(macos, truncated_entry, "truncated Mach-O entry-point")
        truncated_commands = bytearray(self.binary_bytes(macos, b"payload"))
        truncated_commands[16:20] = (2).to_bytes(4, "little")
        truncated_commands[20:24] = (16).to_bytes(4, "little")
        truncated_commands[32:36] = (0).to_bytes(4, "little")
        truncated_commands[36:40] = (12).to_bytes(4, "little")
        assert_invalid(macos, truncated_commands, "truncated Mach-O load command")
        malformed_commands = bytearray(self.binary_bytes(macos, b"payload"))
        malformed_commands.extend(b"\0" * 8)
        malformed_commands[20:24] = (120).to_bytes(4, "little")
        assert_invalid(macos, malformed_commands, "malformed Mach-O load commands")

    def test_macos_deployment_commands(self) -> None:
        arm = "aarch64-apple-darwin"
        intel = "x86_64-apple-darwin"
        for target, offset, value in (
            (arm, 128, 0),  # Missing deployment command
            (arm, 132, 16),  # Truncated LC_BUILD_VERSION
            (arm, 136, 2),  # iOS
            (arm, 140, 0xC0000),  # macOS 12
            (arm, 148, 2),  # Missing build tool record
            (intel, 128, 0x25),  # LC_VERSION_MIN_IPHONEOS
            (intel, 132, 8),  # Truncated LC_VERSION_MIN_MACOSX
            (intel, 136, 0xA0D00),  # macOS 10.13
        ):
            with self.subTest(target=target, offset=offset, value=value):
                binary = bytearray(self.binary_bytes(target, b"payload"))
                struct.pack_into("<I", binary, offset, value)
                with self.assertRaisesRegex(
                    release_artifact.ReleaseError, "macOS deployment"
                ):
                    release_artifact._require_binary_target_bytes(
                        bytes(binary),
                        len(binary),
                        target,
                        "test binary",
                        archive_version="0.8.14",
                    )

        binary = bytearray(self.binary_bytes(arm, b"payload"))
        struct.pack_into("<II", binary, 16, 4, 128)
        binary[128:160] = struct.pack("<4I", 0x24, 16, 0xB0000, 0) * 2
        with self.assertRaisesRegex(
            release_artifact.ReleaseError, "invalid macOS deployment"
        ):
            release_artifact._require_binary_target_bytes(
                bytes(binary), len(binary), arm, "test binary"
            )

        binary = bytearray(self.binary_bytes(intel, b"payload"))
        binary[144:144] = binary[128:144]
        struct.pack_into("<II", binary, 16, 4, 128)
        with self.assertRaisesRegex(
            release_artifact.ReleaseError, "duplicate macOS deployment"
        ):
            release_artifact._require_binary_target_bytes(
                bytes(binary), len(binary), intel, "test binary"
            )

    def test_macos_deployment_preserves_historical_archive_verification(self) -> None:
        target = "aarch64-apple-darwin"
        binary = bytearray(self.binary_bytes(target, b"payload"))
        struct.pack_into("<I", binary, 128, 0)
        release_artifact._require_binary_target_bytes(
            bytes(binary),
            len(binary),
            target,
            "historical binary",
            archive_version="0.8.13",
        )
        with self.assertRaisesRegex(release_artifact.ReleaseError, "macOS deployment"):
            release_artifact._require_binary_target_bytes(
                bytes(binary), len(binary), target, "new binary"
            )

    def test_darwin_archive_passes_its_version_to_both_binary_checks(self) -> None:
        target = "aarch64-apple-darwin"
        for version in ("0.8.13", "0.8.14", "0.8.15"):
            with self.subTest(version=version):
                (self.repository / "Cargo.toml").write_text(
                    f'[workspace.package]\nversion = "{version}"\n', encoding="utf-8"
                )
                for name in release_artifact._archive_documentation_paths(version):
                    path = self.repository / name
                    if not path.exists():
                        path.parent.mkdir(parents=True, exist_ok=True)
                        if name in release_artifact.BINARY_DOCUMENTATION_PATHS:
                            path.write_bytes(self.png_bytes())
                            continue
                        path.write_text("# Synthetic release notes\n", encoding="utf-8")
                archive = self.build(target)
                with mock.patch.object(
                    release_artifact,
                    "_require_binary_target_bytes",
                    wraps=release_artifact._require_binary_target_bytes,
                ) as verify:
                    release_artifact.verify_release_artifact(archive)
                self.assertCountEqual(
                    [
                        (call.args[3], call.kwargs["archive_version"])
                        for call in verify.call_args_list
                    ],
                    [
                        ("archive member bin/viewr", version),
                        ("archive member bin/viewr-decode", version),
                    ],
                )

    def test_verifier_revalidates_exact_archived_binary_formats(self) -> None:
        target = "x86_64-unknown-linux-gnu"
        archive = self.build(target)
        manifest = release_artifact.verify_release_artifact(archive)
        prefix = "viewr-1.2.3-x86_64-unknown-linux-gnu"
        with zipfile.ZipFile(archive) as source:
            payloads = {
                record["path"]: source.read(f"{prefix}/{record['path']}")
                for record in manifest["files"]
            }

        wrong_binary = self.binary_bytes("x86_64-pc-windows-msvc", b"mislabeled")
        payloads["bin/viewr"] = wrong_binary
        payloads["bin/viewr-decode"] = wrong_binary
        for record in manifest["files"]:
            payload = payloads[record["path"]]
            record["size"] = len(payload)
            record["sha256"] = hashlib.sha256(payload).hexdigest()
        entries = [
            release_artifact.ArchiveEntry(
                record["path"],
                int(record["mode"], 8),
                payloads[record["path"]],
            )
            for record in manifest["files"]
        ]
        release_artifact._write_archive(
            archive,
            prefix,
            entries,
            manifest,
            release_artifact._zip_timestamp(SOURCE_DATE_EPOCH),
        )
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        sidecar = archive.with_suffix(archive.suffix + ".sha256")
        sidecar.write_text(f"{digest}  {archive.name}\n", encoding="ascii")

        with self.assertRaisesRegex(release_artifact.ReleaseError, "ELF executable"):
            release_artifact.verify_release_artifact(archive)

    def test_verifier_rejects_tampering_before_extracting_members(self) -> None:
        archive = self.build("x86_64-unknown-linux-gnu")
        data = bytearray(archive.read_bytes())
        data[len(data) // 2] ^= 1
        archive.write_bytes(data)

        with self.assertRaisesRegex(release_artifact.ReleaseError, "checksum"):
            release_artifact.verify_release_artifact(archive)

    def test_verifier_rejects_unsafe_member_with_recomputed_sidecar(self) -> None:
        archive = self.build("x86_64-unknown-linux-gnu")
        with zipfile.ZipFile(archive, mode="a", compression=zipfile.ZIP_STORED) as file:
            file.writestr("../escape", b"not allowed")
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        sidecar = archive.with_suffix(archive.suffix + ".sha256")
        sidecar.write_text(f"{digest}  {archive.name}\n", encoding="ascii")

        with self.assertRaisesRegex(release_artifact.ReleaseError, "unsafe path"):
            release_artifact.verify_release_artifact(archive)

    def test_verifier_rejects_trailing_data_with_recomputed_sidecar(self) -> None:
        archive = self.build("x86_64-unknown-linux-gnu")
        with archive.open("ab") as output:
            output.write(b"trailing payload")
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        sidecar = archive.with_suffix(archive.suffix + ".sha256")
        sidecar.write_text(f"{digest}  {archive.name}\n", encoding="ascii")

        with self.assertRaisesRegex(release_artifact.ReleaseError, "ZIP envelope"):
            release_artifact.verify_release_artifact(archive)

    def test_sidecar_is_standard_sha256_format(self) -> None:
        archive = self.build("aarch64-apple-darwin")
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        sidecar = archive.with_suffix(archive.suffix + ".sha256")
        self.assertEqual(
            sidecar.read_text(encoding="ascii"), f"{digest}  {archive.name}\n"
        )

    def test_cli_builds_verifies_and_reports_contract_errors(self) -> None:
        target = "x86_64-pc-windows-msvc"
        binary_directory = self.write_binaries(target)
        output = io.StringIO()
        with (
            mock.patch.object(release_artifact, "REPOSITORY_ROOT", self.repository),
            mock.patch.dict(
                os.environ,
                {"VIEWR_RELEASE_TAG": "v1.2.3"},
                clear=True,
            ),
            mock.patch("sys.stdout", output),
        ):
            exit_code = release_artifact.main(
                [
                    "build",
                    "--target",
                    target,
                    "--binary-dir",
                    str(binary_directory),
                    "--source-date-epoch",
                    str(SOURCE_DATE_EPOCH),
                    "--expected-tag-from-env",
                ]
            )
        self.assertEqual(exit_code, 0)
        self.assertIn("created and verified", output.getvalue())

        archive = (
            self.repository
            / "target"
            / "release-artifacts"
            / "viewr-1.2.3-x86_64-pc-windows-msvc.zip"
        )
        output = io.StringIO()
        with (
            mock.patch.object(release_artifact, "REPOSITORY_ROOT", self.repository),
            mock.patch("sys.stdout", output),
        ):
            exit_code = release_artifact.main(["verify", str(archive)])
        self.assertEqual(exit_code, 0)
        self.assertIn("verified", output.getvalue())

        error_output = io.StringIO()
        with (
            mock.patch.object(release_artifact, "REPOSITORY_ROOT", self.repository),
            mock.patch.dict(
                os.environ,
                {"VIEWR_RELEASE_TAG": "v1.2.3;Write-Output injected"},
                clear=True,
            ),
            mock.patch("sys.stderr", error_output),
        ):
            exit_code = release_artifact.main(
                [
                    "build",
                    "--target",
                    target,
                    "--binary-dir",
                    str(binary_directory),
                    "--source-date-epoch",
                    str(SOURCE_DATE_EPOCH),
                    "--expected-tag-from-env",
                ]
            )
        self.assertEqual(exit_code, 1)
        self.assertIn("release tag must be v1.2.3", error_output.getvalue())

    def test_release_workflow_passes_tag_as_data_not_shell_source(self) -> None:
        workflow = (PROJECT_ROOT / ".github" / "workflows" / "release.yml").read_text(
            encoding="utf-8"
        )
        self.assertGreaterEqual(
            workflow.count("VIEWR_RELEASE_TAG: ${{ github.ref_name }}"), 2
        )
        self.assertGreaterEqual(workflow.count("--expected-tag-from-env"), 2)
        self.assertNotIn("--expected-tag ${{", workflow)
        self.assertNotIn('--expected-tag "${{', workflow)
        validate_idx = workflow.index("name: Validate release tag and notes")
        verify_set_idx = workflow.index("name: Verify the exact release asset set")
        self.assertLess(validate_idx, verify_set_idx)

    def test_verify_set_cli_supports_expected_tag_from_env(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            missing_dir = Path(temporary)
            error_output = io.StringIO()
            with (
                mock.patch.dict(os.environ, {}, clear=False) as patched_env,
                contextlib.redirect_stderr(error_output),
            ):
                patched_env.pop("VIEWR_RELEASE_TAG", None)
                exit_code = release_artifact.main(
                    ["verify-set", str(missing_dir), "--expected-tag-from-env"]
                )
            self.assertEqual(exit_code, 1)
            self.assertIn(
                "VIEWR_RELEASE_TAG is required with --expected-tag-from-env",
                error_output.getvalue(),
            )

            stdout = io.StringIO()
            with (
                mock.patch.dict(
                    os.environ, {"VIEWR_RELEASE_TAG": "v1.2.3"}, clear=False
                ),
                mock.patch.object(
                    release_artifact, "verify_release_set"
                ) as verify_mock,
                contextlib.redirect_stdout(stdout),
            ):
                exit_code = release_artifact.main(
                    ["verify-set", str(missing_dir), "--expected-tag-from-env"]
                )
            self.assertEqual(exit_code, 0)
            verify_mock.assert_called_once_with(missing_dir, "v1.2.3")
            self.assertIn("for v1.2.3", stdout.getvalue())

    def test_manual_release_workflow_runs_can_never_publish(self) -> None:
        workflow = (PROJECT_ROOT / ".github" / "workflows" / "release.yml").read_text(
            encoding="utf-8"
        )

        self.assertIn("workflow_dispatch:", workflow)
        self.assertIn(
            "if: github.event_name == 'push' && github.ref_type == 'tag'", workflow
        )
        self.assertNotIn("\n    if: github.ref_type == 'tag'\n", workflow)
        self.assertIn("name: product-quality-fixtures", workflow)
        self.assertEqual(
            workflow.count(
                "compression-level: ${{ github.ref_type == 'tag' && 6 || 0 }}"
            ),
            2,
        )
        self.assertIn(
            "if: github.ref_type != 'tag' && matrix.target == 'x86_64-unknown-linux-gnu'",
            workflow,
        )
        self.assertEqual(
            workflow.count("${{ runner.temp }}/product-quality-fixtures"),
            3,
        )
        self.assertNotIn("target/product-quality-fixtures", workflow)
        self.assertIn("pattern: viewr-*", workflow)

    def test_release_workflow_uses_reviewed_notes_and_immutable_installers(
        self,
    ) -> None:
        workflow = (PROJECT_ROOT / ".github" / "workflows" / "release.yml").read_text(
            encoding="utf-8"
        )
        self.assertIn('notes_file="docs/releases/${tag}.md"', workflow)
        self.assertIn('--notes-file "$notes_file"', workflow)
        self.assertNotIn("--generate-notes", workflow)
        self.assertIn("install.ps1.sha256", workflow)
        self.assertIn("install.sh.sha256", workflow)
        self.assertIn("Attest every release asset", workflow)
        self.assertIn("Release assets do not match the exact expected set", workflow)
        attest = workflow.index('gh attestation verify "$asset"')
        undraft = workflow.index('gh release edit "$tag" --draft=false --latest')
        self.assertLess(attest, undraft)
        self.assertIn("--deny-self-hosted-runners", workflow)
        self.assertIn(
            "--signer-workflow blisspixel/viewr/.github/workflows/release.yml",
            workflow,
        )
        self.assertIn("name: Verify the published release", workflow)
        self.assertLess(undraft, workflow.index("name: Verify the published release"))
        self.assertIn("scripts/release_artifact.py verify-published", workflow)
        for option in ("--source-digest", "--signer-digest", "--expected-commit"):
            self.assertIn(f'{option} "$GITHUB_SHA"', workflow)
        self.assertIn('--tag "$GITHUB_REF_NAME"', workflow)
        self.assertIn("--repo blisspixel/viewr", workflow)

    def test_public_and_compiled_installers_use_immutable_release_assets(
        self,
    ) -> None:
        public_surfaces = [
            PROJECT_ROOT / "README.md",
            PROJECT_ROOT / "docs" / "INSTALL.md",
        ]
        public_commands = "\n".join(
            path.read_text(encoding="utf-8") for path in public_surfaces
        )
        compiled_commands = (
            PROJECT_ROOT / "crates" / "viewr" / "src" / "cli.rs"
        ).read_text(encoding="utf-8")
        combined = f"{public_commands}\n{compiled_commands}"
        self.assertNotIn("/main/install.ps1", combined)
        self.assertNotIn("/main/install.sh", combined)
        self.assertNotIn("/master/install.ps1", combined)
        self.assertNotIn("/master/install.sh", combined)
        self.assertIn("/releases/download/v0.8.15/install.ps1", public_commands)
        self.assertIn("/releases/download/v0.8.15/install.sh", public_commands)
        self.assertNotIn("/releases/download/v0.8.14/", public_commands)
        self.assertNotIn("/releases/download/v0.8.13/", public_commands)
        self.assertNotIn("/releases/download/v0.8.12/", public_commands)
        self.assertNotIn("/releases/download/v0.8.11/", public_commands)
        self.assertNotIn("/releases/download/v0.8.10/", public_commands)
        self.assertNotIn("/releases/download/v0.8.9/", public_commands)
        self.assertNotIn("/releases/download/v0.8.8/", public_commands)
        self.assertNotIn("/releases/download/v0.8.7/", public_commands)
        self.assertNotIn("/releases/download/v0.7.6/", public_commands)
        self.assertNotIn("/releases/download/v0.7.7/", public_commands)
        self.assertNotIn("/releases/download/v0.7.8/", public_commands)
        self.assertNotIn("/releases/download/v0.7.9/", public_commands)
        self.assertNotIn("/releases/download/v0.7.10/", public_commands)
        self.assertNotIn("/releases/download/v0.7.11/", public_commands)
        self.assertNotIn("/releases/download/v0.8.0/", public_commands)
        self.assertNotIn("/releases/download/v0.8.1/", public_commands)
        self.assertNotIn("/releases/download/v0.8.2/", public_commands)
        self.assertNotIn("/releases/download/v0.8.4/", public_commands)
        self.assertNotIn("/releases/download/v0.8.3/", public_commands)
        self.assertNotIn("/releases/download/v0.8.5/", public_commands)
        self.assertNotIn("/releases/download/v0.8.6/", public_commands)
        self.assertIn("/releases/download/v0.8.15/install.ps1", compiled_commands)
        self.assertIn("/releases/download/v0.8.15/install.sh", compiled_commands)
        self.assertNotIn("/releases/download/v0.8.14/", compiled_commands)
        self.assertNotIn("/releases/download/v0.8.13/", compiled_commands)
        self.assertNotIn("/releases/download/v0.8.12/", compiled_commands)
        self.assertNotIn("/releases/download/v0.8.11/", compiled_commands)
        self.assertNotIn("/releases/download/v0.8.10/", compiled_commands)
        self.assertNotIn("/releases/download/v0.8.9/", compiled_commands)
        self.assertNotIn("/releases/download/v0.8.8/", compiled_commands)
        self.assertNotIn("/releases/download/v0.8.6/", compiled_commands)
        self.assertNotIn("/releases/download/v0.8.5/", compiled_commands)
        self.assertNotIn("/releases/download/v0.8.3/", compiled_commands)
        self.assertNotIn("/releases/download/v0.8.4/", compiled_commands)
        self.assertNotIn("/releases/download/v0.8.2/", compiled_commands)
        self.assertNotIn("/releases/download/v0.8.1/", compiled_commands)
        self.assertNotIn("/releases/download/v0.8.0/", compiled_commands)
        self.assertNotIn("/releases/download/v0.7.11/", compiled_commands)
        self.assertNotIn("/releases/download/v0.7.10/", compiled_commands)

    def test_update_job_installs_the_workspace_candidate_over_published_v074(
        self,
    ) -> None:
        workflow = (PROJECT_ROOT / ".github" / "workflows" / "ci.yml").read_text(
            encoding="utf-8"
        )
        linux = (PROJECT_ROOT / "scripts" / "ci-update-from-v0.7.4.sh").read_text(
            encoding="utf-8"
        )
        windows = (PROJECT_ROOT / "scripts" / "ci-update-from-v0.7.4.ps1").read_text(
            encoding="utf-8"
        )
        self.assertEqual(workflow.count("--expected-tag v0.8.15"), 3)
        self.assertNotIn("--expected-tag v0.8.14", workflow)
        self.assertNotIn("--expected-tag v0.8.13", workflow)
        self.assertNotIn("--expected-tag v0.8.12", workflow)
        self.assertNotIn("--expected-tag v0.8.11", workflow)
        self.assertNotIn("--expected-tag v0.8.10", workflow)
        self.assertNotIn("--expected-tag v0.8.9", workflow)
        self.assertNotIn("--expected-tag v0.8.8", workflow)
        self.assertNotIn("--expected-tag v0.7.4", workflow)
        self.assertNotIn("--expected-tag v0.7.5", workflow)
        self.assertNotIn("--expected-tag v0.7.6", workflow)
        self.assertNotIn("--expected-tag v0.7.7", workflow)
        self.assertNotIn("--expected-tag v0.7.8", workflow)
        self.assertNotIn("--expected-tag v0.7.9", workflow)
        self.assertNotIn("--expected-tag v0.7.10", workflow)
        self.assertNotIn("--expected-tag v0.7.11", workflow)
        self.assertNotIn("--expected-tag v0.8.0", workflow)
        self.assertNotRegex(workflow, r"--expected-tag v0\.8\.1\b")
        self.assertNotIn("--expected-tag v0.8.2", workflow)
        self.assertNotIn("--expected-tag v0.8.3", workflow)
        self.assertNotIn("--expected-tag v0.8.4", workflow)
        self.assertNotIn("--expected-tag v0.8.5", workflow)
        self.assertNotIn("--expected-tag v0.8.6", workflow)
        self.assertEqual(workflow.count("Update from published v0.7.4"), 3)
        self.assertIn("aarch64-apple-darwin", workflow)
        self.assertIn("bash scripts/ci-update-from-v0.7.4-macos.sh", workflow)

        self.assertEqual(linux.count("gh release download v0.7.4"), 1)
        self.assertEqual(linux.count("viewr-0.7.4-x86_64-unknown-linux-gnu.zip"), 3)
        self.assertEqual(linux.count("viewr-0.8.15-x86_64-unknown-linux-gnu.zip"), 1)
        self.assertEqual(linux.count("VIEWR_VERSION=0.7.4"), 2)
        self.assertEqual(linux.count("VIEWR_VERSION=0.8.15"), 3)
        self.assertLess(
            linux.index("VIEWR_VERSION=0.7.4"),
            linux.index("VIEWR_VERSION=0.8.15"),
        )
        self.assertEqual(linux.count("releases/v0.7.4/viewr"), 1)
        self.assertEqual(linux.count("releases/v0.8.15/viewr"), 5)
        self.assertLess(
            linux.index("releases/v0.7.4/viewr"),
            linux.index("releases/v0.8.15/viewr"),
        )
        self.assertEqual(linux.count('"viewr 0.7.4"'), 3)
        self.assertIn('"viewr 0.8.15"', linux)
        self.assertLess(linux.index('"viewr 0.7.4"'), linux.index('"viewr 0.8.15"'))
        self.assertEqual(linux.count("--source-ref refs/tags/v0.7.4"), 2)
        self.assertIn('"$VIEWR_BIN_DIR/viewr" doctor', linux)
        self.assertIn(
            "xdg-mime default io.github.blisspixel.viewr.desktop image/png", linux
        )
        self.assertIn(
            "xdg-mime default io.github.blisspixel.viewr.desktop image/jpeg", linux
        )
        self.assertIn('sh "$repo/install.sh" uninstall', linux)

        macos = (PROJECT_ROOT / "scripts" / "ci-update-from-v0.7.4-macos.sh").read_text(
            encoding="utf-8"
        )
        self.assertEqual(macos.count("gh release download v0.7.4"), 1)
        self.assertEqual(macos.count("viewr-0.7.4-aarch64-apple-darwin.zip"), 3)
        self.assertEqual(macos.count("viewr-0.8.15-aarch64-apple-darwin.zip"), 1)
        self.assertNotIn("x86_64-apple-darwin", macos)
        self.assertNotIn("xdg-mime", macos)
        self.assertNotIn("image/png", macos)
        self.assertEqual(macos.count("VIEWR_VERSION=0.7.4"), 2)
        self.assertEqual(macos.count("VIEWR_VERSION=0.8.15"), 3)
        self.assertLess(
            macos.index("VIEWR_VERSION=0.7.4"),
            macos.index("VIEWR_VERSION=0.8.15"),
        )
        self.assertEqual(macos.count("releases/v0.7.4/viewr"), 1)
        self.assertEqual(macos.count("releases/v0.8.15/viewr"), 1)
        self.assertEqual(macos.count('"viewr 0.7.4"'), 3)
        self.assertIn('"viewr 0.8.15"', macos)
        self.assertLess(macos.index('"viewr 0.7.4"'), macos.index('"viewr 0.8.15"'))
        self.assertEqual(macos.count("--source-ref refs/tags/v0.7.4"), 2)
        self.assertIn("Application Support/viewr", macos)
        self.assertIn("this update check runs on Apple Silicon", macos)
        self.assertIn('"$VIEWR_BIN_DIR/viewr" doctor', macos)
        self.assertIn('worker_hash=$(file_sha256 "$installed_release-decode")', macos)
        self.assertIn('"$VIEWR_BIN_DIR/viewr" benchmark "$sandbox/input"', macos)
        self.assertIn("^receipt[.]ppm[[:space:]]+2[[:space:]]", macos)
        self.assertIn("sw_vers -productVersion", macos)
        self.assertIn("sysctl -n machdep.cpu.brand_string", macos)
        self.assertIn('sh "$repo/install.sh" uninstall', macos)

        self.assertEqual(windows.count("gh release download v0.7.4"), 1)
        self.assertEqual(
            windows.count("viewr-0.7.4-x86_64-pc-windows-msvc.zip"),
            3,
        )
        self.assertEqual(
            windows.count("viewr-0.8.15-x86_64-pc-windows-msvc.zip"),
            1,
        )
        self.assertEqual(windows.count("-Version 0.7.4"), 2)
        self.assertEqual(windows.count("-Version 0.8.15"), 3)
        self.assertIn('"viewr 0.8.15"', windows)
        self.assertIn('"viewr 0.7.4"', windows)
        self.assertEqual(windows.count("--source-ref refs/tags/v0.7.4"), 2)
        self.assertIn('Invoke-InstalledViewr $installed "doctor"', windows)
        self.assertIn("-Uninstall -InstallDir $installDir", windows)

    def test_windows_update_retries_only_a_transient_release_lookup(self) -> None:
        windows = (PROJECT_ROOT / "scripts" / "ci-update-from-v0.7.4.ps1").read_text(
            encoding="utf-8"
        )
        resolve = "could not resolve the selected official GitHub release"
        self.assertEqual(windows.count(resolve), 1)
        self.assertEqual(windows.count("foreach ($attempt in 1..3)"), 1)
        self.assertEqual(windows.count("-Version 0.7.4"), 2)
        self.assertIn(
            "if (-not $message.Contains($resolveFailure) -or $attempt -eq 3)",
            windows,
        )
        self.assertLess(
            windows.index(resolve),
            windows.index("published v0.7.4 installer did not finish"),
        )
        self.assertLess(
            windows.index("published v0.7.4 installer did not finish"),
            windows.index("-Version 0.8.15"),
        )
        self.assertEqual(
            windows.count(
                '& "$PSScriptRoot\\..\\install.ps1" -Version 0.8.15 '
                "-InstallDir $installDir -LocalRelease $candidateDir"
            ),
            3,
        )

    def test_linux_update_mime_probe_keeps_an_existing_png_default(self) -> None:
        script = (PROJECT_ROOT / "scripts" / "ci-update-from-v0.7.4.sh").read_text(
            encoding="utf-8"
        )
        self.assertIn("Exec=/usr/bin/true", script)
        self.assertIn("MimeType=image/png;", script)
        self.assertNotIn("\nExec=true\n", script)
        if shutil.which("xdg-mime") is None or not Path("/usr/bin/true").is_file():
            return

        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            home = root / "home"
            config = home / ".config"
            applications = home / ".local" / "share" / "applications"
            applications.mkdir(parents=True)
            config.mkdir(parents=True)
            (config / "mimeapps.list").write_text(
                "[Default Applications]\nimage/png=org.example.image.desktop\n",
                encoding="utf-8",
            )
            desktop = (
                "[Desktop Entry]\n"
                "Type=Application\n"
                "Name=Example Image\n"
                "Exec=/usr/bin/true\n"
                "MimeType=image/png;\n"
            )
            (applications / "org.example.image.desktop").write_text(
                desktop, encoding="utf-8"
            )
            (applications / "io.github.blisspixel.viewr.desktop").write_text(
                desktop.replace("Name=Example Image", "Name=viewr"),
                encoding="utf-8",
            )
            env = os.environ.copy()
            env["HOME"] = str(home)
            env["XDG_CONFIG_HOME"] = str(config)
            env["XDG_DATA_HOME"] = str(home / ".local" / "share")
            env.pop("DISPLAY", None)
            env.pop("WAYLAND_DISPLAY", None)
            database = shutil.which("update-desktop-database")
            if database is not None:
                subprocess.run(
                    [database, os.fspath(applications)],
                    check=False,
                    env=env,
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                )
            else:
                (applications / "mimeinfo.cache").write_text(
                    "[MIME Cache]\n"
                    "image/png=io.github.blisspixel.viewr.desktop;"
                    "org.example.image.desktop;\n",
                    encoding="utf-8",
                )

            query = subprocess.run(
                ["xdg-mime", "query", "default", "image/png"],
                check=False,
                env=env,
                capture_output=True,
                text=True,
            )

        self.assertEqual(query.returncode, 0, query.stderr)
        self.assertEqual(query.stdout.strip(), "org.example.image.desktop")

    def test_release_caller_grants_the_nested_update_permissions(self) -> None:
        release = (PROJECT_ROOT / ".github" / "workflows" / "release.yml").read_text(
            encoding="utf-8"
        )
        ci = (PROJECT_ROOT / ".github" / "workflows" / "ci.yml").read_text(
            encoding="utf-8"
        )
        quality = release.split("uses: ./.github/workflows/ci.yml", 1)[1]
        quality = quality.split("uses: ./.github/workflows/fuzz.yml", 1)[0]
        for permission in ("attestations: read", "contents: read", "id-token: write"):
            self.assertIn(permission, quality)
            self.assertIn(permission, ci)

    def test_unpublished_notes_are_not_required_in_a_published_archive(self) -> None:
        published = release_artifact._archive_documentation_paths("0.7.4")
        previous = release_artifact._archive_documentation_paths("0.7.5")
        prior = release_artifact._archive_documentation_paths("0.7.6")
        released = release_artifact._archive_documentation_paths("0.7.7")
        shipped = release_artifact._archive_documentation_paths("0.7.8")
        published_patch = release_artifact._archive_documentation_paths("0.7.9")
        composed = release_artifact._archive_documentation_paths("0.7.10")
        failed_open = release_artifact._archive_documentation_paths("0.7.11")
        beta = release_artifact._archive_documentation_paths("0.8.0")
        compare_patch = release_artifact._archive_documentation_paths("0.8.1")
        concurrency_patch = release_artifact._archive_documentation_paths("0.8.2")
        quality_patch = release_artifact._archive_documentation_paths("0.8.3")
        previous_patch = release_artifact._archive_documentation_paths("0.8.10")
        published_0811 = release_artifact._archive_documentation_paths("0.8.11")
        self.assertEqual(
            published_0811,
            (
                *previous_patch,
                "docs/releases/v0.8.11.md",
            ),
        )
        self.assertNotIn("docs/releases/v0.8.11.md", previous_patch)
        self.assertIn("docs/releases/v0.8.10.md", previous_patch)
        self.assertTrue((PROJECT_ROOT / "docs" / "releases" / "v0.8.11.md").is_file())
        published_0812 = release_artifact._archive_documentation_paths("0.8.12")
        self.assertEqual(
            published_0812,
            (
                *published_0811,
                "docs/releases/v0.8.12.md",
            ),
        )
        self.assertNotIn("docs/releases/v0.8.12.md", published_0811)
        self.assertIn("docs/releases/v0.8.11.md", published_0811)
        self.assertTrue((PROJECT_ROOT / "docs" / "releases" / "v0.8.12.md").is_file())
        published_0813 = release_artifact._archive_documentation_paths("0.8.13")
        self.assertEqual(
            published_0813,
            (
                *published_0812,
                "docs/releases/v0.8.13.md",
            ),
        )
        self.assertNotIn("docs/releases/v0.8.13.md", published_0812)
        self.assertIn("docs/releases/v0.8.12.md", published_0812)
        self.assertTrue((PROJECT_ROOT / "docs" / "releases" / "v0.8.13.md").is_file())
        published_0814 = release_artifact._archive_documentation_paths("0.8.14")
        self.assertEqual(
            published_0814,
            (
                *published_0813,
                "docs/releases/v0.8.14.md",
            ),
        )
        self.assertNotIn("docs/releases/v0.8.14.md", published_0813)
        self.assertIn("docs/releases/v0.8.13.md", published_0813)
        self.assertTrue((PROJECT_ROOT / "docs" / "releases" / "v0.8.14.md").is_file())
        candidate = release_artifact._archive_documentation_paths("0.8.15")
        self.assertEqual(
            candidate,
            (
                *published_0814,
                "docs/releases/v0.8.15.md",
            ),
        )
        self.assertNotIn("docs/releases/v0.8.15.md", published_0814)
        self.assertIn("docs/releases/v0.8.14.md", published_0814)
        self.assertTrue((PROJECT_ROOT / "docs" / "releases" / "v0.8.15.md").is_file())
        self.assertIn("docs/releases/v0.7.4.md", published)
        self.assertNotIn("docs/releases/v0.7.5.md", published)
        self.assertNotIn("docs/releases/v0.7.6.md", published)
        self.assertNotIn("docs/releases/v0.7.7.md", published)
        self.assertNotIn("docs/releases/v0.7.8.md", published)
        self.assertNotIn("docs/releases/v0.7.9.md", published)
        self.assertNotIn("docs/releases/v0.7.10.md", published)
        self.assertNotIn("docs/releases/v0.7.11.md", published)
        self.assertNotIn("docs/releases/v0.8.0.md", published)
        self.assertNotIn("docs/releases/v0.8.1.md", published)
        self.assertNotIn("docs/releases/v0.8.2.md", published)
        self.assertNotIn("docs/releases/v0.8.3.md", published)
        self.assertNotIn("docs/releases/v0.8.4.md", published)
        self.assertIn("docs/releases/v0.7.5.md", previous)
        self.assertNotIn("docs/releases/v0.7.6.md", previous)
        self.assertNotIn("docs/releases/v0.7.7.md", previous)
        self.assertNotIn("docs/releases/v0.7.8.md", previous)
        self.assertNotIn("docs/releases/v0.7.9.md", previous)
        self.assertNotIn("docs/releases/v0.7.10.md", previous)
        self.assertNotIn("docs/releases/v0.7.11.md", previous)
        self.assertNotIn("docs/releases/v0.8.0.md", previous)
        self.assertNotIn("docs/releases/v0.8.1.md", previous)
        self.assertNotIn("docs/releases/v0.8.2.md", previous)
        self.assertNotIn("docs/releases/v0.8.3.md", previous)
        self.assertNotIn("docs/releases/v0.8.4.md", previous)
        self.assertIn("docs/releases/v0.7.5.md", prior)
        self.assertIn("docs/releases/v0.7.6.md", prior)
        self.assertNotIn("docs/releases/v0.7.7.md", prior)
        self.assertNotIn("docs/releases/v0.7.8.md", prior)
        self.assertNotIn("docs/releases/v0.7.9.md", prior)
        self.assertNotIn("docs/releases/v0.7.10.md", prior)
        self.assertNotIn("docs/releases/v0.7.11.md", prior)
        self.assertNotIn("docs/releases/v0.8.0.md", prior)
        self.assertNotIn("docs/releases/v0.8.1.md", prior)
        self.assertNotIn("docs/releases/v0.8.2.md", prior)
        self.assertNotIn("docs/releases/v0.8.3.md", prior)
        self.assertNotIn("docs/releases/v0.8.4.md", prior)
        self.assertIn("docs/releases/v0.7.5.md", released)
        self.assertIn("docs/releases/v0.7.6.md", released)
        self.assertIn("docs/releases/v0.7.7.md", released)
        self.assertNotIn("docs/releases/v0.7.8.md", released)
        self.assertNotIn("docs/releases/v0.7.9.md", released)
        self.assertNotIn("docs/releases/v0.7.10.md", released)
        self.assertNotIn("docs/releases/v0.7.11.md", released)
        self.assertNotIn("docs/releases/v0.8.0.md", released)
        self.assertNotIn("docs/releases/v0.8.1.md", released)
        self.assertNotIn("docs/releases/v0.8.2.md", released)
        self.assertNotIn("docs/releases/v0.8.3.md", released)
        self.assertNotIn("docs/releases/v0.8.4.md", released)
        self.assertIn("docs/releases/v0.7.5.md", shipped)
        self.assertIn("docs/releases/v0.7.6.md", shipped)
        self.assertIn("docs/releases/v0.7.7.md", shipped)
        self.assertIn("docs/releases/v0.7.8.md", shipped)
        self.assertNotIn("docs/releases/v0.7.9.md", shipped)
        self.assertNotIn("docs/releases/v0.7.10.md", shipped)
        self.assertNotIn("docs/releases/v0.7.11.md", shipped)
        self.assertNotIn("docs/releases/v0.8.0.md", shipped)
        self.assertNotIn("docs/releases/v0.8.1.md", shipped)
        self.assertNotIn("docs/releases/v0.8.2.md", shipped)
        self.assertNotIn("docs/releases/v0.8.3.md", shipped)
        self.assertNotIn("docs/releases/v0.8.4.md", shipped)
        self.assertIn("docs/releases/v0.7.5.md", published_patch)
        self.assertIn("docs/releases/v0.7.6.md", published_patch)
        self.assertIn("docs/releases/v0.7.7.md", published_patch)
        self.assertIn("docs/releases/v0.7.8.md", published_patch)
        self.assertIn("docs/releases/v0.7.9.md", published_patch)
        self.assertNotIn("docs/releases/v0.7.10.md", published_patch)
        self.assertNotIn("docs/releases/v0.7.11.md", published_patch)
        self.assertNotIn("docs/releases/v0.8.0.md", published_patch)
        self.assertNotIn("docs/releases/v0.8.1.md", published_patch)
        self.assertNotIn("docs/releases/v0.8.2.md", published_patch)
        self.assertNotIn("docs/releases/v0.8.3.md", published_patch)
        self.assertNotIn("docs/releases/v0.8.4.md", published_patch)
        self.assertIn("docs/releases/v0.7.5.md", composed)
        self.assertIn("docs/releases/v0.7.6.md", composed)
        self.assertIn("docs/releases/v0.7.7.md", composed)
        self.assertIn("docs/releases/v0.7.8.md", composed)
        self.assertIn("docs/releases/v0.7.9.md", composed)
        self.assertIn("docs/releases/v0.7.10.md", composed)
        self.assertNotIn("docs/releases/v0.7.11.md", composed)
        self.assertNotIn("docs/releases/v0.8.0.md", composed)
        self.assertNotIn("docs/releases/v0.8.1.md", composed)
        self.assertNotIn("docs/releases/v0.8.2.md", composed)
        self.assertNotIn("docs/releases/v0.8.3.md", composed)
        self.assertNotIn("docs/releases/v0.8.4.md", composed)
        self.assertIn("docs/releases/v0.7.5.md", failed_open)
        self.assertIn("docs/releases/v0.7.6.md", failed_open)
        self.assertIn("docs/releases/v0.7.7.md", failed_open)
        self.assertIn("docs/releases/v0.7.8.md", failed_open)
        self.assertIn("docs/releases/v0.7.9.md", failed_open)
        self.assertIn("docs/releases/v0.7.10.md", failed_open)
        self.assertIn("docs/releases/v0.7.11.md", failed_open)
        self.assertNotIn("docs/releases/v0.8.0.md", failed_open)
        self.assertNotIn("docs/releases/v0.8.1.md", failed_open)
        self.assertNotIn("docs/releases/v0.8.2.md", failed_open)
        self.assertNotIn("docs/releases/v0.8.3.md", failed_open)
        self.assertNotIn("docs/releases/v0.8.4.md", failed_open)
        self.assertIn("docs/releases/v0.7.5.md", beta)
        self.assertIn("docs/releases/v0.7.6.md", beta)
        self.assertIn("docs/releases/v0.7.7.md", beta)
        self.assertIn("docs/releases/v0.7.8.md", beta)
        self.assertIn("docs/releases/v0.7.9.md", beta)
        self.assertIn("docs/releases/v0.7.10.md", beta)
        self.assertIn("docs/releases/v0.7.11.md", beta)
        self.assertIn("docs/releases/v0.8.0.md", beta)
        self.assertNotIn("docs/releases/v0.8.1.md", beta)
        self.assertNotIn("docs/releases/v0.8.2.md", beta)
        self.assertNotIn("docs/releases/v0.8.3.md", beta)
        self.assertNotIn("docs/releases/v0.8.4.md", beta)
        self.assertIn("docs/releases/v0.7.5.md", compare_patch)
        self.assertIn("docs/releases/v0.7.6.md", compare_patch)
        self.assertIn("docs/releases/v0.7.7.md", compare_patch)
        self.assertIn("docs/releases/v0.7.8.md", compare_patch)
        self.assertIn("docs/releases/v0.7.9.md", compare_patch)
        self.assertIn("docs/releases/v0.7.10.md", compare_patch)
        self.assertIn("docs/releases/v0.7.11.md", compare_patch)
        self.assertIn("docs/releases/v0.8.0.md", compare_patch)
        self.assertIn("docs/releases/v0.8.1.md", compare_patch)
        self.assertNotIn("docs/releases/v0.8.2.md", compare_patch)
        self.assertNotIn("docs/releases/v0.8.3.md", compare_patch)
        self.assertNotIn("docs/releases/v0.8.4.md", compare_patch)
        self.assertIn("docs/releases/v0.7.5.md", concurrency_patch)
        self.assertIn("docs/releases/v0.7.6.md", concurrency_patch)
        self.assertIn("docs/releases/v0.7.7.md", concurrency_patch)
        self.assertIn("docs/releases/v0.7.8.md", concurrency_patch)
        self.assertIn("docs/releases/v0.7.9.md", concurrency_patch)
        self.assertIn("docs/releases/v0.7.10.md", concurrency_patch)
        self.assertIn("docs/releases/v0.7.11.md", concurrency_patch)
        self.assertIn("docs/releases/v0.8.0.md", concurrency_patch)
        self.assertIn("docs/releases/v0.8.1.md", concurrency_patch)
        self.assertIn("docs/releases/v0.8.2.md", concurrency_patch)
        self.assertNotIn("docs/releases/v0.8.3.md", concurrency_patch)
        self.assertNotIn("docs/releases/v0.8.4.md", concurrency_patch)
        self.assertIn("docs/releases/v0.7.5.md", quality_patch)
        self.assertIn("docs/releases/v0.7.6.md", quality_patch)
        self.assertIn("docs/releases/v0.7.7.md", quality_patch)
        self.assertIn("docs/releases/v0.7.8.md", quality_patch)
        self.assertIn("docs/releases/v0.7.9.md", quality_patch)
        self.assertIn("docs/releases/v0.7.10.md", quality_patch)
        self.assertIn("docs/releases/v0.7.11.md", quality_patch)
        self.assertIn("docs/releases/v0.8.0.md", quality_patch)
        self.assertIn("docs/releases/v0.8.1.md", quality_patch)
        self.assertIn("docs/releases/v0.8.2.md", quality_patch)
        self.assertIn("docs/releases/v0.8.3.md", quality_patch)
        self.assertNotIn("docs/releases/v0.8.4.md", quality_patch)
        self.assertIn("docs/releases/v0.7.5.md", candidate)
        self.assertIn("docs/releases/v0.7.6.md", candidate)
        self.assertIn("docs/releases/v0.7.7.md", candidate)
        self.assertIn("docs/releases/v0.7.8.md", candidate)
        self.assertIn("docs/releases/v0.7.9.md", candidate)
        self.assertIn("docs/releases/v0.7.10.md", candidate)
        self.assertIn("docs/releases/v0.7.11.md", candidate)
        self.assertIn("docs/releases/v0.8.0.md", candidate)
        self.assertIn("docs/releases/v0.8.1.md", candidate)
        self.assertIn("docs/releases/v0.8.2.md", candidate)
        self.assertIn("docs/releases/v0.8.3.md", candidate)
        self.assertIn("docs/releases/v0.8.4.md", candidate)
        self.assertNotIn("docs/CONTROLS.md", published)
        self.assertNotIn("docs/CONTROLS.md", candidate)
        self.assertTrue((PROJECT_ROOT / "docs" / "releases" / "v0.7.5.md").is_file())
        self.assertTrue((PROJECT_ROOT / "docs" / "releases" / "v0.7.6.md").is_file())
        self.assertTrue((PROJECT_ROOT / "docs" / "releases" / "v0.7.7.md").is_file())
        self.assertTrue((PROJECT_ROOT / "docs" / "releases" / "v0.7.8.md").is_file())
        self.assertTrue((PROJECT_ROOT / "docs" / "releases" / "v0.7.9.md").is_file())
        self.assertTrue((PROJECT_ROOT / "docs" / "releases" / "v0.7.10.md").is_file())
        self.assertTrue((PROJECT_ROOT / "docs" / "releases" / "v0.7.11.md").is_file())
        self.assertTrue((PROJECT_ROOT / "docs" / "releases" / "v0.8.0.md").is_file())
        self.assertTrue((PROJECT_ROOT / "docs" / "releases" / "v0.8.1.md").is_file())
        self.assertTrue((PROJECT_ROOT / "docs" / "releases" / "v0.8.2.md").is_file())
        self.assertTrue((PROJECT_ROOT / "docs" / "releases" / "v0.8.3.md").is_file())
        self.assertTrue((PROJECT_ROOT / "docs" / "releases" / "v0.8.4.md").is_file())

    def test_readme_linked_controls_join_a_new_archive_only(self) -> None:
        controls = self.repository / "docs" / "CONTROLS.md"
        controls.parent.mkdir(parents=True, exist_ok=True)
        controls.write_text("# Controls\n", encoding="utf-8")
        prefix = f"viewr-{TEST_WORKSPACE_VERSION}-x86_64-pc-windows-msvc"
        member = f"{prefix}/docs/CONTROLS.md"

        unlinked = self.build()
        with zipfile.ZipFile(unlinked) as archive_file:
            self.assertNotIn(member, archive_file.namelist())

        readme = self.repository / "README.md"
        readme.write_text(
            readme.read_text(encoding="utf-8") + "\n[Controls](docs/CONTROLS.md)\n",
            encoding="utf-8",
        )
        linked = self.build()
        with zipfile.ZipFile(linked) as archive_file:
            self.assertIn(member, archive_file.namelist())
        release_artifact.verify_release_artifact(linked)

    def test_acceptance_plan_follows_the_archived_readme(self) -> None:
        plan = self.repository / "docs" / "ACCEPTANCE-PLAN.md"
        plan.write_text("# Desktop acceptance\n", encoding="utf-8")
        member = (
            f"viewr-{TEST_WORKSPACE_VERSION}-x86_64-pc-windows-msvc/docs/{plan.name}"
        )
        previous = self.build()
        release_artifact.verify_release_artifact(previous)
        with zipfile.ZipFile(previous) as archive:
            self.assertNotIn(member, archive.namelist())

        with (self.repository / "README.md").open("a", encoding="utf-8") as readme:
            readme.write("\n[Plan](docs/ACCEPTANCE-PLAN.md#desktop-sessions)\n")
        linked = self.build()
        release_artifact.verify_release_artifact(linked)
        with zipfile.ZipFile(linked) as archive:
            self.assertEqual(archive.read(member), b"# Desktop acceptance\n")

    def test_supply_chain_audit_denies_unreviewed_warnings(self) -> None:
        workflow = (PROJECT_ROOT / ".github" / "workflows" / "ci.yml").read_text(
            encoding="utf-8"
        )
        audit_policy = (PROJECT_ROOT / ".cargo" / "audit.toml").read_text(
            encoding="utf-8"
        )
        self.assertIn("cargo audit -D warnings", workflow)
        self.assertIn("cargo audit --file fuzz/Cargo.lock -D warnings", workflow)
        self.assertIn('"RUSTSEC-2024-0436"', audit_policy)
        self.assertNotIn('"RUSTSEC-2026-0221"', audit_policy)

    def test_source_date_epoch_has_explicit_environment_and_git_fallbacks(self) -> None:
        with mock.patch.dict(os.environ, {"SOURCE_DATE_EPOCH": "123"}, clear=True):
            self.assertEqual(
                release_artifact._resolve_source_date_epoch(self.repository, 456),
                456,
            )
            self.assertEqual(
                release_artifact._resolve_source_date_epoch(self.repository, None),
                123,
            )

        with (
            mock.patch.dict(os.environ, {"SOURCE_DATE_EPOCH": "invalid"}, clear=True),
            self.assertRaisesRegex(release_artifact.ReleaseError, "base-10"),
        ):
            release_artifact._resolve_source_date_epoch(self.repository, None)

        completed = mock.Mock(stdout="789\n")
        with (
            mock.patch.dict(os.environ, {}, clear=True),
            mock.patch("subprocess.run", return_value=completed) as run,
        ):
            self.assertEqual(
                release_artifact._resolve_source_date_epoch(self.repository, None),
                789,
            )
        run.assert_called_once()

    def test_linux_manifest_records_a_measured_glibc_floor(self) -> None:
        with mock.patch.dict(os.environ, {"VIEWR_LINUX_GLIBC_FLOOR": "2.39"}):
            archive = self.build("x86_64-unknown-linux-gnu")

        with zipfile.ZipFile(archive) as archive_file:
            manifest = json.loads(
                archive_file.read(
                    "viewr-1.2.3-x86_64-unknown-linux-gnu/release-manifest.json"
                )
            )

        self.assertEqual(manifest["linux_glibc_floor"], "2.39")

    def test_linux_manifest_rejects_a_glibc_floor_above_2_39(self) -> None:
        with (
            mock.patch.dict(os.environ, {"VIEWR_LINUX_GLIBC_FLOOR": "2.43"}),
            self.assertRaisesRegex(release_artifact.ReleaseError, "2.39"),
        ):
            self.build("x86_64-unknown-linux-gnu")

    def test_glibc_floor_parser_rejects_padded_and_hostile_text(self) -> None:
        self.assertEqual(release_artifact.parse_linux_glibc_floor("2.39"), "2.39")
        self.assertEqual(release_artifact.parse_linux_glibc_floor("0.0"), "0.0")
        for value in (
            "2",
            "2.43",
            "02.39",
            "2.039",
            "2.39.0",
            "2.39 ",
            "",
            "1" * 80,
            "1" * 80 + ".2",
        ):
            with (
                self.subTest(value=value),
                self.assertRaisesRegex(release_artifact.ReleaseError, "2.39"),
            ):
                release_artifact.parse_linux_glibc_floor(value)

    def test_windows_manifest_ignores_a_linux_glibc_floor(self) -> None:
        with mock.patch.dict(os.environ, {"VIEWR_LINUX_GLIBC_FLOOR": "2.39"}):
            archive = self.build()

        with zipfile.ZipFile(archive) as archive_file:
            name = next(
                item
                for item in archive_file.namelist()
                if item.endswith("release-manifest.json")
            )
            manifest = json.loads(archive_file.read(name))

        self.assertNotIn("linux_glibc_floor", manifest)

    def test_build_rejects_unpinned_identity_and_invalid_epoch(self) -> None:
        binary_directory = self.write_binaries("x86_64-unknown-linux-gnu")
        (self.repository / "rust-toolchain.toml").write_text(
            '[toolchain]\nchannel = "stable"\n',
            encoding="utf-8",
        )
        with self.assertRaisesRegex(release_artifact.ReleaseError, "exact stable"):
            release_artifact.build_release_artifact(
                repository_root=self.repository,
                target="x86_64-unknown-linux-gnu",
                binary_directory=binary_directory,
                source_date_epoch=SOURCE_DATE_EPOCH,
            )

        (self.repository / "rust-toolchain.toml").write_text(
            '[toolchain]\nchannel = "1.96.0"\n',
            encoding="utf-8",
        )
        with self.assertRaisesRegex(release_artifact.ReleaseError, "non-negative"):
            release_artifact.build_release_artifact(
                repository_root=self.repository,
                target="x86_64-unknown-linux-gnu",
                binary_directory=binary_directory,
                source_date_epoch=-1,
            )

    def test_contract_rejects_invalid_configuration_and_container_edges(self) -> None:
        self.assertEqual(
            release_artifact._zip_timestamp(0),
            (1980, 1, 1, 0, 0, 0),
        )
        self.assertEqual(
            release_artifact._zip_timestamp(4_400_000_000),
            (2107, 12, 31, 23, 59, 58),
        )

        with self.assertRaisesRegex(release_artifact.ReleaseError, "unsupported"):
            release_artifact.build_release_artifact(
                repository_root=self.repository,
                target="mips-unknown-none",
                binary_directory=self.repository / "target" / "release",
                source_date_epoch=SOURCE_DATE_EPOCH,
            )

        (self.repository / "Cargo.toml").write_text(
            "not valid TOML [", encoding="utf-8"
        )
        with self.assertRaisesRegex(
            release_artifact.ReleaseError, "invalid release identity"
        ):
            release_artifact._load_identity(self.repository)

        wrong_archive = self.repository / "target" / "release-artifacts.tar"
        wrong_archive.write_bytes(b"not a zip")
        with self.assertRaisesRegex(release_artifact.ReleaseError, r"\.zip format"):
            release_artifact.verify_release_artifact(wrong_archive)

    def _populate_published_release_dir(self, directory: Path) -> None:
        directory.mkdir(parents=True, exist_ok=True)
        for target in sorted(release_artifact.SUPPORTED_TARGETS):
            archive = self.build(target)
            sidecar = Path(f"{archive}.sha256")
            shutil.copy2(archive, directory / archive.name)
            shutil.copy2(sidecar, directory / sidecar.name)
        for script in release_artifact.INSTALLER_SCRIPT_NAMES:
            payload = f"# {script}\n".encode()
            script_path = directory / script
            script_path.write_bytes(payload)
            digest = hashlib.sha256(payload).hexdigest()
            (directory / f"{script}.sha256").write_text(
                f"{digest}  {script}\n", encoding="ascii"
            )

    def test_verify_published_release_dir_checks_exact_assets_and_installers(
        self,
    ) -> None:
        published = self.repository / "published"
        self._populate_published_release_dir(published)

        manifests = release_artifact.verify_published_release_dir(
            published, f"v{TEST_WORKSPACE_VERSION}"
        )
        self.assertEqual(set(manifests), release_artifact.SUPPORTED_TARGETS)
        self.assertEqual(
            release_artifact.main(
                [
                    "verify-published",
                    "--tag",
                    f"v{TEST_WORKSPACE_VERSION}",
                    "--dir",
                    str(published),
                ]
            ),
            0,
        )

        # Tampered installer script fails sidecar verification.
        (published / "install.sh").write_bytes(b"# tampered\n")
        with self.assertRaisesRegex(release_artifact.ReleaseError, "does not match"):
            release_artifact.verify_published_release_dir(
                published, f"v{TEST_WORKSPACE_VERSION}"
            )

        # Restoring installer and adding an extra asset fails the exact set check.
        self._populate_published_release_dir(published)
        extra = published / "extra.txt"
        extra.write_text("unexpected\n", encoding="utf-8")
        with self.assertRaisesRegex(
            release_artifact.ReleaseError, "published release asset set mismatch"
        ):
            release_artifact.verify_published_release_dir(
                published, f"v{TEST_WORKSPACE_VERSION}"
            )
        extra.unlink()

        with self.assertRaisesRegex(
            release_artifact.ReleaseError, "missing published release directory"
        ):
            release_artifact.verify_published_release_dir(
                self.repository / "missing", f"v{TEST_WORKSPACE_VERSION}"
            )

    def test_published_targets_keep_older_releases_verifiable(self) -> None:
        arm = "aarch64-unknown-linux-gnu"
        for version in ("0.7.4", "0.8.7"):
            targets = release_artifact.published_targets(version)
            self.assertEqual(targets, release_artifact.SUPPORTED_TARGETS - {arm})
        for version in ("0.8.8", "0.9.0-rc.1", "0.10.0", "1.0.0"):
            self.assertEqual(
                release_artifact.published_targets(version),
                release_artifact.SUPPORTED_TARGETS,
            )

    def test_expected_commit_rejects_invalid_or_offline_requests_before_download(
        self,
    ) -> None:
        tag = f"v{TEST_WORKSPACE_VERSION}"
        with mock.patch("subprocess.run") as run:
            for invalid in (
                "",
                "a" * 39,
                "a" * 41,
                "A" * 40,
                "g" * 40,
                "a" * 40 + "\n",
            ):
                with (
                    self.subTest(invalid=invalid),
                    self.assertRaisesRegex(
                        release_artifact.ReleaseError, "full lowercase"
                    ),
                ):
                    release_artifact.verify_published_release(
                        tag, expected_commit=invalid
                    )
            self.assertEqual(
                release_artifact.main(
                    [
                        "verify-published",
                        "--tag",
                        tag,
                        "--dir",
                        ".",
                        "--expected-commit",
                        "a" * 40,
                    ]
                ),
                1,
            )
            run.assert_not_called()

    def test_verify_published_release_invokes_gh_release_and_attestation_checks(
        self,
    ) -> None:
        commit = "ab" * 20
        calls: list[list[str]] = []

        def fake_run(
            argv: list[str], **_kwargs: object
        ) -> subprocess.CompletedProcess[str]:
            calls.append(argv)
            if argv[:3] == ["gh", "release", "download"]:
                dest = Path(argv[argv.index("--dir") + 1])
                self._populate_published_release_dir(dest)
            return subprocess.CompletedProcess(argv, 0, stdout="", stderr="")

        with mock.patch("subprocess.run", side_effect=fake_run):
            manifests = release_artifact.verify_published_release(
                f"v{TEST_WORKSPACE_VERSION}", "blisspixel/viewr", expected_commit=commit
            )

        self.assertEqual(set(manifests), release_artifact.SUPPORTED_TARGETS)
        self.assertEqual(
            calls[0],
            [
                "gh",
                "release",
                "verify",
                f"v{TEST_WORKSPACE_VERSION}",
                "--repo",
                "blisspixel/viewr",
            ],
        )
        verify_asset_calls = [
            c for c in calls if c[:3] == ["gh", "release", "verify-asset"]
        ]
        attestation_calls = [
            c for c in calls if c[:3] == ["gh", "attestation", "verify"]
        ]
        self.assertEqual(len(verify_asset_calls), 14)
        self.assertEqual(len(attestation_calls), 14)
        for call in attestation_calls:
            for option in ("--source-digest", "--signer-digest"):
                self.assertEqual(call[call.index(option) + 1], commit)
            self.assertIn("--deny-self-hosted-runners", call)
            self.assertIn(f"refs/tags/v{TEST_WORKSPACE_VERSION}", call)
            self.assertIn("blisspixel/viewr/.github/workflows/release.yml", call)

        def reject_revision(
            argv: list[str], **kwargs: object
        ) -> subprocess.CompletedProcess[str]:
            if argv[:3] == ["gh", "attestation", "verify"]:
                self.assertEqual(argv[argv.index("--source-digest") + 1], wrong)
                self.assertEqual(argv[argv.index("--signer-digest") + 1], wrong)
                return subprocess.CompletedProcess(
                    argv, 1, stdout="", stderr="revision mismatch"
                )
            return fake_run(argv, **kwargs)

        wrong = "cd" * 20
        errors = io.StringIO()
        with (
            mock.patch("subprocess.run", side_effect=reject_revision),
            contextlib.redirect_stderr(errors),
        ):
            self.assertEqual(
                release_artifact.main(
                    [
                        "verify-published",
                        "--tag",
                        f"v{TEST_WORKSPACE_VERSION}",
                        "--expected-commit",
                        wrong,
                    ]
                ),
                1,
            )
        self.assertIn("revision mismatch", errors.getvalue())

        # Oversized sidecar must be rejected before unbounded reads.
        oversized_dir = self.repository / "published-oversized"
        self._populate_published_release_dir(oversized_dir)
        sidecar_path = oversized_dir / "install.sh.sha256"
        sidecar_path.write_bytes(b"a" * (release_artifact.MAX_SIDECAR_BYTES + 1))
        with self.assertRaisesRegex(
            release_artifact.ReleaseError, "exceeds size limit"
        ):
            release_artifact.verify_published_release_dir(
                oversized_dir, f"v{TEST_WORKSPACE_VERSION}"
            )

        for bad_repo in ("not a repo", "../evil", "owner/..", "-owner/repo", "./."):
            with (
                self.subTest(bad_repo=bad_repo),
                self.assertRaisesRegex(
                    release_artifact.ReleaseError, "invalid GitHub repository"
                ),
            ):
                release_artifact.verify_published_release(
                    f"v{TEST_WORKSPACE_VERSION}", bad_repo
                )

        def failing_run(
            argv: list[str], **_kwargs: object
        ) -> subprocess.CompletedProcess[str]:
            return subprocess.CompletedProcess(argv, 1, stdout="", stderr="gh failed")

        with (
            mock.patch("subprocess.run", side_effect=failing_run),
            self.assertRaisesRegex(release_artifact.ReleaseError, "gh failed"),
        ):
            release_artifact.verify_published_release(
                f"v{TEST_WORKSPACE_VERSION}", "blisspixel/viewr"
            )

    def test_build_rejects_dangling_symlink_at_release_output_path(self) -> None:
        output_dir = self.repository / "target" / "release-artifacts"
        output_dir.mkdir(parents=True, exist_ok=True)
        target = "x86_64-pc-windows-msvc"
        archive_path = output_dir / f"viewr-{TEST_WORKSPACE_VERSION}-{target}.zip"
        missing_target = self.repository / "does-not-exist.zip"
        try:
            archive_path.symlink_to(missing_target)
        except (NotImplementedError, OSError) as error:
            self.skipTest(f"file symlinks are unavailable: {error}")
        self.addCleanup(lambda: archive_path.unlink(missing_ok=True))

        with self.assertRaisesRegex(
            release_artifact.ReleaseError, "link or reparse point"
        ):
            self.build(target)

    def test_verify_rejects_smuggled_bytes_and_local_cd_desync(self) -> None:
        base_path = self.build("x86_64-unknown-linux-gnu")
        base_bytes = base_path.read_bytes()
        with zipfile.ZipFile(base_path) as zf:
            first = min(zf.infolist(), key=lambda info: info.header_offset)
        end_offset = len(base_bytes) - release_artifact.ZIP_END_RECORD.size
        end_tuple = list(
            release_artifact.ZIP_END_RECORD.unpack(base_bytes[end_offset:])
        )
        cd_offset = end_tuple[6]

        def write_and_sidecar(blob: bytes) -> Path:
            base_path.write_bytes(blob)
            sidecar = base_path.with_name(f"{base_path.name}.sha256")
            sidecar.write_text(
                f"{hashlib.sha256(blob).hexdigest()}  {base_path.name}\n",
                encoding="utf-8",
            )
            return base_path

        # 1. Smuggled bytes before the Central Directory.
        tampered = bytearray(
            base_bytes[:cd_offset] + b"SMUGGLED" + base_bytes[cd_offset:]
        )
        end_copy = list(end_tuple)
        end_copy[6] = cd_offset + 8
        tampered[end_offset + 8 :] = release_artifact.ZIP_END_RECORD.pack(*end_copy)
        with self.assertRaisesRegex(
            release_artifact.ReleaseError,
            "unexpected bytes before the central directory",
        ):
            release_artifact.verify_release_artifact(write_and_sidecar(bytes(tampered)))

        # 2. Local CRC mismatch vs Central Directory.
        tampered_crc = bytearray(base_bytes)
        tampered_crc[14:18] = struct.pack("<I", first.CRC ^ 0xDEAD_BEEF)
        with self.assertRaisesRegex(
            release_artifact.ReleaseError, "local CRC does not match"
        ):
            release_artifact.verify_release_artifact(
                write_and_sidecar(bytes(tampered_crc))
            )

        # 3. Local filename mismatch vs Central Directory.
        tampered_name = bytearray(base_bytes)
        tampered_name[30 : 30 + len(first.filename)] = b"X" * len(first.filename)
        with self.assertRaisesRegex(
            release_artifact.ReleaseError, "local filename does not match"
        ):
            release_artifact.verify_release_artifact(
                write_and_sidecar(bytes(tampered_name))
            )

        # 4. Disallowed local flag bit (0x0040 strong encryption).
        tampered_flag = bytearray(base_bytes)
        orig_flag = struct.unpack_from("<H", tampered_flag, 6)[0]
        struct.pack_into("<H", tampered_flag, 6, orig_flag | 0x0040)
        with self.assertRaisesRegex(
            release_artifact.ReleaseError, "non-canonical local file header"
        ):
            release_artifact.verify_release_artifact(
                write_and_sidecar(bytes(tampered_flag))
            )

        # 5. compress_size > file_size on ZIP_STORED member.
        tampered_comp = bytearray(
            base_bytes[:cd_offset] + b"SMUGGLED" + base_bytes[cd_offset:]
        )
        shifted_cd = cd_offset + 8
        # Bump first CD entry compress_size (at CD+20) while leaving file_size untouched.
        orig_cd_comp = struct.unpack_from("<I", tampered_comp, shifted_cd + 20)[0]
        struct.pack_into("<I", tampered_comp, shifted_cd + 20, orig_cd_comp + 8)
        end_comp = list(end_tuple)
        end_comp[6] = shifted_cd
        tampered_comp[end_offset + 8 :] = release_artifact.ZIP_END_RECORD.pack(
            *end_comp
        )
        with self.assertRaisesRegex(
            release_artifact.ReleaseError, "uncompressed with matching sizes"
        ):
            release_artifact.verify_release_artifact(
                write_and_sidecar(bytes(tampered_comp))
            )

    def test_install_scripts_guard_truncation_newlines_and_running_exe(self) -> None:
        shell = (PROJECT_ROOT / "install.sh").read_text(encoding="utf-8")
        self.assertIn("main() {", shell)
        self.assertTrue(shell.rstrip().endswith('main "$@"'))
        self.assertIn("reject_newline", shell)
        ps1 = (PROJECT_ROOT / "install.ps1").read_text(encoding="utf-8")
        self.assertIn("-cnotmatch '\\Av(", ps1)
        self.assertIn(
            "'\\Av(0|[1-9][0-9]*)\\.(0|[1-9][0-9]*)\\.(0|[1-9][0-9]*)\\z'", ps1
        )
        self.assertIn("-cnotmatch '\\A[0-9a-f]{64}\\z'", ps1)
        self.assertNotIn("Move-Item -LiteralPath $InstallDir -Destination $backup", ps1)
        if os.name != "nt":
            env = {
                **os.environ,
                "VIEWR_VERSION": "0.8.10\n../../evil",
                "VIEWR_LOCAL_RELEASE": str(self.repository),
                "VIEWR_INSTALL_ROOT": str(self.repository / "inst"),
                "VIEWR_BIN_DIR": str(self.repository / "bin"),
            }
            proc = subprocess.run(
                ["sh", str(PROJECT_ROOT / "install.sh")],
                env=env,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertNotEqual(proc.returncode, 0)
            self.assertIn("not a supported semantic version", proc.stderr)


if __name__ == "__main__":
    unittest.main()
