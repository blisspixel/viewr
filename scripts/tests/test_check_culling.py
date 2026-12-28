"""Synthetic whole-loop checks. No application or native Trash calls."""

import contextlib
import io
import os
import tempfile
import unittest
from pathlib import Path

from scripts import check_culling as culling

DRAIN = (
    "[INFO viewr::app] trash drain: accepted=4, queued=3, peak_pending=2, "
    "moved=4, failed=0, spawn_failed=0, unknown=0, abandoned=0, "
    "max_wait_ms=74, total_ms=120\n"
)
RESTORE = "trash restore timing: submitted=1, restored=1, failures=0, total_ms=12\n"
START = "[INFO viewr::app] curation worker started: operation=Trash, submitted=1\n"
DONE = "curation worker reconciled: operation=Trash, submitted=1\n"
MISSING = "trash receipt unavailable: category=identity_mismatch\n"
BURST = 4 * (START + DONE) + DRAIN
UNDO = (
    "trash restore worker started: submitted=1\n"
    + RESTORE
    + DONE.replace("Trash", "Restore")
)
FRAME = "trash frame: first_us=100, full_us=150, peak_rgba_bytes=2000\n"


class CullingTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        self.original, self.copy, self.log = (
            root / "original",
            root / "run",
            root / "log",
        )
        self.original.mkdir()
        self.copy.mkdir()
        for i, name in culling.PHOTOS.items():
            payload = b"\xff\xd8\xff\xe0\x00\x10JFIF\x00" + bytes(9) + bytes([i])
            (self.original / name).write_bytes(payload)
            if i in {1, 2, 3, 24}:
                if i == 1:
                    payload = culling.evidence._expected_first_write(payload, 4)
                (self.copy / name).write_bytes(payload)
        self.log.write_text("unrelated line\n" + 5 * DRAIN, encoding="utf-8")
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            culling.main(["baseline", str(self.original)])
        self.digest = output.getvalue().strip()

    def check(self, restored=None):
        return culling.check(self.original, self.digest, self.copy, self.log, restored)

    def test_drained_then_restored(self):
        self.assertIn(
            "drains=5, moved=20, queued=15, peak_pending=2, max_wait_ms=74",
            self.check(),
        )
        with self.assertRaisesRegex(ValueError, "missing or unexpected restore"):
            self.check(23)
        self.log.write_text(5 * DRAIN + RESTORE, encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "missing or unexpected restore"):
            self.check()
        with self.assertRaisesRegex(ValueError, "04 through 23"):
            self.check(24)
        name = "photo-20.raf"
        (self.copy / name).write_bytes((self.original / name).read_bytes())
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            culling.main(
                [
                    "check",
                    str(self.original),
                    self.digest,
                    str(self.copy),
                    str(self.log),
                    "--restored",
                    "20",
                ]
            )
        self.assertIn("after Undo of photo-20.raf", output.getvalue())
        with self.assertRaisesRegex(ValueError, "expected exactly"):
            self.check(23)
        (self.copy / name).write_bytes((self.original / "photo-16.raf").read_bytes())
        with self.assertRaisesRegex(ValueError, name):
            self.check(20)

    def test_waiting_for_each_move(self):
        serial = (
            "trash drain: accepted=1, queued=0, peak_pending=0, moved=1, "
            "failed=0, spawn_failed=0, unknown=0, abandoned=0, max_wait_ms=0, total_ms=4\n"
        )
        self.log.write_text(20 * serial, encoding="utf-8")
        self.assertIn("drains=20, moved=20, queued=0", self.check())
        self.assertIn(
            "workers=unverified", culling._summaries(self.log, False, serial=True)
        )
        with self.assertRaisesRegex(ValueError, "worker records required"):
            culling._summaries(self.log, False, require_workers=True)
        self.log.write_text(5 * DRAIN, encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "serial run"):
            culling._summaries(self.log, False, serial=True)

    def test_workers_restore_and_drain_durations(self):
        first = BURST.replace(START, START + MISSING, 1).replace(
            "total_ms=120", "total_ms=201"
        )
        self.log.write_text(first + 4 * BURST + UNDO, encoding="utf-8")
        summary = culling._summaries(self.log, True, require_workers=True)
        self.assertIn("workers=verified, missing_receipts=1", summary)
        self.assertIn("drain_sum_ms=681, max_drain_ms=201, restore_ms=12", summary)

    def test_reject_incomplete_or_extra_worker_activity(self):
        for log in [
            5 * BURST + START,
            5 * BURST + "trash restore worker spawn failed: submitted=1\n",
            5 * BURST
            + "source-bound file action failed: action=trash, category=denied\n",
            5 * BURST + "curation worker panicked after terminal channel state\n",
            5 * BURST + MISSING,
            4 * BURST + DRAIN,
            5 * BURST.replace(START, START.replace("Trash", "PermanentDelete")),
            5 * BURST.replace(DONE, START),
            5 * BURST.replace(START, START + MISSING + MISSING),
            5 * BURST.replace(START, START + MISSING) + UNDO,
            5 * BURST + UNDO.replace("operation=Restore", "operation=Trash"),
            5 * BURST + RESTORE,
        ]:
            with self.subTest(log=log), self.assertRaises(ValueError):
                self.log.write_text(log, encoding="utf-8")
                culling._summaries(self.log, RESTORE in log)

    def test_frame_metrics_are_independent_of_drain_and_restore_durations(self):
        frames = [
            f"trash frame: first_us={i}, full_us={100 - i}, peak_rgba_bytes={8000 - i}\n"
            for i in range(20)
        ]
        # First frame before reconciliation, last after drain.
        log = (
            "".join(
                START
                + ("" if i == 19 else frame)
                + DONE
                + (DRAIN if i % 4 == 3 else "")
                for i, frame in enumerate(frames)
            )
            + frames[-1]
            + UNDO
        )
        self.log.write_text(log, encoding="utf-8")
        (self.copy / "photo-23.jpg").write_bytes(
            (self.original / "photo-23.jpg").read_bytes()
        )
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            culling.main(
                [
                    "check",
                    str(self.original),
                    self.digest,
                    str(self.copy),
                    str(self.log),
                    "--require-workers",
                    "--require-frames",
                    "--restored",
                    "23",
                ]
            )
        self.assertIn(
            "frames=20, median_first_us=9, median_full_us=90, peak_rgba_bytes=8000",
            output.getvalue(),
        )

    def test_complete_frame_counts_must_follow_admissions(self):
        for log in [
            5 * BURST + FRAME * 20,
            START + FRAME * 20 + DONE + 3 * (START + DONE) + DRAIN + 4 * BURST,
            # Missing last successor from the first burst shows up too late.
            3 * (START + FRAME + DONE)
            + START
            + DONE
            + DRAIN
            + START
            + FRAME * 2
            + DONE
            + 3 * (START + FRAME + DONE)
            + DRAIN
            + 3 * (4 * (START + FRAME + DONE) + DRAIN),
        ]:
            with (
                self.subTest(log=log),
                self.assertRaisesRegex(ValueError, "frame order"),
            ):
                self.log.write_text(log, encoding="utf-8")
                culling._summaries(self.log, False, require_frames=True)

    def test_partial_frames_cannot_supply_complete_metrics(self):
        self.log.write_text(FRAME + 5 * BURST, encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "frame precedes"):
            self.check()
        self.log.write_text(5 * BURST + FRAME * 19, encoding="utf-8")
        self.assertIn("frames=19", self.check())
        self.assertNotIn("median", self.check())
        with self.assertRaisesRegex(ValueError, "expected 20 complete"):
            culling._summaries(self.log, False, require_frames=True)
        for tail in [
            FRAME * 21,
            FRAME.replace("first_us=100", "first_us=151"),
            FRAME.replace("bytes=2000", "bytes=0"),
            FRAME.replace("full_us=150", "full_us="),
            UNDO + FRAME,
            UNDO.replace(RESTORE, FRAME + RESTORE),
        ]:
            with self.subTest(tail=tail), self.assertRaisesRegex(ValueError, "frame"):
                self.log.write_text(5 * BURST + tail, encoding="utf-8")
                culling._summaries(self.log, RESTORE in tail)

    def test_incomplete_or_inconsistent_report(self):
        for log in [
            "",
            DRAIN * 4,
            DRAIN * 6,
            DRAIN * 4 + "trash drain:",
            DRAIN.replace("unknown=0", "unknown=1") * 5,
            DRAIN.replace("queued=3", "queued=4") * 5,
            DRAIN.replace("pending=2", "pending=4") * 5,
            DRAIN.replace("wait_ms=74", "wait_ms=150") * 5,
            DRAIN * 5 + RESTORE * 2,
            RESTORE + DRAIN * 5,
            DRAIN * 5 + RESTORE.replace("restored=1", "restored=0"),
        ]:
            with self.subTest(log=log), self.assertRaises(ValueError):
                self.log.write_text(log, encoding="utf-8")
                culling._summaries(self.log, "trash restore" in log)

    def test_missing_rating_or_changed_source(self):
        name = "photo-01.jpg"
        (self.copy / name).write_bytes((self.original / name).read_bytes())
        with self.assertRaisesRegex(ValueError, "four stars"):
            self.check()
        (self.original / "photo-09.jpg").write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "baseline"):
            self.check()

    def test_reject_linked_survivor(self):
        os.link(self.original / "photo-23.jpg", self.copy / "photo-23.jpg")
        self.log.write_text(5 * DRAIN + RESTORE, encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "independent"):
            self.check(23)
