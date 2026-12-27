"""Read-only checks for the synthetic 24-image rehearsal in docs/PERFORMANCE.md."""

from __future__ import annotations

import argparse
import hashlib
import re
from pathlib import Path

if __package__:
    from scripts import product_quality_evidence as evidence
else:
    import product_quality_evidence as evidence


PHOTOS = {i: f"photo-{i:02}.{'raf' if i % 4 == 0 else 'jpg'}" for i in range(1, 25)}
MAX_PHOTO = 32 * 1024 * 1024
DRAIN = re.compile(
    r"trash drain: accepted=([0-9]{1,2}), queued=([0-9]{1,2}), peak_pending=([0-9]{1,2}), "
    r"moved=([0-9]{1,2}), failed=([01]), spawn_failed=([01]), unknown=([01]), "
    r"abandoned=([0-9]{1,2}), max_wait_ms=([0-9]{1,20}), total_ms=([0-9]{1,20})"
)
RESTORE = re.compile(
    r"trash restore timing: submitted=1, restored=1, failures=0, total_ms=[0-9]{1,20}"
)


def _files(directory: Path, ids: set[int]) -> dict[int, Path]:
    root = evidence._require_directory(directory, "synthetic folder")
    names = {PHOTOS[i] for i in ids}
    if any(p.name not in names for p in root.iterdir()):
        raise ValueError(f"expected exactly photos {sorted(ids)} in {directory}")
    files = {}
    for i in sorted(ids):
        name = PHOTOS[i]
        path = evidence._require_regular_file(
            root / name, name, root=root, direct_child=True, max_bytes=MAX_PHOTO
        )
        info = path.stat()
        if info.st_nlink != 1 or info.st_size == 0:
            raise ValueError(f"{name}: expected a nonempty, independent file")
        files[i] = path
    return files


def _hashes(directory: Path, ids: set[int]) -> dict[int, str]:
    return {
        i: evidence._sha256_file(p, MAX_PHOTO)
        for i, p in _files(directory, ids).items()
    }


def _digest(hashes: dict[int, str]) -> str:
    if len(set(hashes.values())) != 24:
        raise ValueError("expected 24 distinct synthetic photos")
    manifest = "".join(f"{digest}  {PHOTOS[i]}\n" for i, digest in hashes.items())
    return hashlib.sha256(manifest.encode("ascii")).hexdigest()


def _summaries(log: Path, expect_restore: bool) -> str:
    parent = evidence._require_directory(log.parent, "log directory")
    path = evidence._require_regular_file(log, "log", root=parent, direct_child=True)
    lines = evidence._read_bounded_bytes(path, 1024 * 1024, "log").decode("utf-8")
    drains = moved = queued = peak = longest = 0
    restored = False
    for line in lines.splitlines():
        marker = re.search(r"trash (?:drain|restore timing)", line)
        if not marker:
            continue
        record = line[marker.start() :]
        if record.startswith("trash drain"):
            drain = DRAIN.fullmatch(record)
            if restored or not drain:
                raise ValueError("malformed or out-of-order drain")
            count, waiting, high, done, failed, spawn, unknown, lost, wait, total = map(
                int, drain.groups()
            )
            if failed or spawn or unknown or lost:
                raise ValueError(
                    f"incomplete drain: failed={failed}, spawn_failed={spawn}, unknown={unknown}, abandoned={lost}"
                )
            if (
                count != done
                or waiting != count - 1
                or high > waiting
                or bool(waiting) != bool(high)
                or wait > total
                or (wait and not waiting)
            ):
                raise ValueError("inconsistent drain counts or timings")
            moved += done
            queued += waiting
            peak = max(peak, high)
            longest = max(longest, wait)
            drains += 1
        else:
            if restored or not RESTORE.fullmatch(record):
                raise ValueError("expected one successful single-photo restore")
            restored = True
    if moved != 20:
        raise ValueError(f"expected 20 confirmed moves, found {moved}")
    if restored != expect_restore:
        raise ValueError("missing or unexpected restore summary")
    return f"drains={drains}, moved={moved}, queued={queued}, peak_pending={peak}, max_wait_ms={longest}"


def check(
    original: Path, digest: str, working: Path, log: Path, restored: int | None
) -> str:
    summary = _summaries(log, restored is not None)
    expected = _hashes(original, set(PHOTOS))
    if _digest(expected) != digest:
        raise ValueError("originals do not match the recorded baseline")
    survivors = {1, 2, 3, 24}
    if restored is not None:
        if restored not in range(4, 24):
            raise ValueError("expected an Undo of photo 04 through 23")
        survivors.add(restored)
    first = evidence._read_bounded_bytes(original / PHOTOS[1], MAX_PHOTO, PHOTOS[1])
    if hashlib.sha256(first).hexdigest() != expected[1]:
        raise ValueError("photo 01 changed during verification")
    expected[1] = hashlib.sha256(evidence._expected_first_write(first, 4)).hexdigest()
    for i, actual in _hashes(working, survivors).items():
        if actual != expected[i]:
            raise ValueError(
                f"{PHOTOS[i]}: expected original bytes with only photo 01 rated four stars"
            )
    checkpoint = (
        "before Undo" if restored is None else f"after Undo of {PHOTOS[restored]}"
    )
    return f"{checkpoint}: {summary}, remaining files match, photo 01 XMP Rating=4"


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("baseline").add_argument("original", type=Path)
    verify = commands.add_parser("check")
    verify.add_argument("original", type=Path)
    verify.add_argument("digest")
    verify.add_argument("working", type=Path)
    verify.add_argument("log", type=Path)
    verify.add_argument(
        "--restored",
        type=int,
        choices=range(4, 24),
        help="expected photo number after Undo",
    )
    args = parser.parse_args(argv)
    try:
        if args.command == "baseline":
            print(_digest(_hashes(args.original, set(PHOTOS))))
        else:
            print(
                check(args.original, args.digest, args.working, args.log, args.restored)
            )
    except (ValueError, OSError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
