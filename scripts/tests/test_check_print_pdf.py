"""Synthetic single-page exports for the independent PQ-PW-11 checker."""

import contextlib
import hashlib
import io
import struct
import tempfile
import unittest
import zlib
from pathlib import Path

from scripts import check_print_pdf as checker


def synthetic_profile():
    """Build an RGB header, tag directory and placeholder matrix and curve data."""
    profile = bytearray(128)
    profile[16:24] = b"RGB XYZ "
    profile[36:40] = b"acsp"
    tags = (b"rXYZ", b"gXYZ", b"bXYZ", b"wtpt", b"rTRC", b"gTRC", b"bTRC")
    profile.extend(len(tags).to_bytes(4, "big"))
    profile.extend(bytes(12 * len(tags)))
    for index, tag in enumerate(tags):
        value = b"curv" + bytes(8) if tag.endswith(b"TRC") else b"XYZ " + bytes(16)
        struct.pack_into(
            ">4sII", profile, 132 + 12 * index, tag, len(profile), len(value)
        )
        profile.extend(value)
    profile[:4] = len(profile).to_bytes(4, "big")
    return bytes(profile)


def fixture(*, icc=False, profile=None, size=640 * 640 * 3, first=0):
    def stream(data):
        return f"/Length {len(data)} >>\nstream\n".encode() + data

    content = b"q 129.6 0 0 129.6 151.2 79.2 cm /Im0 Do Q\n"
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R /ViewerPreferences << /PrintScaling /None >> >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 432 288] "
        b"/Resources << /XObject << /Im0 %d 0 R >> >> /Contents 4 0 R >>" % (5 + icc),
        b"<< " + stream(content) + b"endstream",
    ]
    if icc:
        objects.append(
            b"<< /N 3 /Alternate /DeviceRGB /Filter /FlateDecode "
            + stream(zlib.compress(synthetic_profile() if profile is None else profile))
            + b"\nendstream"
        )
    objects.append(
        b"<< /Type /XObject /Subtype /Image /Width 640 /Height 640 /ColorSpace "
        + (b"[/ICCBased 5 0 R]" if icc else b"/DeviceRGB")
        + b" /BitsPerComponent 8 /Filter /FlateDecode "
        + stream(zlib.compress(bytes([first]) + bytes(size - 1)))
        + b"\nendstream"
    )
    pdf = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    count = len(objects) + 1
    table = f"xref\n0 {count}\n0000000000 65535 f \n"
    for index, obj in enumerate(objects, 1):
        table += f"{len(pdf):010} 00000 n \n"
        pdf.extend(f"{index} 0 obj\n".encode() + obj + b"\nendobj\n")
    table += f"trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{len(pdf)}\n%%EOF\n"
    return bytes(pdf) + table.encode()


class CheckPrintPdf(unittest.TestCase):
    def test_corrupt_icc_fails_even_when_the_crop_and_pdf_offsets_match(self):
        original = synthetic_profile()
        with self.assertRaisesRegex(ValueError, "ICC header"):
            checker.check_pdf(fixture(icc=True, profile=b"synthetic profile"))
        for offset, replacement in (
            (0, bytes(4)),
            (16, b"CMYK"),
            (20, b"Lab "),
            (24, b"\x01"),
            (36, b"xxxx"),
            (84, b"\x01"),
            (128, b"\xff" * 4),
            (132, b"junk"),
            (136, bytes(4)),
            (140, bytes(4)),
            (140, b"\xff" * 4),
        ):
            bad = bytearray(original)
            bad[offset : offset + len(replacement)] = replacement
            with (
                self.subTest(offset=offset, replacement=replacement),
                self.assertRaisesRegex(ValueError, "ICC"),
            ):
                checker.check_pdf(fixture(icc=True, profile=bad))

    def test_read_only_and_reports_digest_of_each_export(self):
        with tempfile.TemporaryDirectory() as folder:
            pdf = Path(folder) / "sample.pdf"
            for icc in (False, True):
                original = fixture(icc=icc)
                pdf.write_bytes(original)
                with contextlib.redirect_stdout(io.StringIO()) as output:
                    checker.main([str(pdf)])
                self.assertIn(hashlib.sha256(original).hexdigest(), output.getvalue())
                self.assertEqual(pdf.read_bytes(), original)

    def test_crop_digest_detects_a_changed_sample_even_with_valid_geometry(self):
        digest = hashlib.sha256(bytes(640 * 640 * 3)).hexdigest()
        with tempfile.TemporaryDirectory() as folder:
            pdf = Path(folder) / "export.pdf"
            args = [str(pdf), "--expected-rgb-sha256", digest.upper()]
            for icc in (False, True):
                pdf.write_bytes(fixture(icc=icc))
                with contextlib.redirect_stdout(io.StringIO()) as output:
                    checker.main(args)
                self.assertIn(f"RGB SHA-256 {digest}", output.getvalue())
                pdf.write_bytes(fixture(icc=icc, first=1))
                self.assertNotEqual(checker.check_pdf(pdf.read_bytes()), digest)
                for expected in (digest, "", "g" * 64):
                    with (
                        contextlib.redirect_stderr(io.StringIO()),
                        self.assertRaises(SystemExit) as result,
                    ):
                        checker.main([*args[:-1], expected])
                    self.assertEqual(result.exception.code, 2)

    def test_wrong_geometry_and_misdirected_references(self):
        original = fixture()
        for before, after in [
            (b"432 288", b"288 432"),
            (b"129.6", b"129.5"),
            (b"151.2", b"151.3"),
            (b"79.2", b"79.1"),
            (b"0 0 129", b"0 1 129"),
            (b"/None", b"/Auto"),
            (b"/Contents 4", b"/Contents 5"),
            (b"/Im0 5", b"/Im0 6"),
            (b"/Width 640", b"/Width 639"),
            (b"/Root 1", b"/Root 2"),
            (b"00000 n ", b"00000 f "),
        ]:
            with self.subTest(before=before), self.assertRaises(ValueError):
                checker.check_pdf(original.replace(before, after, 1))

    def test_truncated_appended_and_wrong_raster_sizes(self):
        pdf = fixture()
        for data in (pdf[:-5], pdf + pdf, fixture(size=64), fixture(size=2_000_000)):
            with self.assertRaises(ValueError):
                checker.check_pdf(data)

    def test_cli_rejects_oversize_and_non_regular_input(self):
        with tempfile.TemporaryDirectory() as folder:
            pdf = Path(folder) / "sample.pdf"
            pdf.write_bytes(bytes(checker.MAX_BYTES + 1))
            for path in (pdf, pdf.parent):
                with (
                    contextlib.redirect_stderr(io.StringIO()),
                    self.assertRaises(SystemExit) as result,
                ):
                    checker.main([str(path)])
                self.assertEqual(result.exception.code, 2)
