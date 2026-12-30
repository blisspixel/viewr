#!/usr/bin/env python3
"""Build and verify deterministic, checksummed viewr release archives."""

from __future__ import annotations

import argparse
import hashlib
import hmac
import json
import os
import re
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
import tomllib
import zipfile
import zlib
from collections.abc import Callable
from dataclasses import dataclass
from datetime import UTC, datetime
from pathlib import Path, PurePosixPath
from typing import BinaryIO

REPOSITORY_ROOT = Path(__file__).resolve().parent.parent
SUPPORTED_TARGETS = frozenset(
    {
        "aarch64-apple-darwin",
        "aarch64-unknown-linux-gnu",
        "x86_64-apple-darwin",
        "x86_64-pc-windows-msvc",
        "x86_64-unknown-linux-gnu",
    }
)
MANIFEST_NAME = "release-manifest.json"
MANIFEST_SCHEMA_VERSION = 1
ARCHIVE_FORMAT = "zip-store-v1"
MAX_MANIFEST_BYTES = 1024 * 1024
MAX_BINARY_HEADER_BYTES = 1024 * 1024 + 512
MAX_README_BYTES = 512 * 1024
MAX_DOCUMENTATION_ASSET_BYTES = 5 * 1024 * 1024
BINARY_DOCUMENTATION_PATHS = frozenset(
    {
        "docs/screenshots/viewr-collage-example.png",
        "docs/screenshots/viewr-compare-example.png",
        "docs/screenshots/viewr-crop-example.png",
        "docs/screenshots/viewr-dark-example.png",
        "docs/screenshots/viewr-print-example.png",
        "docs/screenshots/viewr-tools-example.png",
    }
)
ARCHIVE_DOCUMENTATION_PATHS = (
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
)
ZIP_END_RECORD = struct.Struct("<4s4H2LH")
VERSION_PATTERN = re.compile(
    r"^(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:[-+][0-9A-Za-z.-]+)?$"
)
MAX_RELEASE_TAG_LEN = 64
SHA256_PATTERN = re.compile(r"[0-9a-f]{64}")
TOOLCHAIN_PATTERN = re.compile(r"[0-9]+\.[0-9]+\.[0-9]+")
README_LINK_PATTERN = re.compile(r"(?<!!)\[[^\]]+\]\(([^)]+)\)")
REPOSITORY_PATTERN = re.compile(
    r"[A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?/[A-Za-z0-9][A-Za-z0-9_.-]{0,99}"
)
INSTALLER_SCRIPT_NAMES = ("install.ps1", "install.sh")
DEFAULT_REPOSITORY = "blisspixel/viewr"
MAX_SIDECAR_BYTES = 256


class ReleaseError(ValueError):
    """A release artifact violated the repository's packaging contract."""


# ELF machine number and name for each Linux target.
LINUX_MACHINES = {
    "aarch64-unknown-linux-gnu": (0xB7, "AArch64"),
    "x86_64-unknown-linux-gnu": (0x3E, "x86-64"),
}
# Targets added after a published version. Releases up to and including that
# version stay verifiable without them.
TARGET_ADDED_AFTER = {"aarch64-unknown-linux-gnu": (0, 8, 7)}
LINUX_GLIBC_FLOOR_MAXIMUM = (2, 39)
_GLIBC_COMPONENT_LIMIT = 4


def _glibc_component(text: str) -> int | None:
    """Parse one ASCII glibc version component, rejecting padding and huge input."""

    if not 1 <= len(text) <= _GLIBC_COMPONENT_LIMIT:
        return None
    if any(character < "0" or character > "9" for character in text):
        return None
    if len(text) > 1 and text.startswith("0"):
        return None
    return int(text)


def parse_linux_glibc_floor(value: object) -> str:
    """Return a Linux glibc floor at or below the supported maximum."""

    if isinstance(value, str):
        major_text, separator, minor_text = value.partition(".")
        major = _glibc_component(major_text)
        minor = _glibc_component(minor_text)
        if (
            separator == "."
            and major is not None
            and minor is not None
            and (major, minor) <= LINUX_GLIBC_FLOOR_MAXIMUM
        ):
            return value
    raise ReleaseError(
        "linux_glibc_floor must be a major.minor version at or below 2.39"
    )


@dataclass(frozen=True)
class ArchiveEntry:
    """One immutable payload entry and its Unix archive mode."""

    relative_path: str
    mode: int
    payload: Path | bytes

    @property
    def size(self) -> int:
        if isinstance(self.payload, bytes):
            return len(self.payload)
        return self.payload.stat().st_size

    def digest(self) -> str:
        if isinstance(self.payload, bytes):
            return hashlib.sha256(self.payload).hexdigest()
        return sha256_file(self.payload)

    def copy_to(self, destination: BinaryIO) -> None:
        if isinstance(self.payload, bytes):
            destination.write(self.payload)
            return
        with self.payload.open("rb") as source:
            shutil.copyfileobj(source, destination, length=1024 * 1024)


def sha256_file(path: Path) -> str:
    """Return a lower-case SHA-256 digest without loading the file into memory."""
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _is_reparse_point(path: Path) -> bool:
    if path.is_symlink():
        return True
    attributes = getattr(path.lstat(), "st_file_attributes", 0)
    reparse_attribute = getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0x400)
    return bool(attributes & reparse_attribute)


def _require_regular_file(path: Path, description: str) -> None:
    try:
        if _is_reparse_point(path) or not path.is_file():
            raise ReleaseError(f"{description} must be a regular non-link file: {path}")
    except FileNotFoundError as error:
        raise ReleaseError(f"missing {description}: {path}") from error


def _require_directory_below_target(repository_root: Path, directory: Path) -> Path:
    target_path = repository_root / "target"
    candidate = directory if directory.is_absolute() else repository_root / directory
    try:
        target_root = target_path.resolve(strict=True)
        resolved = candidate.resolve(strict=True)
        resolved.relative_to(target_root)
    except (FileNotFoundError, OSError, RuntimeError, ValueError) as error:
        raise ReleaseError(
            "binary directory must be an existing directory below the target directory"
        ) from error
    if not resolved.is_dir():
        raise ReleaseError(
            "binary directory must be an existing directory below the target directory"
        )

    # Check lexical components only until the target boundary. Hosts may expose an
    # otherwise canonical repository through a trusted system alias, such as
    # /var -> /private/var on macOS. Links at or below target remain forbidden.
    current = candidate.absolute()
    while True:
        try:
            if _is_reparse_point(current):
                raise ReleaseError(
                    f"binary directory contains a link or reparse point: {current}"
                )
            if current.resolve(strict=True) == target_root:
                break
        except (FileNotFoundError, OSError, RuntimeError) as error:
            raise ReleaseError(
                "binary directory must be an existing directory below the target directory"
            ) from error
        parent = current.parent
        if parent == current:
            raise ReleaseError(
                "binary directory must be an existing directory below the target directory"
            )
        current = parent
    return resolved


def workspace_version(repository_root: Path) -> str:
    """Return the validated `[workspace.package]` version from `Cargo.toml`.

    Release archives and product-quality evidence both bind to this value, so it
    is read from the manifest rather than repeated as a literal that can drift.
    """
    cargo_path = repository_root / "Cargo.toml"
    _require_regular_file(cargo_path, "workspace manifest")
    try:
        cargo = tomllib.loads(cargo_path.read_text(encoding="utf-8"))
        version = cargo["workspace"]["package"]["version"]
    except (KeyError, tomllib.TOMLDecodeError) as error:
        raise ReleaseError(
            f"invalid release identity configuration: {error}"
        ) from error
    if not isinstance(version, str) or VERSION_PATTERN.fullmatch(version) is None:
        raise ReleaseError("workspace version must be an explicit semantic version")
    return version


def _load_identity(repository_root: Path) -> tuple[str, str]:
    version = workspace_version(repository_root)
    toolchain_path = repository_root / "rust-toolchain.toml"
    _require_regular_file(toolchain_path, "toolchain manifest")
    try:
        toolchain = tomllib.loads(toolchain_path.read_text(encoding="utf-8"))
        channel = toolchain["toolchain"]["channel"]
    except (KeyError, tomllib.TOMLDecodeError) as error:
        raise ReleaseError(
            f"invalid release identity configuration: {error}"
        ) from error
    if not isinstance(channel, str) or TOOLCHAIN_PATTERN.fullmatch(channel) is None:
        raise ReleaseError(
            "release toolchain must be pinned to an exact stable version"
        )
    return version, channel


# These guides joined after the v0.7.4 archive floor. Check the README
# inside each archive so older releases keep their original file sets.
README_LINKED_DOCUMENTATION = frozenset({"docs/ACCEPTANCE-PLAN.md", "docs/CONTROLS.md"})

# Notes published after the static floor. The update job still verifies the
# published v0.7.4 archive, which does not contain later notes. A listed
# archive version includes every notes file through its own version. Any
# other version, including release-artifact test fixtures, appends only its
# own notes file.
_RELEASE_NOTES_THROUGH = {
    "0.7.5": ("docs/releases/v0.7.5.md",),
    "0.7.6": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
    ),
    "0.7.7": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
    ),
    "0.7.8": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
    ),
    "0.7.9": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
    ),
    "0.7.10": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
    ),
    "0.7.11": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
        "docs/releases/v0.7.11.md",
    ),
    "0.8.0": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
        "docs/releases/v0.7.11.md",
        "docs/releases/v0.8.0.md",
    ),
    "0.8.1": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
        "docs/releases/v0.7.11.md",
        "docs/releases/v0.8.0.md",
        "docs/releases/v0.8.1.md",
    ),
    "0.8.2": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
        "docs/releases/v0.7.11.md",
        "docs/releases/v0.8.0.md",
        "docs/releases/v0.8.1.md",
        "docs/releases/v0.8.2.md",
    ),
    "0.8.3": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
        "docs/releases/v0.7.11.md",
        "docs/releases/v0.8.0.md",
        "docs/releases/v0.8.1.md",
        "docs/releases/v0.8.2.md",
        "docs/releases/v0.8.3.md",
    ),
    "0.8.4": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
        "docs/releases/v0.7.11.md",
        "docs/releases/v0.8.0.md",
        "docs/releases/v0.8.1.md",
        "docs/releases/v0.8.2.md",
        "docs/releases/v0.8.3.md",
        "docs/releases/v0.8.4.md",
    ),
    "0.8.5": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
        "docs/releases/v0.7.11.md",
        "docs/releases/v0.8.0.md",
        "docs/releases/v0.8.1.md",
        "docs/releases/v0.8.2.md",
        "docs/releases/v0.8.3.md",
        "docs/releases/v0.8.4.md",
        "docs/releases/v0.8.5.md",
    ),
    "0.8.6": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
        "docs/releases/v0.7.11.md",
        "docs/releases/v0.8.0.md",
        "docs/releases/v0.8.1.md",
        "docs/releases/v0.8.2.md",
        "docs/releases/v0.8.3.md",
        "docs/releases/v0.8.4.md",
        "docs/releases/v0.8.5.md",
        "docs/releases/v0.8.6.md",
    ),
    "0.8.7": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
        "docs/releases/v0.7.11.md",
        "docs/releases/v0.8.0.md",
        "docs/releases/v0.8.1.md",
        "docs/releases/v0.8.2.md",
        "docs/releases/v0.8.3.md",
        "docs/releases/v0.8.4.md",
        "docs/releases/v0.8.5.md",
        "docs/releases/v0.8.6.md",
        "docs/releases/v0.8.7.md",
    ),
    "0.8.8": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
        "docs/releases/v0.7.11.md",
        "docs/releases/v0.8.0.md",
        "docs/releases/v0.8.1.md",
        "docs/releases/v0.8.2.md",
        "docs/releases/v0.8.3.md",
        "docs/releases/v0.8.4.md",
        "docs/releases/v0.8.5.md",
        "docs/releases/v0.8.6.md",
        "docs/releases/v0.8.7.md",
        "docs/releases/v0.8.8.md",
    ),
    "0.8.9": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
        "docs/releases/v0.7.11.md",
        "docs/releases/v0.8.0.md",
        "docs/releases/v0.8.1.md",
        "docs/releases/v0.8.2.md",
        "docs/releases/v0.8.3.md",
        "docs/releases/v0.8.4.md",
        "docs/releases/v0.8.5.md",
        "docs/releases/v0.8.6.md",
        "docs/releases/v0.8.7.md",
        "docs/releases/v0.8.8.md",
        "docs/releases/v0.8.9.md",
        "docs/screenshots/viewr-collage-example.png",
        "docs/screenshots/viewr-compare-example.png",
        "docs/screenshots/viewr-crop-example.png",
        "docs/screenshots/viewr-print-example.png",
    ),
    "0.8.10": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
        "docs/releases/v0.7.11.md",
        "docs/releases/v0.8.0.md",
        "docs/releases/v0.8.1.md",
        "docs/releases/v0.8.2.md",
        "docs/releases/v0.8.3.md",
        "docs/releases/v0.8.4.md",
        "docs/releases/v0.8.5.md",
        "docs/releases/v0.8.6.md",
        "docs/releases/v0.8.7.md",
        "docs/releases/v0.8.8.md",
        "docs/releases/v0.8.9.md",
        "docs/screenshots/viewr-collage-example.png",
        "docs/screenshots/viewr-compare-example.png",
        "docs/screenshots/viewr-crop-example.png",
        "docs/screenshots/viewr-print-example.png",
        "docs/releases/v0.8.10.md",
    ),
    "0.8.11": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
        "docs/releases/v0.7.11.md",
        "docs/releases/v0.8.0.md",
        "docs/releases/v0.8.1.md",
        "docs/releases/v0.8.2.md",
        "docs/releases/v0.8.3.md",
        "docs/releases/v0.8.4.md",
        "docs/releases/v0.8.5.md",
        "docs/releases/v0.8.6.md",
        "docs/releases/v0.8.7.md",
        "docs/releases/v0.8.8.md",
        "docs/releases/v0.8.9.md",
        "docs/screenshots/viewr-collage-example.png",
        "docs/screenshots/viewr-compare-example.png",
        "docs/screenshots/viewr-crop-example.png",
        "docs/screenshots/viewr-print-example.png",
        "docs/releases/v0.8.10.md",
        "docs/releases/v0.8.11.md",
    ),
    "0.8.12": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
        "docs/releases/v0.7.11.md",
        "docs/releases/v0.8.0.md",
        "docs/releases/v0.8.1.md",
        "docs/releases/v0.8.2.md",
        "docs/releases/v0.8.3.md",
        "docs/releases/v0.8.4.md",
        "docs/releases/v0.8.5.md",
        "docs/releases/v0.8.6.md",
        "docs/releases/v0.8.7.md",
        "docs/releases/v0.8.8.md",
        "docs/releases/v0.8.9.md",
        "docs/screenshots/viewr-collage-example.png",
        "docs/screenshots/viewr-compare-example.png",
        "docs/screenshots/viewr-crop-example.png",
        "docs/screenshots/viewr-print-example.png",
        "docs/releases/v0.8.10.md",
        "docs/releases/v0.8.11.md",
        "docs/releases/v0.8.12.md",
    ),
    "0.8.13": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
        "docs/releases/v0.7.11.md",
        "docs/releases/v0.8.0.md",
        "docs/releases/v0.8.1.md",
        "docs/releases/v0.8.2.md",
        "docs/releases/v0.8.3.md",
        "docs/releases/v0.8.4.md",
        "docs/releases/v0.8.5.md",
        "docs/releases/v0.8.6.md",
        "docs/releases/v0.8.7.md",
        "docs/releases/v0.8.8.md",
        "docs/releases/v0.8.9.md",
        "docs/screenshots/viewr-collage-example.png",
        "docs/screenshots/viewr-compare-example.png",
        "docs/screenshots/viewr-crop-example.png",
        "docs/screenshots/viewr-print-example.png",
        "docs/releases/v0.8.10.md",
        "docs/releases/v0.8.11.md",
        "docs/releases/v0.8.12.md",
        "docs/releases/v0.8.13.md",
    ),
    "0.8.14": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
        "docs/releases/v0.7.11.md",
        "docs/releases/v0.8.0.md",
        "docs/releases/v0.8.1.md",
        "docs/releases/v0.8.2.md",
        "docs/releases/v0.8.3.md",
        "docs/releases/v0.8.4.md",
        "docs/releases/v0.8.5.md",
        "docs/releases/v0.8.6.md",
        "docs/releases/v0.8.7.md",
        "docs/releases/v0.8.8.md",
        "docs/releases/v0.8.9.md",
        "docs/screenshots/viewr-collage-example.png",
        "docs/screenshots/viewr-compare-example.png",
        "docs/screenshots/viewr-crop-example.png",
        "docs/screenshots/viewr-print-example.png",
        "docs/releases/v0.8.10.md",
        "docs/releases/v0.8.11.md",
        "docs/releases/v0.8.12.md",
        "docs/releases/v0.8.13.md",
        "docs/releases/v0.8.14.md",
    ),
    "0.8.15": (
        "docs/releases/v0.7.5.md",
        "docs/releases/v0.7.6.md",
        "docs/releases/v0.7.7.md",
        "docs/releases/v0.7.8.md",
        "docs/releases/v0.7.9.md",
        "docs/releases/v0.7.10.md",
        "docs/releases/v0.7.11.md",
        "docs/releases/v0.8.0.md",
        "docs/releases/v0.8.1.md",
        "docs/releases/v0.8.2.md",
        "docs/releases/v0.8.3.md",
        "docs/releases/v0.8.4.md",
        "docs/releases/v0.8.5.md",
        "docs/releases/v0.8.6.md",
        "docs/releases/v0.8.7.md",
        "docs/releases/v0.8.8.md",
        "docs/releases/v0.8.9.md",
        "docs/screenshots/viewr-collage-example.png",
        "docs/screenshots/viewr-compare-example.png",
        "docs/screenshots/viewr-crop-example.png",
        "docs/screenshots/viewr-print-example.png",
        "docs/releases/v0.8.10.md",
        "docs/releases/v0.8.11.md",
        "docs/releases/v0.8.12.md",
        "docs/releases/v0.8.13.md",
        "docs/releases/v0.8.14.md",
        "docs/releases/v0.8.15.md",
    ),
}


def _archive_documentation_paths(version: str) -> tuple[str, ...]:
    extra = _RELEASE_NOTES_THROUGH.get(version, (f"docs/releases/v{version}.md",))
    return tuple(dict.fromkeys((*ARCHIVE_DOCUMENTATION_PATHS, *extra)))


def _readme_linked_documentation(readme: str) -> tuple[str, ...]:
    """Return allowlisted docs this README links to, in link order."""
    found: list[str] = []
    for raw_target in README_LINK_PATTERN.findall(readme):
        target = raw_target.strip()
        if not target or target.startswith("#"):
            continue
        if target.lower().startswith(("http://", "https://", "mailto:")):
            continue
        relative = target.partition("#")[0]
        if not relative:
            continue
        normalized = PurePosixPath(relative).as_posix()
        if normalized in README_LINKED_DOCUMENTATION and normalized not in found:
            found.append(normalized)
    return tuple(found)


def _documentation_paths_for_readme(
    version: str,
    readme: str,
    present: Callable[[str], bool],
) -> tuple[str, ...]:
    """Floor paths plus allowlisted docs this README links to and `present` accepts."""
    paths = list(_archive_documentation_paths(version))
    for relative_path in _readme_linked_documentation(readme):
        if relative_path not in paths and present(relative_path):
            paths.append(relative_path)
    return tuple(paths)


def _canonical_text(path: Path, description: str) -> bytes:
    _require_regular_file(path, description)
    try:
        text = path.read_text(encoding="utf-8")
    except UnicodeDecodeError as error:
        raise ReleaseError(f"{description} must be UTF-8 text: {path}") from error
    return text.replace("\r\n", "\n").replace("\r", "\n").encode("utf-8")


def _bounded_png(path: Path, description: str) -> bytes:
    _require_regular_file(path, description)
    if path.stat().st_size > MAX_DOCUMENTATION_ASSET_BYTES:
        raise ReleaseError(f"{description} exceeds its release size limit")
    payload = path.read_bytes()
    if payload[:8] != b"\x89PNG\r\n\x1a\n":
        raise ReleaseError(f"{description} must be a valid PNG")

    offset = 8
    chunk_index = 0
    saw_iend = False
    while offset < len(payload):
        if offset + 12 > len(payload):
            raise ReleaseError(f"{description} has a truncated PNG chunk")
        chunk_size = int.from_bytes(payload[offset : offset + 4], "big")
        chunk_end = offset + 12 + chunk_size
        if chunk_size > MAX_DOCUMENTATION_ASSET_BYTES or chunk_end > len(payload):
            raise ReleaseError(f"{description} has an invalid PNG chunk size")
        chunk_type = payload[offset + 4 : offset + 8]
        chunk_data = payload[offset + 8 : offset + 8 + chunk_size]
        expected_crc = int.from_bytes(payload[chunk_end - 4 : chunk_end], "big")
        actual_crc = zlib.crc32(chunk_type + chunk_data) & 0xFFFFFFFF
        if actual_crc != expected_crc:
            raise ReleaseError(f"{description} has an invalid PNG checksum")

        if chunk_index == 0:
            if chunk_type != b"IHDR" or chunk_size != 13:
                raise ReleaseError(f"{description} must begin with a PNG header")
            width, height = struct.unpack(">II", chunk_data[:8])
            if width == 0 or height == 0 or width > 16_384 or height > 16_384:
                raise ReleaseError(f"{description} has unsafe PNG dimensions")
        if chunk_type == b"IEND":
            if chunk_size != 0 or chunk_end != len(payload):
                raise ReleaseError(f"{description} has an invalid PNG end marker")
            saw_iend = True
        elif saw_iend:
            raise ReleaseError(f"{description} has data after its PNG end marker")

        offset = chunk_end
        chunk_index += 1

    if not saw_iend:
        raise ReleaseError(f"{description} is missing its PNG end marker")
    return payload


def _documentation_bytes(repository_root: Path, relative_path: str) -> bytes:
    path = repository_root / relative_path
    description = f"documentation file {relative_path}"
    if relative_path in BINARY_DOCUMENTATION_PATHS:
        return _bounded_png(path, description)
    return _canonical_text(path, description)


def _binary_names(target: str) -> tuple[str, str]:
    suffix = ".exe" if target.endswith("-windows-msvc") else ""
    return f"viewr{suffix}", f"viewr-decode{suffix}"


def _version_core(version: str) -> tuple[int, ...]:
    if len(version) + 1 > MAX_RELEASE_TAG_LEN:
        raise ReleaseError("release version exceeds tag length limit")
    return tuple(int(part) for part in re.split(r"[-+]", version)[0].split("."))


# Mach-O deployment versions encode major.minor.patch in 16.8.8 bits.
MACOS_DEPLOYMENT = {
    "aarch64-apple-darwin": 0x000B0000,  # 11.0
    "x86_64-apple-darwin": 0x000A0C00,  # 10.12
}


def _macos_minimum(command: bytes, target: str, description: str) -> int:
    kind, size = struct.unpack_from("<II", command)
    if kind == 0x32 and size >= 24:  # LC_BUILD_VERSION
        platform, minimum, _sdk, tools = struct.unpack_from("<4I", command, 8)
        if platform == 1 and size == 24 + 8 * tools:
            return minimum
    elif kind == 0x24 and size == 16 and target == "x86_64-apple-darwin":
        # Intel deployment predates LC_BUILD_VERSION.
        return struct.unpack_from("<I", command, 8)[0]
    raise ReleaseError(f"invalid macOS deployment command for {target}: {description}")


def _require_binary_target_bytes(
    header: bytes,
    file_size: int,
    target: str,
    description: str,
    *,
    archive_version: str | None = None,
) -> None:
    if target == "x86_64-pc-windows-msvc":
        if len(header) < 64 or header[:2] != b"MZ":
            raise ReleaseError(f"binary is not a Windows PE executable: {description}")
        pe_offset = int.from_bytes(header[60:64], "little")
        if pe_offset > 1024 * 1024 or pe_offset + 44 > len(header):
            raise ReleaseError(
                f"binary has an invalid Windows PE header offset: {description}"
            )
        pe_header = header[pe_offset : pe_offset + 44]
        section_count = int.from_bytes(pe_header[6:8], "little")
        optional_header_size = int.from_bytes(pe_header[20:22], "little")
        optional_header_offset = pe_offset + 24
        section_table_offset = optional_header_offset + optional_header_size
        section_table_end = section_table_offset + section_count * 40
        if (
            pe_header[:6] != b"PE\0\0\x64\x86"
            or section_count == 0
            or optional_header_size < 112
            or int.from_bytes(pe_header[22:24], "little") & 0x0002 == 0
            or int.from_bytes(pe_header[24:26], "little") != 0x020B
            or section_table_end > len(header)
            or section_table_end > file_size
        ):
            raise ReleaseError(
                f"binary is not a structurally valid x86-64 Windows PE executable: {description}"
            )
        entry_rva = int.from_bytes(
            header[optional_header_offset + 16 : optional_header_offset + 20],
            "little",
        )
        entry_is_executable = False
        for index in range(section_count):
            section_offset = section_table_offset + index * 40
            section = header[section_offset : section_offset + 40]
            virtual_size = int.from_bytes(section[8:12], "little")
            virtual_address = int.from_bytes(section[12:16], "little")
            raw_size = int.from_bytes(section[16:20], "little")
            raw_offset = int.from_bytes(section[20:24], "little")
            characteristics = int.from_bytes(section[36:40], "little")
            mapped_size = max(virtual_size, raw_size)
            if raw_size > 0 and raw_offset + raw_size > file_size:
                raise ReleaseError(
                    f"binary has an out-of-bounds Windows PE section: {description}"
                )
            if (
                characteristics & 0x20000020 == 0x20000020
                and raw_size > 0
                and virtual_address
                <= entry_rva
                < virtual_address + min(mapped_size, raw_size)
            ):
                entry_is_executable = True
        if entry_rva == 0 or not entry_is_executable:
            raise ReleaseError(
                f"binary entry point is not mapped by executable Windows PE code: {description}"
            )
        return

    if target in LINUX_MACHINES:
        machine, machine_name = LINUX_MACHINES[target]
        if len(header) < 64:
            raise ReleaseError(
                f"binary is not a complete {machine_name} ELF executable: {description}"
            )
        program_offset = int.from_bytes(header[32:40], "little")
        program_entry_size = int.from_bytes(header[54:56], "little")
        program_count = int.from_bytes(header[56:58], "little")
        program_table_end = program_offset + program_entry_size * program_count
        if (
            header[:7] != b"\x7fELF\x02\x01\x01"
            or int.from_bytes(header[16:18], "little") not in {2, 3}
            or int.from_bytes(header[18:20], "little") != machine
            or int.from_bytes(header[20:24], "little") != 1
            or int.from_bytes(header[52:54], "little") != 64
            or program_offset < 64
            or program_entry_size < 56
            or program_count == 0
            or program_table_end > len(header)
            or program_table_end > file_size
        ):
            raise ReleaseError(
                f"binary is not a structurally valid {machine_name} little-endian ELF executable: {description}"
            )
        entry_address = int.from_bytes(header[24:32], "little")
        entry_is_executable = False
        for index in range(program_count):
            entry_offset = program_offset + index * program_entry_size
            program = header[entry_offset : entry_offset + 56]
            program_type = int.from_bytes(program[:4], "little")
            flags = int.from_bytes(program[4:8], "little")
            file_offset = int.from_bytes(program[8:16], "little")
            virtual_address = int.from_bytes(program[16:24], "little")
            file_segment_size = int.from_bytes(program[32:40], "little")
            memory_segment_size = int.from_bytes(program[40:48], "little")
            if program_type == 1 and (
                file_segment_size > memory_segment_size
                or file_offset + file_segment_size > file_size
            ):
                raise ReleaseError(
                    f"binary has an out-of-bounds ELF load segment: {description}"
                )
            if (
                program_type == 1
                and flags & 0x1 != 0
                and file_segment_size > 0
                and virtual_address
                <= entry_address
                < virtual_address + file_segment_size
            ):
                entry_is_executable = True
        if entry_address == 0 or not entry_is_executable:
            raise ReleaseError(
                f"binary entry point is not mapped by an executable ELF load segment: {description}"
            )
        return

    expected_cpu = 0x0100000C if target == "aarch64-apple-darwin" else 0x01000007
    command_count = int.from_bytes(header[16:20], "little") if len(header) >= 24 else 0
    command_bytes = int.from_bytes(header[20:24], "little") if len(header) >= 24 else 0
    commands_end = 32 + command_bytes
    if (
        len(header) < 32
        or header[:4] != b"\xcf\xfa\xed\xfe"
        or int.from_bytes(header[4:8], "little") != expected_cpu
        or int.from_bytes(header[12:16], "little") != 2
        or command_count == 0
        or command_bytes < command_count * 8
        or commands_end > len(header)
        or commands_end > file_size
    ):
        raise ReleaseError(
            f"binary is not a structurally valid thin 64-bit Mach-O for {target}: {description}"
        )
    command_offset = 32
    check_deployment = archive_version is None or _version_core(archive_version) >= (
        0,
        8,
        14,
    )
    minimum_os: int | None = None
    executable_segments: list[tuple[int, int]] = []
    entry_file_offset: int | None = None
    for _ in range(command_count):
        if command_offset + 8 > commands_end:
            raise ReleaseError(
                f"binary has a truncated Mach-O load command: {description}"
            )
        command = int.from_bytes(header[command_offset : command_offset + 4], "little")
        command_size = int.from_bytes(
            header[command_offset + 4 : command_offset + 8], "little"
        )
        next_command = command_offset + command_size
        if command_size < 8 or next_command > commands_end:
            raise ReleaseError(
                f"binary has an invalid Mach-O load command: {description}"
            )
        if command == 0x19:
            if command_size < 72:
                raise ReleaseError(
                    f"binary has a truncated Mach-O segment command: {description}"
                )
            file_offset = int.from_bytes(
                header[command_offset + 40 : command_offset + 48], "little"
            )
            file_segment_size = int.from_bytes(
                header[command_offset + 48 : command_offset + 56], "little"
            )
            init_protection = int.from_bytes(
                header[command_offset + 60 : command_offset + 64], "little"
            )
            section_count = int.from_bytes(
                header[command_offset + 64 : command_offset + 68], "little"
            )
            if (
                command_size < 72 + section_count * 80
                or file_offset + file_segment_size > file_size
            ):
                raise ReleaseError(
                    f"binary has an invalid Mach-O segment command: {description}"
                )
            if init_protection & 0x4 != 0 and file_segment_size > 0:
                executable_segments.append(
                    (file_offset, file_offset + file_segment_size)
                )
        elif command == 0x80000028:
            if command_size < 24:
                raise ReleaseError(
                    f"binary has a truncated Mach-O entry-point command: {description}"
                )
            entry_file_offset = int.from_bytes(
                header[command_offset + 8 : command_offset + 16], "little"
            )
        elif check_deployment and command in (0x24, 0x25, 0x2F, 0x30, 0x32):
            # LC_VERSION_MIN_* (including non-macOS platforms) or LC_BUILD_VERSION.
            if minimum_os is not None:
                raise ReleaseError(f"duplicate macOS deployment command: {description}")
            minimum_os = _macos_minimum(
                header[command_offset:next_command], target, description
            )
        command_offset = next_command
    if command_offset != commands_end:
        raise ReleaseError(f"binary has malformed Mach-O load commands: {description}")
    if check_deployment and minimum_os != MACOS_DEPLOYMENT[target]:
        raise ReleaseError(
            f"missing or incorrect macOS deployment target for {target}: {description}"
        )
    if entry_file_offset is None or not any(
        start <= entry_file_offset < end for start, end in executable_segments
    ):
        raise ReleaseError(
            f"binary entry point is not mapped by an executable Mach-O segment: {description}"
        )


def _require_binary_target(path: Path, target: str) -> None:
    """Reject an executable whose structure does not match its target label."""
    file_size = path.stat().st_size
    with path.open("rb") as binary:
        header = binary.read(MAX_BINARY_HEADER_BYTES)
    _require_binary_target_bytes(header, file_size, target, str(path))


def _zip_timestamp(source_date_epoch: int) -> tuple[int, int, int, int, int, int]:
    if isinstance(source_date_epoch, bool) or source_date_epoch < 0:
        raise ReleaseError("SOURCE_DATE_EPOCH must be a non-negative integer")
    try:
        timestamp = datetime.fromtimestamp(source_date_epoch, UTC)
    except (OSError, OverflowError, ValueError) as error:
        raise ReleaseError(
            "SOURCE_DATE_EPOCH is outside the supported date range"
        ) from error
    if timestamp.year < 1980:
        return (1980, 1, 1, 0, 0, 0)
    if timestamp.year > 2107:
        return (2107, 12, 31, 23, 59, 58)
    return (
        timestamp.year,
        timestamp.month,
        timestamp.day,
        timestamp.hour,
        timestamp.minute,
        timestamp.second - timestamp.second % 2,
    )


def _zip_info(
    name: str, mode: int, timestamp: tuple[int, int, int, int, int, int]
) -> zipfile.ZipInfo:
    info = zipfile.ZipInfo(name, date_time=timestamp)
    info.compress_type = zipfile.ZIP_STORED
    info.create_system = 3
    info.external_attr = (stat.S_IFREG | mode) << 16
    return info


def _serialize_manifest(manifest: dict[str, object]) -> bytes:
    return (json.dumps(manifest, indent=2, sort_keys=True) + "\n").encode("utf-8")


def _write_archive(
    destination: Path,
    prefix: str,
    entries: list[ArchiveEntry],
    manifest: dict[str, object],
    timestamp: tuple[int, int, int, int, int, int],
) -> None:
    manifest_entry = ArchiveEntry(
        relative_path=MANIFEST_NAME,
        mode=0o644,
        payload=_serialize_manifest(manifest),
    )
    with zipfile.ZipFile(
        destination, mode="w", compression=zipfile.ZIP_STORED, allowZip64=True
    ) as archive:
        for entry in sorted(
            [*entries, manifest_entry], key=lambda item: item.relative_path
        ):
            member_name = f"{prefix}/{entry.relative_path}"
            info = _zip_info(member_name, entry.mode, timestamp)
            with archive.open(info, mode="w", force_zip64=True) as output:
                entry.copy_to(output)


def _validate_member_name(name: str) -> None:
    if "\\" in name:
        raise ReleaseError(f"archive member uses a non-portable separator: {name}")
    path = PurePosixPath(name)
    if path.is_absolute() or any(part in {"", ".", ".."} for part in path.parts):
        raise ReleaseError(f"archive member has an unsafe path: {name}")


def _require_resolved_readme_links(
    archive: zipfile.ZipFile, prefix: str, names: set[str]
) -> None:
    readme_member = f"{prefix}/README.md"
    readme_info = archive.getinfo(readme_member)
    if readme_info.file_size > MAX_README_BYTES:
        raise ReleaseError("release README exceeds its safety limit")
    try:
        readme = archive.read(readme_info).decode("utf-8")
    except UnicodeDecodeError as error:
        raise ReleaseError("release README is not valid UTF-8") from error

    for raw_target in README_LINK_PATTERN.findall(readme):
        target = raw_target.strip()
        if not target or target.startswith("#"):
            continue
        if target.lower().startswith(("http://", "https://", "mailto:")):
            continue
        relative_target = target.partition("#")[0]
        target_path = PurePosixPath(relative_target)
        member_name = f"{prefix}/{target_path.as_posix()}"
        _validate_member_name(member_name)
        if member_name not in names:
            raise ReleaseError(
                f"release README contains an unresolved local link: {target}"
            )


def _require_canonical_zip_envelope(archive_path: Path) -> None:
    size = archive_path.stat().st_size
    if size < ZIP_END_RECORD.size:
        raise ReleaseError("release archive is too short to be a canonical ZIP")
    local_header = struct.Struct("<4s5H3I2H")
    descriptor_32 = struct.Struct("<4sIII")
    descriptor_64 = struct.Struct("<4sIQQ")
    with archive_path.open("rb") as archive:
        if archive.read(4) != b"PK\x03\x04":
            raise ReleaseError("release archive has data before its first ZIP member")
        archive.seek(-ZIP_END_RECORD.size, os.SEEK_END)
        end_record = ZIP_END_RECORD.unpack(archive.read(ZIP_END_RECORD.size))
        (
            signature,
            disk_number,
            central_directory_disk,
            entries_on_disk,
            total_entries,
            central_directory_size,
            central_directory_offset,
            comment_length,
        ) = end_record
        if (
            signature != b"PK\x05\x06"
            or disk_number != 0
            or central_directory_disk != 0
            or entries_on_disk != total_entries
            or total_entries == 0
            or comment_length != 0
            or central_directory_offset + central_directory_size
            != size - ZIP_END_RECORD.size
        ):
            raise ReleaseError("release archive has a non-canonical ZIP envelope")
        with zipfile.ZipFile(archive_path) as zf:
            infos = sorted(zf.infolist(), key=lambda info: info.header_offset)
        if len(infos) != total_entries:
            raise ReleaseError("release archive central directory entry count mismatch")
        cursor = 0
        for info in infos:
            if info.header_offset != cursor:
                raise ReleaseError(
                    "release archive contains unexpected bytes between ZIP members"
                )
            if info.compress_type != zipfile.ZIP_STORED or (
                info.compress_size != info.file_size
            ):
                raise ReleaseError(
                    "release archive member must be uncompressed with matching sizes"
                )
            if cursor + local_header.size > central_directory_offset:
                raise ReleaseError("release archive has a truncated local file header")
            archive.seek(cursor)
            (
                local_sig,
                extract_ver,
                local_flags,
                local_method,
                _mod_time,
                _mod_date,
                local_crc,
                local_comp_size,
                local_file_size,
                name_len,
                extra_len,
            ) = local_header.unpack(archive.read(local_header.size))
            if (
                local_sig != b"PK\x03\x04"
                or local_method != zipfile.ZIP_STORED
                or local_flags != info.flag_bits
                or (local_flags & ~0x0808) != 0
            ):
                raise ReleaseError(
                    "release archive contains a non-canonical local file header"
                )
            if cursor + local_header.size + name_len + extra_len > (
                central_directory_offset
            ):
                raise ReleaseError("release archive has a truncated local file header")
            filename_bytes = archive.read(name_len)
            extra_bytes = archive.read(extra_len)
            expected_name = info.filename.encode(
                "utf-8" if (local_flags & 0x0800) else "cp437"
            )
            if filename_bytes != expected_name:
                raise ReleaseError(
                    "release archive local filename does not match central directory"
                )
            if local_flags & 0x08:
                if (
                    local_crc != 0
                    or local_comp_size != 0
                    or local_file_size != 0
                    or extra_len != 0
                ):
                    raise ReleaseError(
                        "release archive contains a non-canonical data-descriptor header"
                    )
            else:
                if local_crc != info.CRC:
                    raise ReleaseError(
                        "release archive local CRC does not match central directory"
                    )
                if extra_len == 0:
                    if (
                        local_comp_size != info.compress_size
                        or local_file_size != info.file_size
                    ):
                        raise ReleaseError(
                            "release archive local sizes do not match central directory"
                        )
                else:
                    expected_extra = struct.pack(
                        "<HHQQ", 0x0001, 16, info.file_size, info.compress_size
                    )
                    if (
                        local_comp_size != 0xFFFFFFFF
                        or local_file_size != 0xFFFFFFFF
                        or extra_bytes != expected_extra
                    ):
                        raise ReleaseError(
                            "release archive contains non-canonical local extra metadata"
                        )
            cursor += local_header.size + name_len + extra_len + info.compress_size
            if cursor > central_directory_offset:
                raise ReleaseError(
                    "release archive member extends past the central directory"
                )
            if local_flags & 0x08:
                archive.seek(cursor)
                desc_struct = descriptor_64 if extract_ver >= 45 else descriptor_32
                if cursor + desc_struct.size > central_directory_offset:
                    raise ReleaseError(
                        "release archive has a missing or invalid data descriptor"
                    )
                sig, crc, comp_sz, file_sz = desc_struct.unpack(
                    archive.read(desc_struct.size)
                )
                if (
                    sig != b"PK\x07\x08"
                    or crc != info.CRC
                    or comp_sz != info.compress_size
                    or file_sz != info.file_size
                ):
                    raise ReleaseError(
                        "release archive has a missing or invalid data descriptor"
                    )
                cursor += desc_struct.size
        if cursor != central_directory_offset:
            raise ReleaseError(
                "release archive contains unexpected bytes before the central directory"
            )


def _validated_manifest(
    archive: zipfile.ZipFile, archive_name: str
) -> dict[str, object]:
    if archive.comment:
        raise ReleaseError("release archive must not contain an archive comment")
    infos = archive.infolist()
    names = [info.filename for info in infos]
    if len(names) != len(set(names)):
        raise ReleaseError("archive contains duplicate member names")
    for info in infos:
        _validate_member_name(info.filename)
        if info.is_dir() or info.compress_type != zipfile.ZIP_STORED:
            raise ReleaseError(
                f"archive member must be a stored regular file: {info.filename}"
            )
        if info.flag_bits & 1:
            raise ReleaseError(f"archive member must not be encrypted: {info.filename}")
        if info.comment or info.extra:
            raise ReleaseError(
                f"archive member contains non-canonical metadata: {info.filename}"
            )
        archived_mode = info.external_attr >> 16
        if not stat.S_ISREG(archived_mode):
            raise ReleaseError(f"archive member is not a regular file: {info.filename}")

    manifest_infos = [
        info for info in infos if PurePosixPath(info.filename).name == MANIFEST_NAME
    ]
    if len(manifest_infos) != 1:
        raise ReleaseError("archive must contain exactly one release manifest")
    manifest_info = manifest_infos[0]
    if manifest_info.file_size > MAX_MANIFEST_BYTES:
        raise ReleaseError("release manifest exceeds its safety limit")
    try:
        manifest_bytes = archive.read(manifest_info)
        manifest = json.loads(manifest_bytes)
    except (UnicodeDecodeError, json.JSONDecodeError) as error:
        raise ReleaseError("release manifest is not valid UTF-8 JSON") from error
    if (
        not isinstance(manifest, dict)
        or _serialize_manifest(manifest) != manifest_bytes
    ):
        raise ReleaseError("release manifest is not in canonical form")

    expected_keys = {
        "archive_format",
        "files",
        "package_name",
        "rust_toolchain",
        "schema_version",
        "source_date_epoch",
        "target",
        "version",
    }
    keys = set(manifest)
    floor_value = None
    if "linux_glibc_floor" in keys:
        floor_value = manifest["linux_glibc_floor"]
        keys.remove("linux_glibc_floor")
    if keys != expected_keys:
        raise ReleaseError("release manifest has an unexpected field set")
    if (
        manifest["schema_version"] != MANIFEST_SCHEMA_VERSION
        or manifest["archive_format"] != ARCHIVE_FORMAT
    ):
        raise ReleaseError("release manifest uses an unsupported schema")
    if manifest["package_name"] != "viewr":
        raise ReleaseError("release manifest has an unexpected package name")
    version = manifest["version"]
    target = manifest["target"]
    toolchain = manifest["rust_toolchain"]
    source_date_epoch = manifest["source_date_epoch"]
    if not isinstance(version, str) or VERSION_PATTERN.fullmatch(version) is None:
        raise ReleaseError("release manifest has an invalid version")
    if not isinstance(target, str) or target not in SUPPORTED_TARGETS:
        raise ReleaseError("release manifest has an unsupported target")
    if floor_value is not None:
        if target not in LINUX_MACHINES:
            raise ReleaseError("linux_glibc_floor is only valid on a Linux archive")
        parse_linux_glibc_floor(floor_value)
    if not isinstance(toolchain, str) or TOOLCHAIN_PATTERN.fullmatch(toolchain) is None:
        raise ReleaseError("release manifest has an unpinned toolchain")
    if (
        isinstance(source_date_epoch, bool)
        or not isinstance(source_date_epoch, int)
        or source_date_epoch < 0
    ):
        raise ReleaseError("release manifest has an invalid SOURCE_DATE_EPOCH")

    prefix = f"viewr-{version}-{target}"
    if (
        archive_name != f"{prefix}.zip"
        or manifest_info.filename != f"{prefix}/{MANIFEST_NAME}"
    ):
        raise ReleaseError(
            "archive name, target, version, and manifest prefix do not agree"
        )
    files = manifest["files"]
    if not isinstance(files, list):
        raise ReleaseError("release manifest files must be a list")
    main_binary, worker_binary = _binary_names(target)
    expected_paths = {
        "LICENSE",
        f"bin/{main_binary}",
        f"bin/{worker_binary}",
    }
    readme_member = f"{prefix}/README.md"
    archived_names = set(names)
    readme_text = ""
    if readme_member in archived_names:
        readme_info = archive.getinfo(readme_member)
        if readme_info.file_size > MAX_README_BYTES:
            raise ReleaseError("release README exceeds its safety limit")
        try:
            readme_text = archive.read(readme_info).decode("utf-8")
        except UnicodeDecodeError as error:
            raise ReleaseError("release README is not valid UTF-8") from error
    expected_paths.update(
        _documentation_paths_for_readme(
            version,
            readme_text,
            lambda relative_path: f"{prefix}/{relative_path}" in archived_names,
        )
    )
    expected_members = {f"{prefix}/{path}" for path in expected_paths}
    expected_members.add(f"{prefix}/{MANIFEST_NAME}")
    if set(names) != expected_members:
        raise ReleaseError("archive member set does not match the release contract")
    _require_resolved_readme_links(archive, prefix, set(names))
    expected_timestamp = _zip_timestamp(source_date_epoch)
    for info in infos:
        if info.date_time != expected_timestamp:
            raise ReleaseError(
                f"archive member has a non-reproducible timestamp: {info.filename}"
            )
    manifest_mode = manifest_info.external_attr >> 16
    if stat.S_IMODE(manifest_mode) != 0o644:
        raise ReleaseError("release manifest must use mode 0644")

    seen_paths: set[str] = set()
    for file_record in files:
        if not isinstance(file_record, dict) or set(file_record) != {
            "mode",
            "path",
            "sha256",
            "size",
        }:
            raise ReleaseError("release manifest contains an invalid file record")
        path = file_record["path"]
        digest = file_record["sha256"]
        size = file_record["size"]
        mode = file_record["mode"]
        if (
            not isinstance(path, str)
            or path not in expected_paths
            or path in seen_paths
        ):
            raise ReleaseError(
                "release manifest contains an unexpected or duplicate path"
            )
        if not isinstance(digest, str) or SHA256_PATTERN.fullmatch(digest) is None:
            raise ReleaseError(
                f"release manifest contains an invalid checksum for {path}"
            )
        if isinstance(size, bool) or not isinstance(size, int) or size < 0:
            raise ReleaseError(f"release manifest contains an invalid size for {path}")
        expected_mode = "0755" if path.startswith("bin/") else "0644"
        if mode != expected_mode:
            raise ReleaseError(f"release manifest contains an invalid mode for {path}")

        member = archive.getinfo(f"{prefix}/{path}")
        archived_mode = member.external_attr >> 16
        if (
            stat.S_IMODE(archived_mode) != int(expected_mode, 8)
            or member.file_size != size
        ):
            raise ReleaseError(
                f"archive metadata does not match the manifest for {path}"
            )
        member_digest = hashlib.sha256()
        member_header = bytearray()
        with archive.open(member) as source:
            for chunk in iter(lambda: source.read(1024 * 1024), b""):
                member_digest.update(chunk)
                remaining_header = MAX_BINARY_HEADER_BYTES - len(member_header)
                if path.startswith("bin/") and remaining_header > 0:
                    member_header.extend(chunk[:remaining_header])
        if not hmac.compare_digest(member_digest.hexdigest(), digest):
            raise ReleaseError(
                f"archive member checksum does not match the manifest for {path}"
            )
        if path.startswith("bin/"):
            _require_binary_target_bytes(
                bytes(member_header),
                member.file_size,
                target,
                f"archive member {path}",
                archive_version=version,
            )
        seen_paths.add(path)
    if seen_paths != expected_paths:
        raise ReleaseError("release manifest does not describe every required file")
    return manifest


def _verify_archive_contract(
    archive_path: Path, archive_name: str
) -> dict[str, object]:
    try:
        _require_canonical_zip_envelope(archive_path)
        with zipfile.ZipFile(archive_path) as archive:
            return _validated_manifest(archive, archive_name)
    except (OSError, zipfile.BadZipFile, zipfile.LargeZipFile) as error:
        raise ReleaseError(f"invalid release archive: {error}") from error


def build_release_artifact(
    *,
    repository_root: Path,
    target: str,
    binary_directory: Path,
    source_date_epoch: int,
    expected_tag: str | None = None,
) -> Path:
    """Build a deterministic archive and sidecar from prebuilt workspace binaries."""
    repository_root = repository_root.resolve(strict=True)
    if target not in SUPPORTED_TARGETS:
        raise ReleaseError(f"unsupported release target: {target}")
    version, toolchain = _load_identity(repository_root)
    if expected_tag is not None and expected_tag != f"v{version}":
        raise ReleaseError(f"release tag must be v{version}, got {expected_tag}")
    binary_directory = _require_directory_below_target(
        repository_root, binary_directory
    )
    main_binary, worker_binary = _binary_names(target)
    main_path = binary_directory / main_binary
    worker_path = binary_directory / worker_binary
    _require_regular_file(main_path, main_binary)
    _require_regular_file(worker_path, worker_binary)
    _require_binary_target(main_path, target)
    _require_binary_target(worker_path, target)

    readme_text = _canonical_text(repository_root / "README.md", "README").decode(
        "utf-8"
    )
    documentation_paths = _documentation_paths_for_readme(
        version,
        readme_text,
        lambda relative_path: (repository_root / relative_path).is_file(),
    )
    entries = [
        ArchiveEntry(
            "LICENSE",
            0o644,
            _canonical_text(repository_root / "LICENSE", "license"),
        ),
        *(
            ArchiveEntry(
                relative_path,
                0o644,
                _documentation_bytes(repository_root, relative_path),
            )
            for relative_path in documentation_paths
        ),
        ArchiveEntry(f"bin/{main_binary}", 0o755, main_path),
        ArchiveEntry(f"bin/{worker_binary}", 0o755, worker_path),
    ]
    manifest: dict[str, object] = {
        "archive_format": ARCHIVE_FORMAT,
        "files": [
            {
                "mode": f"{entry.mode:04o}",
                "path": entry.relative_path,
                "sha256": entry.digest(),
                "size": entry.size,
            }
            for entry in sorted(entries, key=lambda item: item.relative_path)
        ],
        "package_name": "viewr",
        "rust_toolchain": toolchain,
        "schema_version": MANIFEST_SCHEMA_VERSION,
        "source_date_epoch": source_date_epoch,
        "target": target,
        "version": version,
    }
    if target in LINUX_MACHINES:
        measured_floor = os.environ.get("VIEWR_LINUX_GLIBC_FLOOR")
        if measured_floor:
            manifest["linux_glibc_floor"] = parse_linux_glibc_floor(measured_floor)
    prefix = f"viewr-{version}-{target}"
    archive_name = f"{prefix}.zip"
    target_root = repository_root / "target"
    if _is_reparse_point(target_root):
        raise ReleaseError("target directory must not be a link or reparse point")
    output_directory = target_root / "release-artifacts"
    output_directory.mkdir(exist_ok=True)
    if _is_reparse_point(output_directory) or not output_directory.is_dir():
        raise ReleaseError("release artifact directory must be a regular directory")
    archive_path = output_directory / archive_name
    sidecar_path = archive_path.with_suffix(archive_path.suffix + ".sha256")
    for output_path in (archive_path, sidecar_path):
        try:
            is_link = _is_reparse_point(output_path)
        except FileNotFoundError:
            is_link = False
        if is_link:
            raise ReleaseError(
                f"release output must not be a link or reparse point: {output_path}"
            )

    temporary_archive: Path | None = None
    temporary_sidecar: Path | None = None
    try:
        with tempfile.NamedTemporaryFile(
            dir=output_directory,
            prefix=f".{archive_name}.",
            suffix=".tmp",
            delete=False,
        ) as temporary:
            temporary_archive = Path(temporary.name)
        _write_archive(
            temporary_archive,
            prefix,
            entries,
            manifest,
            _zip_timestamp(source_date_epoch),
        )
        _verify_archive_contract(temporary_archive, archive_name)
        archive_digest = sha256_file(temporary_archive)
        sidecar_bytes = f"{archive_digest}  {archive_name}\n".encode("ascii")
        with tempfile.NamedTemporaryFile(
            dir=output_directory,
            prefix=f".{archive_name}.sha256.",
            suffix=".tmp",
            delete=False,
        ) as temporary:
            temporary.write(sidecar_bytes)
            temporary_sidecar = Path(temporary.name)
        os.replace(temporary_archive, archive_path)
        temporary_archive = None
        os.replace(temporary_sidecar, sidecar_path)
        temporary_sidecar = None
    finally:
        for temporary_path in (temporary_archive, temporary_sidecar):
            if temporary_path is not None:
                temporary_path.unlink(missing_ok=True)

    verify_release_artifact(archive_path)
    return archive_path


def _verify_sha256_sidecar(asset_path: Path, description: str) -> str:
    """Verify `<digest>  <filename>\\n` sidecar against an asset file."""
    _require_regular_file(asset_path, description)
    asset_path = asset_path.resolve(strict=True)
    sidecar_path = Path(f"{asset_path}.sha256")
    _require_regular_file(sidecar_path, f"{description} checksum sidecar")
    if sidecar_path.stat().st_size > MAX_SIDECAR_BYTES:
        raise ReleaseError(f"{description} checksum sidecar exceeds size limit")
    try:
        sidecar = sidecar_path.read_bytes().decode("ascii")
    except UnicodeDecodeError as error:
        raise ReleaseError(f"{description} checksum sidecar must be ASCII") from error
    match = re.fullmatch(r"([0-9a-f]{64})  ([^/\\\r\n]+)\r?\n", sidecar)
    if match is None or match.group(2) != asset_path.name:
        raise ReleaseError(
            f"{description} checksum sidecar has an invalid format or filename"
        )
    actual_digest = sha256_file(asset_path)
    if not hmac.compare_digest(match.group(1), actual_digest):
        raise ReleaseError(f"{description} checksum does not match its sidecar")
    return actual_digest


def verify_release_artifact(archive_path: Path) -> dict[str, object]:
    """Verify a sidecar checksum and every member described by the manifest."""
    _require_regular_file(archive_path, "release archive")
    archive_path = archive_path.resolve(strict=True)
    if archive_path.suffix != ".zip":
        raise ReleaseError("release archive must use the .zip format")
    _verify_sha256_sidecar(archive_path, "release archive")
    return _verify_archive_contract(archive_path, archive_path.name)


def _validate_release_tag(expected_tag: str) -> str:
    if (
        len(expected_tag) > MAX_RELEASE_TAG_LEN
        or not expected_tag.startswith("v")
        or VERSION_PATTERN.fullmatch(expected_tag[1:]) is None
    ):
        raise ReleaseError(
            "expected release tag must be v followed by a semantic version"
        )
    return expected_tag[1:]


def verify_release_set(
    directory: Path, expected_tag: str
) -> dict[str, dict[str, object]]:
    """Verify the exact supported-target asset set for one release tag."""
    version = _validate_release_tag(expected_tag)
    if not directory.exists():
        raise ReleaseError(f"missing release set directory: {directory}")
    if _is_reparse_point(directory) or not directory.is_dir():
        raise ReleaseError("release set path must be a regular non-link directory")
    directory = directory.resolve(strict=True)

    expected_names = {
        name
        for target in SUPPORTED_TARGETS
        for name in (
            f"viewr-{version}-{target}.zip",
            f"viewr-{version}-{target}.zip.sha256",
        )
    }
    entries_by_name: dict[str, Path] = {}
    for entry in directory.iterdir():
        _require_regular_file(entry, "release set member")
        entries_by_name[entry.name] = entry
    actual_names = set(entries_by_name)
    if actual_names != expected_names:
        missing = sorted(expected_names - actual_names)
        unexpected = sorted(actual_names - expected_names)
        raise ReleaseError(
            f"release asset set mismatch; missing={missing}, unexpected={unexpected}"
        )

    manifests: dict[str, dict[str, object]] = {}
    for name, archive in sorted(entries_by_name.items()):
        if not name.endswith(".zip"):
            continue
        manifest = verify_release_artifact(archive)
        target = manifest.get("target")
        if (
            manifest.get("version") != version
            or not isinstance(target, str)
            or target not in SUPPORTED_TARGETS
            or name != f"viewr-{version}-{target}.zip"
        ):
            raise ReleaseError("release set manifest identity mismatch")
        manifests[target] = manifest
    if set(manifests) != SUPPORTED_TARGETS:
        raise ReleaseError("release set manifest identity mismatch")
    return manifests


def published_targets(version: str) -> frozenset[str]:
    """Return the targets that a published version must contain."""

    core = _version_core(version)
    return frozenset(
        target
        for target in SUPPORTED_TARGETS
        if target not in TARGET_ADDED_AFTER or core > TARGET_ADDED_AFTER[target]
    )


def verify_published_release_dir(
    directory: Path, expected_tag: str
) -> dict[str, dict[str, object]]:
    """Verify the complete published release directory for one tag."""
    version = _validate_release_tag(expected_tag)
    targets = published_targets(version)
    try:
        if _is_reparse_point(directory):
            raise ReleaseError(
                "published release path must be a regular non-link directory"
            )
        directory = directory.resolve(strict=True)
    except FileNotFoundError as error:
        raise ReleaseError(
            f"missing published release directory: {directory}"
        ) from error
    if not directory.is_dir():
        raise ReleaseError(
            "published release path must be a regular non-link directory"
        )

    expected_names = {
        name
        for target in targets
        for name in (
            f"viewr-{version}-{target}.zip",
            f"viewr-{version}-{target}.zip.sha256",
        )
    }
    for script in INSTALLER_SCRIPT_NAMES:
        expected_names.add(script)
        expected_names.add(f"{script}.sha256")

    actual_names: set[str] = set()
    for entry in directory.iterdir():
        _require_regular_file(entry, "published release asset")
        actual_names.add(entry.name)
    if actual_names != expected_names:
        missing = sorted(expected_names - actual_names)
        unexpected = sorted(actual_names - expected_names)
        raise ReleaseError(
            f"published release asset set mismatch; missing={missing}, unexpected={unexpected}"
        )

    for script in INSTALLER_SCRIPT_NAMES:
        _verify_sha256_sidecar(directory / script, f"installer script {script}")

    manifests: dict[str, dict[str, object]] = {}
    for target in sorted(targets):
        archive = directory / f"viewr-{version}-{target}.zip"
        manifest = verify_release_artifact(archive)
        if manifest.get("version") != version or manifest.get("target") != target:
            raise ReleaseError("published release manifest identity mismatch")
        manifests[target] = manifest
    return manifests


def _run_gh_command(arguments: list[str], description: str) -> None:
    try:
        completed = subprocess.run(
            ["gh", *arguments],
            check=False,
            capture_output=True,
            text=True,
        )
    except OSError as error:
        raise ReleaseError(f"could not run gh for {description}: {error}") from error
    if completed.returncode != 0:
        detail = (completed.stderr or completed.stdout).strip()
        raise ReleaseError(f"{description} failed: {detail or completed.returncode}")


def verify_published_release(
    expected_tag: str,
    repository: str = DEFAULT_REPOSITORY,
    directory: Path | None = None,
    *,
    expected_commit: str | None = None,
) -> dict[str, dict[str, object]]:
    """Verify a published GitHub release's assets, checksums, and provenance."""
    version = _validate_release_tag(expected_tag)
    targets = published_targets(version)
    if (
        REPOSITORY_PATTERN.fullmatch(repository) is None
        or ".." in repository
        or repository.endswith(".")
    ):
        raise ReleaseError(f"invalid GitHub repository identifier: {repository}")
    revision_args: list[str] = []
    if expected_commit is not None:
        if re.fullmatch(r"[0-9a-f]{40}", expected_commit) is None:
            raise ReleaseError("--expected-commit requires a full lowercase commit SHA")
        if directory is not None:
            raise ReleaseError(
                "--expected-commit requires online verification without --dir"
            )
        revision_args = [
            "--source-digest",
            expected_commit,
            "--signer-digest",
            expected_commit,
        ]
    if directory is not None:
        return verify_published_release_dir(directory, expected_tag)

    _run_gh_command(
        ["release", "verify", expected_tag, "--repo", repository],
        f"gh release verify {expected_tag}",
    )
    with tempfile.TemporaryDirectory(prefix="viewr-verify-published-") as temporary:
        destination = Path(temporary).resolve(strict=True)
        _run_gh_command(
            [
                "release",
                "download",
                expected_tag,
                "--repo",
                repository,
                "--dir",
                os.fspath(destination),
                "--clobber",
            ],
            f"gh release download {expected_tag}",
        )
        manifests = verify_published_release_dir(destination, expected_tag)
        signer_workflow = f"{repository}/.github/workflows/release.yml"
        source_ref = f"refs/tags/{expected_tag}"
        asset_names = sorted(
            [
                *(
                    name
                    for target in targets
                    for name in (
                        f"viewr-{version}-{target}.zip",
                        f"viewr-{version}-{target}.zip.sha256",
                    )
                ),
                *(
                    name
                    for script in INSTALLER_SCRIPT_NAMES
                    for name in (script, f"{script}.sha256")
                ),
            ]
        )
        for name in asset_names:
            asset = destination / name
            _run_gh_command(
                [
                    "release",
                    "verify-asset",
                    expected_tag,
                    os.fspath(asset),
                    "--repo",
                    repository,
                ],
                f"gh release verify-asset {name}",
            )
            _run_gh_command(
                [
                    "attestation",
                    "verify",
                    os.fspath(asset),
                    "--repo",
                    repository,
                    "--signer-workflow",
                    signer_workflow,
                    "--source-ref",
                    source_ref,
                    *revision_args,
                    "--deny-self-hosted-runners",
                ],
                f"gh attestation verify {name}",
            )
        return manifests


def _resolve_source_date_epoch(repository_root: Path, explicit: int | None) -> int:
    if explicit is not None:
        return explicit
    environment_value = os.environ.get("SOURCE_DATE_EPOCH")
    if environment_value is not None:
        try:
            return int(environment_value, 10)
        except ValueError as error:
            raise ReleaseError(
                "SOURCE_DATE_EPOCH must contain a base-10 integer"
            ) from error
    try:
        result = subprocess.run(
            ["git", "log", "-1", "--format=%ct"],
            cwd=repository_root,
            check=True,
            capture_output=True,
            text=True,
        )
        return int(result.stdout.strip(), 10)
    except (OSError, subprocess.CalledProcessError, ValueError) as error:
        raise ReleaseError(
            "cannot determine SOURCE_DATE_EPOCH from the environment or Git"
        ) from error


def _argument_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)
    build = subparsers.add_parser("build", help="package prebuilt release binaries")
    build.add_argument("--target", required=True, choices=sorted(SUPPORTED_TARGETS))
    build.add_argument("--binary-dir", required=True, type=Path)
    tag_source = build.add_mutually_exclusive_group()
    tag_source.add_argument("--expected-tag")
    tag_source.add_argument("--expected-tag-from-env", action="store_true")
    build.add_argument("--source-date-epoch", type=int)
    verify = subparsers.add_parser(
        "verify", help="verify an archive and its checksum sidecar"
    )
    verify.add_argument("archive", type=Path)
    verify_set = subparsers.add_parser(
        "verify-set",
        help="verify the exact release asset set for every supported target",
    )
    verify_set.add_argument("directory", type=Path)
    verify_set_tag_source = verify_set.add_mutually_exclusive_group(required=True)
    verify_set_tag_source.add_argument("--expected-tag", default=None)
    verify_set_tag_source.add_argument("--expected-tag-from-env", action="store_true")
    verify_published = subparsers.add_parser(
        "verify-published",
        help="verify a complete published release, checksums, manifests, and provenance",
    )
    verify_published.add_argument("--tag", required=True)
    verify_published.add_argument(
        "--expected-commit",
        help="require the reviewed full commit SHA for both source and signer workflow",
    )
    verify_published.add_argument("--repo", default=DEFAULT_REPOSITORY)
    verify_published.add_argument(
        "--dir",
        type=Path,
        default=None,
        help="verify an already-downloaded local release directory without online gh provenance checks",
    )
    return parser


def main(arguments: list[str] | None = None) -> int:
    args = _argument_parser().parse_args(arguments)
    try:
        if args.command == "build":
            expected_tag = args.expected_tag
            if args.expected_tag_from_env:
                expected_tag = os.environ.get("VIEWR_RELEASE_TAG")
                if expected_tag is None:
                    raise ReleaseError(
                        "VIEWR_RELEASE_TAG is required with --expected-tag-from-env"
                    )
            archive = build_release_artifact(
                repository_root=REPOSITORY_ROOT,
                target=args.target,
                binary_directory=args.binary_dir,
                source_date_epoch=_resolve_source_date_epoch(
                    REPOSITORY_ROOT, args.source_date_epoch
                ),
                expected_tag=expected_tag,
            )
            print(f"created and verified {archive}")
        elif args.command == "verify":
            verify_release_artifact(args.archive)
            print(f"verified {args.archive}")
        elif args.command == "verify-set":
            expected_tag = args.expected_tag
            if args.expected_tag_from_env:
                expected_tag = os.environ.get("VIEWR_RELEASE_TAG")
                if expected_tag is None:
                    raise ReleaseError(
                        "VIEWR_RELEASE_TAG is required with --expected-tag-from-env"
                    )
            verify_release_set(args.directory, expected_tag)
            print(f"verified release set {args.directory} for {expected_tag}")
        else:
            verify_published_release(
                args.tag, args.repo, args.dir, expected_commit=args.expected_commit
            )
            if args.dir is not None:
                print(
                    f"verified local release directory {args.dir} for {args.tag} "
                    "(online provenance not checked)"
                )
            else:
                print(f"verified published release {args.tag} ({args.repo})")
        return 0
    except (OSError, ReleaseError) as error:
        print(f"release-artifact: error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
