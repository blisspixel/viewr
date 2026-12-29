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
    r"trash restore timing: submitted=1, restored=1, failures=0, total_ms=([0-9]{1,20})"
)
FRAME = re.compile(
    r"trash frame: first_us=([0-9]{1,20}), full_us=([0-9]{1,20}), peak_rgba_bytes=([0-9]{1,20})"
)
MARKER = re.compile(
    r"trash (?:drain|frame|restore timing|restore worker|restore guarded result|receipt unavailable)"
    r"|curation worker|source-bound file action|queued Trash worker"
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


def _workers(records: list[str], expect_restore: bool) -> tuple[int, int | None]:
    """Cross-check each terminal summary against the serialized worker events."""
    # Drain summaries follow reconciliation, so walk records backwards.
    events = reversed(records)
    if expect_restore and (
        next(events, None)
        != "curation worker reconciled: operation=Restore, submitted=1"
        or not RESTORE.fullmatch(next(events, ""))
        or next(events, None) != "trash restore worker started: submitted=1"
    ):
        raise ValueError("missing or incomplete restore worker activity")
    missing = 0
    latest = None
    for record in events:
        drain = DRAIN.fullmatch(record)
        if not drain:
            raise ValueError("unexpected or incomplete curation worker activity")
        for _ in range(int(drain[1])):
            if (
                next(events, None)
                != "curation worker reconciled: operation=Trash, submitted=1"
            ):
                raise ValueError("missing Trash reconciliation before drain")
            start = next(events, "")
            if re.fullmatch(r"trash receipt unavailable: category=[a-z_]+", start):
                missing += 1
                start = next(events, "")
            elif latest is None:
                # The rehearsal submits 04 through 23 in name order. In
                # reverse, only trailing gaps precede the latest receipt.
                latest = 23 - missing
            if start != "curation worker started: operation=Trash, submitted=1":
                raise ValueError("missing or unexpected Trash worker start")
    if expect_restore and latest is None:
        raise ValueError("restore reported without a recoverable move")
    return missing, latest


def _frames(samples: list[tuple[int, int, int]], required: bool) -> str:
    if len(samples) > 20 or (required and len(samples) != 20):
        raise ValueError(f"expected 20 complete frame records, found {len(samples)}")
    summary = f"frames={len(samples)}"
    if len(samples) != 20:
        return summary

    def median(column: int) -> int:
        values = sorted(sample[column] for sample in samples)
        return (values[9] + values[10]) // 2

    peak = max(sample[2] for sample in samples)
    return (
        f"{summary}, median_first_us={median(0)}, median_full_us={median(1)}, peak_rgba_bytes={peak}, "
        f"max_first_us={max(sample[0] for sample in samples)}, "
        f"max_full_us={max(sample[1] for sample in samples)}"
    )


def _summaries(
    log: Path,
    expect_restore: bool,
    *,
    restored_photo: int | None = None,
    require_workers: bool = False,
    serial: bool = False,
    require_backlog: bool = False,
    require_frames: bool = False,
) -> str:
    if serial and require_backlog:
        raise ValueError("serial and backlog checks are mutually exclusive")
    parent = evidence._require_directory(log.parent, "log directory")
    path = evidence._require_regular_file(log, "log", root=parent, direct_child=True)
    lines = evidence._read_bounded_bytes(path, 1024 * 1024, "log").decode("utf-8")
    drains = moved = queued = peak = longest = 0
    drain_sum = max_drain = 0
    queued_drains = largest_batch = 0
    starts = peak_lead = 0
    restore_ms = None
    records = []
    samples = []
    restoring = False
    frame_before_workers = False
    frames_in_order = True
    for line in lines.splitlines():
        marker = MARKER.search(line)
        if not marker:
            continue
        record = line[marker.start() :]
        if record.startswith("trash restore"):
            restoring = True
        if record.startswith("trash frame"):
            if not records:
                frame_before_workers = True
            elif records[-1].startswith(
                ("curation worker reconciled:", "trash receipt unavailable")
            ):
                # Reconciliation hands off to the next worker or logs a
                # drain synchronously. No frame can be presented in between.
                frames_in_order = False
            frame = FRAME.fullmatch(record)
            if restoring or not frame:
                raise ValueError("malformed or out-of-order frame")
            first, full, rgba = map(int, frame.groups())
            if first > full or rgba == 0:
                raise ValueError("inconsistent frame timing or memory")
            samples.append((first, full, rgba))
            continue
        if record.startswith("curation worker started:"):
            # Before dequeue, completed successor frames ahead of workers
            # are queued admissions. At most one more can await a frame.
            lead = len(samples) - moved - starts
            frames_in_order &= lead >= 0 if starts else lead == 0
            peak_lead = max(peak_lead, lead)
            starts += 1
        records.append(record)
        if record.startswith("trash drain"):
            drain = DRAIN.fullmatch(record)
            if restore_ms is not None or not drain:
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
            # Only the latest successor can remain unpresented at a drain.
            frames_in_order &= moved - 1 <= len(samples) <= moved
            if starts:
                frames_in_order &= peak_lead <= high <= peak_lead + 1
            starts = peak_lead = 0
            queued_drains += int(waiting > 0)
            largest_batch = max(largest_batch, count)
            queued += waiting
            peak = max(peak, high)
            longest = max(longest, wait)
            drain_sum += total
            max_drain = max(max_drain, total)
            drains += 1
        elif record.startswith("trash restore timing"):
            restore = RESTORE.fullmatch(record)
            if restore_ms is not None or not restore:
                raise ValueError("expected one successful single-photo restore")
            restore_ms = int(restore[1])
    if moved != 20:
        raise ValueError(f"expected 20 confirmed moves, found {moved}")
    if (restore_ms is not None) != expect_restore:
        raise ValueError("missing or unexpected restore summary")
    if serial and queued:
        raise ValueError("serial run includes queued moves")
    summary = (
        f"drains={drains}, moved={moved}, queued={queued}, peak_pending={peak}, max_wait_ms={longest}, "
        f"drain_sum_ms={drain_sum}, max_drain_ms={max_drain}"
    )
    if restore_ms is not None:
        summary += f", restore_ms={restore_ms}"
    summary += f", queued_drains={queued_drains}, largest_batch={largest_batch}"
    summary += ", " + _frames(samples, require_frames or require_backlog)
    if len(samples) == 20 and not frames_in_order:
        raise ValueError("inconsistent successor frame order across drains")
    if len(records) == drains + int(expect_restore):
        if require_workers or require_backlog:
            raise ValueError("worker records required")
        return summary + ", workers=unverified"
    missing, latest = _workers(records, expect_restore)
    if frame_before_workers:
        raise ValueError("frame precedes the first Trash worker")
    if restored_photo is not None and latest is not None and restored_photo != latest:
        raise ValueError(f"expected Undo of {PHOTOS[latest]} in rehearsal order")
    summary += (
        f", workers=verified, missing_receipts={missing}, "
        f"latest_recoverable={latest if latest is not None else 'none'}"
    )
    if require_backlog and not queued:
        raise ValueError(f"no backlog observed: {summary}")
    return summary


def check(
    original: Path,
    digest: str,
    working: Path,
    log: Path,
    restored: int | None,
    *,
    require_workers: bool = False,
    serial: bool = False,
    require_backlog: bool = False,
    require_frames: bool = False,
) -> str:
    summary = _summaries(
        log,
        restored is not None,
        restored_photo=restored,
        require_workers=require_workers,
        serial=serial,
        require_backlog=require_backlog,
        require_frames=require_frames,
    )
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
        "--require-workers",
        action="store_true",
        help="reject timing summaries without worker records",
    )
    verify.add_argument(
        "--require-frames",
        action="store_true",
        help="require 20 complete successor frame records",
    )
    mode = verify.add_mutually_exclusive_group()
    mode.add_argument(
        "--require-backlog",
        action="store_true",
        help="require complete worker and frame records and at least one queued move",
    )
    mode.add_argument(
        "--serial",
        action="store_true",
        help="require zero queued moves for the deliberate run",
    )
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
                check(
                    args.original,
                    args.digest,
                    args.working,
                    args.log,
                    args.restored,
                    require_workers=args.require_workers,
                    serial=args.serial,
                    require_backlog=args.require_backlog,
                    require_frames=args.require_frames,
                )
            )
    except (ValueError, OSError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
