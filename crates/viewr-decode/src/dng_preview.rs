//! Embedded baseline JPEG preview decoder for camera RAW containers (`DNG`,
//! `ARW`, `CR2`, `CR3`, `NEF`, `RAF`, `ORF`, `RW2`).
//!
//! Container parsing lives in [`viewr_protocol::raw_preview`]. This module
//! decodes the largest valid baseline candidate (trying up to
//! `MAX_PREVIEW_DECODE_ATTEMPTS` candidates if a larger frame fails to decode)
//! and normalizes orientation without double-rotating when the JPEG stream
//! already specifies its own EXIF orientation.

use std::io::Cursor;

use image::ImageDecoder;
use image::metadata::Orientation;
use viewr_protocol::raw_preview::{
    SparseBytes, SparsePreviewCandidate, embedded_baseline_previews,
};
use viewr_protocol::{MAX_DECODE_DIMENSION, WorkerColorProfile};

use super::DecodedOutput;

const MAX_PREVIEW_DECODE_ATTEMPTS: usize = 4;

/// Decode the largest embedded baseline JPEG preview for `format`.
///
/// A frame past the pixel budget, or a frame the JPEG decoder rejects, is
/// skipped. A smaller baseline preview in the same file can still be shown.
/// `None` means no such preview could be shown. Callers keep the camera-RAW
/// refusal in that case.
pub(crate) fn decode_embedded_preview_for_format(
    format: &str,
    bytes: &[u8],
) -> Option<DecodedOutput> {
    for candidate in embedded_baseline_previews(format, bytes)
        .into_iter()
        .take(MAX_PREVIEW_DECODE_ATTEMPTS)
    {
        let Some(end) = candidate.offset.checked_add(candidate.len) else {
            continue;
        };
        let Some(jpeg) = bytes.get(candidate.offset..end) else {
            continue;
        };
        let Some((width, height, rgba)) =
            decode_baseline_jpeg(jpeg, candidate.container_orientation)
        else {
            continue;
        };
        if viewr_protocol::checked_rgba_len(width, height).ok() != Some(rgba.len()) {
            continue;
        }
        return Some(DecodedOutput {
            width,
            height,
            rgba,
            color_profile: WorkerColorProfile::Unknown,
        });
    }
    None
}

/// Decode the largest valid baseline JPEG preview from a [`SparseBytes`] view.
pub(crate) fn decode_sparse_candidates(
    sparse: &SparseBytes,
    candidates: &[SparsePreviewCandidate],
) -> Option<DecodedOutput> {
    for candidate in candidates.iter().take(MAX_PREVIEW_DECODE_ATTEMPTS) {
        let Some(jpeg) = sparse.slice(candidate.offset, candidate.len) else {
            continue;
        };
        let Some((width, height, rgba)) =
            decode_baseline_jpeg(jpeg, candidate.container_orientation)
        else {
            continue;
        };
        if viewr_protocol::checked_rgba_len(width, height).ok() != Some(rgba.len()) {
            continue;
        }
        return Some(DecodedOutput {
            width,
            height,
            rgba,
            color_profile: WorkerColorProfile::Unknown,
        });
    }
    None
}

#[cfg(test)]
pub(crate) fn decode_embedded_preview(bytes: &[u8]) -> Option<DecodedOutput> {
    decode_embedded_preview_for_format("dng", bytes)
}

fn decode_baseline_jpeg(
    jpeg: &[u8],
    container_orientation: Option<u8>,
) -> Option<(u32, u32, Vec<u8>)> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DECODE_DIMENSION);
    limits.max_image_height = Some(MAX_DECODE_DIMENSION);
    limits.max_alloc = Some(viewr_protocol::MAX_RGBA_BYTES);
    let mut reader = image::ImageReader::with_format(Cursor::new(jpeg), image::ImageFormat::Jpeg);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    if viewr_protocol::checked_rgba_len(width, height).is_err()
        || decoder.total_bytes() > viewr_protocol::MAX_RGBA_BYTES
    {
        return None;
    }
    let jpeg_orientation = ImageDecoder::orientation(&mut decoder).ok()?;
    let effective_orientation = if jpeg_orientation == Orientation::NoTransforms {
        container_orientation
            .and_then(Orientation::from_exif)
            .unwrap_or(Orientation::NoTransforms)
    } else {
        jpeg_orientation
    };
    let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(effective_orientation);
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    Some((width, height, rgba.into_raw()))
}

#[cfg(test)]
mod tests {
    use super::decode_embedded_preview;
    use image::ExtendedColorType;
    use image::codecs::jpeg::JpegEncoder;

    fn jpeg(width: u32, height: u32) -> Vec<u8> {
        let pixel = [9, 8, 7];
        let mut pixels = vec![0u8; usize::try_from(width * height * 3).unwrap()];
        for chunk in pixels.as_chunks_mut::<3>().0 {
            chunk.copy_from_slice(&pixel);
        }
        let mut encoded = Vec::new();
        JpegEncoder::new_with_quality(&mut encoded, 90)
            .encode(&pixels, width, height, ExtendedColorType::Rgb8)
            .expect("encode baseline jpeg");
        encoded
    }

    fn endian_u16(le: bool, value: u16) -> [u8; 2] {
        if le {
            value.to_le_bytes()
        } else {
            value.to_be_bytes()
        }
    }

    fn endian_u32(le: bool, value: u32) -> [u8; 4] {
        if le {
            value.to_le_bytes()
        } else {
            value.to_be_bytes()
        }
    }

    fn long_entry(le: bool, tag: u16, value: u32) -> [u8; 12] {
        let mut entry = [0u8; 12];
        entry[0..2].copy_from_slice(&endian_u16(le, tag));
        entry[2..4].copy_from_slice(&endian_u16(le, 4));
        entry[4..8].copy_from_slice(&endian_u32(le, 1));
        entry[8..12].copy_from_slice(&endian_u32(le, value));
        entry
    }

    fn short_entry(le: bool, tag: u16, value: u16) -> [u8; 12] {
        let mut entry = long_entry(le, tag, 0);
        entry[2..4].copy_from_slice(&endian_u16(le, 3));
        entry[8..10].copy_from_slice(&endian_u16(le, value));
        entry[10] = 0;
        entry[11] = 0;
        entry
    }

    fn counted_entry(le: bool, tag: u16, kind: u16, count: u32, value: u32) -> [u8; 12] {
        let mut entry = long_entry(le, tag, value);
        entry[2..4].copy_from_slice(&endian_u16(le, kind));
        entry[4..8].copy_from_slice(&endian_u32(le, count));
        entry
    }

    fn ifd(le: bool, entries: &[[u8; 12]], next: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend(endian_u16(le, u16::try_from(entries.len()).unwrap()));
        for entry in entries {
            bytes.extend_from_slice(entry);
        }
        bytes.extend(endian_u32(le, next));
        bytes
    }

    fn classic_header(le: bool) -> Vec<u8> {
        let mut file = Vec::new();
        file.extend(if le { b"II" } else { b"MM" });
        file.extend(endian_u16(le, 42));
        file.extend(endian_u32(le, 8));
        file
    }

    fn interchange_entries(
        le: bool,
        reduced: u32,
        compression: u16,
        at: usize,
        len: usize,
    ) -> [[u8; 12]; 4] {
        [
            long_entry(le, 254, reduced),
            short_entry(le, 259, compression),
            long_entry(le, 513, u32::try_from(at).unwrap()),
            long_entry(le, 514, u32::try_from(len).unwrap()),
        ]
    }

    fn preview_file(le: bool, small: &[u8], large: &[u8]) -> Vec<u8> {
        let ifd1_at = 8 + 2 + 12 + 4;
        let sub_at = ifd1_at + 2 + 12 * 4 + 4;
        let small_at = sub_at + 2 + 12 * 4 + 4;
        let ifd0 = ifd(
            le,
            &[long_entry(le, 330, u32::try_from(sub_at).unwrap())],
            u32::try_from(ifd1_at).unwrap(),
        );
        let preview = |offset: usize, bytes: &[u8]| {
            [
                long_entry(le, 254, 1),
                short_entry(le, 259, 7),
                long_entry(le, 513, u32::try_from(offset).unwrap()),
                long_entry(le, 514, u32::try_from(bytes.len()).unwrap()),
            ]
        };
        let large_at = small_at + small.len();
        let ifd1 = ifd(le, &preview(small_at, small), 0);
        let sub = ifd(le, &preview(large_at, large), 0);
        let mut file = classic_header(le);
        file.extend(ifd0);
        file.extend(ifd1);
        file.extend(sub);
        assert_eq!(file.len(), small_at);
        file.extend(small);
        file.extend(large);
        file
    }

    #[test]
    fn largest_baseline_preview_wins_across_all_tiff_raw_formats() {
        let small = jpeg(1, 1);
        let large = jpeg(2, 2);
        for le in [true, false] {
            let file = preview_file(le, &small, &large);
            let decoded = decode_embedded_preview(&file).expect("preview");
            assert_eq!((decoded.width, decoded.height), (2, 2), "le={le}");
            for format in ["dng", "arw", "cr2", "nef", "orf", "rw2"] {
                let raw = super::super::decode_input(format, &file).expect(format);
                assert_eq!((raw.width, raw.height), (2, 2), "{format} le={le}");
            }
        }
    }

    #[test]
    fn lossless_sensor_jpeg_and_a_looping_ifd_do_not_decode() {
        let mut sensor = vec![
            0xFF, 0xD8, 0xFF, 0xC3, 0x00, 0x0B, 0x08, 0x01, 0x00, 0x01, 0x00,
        ];
        sensor.extend_from_slice(&[0x01, 0x11, 0x00, 0xFF, 0xD9]);
        let file = preview_file(true, &sensor, &sensor);
        assert!(decode_embedded_preview(&file).is_none());

        let mut looped = Vec::new();
        looped.extend_from_slice(b"II");
        looped.extend(42u16.to_le_bytes());
        looped.extend(8u32.to_le_bytes());
        looped.extend(0u16.to_le_bytes());
        looped.extend(8u32.to_le_bytes());
        assert!(decode_embedded_preview(&looped).is_none());
        assert!(decode_embedded_preview(b"MM\x00\x2b\x00\x00\x00\x08").is_none());
        assert!(decode_embedded_preview(&[0, 1, 2, 3]).is_none());
    }

    #[test]
    fn strip_old_jpeg_and_oriented_preview_decode_without_double_rotation() {
        let pixels = jpeg(2, 1);
        let mut oriented = pixels.clone();
        let exif = [
            0xFF, 0xE1, 0x00, 0x22, b'E', b'x', b'i', b'f', 0x00, 0x00, b'I', b'I', 0x2A, 0x00,
            0x08, 0x00, 0x00, 0x00, 0x01, 0x00, 0x12, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        oriented.splice(2..2, exif);

        // JPEG EXIF orientation 6 takes precedence even when IFD0 also sets 6
        // (must rotate once from 2x1 to 1x2, never twice back to 2x1).
        let oriented_at = 8 + 2 + 12 * 5 + 4;
        let oriented_ifd = ifd(
            true,
            &[
                long_entry(true, 254, 1),
                short_entry(true, 259, 7),
                short_entry(true, 274, 6),
                long_entry(true, 513, u32::try_from(oriented_at).unwrap()),
                long_entry(true, 514, u32::try_from(oriented.len()).unwrap()),
            ],
            0,
        );
        let mut oriented_file = classic_header(true);
        oriented_file.extend(oriented_ifd);
        assert_eq!(oriented_file.len(), oriented_at);
        oriented_file.extend(oriented);
        let decoded = decode_embedded_preview(&oriented_file).expect("oriented preview");
        assert_eq!((decoded.width, decoded.height), (1, 2));

        // When the preview JPEG lacks EXIF orientation, container IFD0 tag 6 applies.
        let unoriented_at = oriented_at;
        let mut fallback_file = classic_header(true);
        fallback_file.extend(ifd(
            true,
            &[
                long_entry(true, 254, 1),
                short_entry(true, 259, 7),
                short_entry(true, 274, 6),
                long_entry(true, 513, u32::try_from(unoriented_at).unwrap()),
                long_entry(true, 514, u32::try_from(pixels.len()).unwrap()),
            ],
            0,
        ));
        assert_eq!(fallback_file.len(), unoriented_at);
        fallback_file.extend(&pixels);
        let rotated_fallback =
            super::super::decode_input("cr2", &fallback_file).expect("cr2 fallback orient");
        assert_eq!((rotated_fallback.width, rotated_fallback.height), (1, 2));

        let strip_at = 8 + 2 + 12 * 4 + 4;
        let mut strip_file = classic_header(true);
        strip_file.extend(ifd(
            true,
            &[
                long_entry(true, 254, 1),
                short_entry(true, 259, 6),
                long_entry(true, 273, u32::try_from(strip_at).unwrap()),
                long_entry(true, 279, u32::try_from(pixels.len()).unwrap()),
            ],
            0,
        ));
        assert_eq!(strip_file.len(), strip_at);
        strip_file.extend(&pixels);
        let stripped = decode_embedded_preview(&strip_file).expect("old-jpeg strip");
        assert_eq!((stripped.width, stripped.height), (2, 1));
    }

    #[test]
    fn subfile_links_survive_an_oversized_tag_and_an_ifd_type() {
        let preview = jpeg(1, 1);
        for le in [true, false] {
            let ifd0_end = 8 + 2 + 12 + 4;
            let preview_end = ifd0_end + 2 + 12 * 4 + 4;
            let jpeg_at = preview_end;
            let mut file = classic_header(le);
            file.extend(ifd(
                le,
                &[counted_entry(le, 330, 4, 17, 0)],
                u32::try_from(ifd0_end).unwrap(),
            ));
            file.extend(ifd(
                le,
                &interchange_entries(le, 1, 7, jpeg_at, preview.len()),
                0,
            ));
            assert_eq!(file.len(), jpeg_at);
            file.extend(&preview);
            let decoded = decode_embedded_preview(&file).expect("next ifd");
            assert_eq!((decoded.width, decoded.height), (1, 1), "le={le}");

            let mut linked = classic_header(le);
            let sub_at = 8 + 2 + 12 + 4;
            let sub_jpeg_at = sub_at + 2 + 12 * 4 + 4;
            linked.extend(ifd(
                le,
                &[counted_entry(
                    le,
                    330,
                    13,
                    1,
                    u32::try_from(sub_at).unwrap(),
                )],
                0,
            ));
            linked.extend(ifd(
                le,
                &interchange_entries(le, 1, 7, sub_jpeg_at, preview.len()),
                0,
            ));
            assert_eq!(linked.len(), sub_jpeg_at);
            linked.extend(&preview);
            let child = decode_embedded_preview(&linked).expect("ifd type subfile");
            assert_eq!((child.width, child.height), (1, 1), "le={le}");
        }

        let full = jpeg(1, 1);
        let full_at = 8 + 2 + 12 * 4 + 4;
        let mut unreduced = classic_header(true);
        unreduced.extend(ifd(
            true,
            &interchange_entries(true, 0, 7, full_at, full.len()),
            0,
        ));
        unreduced.extend(&full);
        assert!(decode_embedded_preview(&unreduced).is_none());

        let mut cut = jpeg(1, 1);
        assert_eq!(cut.split_off(cut.len() - 2), vec![0xFF, 0xD9]);
        let cut_at = full_at;
        let mut damaged = classic_header(true);
        damaged.extend(ifd(
            true,
            &interchange_entries(true, 1, 7, cut_at, cut.len()),
            0,
        ));
        damaged.extend(cut);
        assert!(decode_embedded_preview(&damaged).is_none());
    }

    #[test]
    fn an_oversized_baseline_frame_and_undecodable_frame_do_not_hide_smaller_preview() {
        let mut huge = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B, 0x08];
        huge.extend(65_535u16.to_be_bytes());
        huge.extend(4_096u16.to_be_bytes());
        huge.extend_from_slice(&[0x01, 0x01, 0x11, 0x00, 0xFF, 0xD9]);
        let small = jpeg(1, 1);
        let decoded = decode_embedded_preview(&preview_file(true, &small, &huge)).expect("smaller");
        assert_eq!((decoded.width, decoded.height), (1, 1));
        assert!(decode_embedded_preview(&preview_file(true, &huge, &huge)).is_none());

        let mut broken = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B, 0x08];
        broken.extend(8u16.to_be_bytes());
        broken.extend(8u16.to_be_bytes());
        broken.extend_from_slice(&[0x01, 0x01, 0x11, 0x00, 0xFF, 0xD9]);
        let fallback =
            decode_embedded_preview(&preview_file(true, &small, &broken)).expect("fallback");
        assert_eq!((fallback.width, fallback.height), (1, 1));
    }

    #[test]
    fn an_unreduced_sensor_image_does_not_hide_the_arw_preview() {
        let preview = jpeg(2, 2);
        let sensor = jpeg(4, 4);
        let thumb = jpeg(1, 1);
        let thumb_ifd = 8 + 2 + 12 * 5 + 4;
        let sensor_ifd = thumb_ifd + 2 + 12 * 4 + 4;
        let thumb_at = sensor_ifd + 2 + 12 * 4 + 4;
        let preview_at = thumb_at + thumb.len();
        let sensor_at = preview_at + preview.len();
        let mut file = classic_header(true);
        file.extend(ifd(
            true,
            &[
                long_entry(true, 254, 1),
                short_entry(true, 259, 6),
                long_entry(true, 513, u32::try_from(preview_at).unwrap()),
                long_entry(true, 514, u32::try_from(preview.len()).unwrap()),
                long_entry(true, 330, u32::try_from(sensor_ifd).unwrap()),
            ],
            u32::try_from(thumb_ifd).unwrap(),
        ));
        file.extend(ifd(
            true,
            &interchange_entries(true, 1, 6, thumb_at, thumb.len()),
            0,
        ));
        file.extend(ifd(
            true,
            &[
                long_entry(true, 254, 0),
                short_entry(true, 259, 32_767),
                long_entry(true, 273, u32::try_from(sensor_at).unwrap()),
                long_entry(true, 279, u32::try_from(sensor.len()).unwrap()),
            ],
            0,
        ));
        assert_eq!(file.len(), thumb_at);
        file.extend(&thumb);
        file.extend(&preview);
        file.extend(&sensor);
        let decoded = super::super::decode_input("arw", &file).expect("arw preview");
        assert_eq!((decoded.width, decoded.height), (2, 2));
        assert_eq!(
            decoded.color_profile,
            viewr_protocol::WorkerColorProfile::Unknown
        );
    }

    #[test]
    fn raf_and_cr3_previews_decode_through_worker_routing() {
        let preview = jpeg(3, 2);
        let mut raf = vec![0u8; 92];
        raf[..16].copy_from_slice(b"FUJIFILMCCD-RAW ");
        raf[84..88].copy_from_slice(&92u32.to_be_bytes());
        raf[88..92].copy_from_slice(&u32::try_from(preview.len()).unwrap().to_be_bytes());
        raf.extend_from_slice(&preview);
        let raf_decoded = super::super::decode_input("raf", &raf).expect("raf preview");
        assert_eq!((raf_decoded.width, raf_decoded.height), (3, 2));

        let bmff_box = |tag: &[u8; 4], payload: &[u8]| {
            let mut out = u32::try_from(8 + payload.len())
                .unwrap()
                .to_be_bytes()
                .to_vec();
            out.extend_from_slice(tag);
            out.extend_from_slice(payload);
            out
        };
        let mut prvw_payload = vec![0u8; 16];
        prvw_payload[6..8].copy_from_slice(&3u16.to_be_bytes());
        prvw_payload[8..10].copy_from_slice(&2u16.to_be_bytes());
        prvw_payload[12..16].copy_from_slice(&u32::try_from(preview.len()).unwrap().to_be_bytes());
        prvw_payload.extend_from_slice(&preview);
        let prvw = bmff_box(b"PRVW", &prvw_payload);

        let mut uuid_payload = vec![
            0xEA, 0xF4, 0x2B, 0x5E, 0x1C, 0x98, 0x4B, 0x88, 0xB9, 0xFB, 0xB7, 0xDC, 0x40, 0x6E,
            0x4D, 0x16, 0, 0, 0, 1, 0, 0, 0, 0,
        ];
        uuid_payload.extend_from_slice(&prvw);
        let mut cr3 = bmff_box(b"ftyp", b"crx \0\0\0\x01crx isom");
        cr3.extend_from_slice(&bmff_box(b"uuid", &uuid_payload));
        let cr3_decoded = super::super::decode_input("cr3", &cr3).expect("cr3 preview");
        assert_eq!((cr3_decoded.width, cr3_decoded.height), (3, 2));
    }
}
