//! Lossless JPEG metadata stripping for zero-recompression privacy export.
//!
//! When an unedited JPEG has identity EXIF orientation (`1` or absent) and no
//! embedded ICC color profile, `try_strip_jpeg_metadata` removes APP1
//! (EXIF/XMP), APP3..APP13 (IPTC, MPF, vendor markers), APP15, COM comments,
//! JFIF thumbnails, and post-EOI trailing bytes while copying SOF/DQT/DHT/DRI
//! and entropy-coded scan segments verbatim without re-encoding DCT blocks.

/// Maximum raw JPEG file size considered for in-memory lossless stripping.
pub const MAX_LOSSLESS_JPEG_BYTES: usize = 128 * 1024 * 1024;

/// Why lossless JPEG metadata stripping declined a file and deferred to the
/// standard color-managed re-encode path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LosslessStripSkipReason {
    /// Input exceeds [`MAX_LOSSLESS_JPEG_BYTES`].
    TooLarge,
    /// Input does not begin with a JPEG SOI marker (`0xFF 0xD8`).
    NotJpeg,
    /// Segment boundaries or scan termination could not be verified cleanly.
    MalformedStructure,
    /// Source EXIF specifies a non-identity orientation (`!= 1`), which would
    /// display sideways once EXIF is removed.
    NonIdentityOrientation,
    /// Source carries an embedded `ICC_PROFILE` requiring sRGB normalization.
    EmbeddedIccProfile,
}

/// Outcome of inspecting and attempting a lossless JPEG metadata strip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LosslessStripOutcome {
    /// Output JPEG bytes preserve all image frames and entropy verbatim with
    /// metadata segments removed.
    Stripped {
        /// Clean JPEG file bytes ready for atomic write.
        bytes: Vec<u8>,
        /// Number of metadata/comment/thumbnail segments removed.
        removed_segments: usize,
    },
    /// Lossless copy is unsafe or unsupported; caller should re-encode pixels.
    Ineligible(LosslessStripSkipReason),
}

/// Strip metadata, comments, thumbnails, and trailing bytes from a raw JPEG
/// without touching frame headers, quantization/Huffman tables, or entropy data.
#[must_use]
pub fn try_strip_jpeg_metadata(source: &[u8]) -> LosslessStripOutcome {
    if source.len() > MAX_LOSSLESS_JPEG_BYTES {
        return LosslessStripOutcome::Ineligible(LosslessStripSkipReason::TooLarge);
    }
    if source.len() < 4 || source[0] != 0xFF || source[1] != 0xD8 {
        return LosslessStripOutcome::Ineligible(LosslessStripSkipReason::NotJpeg);
    }

    let mut out = Vec::new();
    if out.try_reserve_exact(source.len()).is_err() {
        return LosslessStripOutcome::Ineligible(LosslessStripSkipReason::TooLarge);
    }
    out.extend_from_slice(&[0xFF, 0xD8]);

    let mut pos = 2_usize;
    let mut has_frame = false;
    let mut has_scan = false;
    let mut removed_segments = 0_usize;

    let result: Result<(), LosslessStripSkipReason> = (|| {
        loop {
            let marker = next_marker(source, &mut pos)?;
            if marker == 0xD9 {
                if !has_frame || !has_scan {
                    return Err(LosslessStripSkipReason::MalformedStructure);
                }
                out.extend_from_slice(&[0xFF, 0xD9]);
                return Ok(());
            }
            if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
                out.extend_from_slice(&[0xFF, marker]);
                continue;
            }
            if marker == 0x00 || marker == 0xD8 {
                return Err(LosslessStripSkipReason::MalformedStructure);
            }

            let seg_len = read_segment_length(source, &mut pos)?;
            let payload_len = seg_len - 2;
            let payload_end = pos
                .checked_add(payload_len)
                .ok_or(LosslessStripSkipReason::MalformedStructure)?;
            let body_start = pos
                .checked_sub(2)
                .ok_or(LosslessStripSkipReason::MalformedStructure)?;
            let payload = source
                .get(pos..payload_end)
                .ok_or(LosslessStripSkipReason::MalformedStructure)?;
            let raw_segment_body = source
                .get(body_start..payload_end)
                .ok_or(LosslessStripSkipReason::MalformedStructure)?;
            pos = payload_end;

            if marker == 0xDA {
                if !has_frame {
                    return Err(LosslessStripSkipReason::MalformedStructure);
                }
                has_scan = true;
                out.extend_from_slice(&[0xFF, 0xDA]);
                out.extend_from_slice(raw_segment_body);

                let ecs_start = pos;
                let (ecs_end, following_marker) = scan_entropy_until_marker(source, ecs_start)?;
                out.extend_from_slice(&source[ecs_start..ecs_end]);
                // Back up so the next iteration reads `following_marker` or EOI.
                pos = following_marker;
                continue;
            }

            match classify_segment(marker, payload)? {
                SegmentDisposition::Keep => {
                    if is_sof_marker(marker) {
                        if has_frame {
                            return Err(LosslessStripSkipReason::MalformedStructure);
                        }
                        has_frame = true;
                    }
                    out.extend_from_slice(&[0xFF, marker]);
                    out.extend_from_slice(raw_segment_body);
                }
                SegmentDisposition::Strip => {
                    removed_segments = removed_segments.saturating_add(1);
                }
            }
        }
    })();

    match result {
        Ok(()) => LosslessStripOutcome::Stripped {
            bytes: out,
            removed_segments,
        },
        Err(reason) => LosslessStripOutcome::Ineligible(reason),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SegmentDisposition {
    Keep,
    Strip,
}

fn classify_segment(
    marker: u8,
    payload: &[u8],
) -> Result<SegmentDisposition, LosslessStripSkipReason> {
    match marker {
        0xE0 => {
            // Keep clean JFIF only when zero embedded thumbnail or trailing data is present.
            if payload.len() == 14
                && payload.starts_with(b"JFIF\0")
                && payload[12] == 0
                && payload[13] == 0
            {
                Ok(SegmentDisposition::Keep)
            } else {
                Ok(SegmentDisposition::Strip)
            }
        }
        0xE1 => {
            if let Some(tiff) = payload.strip_prefix(b"Exif\0\0")
                && has_non_identity_exif_orientation(tiff)
            {
                return Err(LosslessStripSkipReason::NonIdentityOrientation);
            }
            Ok(SegmentDisposition::Strip)
        }
        0xE2 => {
            if payload.starts_with(b"ICC_PROFILE\0") {
                return Err(LosslessStripSkipReason::EmbeddedIccProfile);
            }
            Ok(SegmentDisposition::Strip)
        }
        0xEE => {
            // Preserve the standard Adobe color-transform header when present.
            if payload.len() == 12 && payload.starts_with(b"Adobe") {
                Ok(SegmentDisposition::Keep)
            } else {
                Ok(SegmentDisposition::Strip)
            }
        }
        0xE3..=0xED | 0xEF | 0xFE => Ok(SegmentDisposition::Strip),
        0xC0..=0xC3
        | 0xC5..=0xC7
        | 0xC9..=0xCB
        | 0xCD..=0xCF
        | 0xC4
        | 0xCC
        | 0xDB
        | 0xDC
        | 0xDD
        | 0xDE
        | 0xDF => Ok(SegmentDisposition::Keep),
        _ => Err(LosslessStripSkipReason::MalformedStructure),
    }
}

const fn is_sof_marker(marker: u8) -> bool {
    matches!(
        marker,
        0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
    )
}

fn next_marker(source: &[u8], pos: &mut usize) -> Result<u8, LosslessStripSkipReason> {
    if source.get(*pos) != Some(&0xFF) {
        return Err(LosslessStripSkipReason::MalformedStructure);
    }
    while *pos < source.len() && source[*pos] == 0xFF {
        *pos += 1;
    }
    let marker = *source
        .get(*pos)
        .ok_or(LosslessStripSkipReason::MalformedStructure)?;
    *pos += 1;
    Ok(marker)
}

fn read_segment_length(source: &[u8], pos: &mut usize) -> Result<usize, LosslessStripSkipReason> {
    let hi = *source
        .get(*pos)
        .ok_or(LosslessStripSkipReason::MalformedStructure)?;
    let second = pos
        .checked_add(1)
        .ok_or(LosslessStripSkipReason::MalformedStructure)?;
    let lo = *source
        .get(second)
        .ok_or(LosslessStripSkipReason::MalformedStructure)?;
    let len = usize::from(u16::from_be_bytes([hi, lo]));
    if len < 2 || pos.checked_add(len).is_none_or(|end| end > source.len()) {
        return Err(LosslessStripSkipReason::MalformedStructure);
    }
    *pos = pos
        .checked_add(2)
        .ok_or(LosslessStripSkipReason::MalformedStructure)?;
    Ok(len)
}

fn scan_entropy_until_marker(
    source: &[u8],
    ecs_start: usize,
) -> Result<(usize, usize), LosslessStripSkipReason> {
    let mut pos = ecs_start;
    while pos < source.len() {
        if source[pos] != 0xFF {
            pos += 1;
            continue;
        }
        let mut marker_pos = pos + 1;
        while marker_pos < source.len() && source[marker_pos] == 0xFF {
            marker_pos += 1;
        }
        if marker_pos >= source.len() {
            return Err(LosslessStripSkipReason::MalformedStructure);
        }
        let code = source[marker_pos];
        if (marker_pos == pos + 1 && code == 0x00) || (0xD0..=0xD7).contains(&code) {
            pos = marker_pos + 1;
            continue;
        }
        return Ok((pos, pos));
    }
    Err(LosslessStripSkipReason::MalformedStructure)
}

#[derive(Clone, Copy)]
enum ByteOrder {
    Little,
    Big,
}

impl ByteOrder {
    fn u16(self, bytes: &[u8], offset: usize) -> Option<u16> {
        let end = offset.checked_add(2)?;
        let slice = bytes.get(offset..end)?;
        let raw = [slice[0], slice[1]];
        Some(match self {
            Self::Little => u16::from_le_bytes(raw),
            Self::Big => u16::from_be_bytes(raw),
        })
    }

    fn u32(self, bytes: &[u8], offset: usize) -> Option<u32> {
        let end = offset.checked_add(4)?;
        let slice = bytes.get(offset..end)?;
        let raw = [slice[0], slice[1], slice[2], slice[3]];
        Some(match self {
            Self::Little => u32::from_le_bytes(raw),
            Self::Big => u32::from_be_bytes(raw),
        })
    }
}

/// Fail closed: return `true` if EXIF IFD0 declares Orientation != 1, or if a
/// tagged Orientation entry cannot be confirmed as value 1.
fn has_non_identity_exif_orientation(tiff: &[u8]) -> bool {
    let order = match tiff.get(0..2) {
        Some(b"II") => ByteOrder::Little,
        Some(b"MM") => ByteOrder::Big,
        _ => return true,
    };
    if order.u16(tiff, 2) != Some(42) {
        return true;
    }
    let Some(ifd_offset_u32) = order.u32(tiff, 4) else {
        return true;
    };
    let Ok(ifd_offset) = usize::try_from(ifd_offset_u32) else {
        return true;
    };
    let Some(entry_count) = order.u16(tiff, ifd_offset) else {
        return true;
    };
    let entries_start = ifd_offset.saturating_add(2);
    for index in 0..usize::from(entry_count) {
        let Some(entry_offset) = entries_start.checked_add(index * 12) else {
            return true;
        };
        let Some(tag) = order.u16(tiff, entry_offset) else {
            return true;
        };
        if tag == 0x0112 {
            let ty = order.u16(tiff, entry_offset + 2);
            let count = order.u32(tiff, entry_offset + 4);
            let val = order.u16(tiff, entry_offset + 8);
            return !(ty == Some(3) && count == Some(1) && val == Some(1));
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{LosslessStripOutcome, LosslessStripSkipReason, try_strip_jpeg_metadata};

    fn make_segment(marker: u8, payload: &[u8]) -> Vec<u8> {
        let len = u16::try_from(payload.len() + 2).expect("test segment length");
        let mut out = vec![0xFF, marker];
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(payload);
        out
    }

    fn make_exif_orientation(big_endian: bool, orientation: u16) -> Vec<u8> {
        let mut tiff = Vec::new();
        if big_endian {
            tiff.extend_from_slice(b"MM");
            tiff.extend_from_slice(&42_u16.to_be_bytes());
            tiff.extend_from_slice(&8_u32.to_be_bytes());
            tiff.extend_from_slice(&1_u16.to_be_bytes());
            tiff.extend_from_slice(&0x0112_u16.to_be_bytes());
            tiff.extend_from_slice(&3_u16.to_be_bytes());
            tiff.extend_from_slice(&1_u32.to_be_bytes());
            tiff.extend_from_slice(&orientation.to_be_bytes());
            tiff.extend_from_slice(&[0, 0]);
        } else {
            tiff.extend_from_slice(b"II");
            tiff.extend_from_slice(&42_u16.to_le_bytes());
            tiff.extend_from_slice(&8_u32.to_le_bytes());
            tiff.extend_from_slice(&1_u16.to_le_bytes());
            tiff.extend_from_slice(&0x0112_u16.to_le_bytes());
            tiff.extend_from_slice(&3_u16.to_le_bytes());
            tiff.extend_from_slice(&1_u32.to_le_bytes());
            tiff.extend_from_slice(&orientation.to_le_bytes());
            tiff.extend_from_slice(&[0, 0]);
        }
        let mut payload = b"Exif\0\0".to_vec();
        payload.extend_from_slice(&tiff);
        make_segment(0xE1, &payload)
    }

    fn minimal_sof0() -> Vec<u8> {
        make_segment(0xC0, &[8, 0, 1, 0, 1, 1, 1, 0x11, 0])
    }

    fn minimal_sos() -> Vec<u8> {
        make_segment(0xDA, &[1, 1, 0, 0, 63, 0])
    }

    #[test]
    fn strips_exif_xmp_iptc_com_thumbnail_and_trailing_bytes_losslessly() {
        let mut jpeg = vec![0xFF, 0xD8];
        // Clean JFIF (thumbnail 0x0) -> kept
        jpeg.extend_from_slice(&make_segment(
            0xE0,
            b"JFIF\0\x01\x01\x00\x00\x01\x00\x01\x00\x00",
        ));
        // EXIF with Orientation = 1 -> stripped
        jpeg.extend_from_slice(&make_exif_orientation(false, 1));
        // XMP, IPTC APP13, COM -> stripped
        jpeg.extend_from_slice(&make_segment(0xE1, b"http://ns.adobe.com/xap/1.0/\0<x/>"));
        jpeg.extend_from_slice(&make_segment(0xED, b"Photoshop 3.0\0"));
        jpeg.extend_from_slice(&make_segment(0xFE, b"Secret camera comment"));

        let dqt = make_segment(0xDB, &[0; 65]);
        let sof = minimal_sof0();
        let dht = make_segment(0xC4, &[0; 19]);
        let sos = minimal_sos();
        let entropy = [0x12_u8, 0xFF, 0x00, 0x34, 0xFF, 0xD0, 0x56, 0x78];

        jpeg.extend_from_slice(&dqt);
        jpeg.extend_from_slice(&sof);
        jpeg.extend_from_slice(&dht);
        jpeg.extend_from_slice(&sos);
        jpeg.extend_from_slice(&entropy);
        jpeg.extend_from_slice(&[0xFF, 0xD9]);
        // Hidden trailing payload after EOI -> discarded
        jpeg.extend_from_slice(b"TRAILING_SECRET");

        match try_strip_jpeg_metadata(&jpeg) {
            LosslessStripOutcome::Stripped {
                bytes,
                removed_segments,
            } => {
                assert_eq!(removed_segments, 4);
                assert!(!bytes.windows(10).any(|w| w == b"Photoshop "));
                assert!(!bytes.windows(6).any(|w| w == b"Secret"));
                assert!(!bytes.windows(8).any(|w| w == b"TRAILING"));
                assert!(bytes.ends_with(&[0xFF, 0xD9]));
                assert!(bytes.windows(entropy.len()).any(|w| w == entropy));
                // Clean JFIF preserved
                assert!(bytes.windows(5).any(|w| w == b"JFIF\0"));
            }
            other @ LosslessStripOutcome::Ineligible(_) => {
                panic!("expected stripped output, got {other:?}");
            }
        }
    }

    #[test]
    fn rejects_non_identity_orientation_and_embedded_icc_profile() {
        for (big_endian, orient) in [(false, 6), (true, 8), (false, 3)] {
            let mut jpeg = vec![0xFF, 0xD8];
            jpeg.extend_from_slice(&make_exif_orientation(big_endian, orient));
            jpeg.extend_from_slice(&minimal_sof0());
            jpeg.extend_from_slice(&minimal_sos());
            jpeg.extend_from_slice(&[0xAA, 0xFF, 0xD9]);
            assert_eq!(
                try_strip_jpeg_metadata(&jpeg),
                LosslessStripOutcome::Ineligible(LosslessStripSkipReason::NonIdentityOrientation)
            );
        }

        let mut icc_jpeg = vec![0xFF, 0xD8];
        icc_jpeg.extend_from_slice(&make_segment(0xE2, b"ICC_PROFILE\0\x01\x01DATA"));
        icc_jpeg.extend_from_slice(&minimal_sof0());
        icc_jpeg.extend_from_slice(&minimal_sos());
        icc_jpeg.extend_from_slice(&[0xAA, 0xFF, 0xD9]);
        assert_eq!(
            try_strip_jpeg_metadata(&icc_jpeg),
            LosslessStripOutcome::Ineligible(LosslessStripSkipReason::EmbeddedIccProfile)
        );
    }

    #[test]
    fn handles_progressive_multiscan_and_rejects_malformed_or_non_jpeg() {
        assert_eq!(
            try_strip_jpeg_metadata(b"PNGDATA"),
            LosslessStripOutcome::Ineligible(LosslessStripSkipReason::NotJpeg)
        );
        assert_eq!(
            try_strip_jpeg_metadata(&[0xFF, 0xD8, 0xFF, 0xD9]),
            LosslessStripOutcome::Ineligible(LosslessStripSkipReason::MalformedStructure)
        );
        assert_eq!(
            try_strip_jpeg_metadata(&[0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x01]),
            LosslessStripOutcome::Ineligible(LosslessStripSkipReason::MalformedStructure)
        );

        let mut prog = vec![0xFF, 0xD8];
        prog.extend_from_slice(&make_segment(
            0xE0,
            b"JFIF\0\x01\x01\0\0\x01\0\x01\x01\x01THUMB",
        ));
        prog.extend_from_slice(&make_segment(0xC2, &[8, 0, 1, 0, 1, 1, 1, 0x11, 0]));
        prog.extend_from_slice(&minimal_sos());
        prog.extend_from_slice(&[0x11, 0x22]);
        prog.extend_from_slice(&minimal_sos());
        prog.extend_from_slice(&[0x33, 0x44, 0xFF, 0xD9]);

        match try_strip_jpeg_metadata(&prog) {
            LosslessStripOutcome::Stripped {
                bytes,
                removed_segments,
            } => {
                // Non-empty JFIF thumbnail (1x1) stripped!
                assert_eq!(removed_segments, 1);
                assert!(!bytes.windows(5).any(|w| w == b"THUMB"));
                assert!(bytes.windows(2).any(|w| w == [0x33, 0x44]));
            }
            other @ LosslessStripOutcome::Ineligible(_) => {
                panic!("expected progressive stripped output, got {other:?}");
            }
        }
    }

    #[test]
    fn strips_trailing_jfif_bytes_and_preserves_padded_restart_markers() {
        let mut jpeg = vec![0xFF, 0xD8];
        // JFIF APP0 claiming 0x0 thumbnail but smuggling hidden trailing payload > 14 bytes.
        jpeg.extend_from_slice(&make_segment(
            0xE0,
            b"JFIF\0\x01\x01\x00\x00\x01\x00\x01\x00\x00HIDDEN_JFIF_TAIL",
        ));
        // Adobe APP14 without NUL trailer byte ('Adobe' + 7-byte transform block = 12 bytes) -> kept.
        jpeg.extend_from_slice(&make_segment(0xEE, b"Adobe\x00\x64\x00\x00\x00\x00\x01"));
        jpeg.extend_from_slice(&minimal_sof0());
        jpeg.extend_from_slice(&minimal_sos());
        // Entropy with 0xFF fill bytes before RST0 (0xFF 0xFF 0xD0).
        jpeg.extend_from_slice(&[0x12, 0xFF, 0xFF, 0xD0, 0x34, 0xFF, 0xD9]);

        match try_strip_jpeg_metadata(&jpeg) {
            LosslessStripOutcome::Stripped {
                bytes,
                removed_segments,
            } => {
                assert_eq!(removed_segments, 1);
                assert!(!bytes.windows(16).any(|w| w == b"HIDDEN_JFIF_TAIL"));
                assert!(bytes.windows(5).any(|w| w == b"Adobe"));
                assert!(bytes.windows(4).any(|w| w == [0xFF, 0xFF, 0xD0, 0x34]));
            }
            other @ LosslessStripOutcome::Ineligible(_) => {
                panic!("expected clean strip with padded RST0, got {other:?}");
            }
        }
    }

    #[test]
    fn rejects_duplicate_sof_and_strip_is_idempotent() {
        let mut duplicate_sof = vec![0xFF, 0xD8];
        duplicate_sof.extend_from_slice(&minimal_sof0());
        duplicate_sof.extend_from_slice(&minimal_sof0());
        duplicate_sof.extend_from_slice(&minimal_sos());
        duplicate_sof.extend_from_slice(&[0x12, 0xFF, 0xD9]);
        assert_eq!(
            try_strip_jpeg_metadata(&duplicate_sof),
            LosslessStripOutcome::Ineligible(LosslessStripSkipReason::MalformedStructure)
        );

        let mut jpeg = vec![0xFF, 0xD8];
        jpeg.extend_from_slice(&make_segment(0xFE, b"comment"));
        jpeg.extend_from_slice(&minimal_sof0());
        jpeg.extend_from_slice(&minimal_sos());
        jpeg.extend_from_slice(&[0x12, 0xFF, 0xD9]);
        let LosslessStripOutcome::Stripped {
            bytes: first,
            removed_segments,
        } = try_strip_jpeg_metadata(&jpeg)
        else {
            panic!("expected first strip to succeed");
        };
        assert_eq!(removed_segments, 1);
        assert_eq!(
            try_strip_jpeg_metadata(&first),
            LosslessStripOutcome::Stripped {
                bytes: first,
                removed_segments: 0,
            }
        );
    }
}
