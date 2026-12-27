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
