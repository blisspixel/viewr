"""Decide whether a pull request needs the macOS CI jobs.

Every changed path needs macOS unless it is listed here as documentation or
platform-neutral code. New and unknown paths therefore run the macOS jobs.
"""

from __future__ import annotations

import argparse
import subprocess
from collections.abc import Iterable
from pathlib import Path

MACOS_PATH_MARKERS = ("darwin", "macos", "apple", "metal")

NEUTRAL_TREES = ("docs/", ".github/ISSUE_TEMPLATE/")

NEUTRAL_MODULES = frozenset(
    f"crates/viewr/src/{name}.rs"
    for name in (
        "chrome",
        "crop",
        "crop_state",
        "curation_state",
        "current_work",
        "edit_state",
        "guides",
        "heal",
        "inspect",
        "job",
        "jpeg_strip",
        "mosaic",
        "print_layout",
        "rating_state",
        "save_state",
        "shortcuts",
        "view",
        "work_currency",
    )
)

NEUTRAL_FILES = NEUTRAL_MODULES | frozenset(
    {
        ".github/PULL_REQUEST_TEMPLATE.md",
        "fuzz/README.md",
        "scripts/tests/test_documentation.py",
    }
)


def is_macos_relevant(path: str) -> bool:
    """Return whether a changed repository path could affect macOS."""
    lowered = path.lower()
    if any(marker in lowered for marker in MACOS_PATH_MARKERS):
        return True
    if path in NEUTRAL_FILES or path.startswith(NEUTRAL_TREES):
        return False
    return "/" in path or not path.endswith(".md")


def macos_relevant_paths(paths: Iterable[str]) -> list[str]:
    return [path for path in paths if is_macos_relevant(path)]


def changed_paths(repository: Path = Path()) -> list[str]:
    """List paths the pull request merge commit changes against its base."""

    def git(*args: str) -> bytes:
        return subprocess.run(
            ["git", *args], cwd=repository, check=True, capture_output=True
        ).stdout

    git("rev-parse", "--verify", "HEAD^2")
    output = git("diff", "--no-renames", "--name-only", "-z", "HEAD^1", "HEAD")
    return [name.decode("utf-8", "replace") for name in output.split(b"\0") if name]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args(argv)

    paths = changed_paths()
    relevant = macos_relevant_paths(paths)
    needed = not paths or bool(relevant)
    with args.output.open("a", encoding="utf-8") as output:
        output.write(f"macos={str(needed).lower()}\n")

    print(f"{len(paths)} changed paths, {len(relevant)} macOS-relevant")
    for path in relevant[:20]:
        print(f"  {path!r}")
    print("macOS jobs will run" if needed else "macOS jobs will be skipped")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
