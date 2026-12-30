"""Inspect only viewr's unmodified, single-photo PQ-PW-11 PDF export."""

import argparse
import hashlib
import io
import re
import stat
import struct
import zlib
from pathlib import Path

MAX_BYTES = 2 * 1024 * 1024
RGB_BYTES = 640 * 640 * 3
PLACEMENT = b"q 129.6 0 0 129.6 151.2 79.2 cm /Im0 Do Q\n"


def check_icc(profile: bytes) -> None:
    """Check the exporter's deterministic RGB profile structure, not color accuracy."""
    if (
        len(profile) < 132
        or int.from_bytes(profile[:4], "big") != len(profile)
        or profile[16:24] != b"RGB XYZ "
        or profile[36:40] != b"acsp"
    ):
        raise ValueError("unexpected ICC header")
    # print_pdf clears both the creation timestamp and the profile ID.
    if any(profile[24:36]) or any(profile[84:100]):
        raise ValueError("unexpected ICC timestamp or profile ID")
    table_end = 132 + 12 * int.from_bytes(profile[128:132], "big")
    if table_end > len(profile):
        raise ValueError("truncated ICC tag table")
    required = {b"rXYZ", b"gXYZ", b"bXYZ", b"wtpt", b"rTRC", b"gTRC", b"bTRC"}
    for tag, start, size in struct.iter_unpack(">4sII", profile[132:table_end]):
        if start < table_end or size < 8 or start + size > len(profile):
            raise ValueError("invalid ICC tag bounds")
        required.discard(tag)
    if required:
        raise ValueError("missing ICC RGB profile tags")


def check_pdf(data: bytes) -> str:
    """Match the narrow export layout sequentially, never searching binary data."""
    source = io.BytesIO(data)
    offsets = []

    def expect(value: bytes, label: str) -> None:
        if source.read(len(value)) != value:
            raise ValueError(f"unexpected {label}")

    def header() -> None:
        offsets.append(source.tell())
        expect(f"{len(offsets)} 0 obj\n".encode(), "object order")

    def compressed_stream(label: str, limit: int) -> bytes:
        length = re.fullmatch(rb"([1-9][0-9]{0,6}) >>\n", source.readline(12))
        if not length:
            raise ValueError(f"invalid {label} length")
        expect(b"stream\n", label)
        decoder = zlib.decompressobj()
        try:
            pixels = decoder.decompress(source.read(int(length[1])), limit + 1)
        except zlib.error as error:
            raise ValueError(f"invalid compressed {label}") from error
        if not decoder.eof or decoder.unused_data or not 0 < len(pixels) <= limit:
            raise ValueError(f"invalid {label} stream bounds")
        expect(b"\nendstream\nendobj\n", label)
        return pixels

    expect(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n", "PDF header")
    header()
    expect(
        b"<< /Type /Catalog /Pages 2 0 R /ViewerPreferences "
        b"<< /PrintScaling /None >> >>\nendobj\n",
        "catalog or print scaling",
    )
    header()
    expect(b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n", "page tree")
    header()
    expect(
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 432 288] "
        b"/Resources << /XObject << /Im0 ",
        "page bounds or resources",
    )
    image = source.read(1)
    if image not in (b"5", b"6"):
        raise ValueError("unexpected image reference")
    expect(b" 0 R >> >> /Contents 4 0 R >>\nendobj\n", "page references")
    header()
    expect(f"<< /Length {len(PLACEMENT)} >>\nstream\n".encode(), "content length")
    expect(PLACEMENT, "image transform or drawing command")
    expect(b"endstream\nendobj\n", "content terminator")

    color = b"/DeviceRGB"
    if image == b"6":
        header()
        expect(
            b"<< /N 3 /Alternate /DeviceRGB /Filter /FlateDecode /Length ",
            "ICC dictionary",
        )
        check_icc(compressed_stream("ICC", MAX_BYTES))
        color = b"[/ICCBased 5 0 R]"
    header()
    expect(
        b"<< /Type /XObject /Subtype /Image /Width 640 /Height 640 /ColorSpace "
        + color
        + b" /BitsPerComponent 8 /Filter /FlateDecode /Length ",
        "square image dictionary",
    )
    rgb = compressed_stream("image", RGB_BYTES)
    if len(rgb) != RGB_BYTES:
        raise ValueError("wrong RGB byte count")

    # Bind the visible page to the actual document root and reject appended edits.
    xref = source.tell()
    count = len(offsets) + 1
    expect(f"xref\n0 {count}\n0000000000 65535 f \n".encode(), "xref header")
    for offset in offsets:
        expect(f"{offset:010} 00000 n \n".encode(), "xref offset")
    expect(
        f"trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode(),
        "root or trailer",
    )
    if source.read(1):
        raise ValueError("unexpected data after PDF trailer")
    return hashlib.sha256(rgb).hexdigest()


def main(argv=None) -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pdf", type=Path)
    parser.add_argument(
        "--expected-rgb-sha256",
        help="require this SHA-256 of the independent 640 x 640 RGB8 crop",
    )
    args = parser.parse_args(argv)
    path = args.pdf
    try:
        info = path.lstat()
        if not stat.S_ISREG(info.st_mode):
            raise ValueError("expected a regular file")
        with path.open("rb") as source:
            data = source.read(MAX_BYTES + 1)
        if len(data) > MAX_BYTES:
            raise ValueError("PDF exceeds 2 MiB")
        digest = check_pdf(data)
        if args.expected_rgb_sha256 is not None:
            if not re.fullmatch("[a-fA-F0-9]{64}", args.expected_rgb_sha256):
                raise ValueError("expected 64 hexadecimal digits for the RGB SHA-256")
            if digest != args.expected_rgb_sha256.lower():
                raise ValueError("embedded raster differs from the expected RGB crop")
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print("PQ-PW-11 PDF only: page 432 x 288 pt, image 129.6 x 129.6 pt")
    print("Bottom-left origin (151.2, 79.2) pt, /PrintScaling /None")
    print(f"RGB SHA-256 {digest}")
    print(f"SHA-256 {hashlib.sha256(data).hexdigest()}")


if __name__ == "__main__":
    main()
