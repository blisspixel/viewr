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
    /// Source carries DCF 2.0 Adobe RGB EXIF markers (`ColorSpace=0xFFFF` + `R03`)
    /// requiring sRGB normalization before EXIF removal.
    DcfAdobeRgbColorSpace,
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
            if let Some(tiff) = payload.strip_prefix(b"Exif\0\0") {
                if has_non_identity_exif_orientation(tiff) {
                    return Err(LosslessStripSkipReason::NonIdentityOrientation);
                }
                if exif_is_dcf_adobe_rgb(tiff) {
                    return Err(LosslessStripSkipReason::DcfAdobeRgbColorSpace);
                }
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

/// Return `true` when bounded EXIF TIFF metadata declares DCF 2.0 Adobe RGB:
/// `ExifIFD` `ColorSpace (0xA001) == 0xFFFF` (Uncalibrated) together with
/// Interoperability IFD `InteropIndex (0x0001)` beginning with `"R03"`.
///
/// Accepts either raw TIFF bytes (`II`/`MM`...) or an APP1 payload prefixed
/// with `Exif\0\0`. Any malformed, truncated, or oversized structure returns
/// `false` cleanly without panicking.
#[must_use]
pub fn exif_is_dcf_adobe_rgb(exif_or_tiff: &[u8]) -> bool {
    const MAX_IFD_ENTRIES: usize = 64;
    const TAG_EXIF_IFD: u16 = 0x8769;
    const TAG_COLOR_SPACE: u16 = 0xA001;
    const TAG_INTEROP_IFD: u16 = 0xA005;
    const COLOR_SPACE_UNCALIBRATED: u16 = 0xFFFF;

    let tiff = exif_or_tiff
        .strip_prefix(b"Exif\0\0")
        .unwrap_or(exif_or_tiff);
    let order = match tiff.get(0..2) {
        Some(b"II") => ByteOrder::Little,
        Some(b"MM") => ByteOrder::Big,
        _ => return false,
    };
    if order.u16(tiff, 2) != Some(42) {
        return false;
    }
    let Some(ifd0_offset) = order.u32(tiff, 4).and_then(|v| usize::try_from(v).ok()) else {
        return false;
    };
    let Some(exif_ifd_offset) = find_ifd_u32_tag(tiff, order, ifd0_offset, TAG_EXIF_IFD)
        .and_then(|v| usize::try_from(v).ok())
    else {
        return false;
    };
    let Some(exif_count) = order
        .u16(tiff, exif_ifd_offset)
        .map(|c| usize::from(c).min(MAX_IFD_ENTRIES))
    else {
        return false;
    };
    let Some(exif_entries_start) = exif_ifd_offset.checked_add(2) else {
        return false;
    };

    let mut color_space_uncalibrated = false;
    let mut interop_ifd_offset: Option<usize> = None;
    for index in 0..exif_count {
        let Some(entry) = index
            .checked_mul(12)
            .and_then(|off| exif_entries_start.checked_add(off))
        else {
            return false;
        };
        let Some(tag) = order.u16(tiff, entry) else {
            return false;
        };
        match tag {
            TAG_COLOR_SPACE
                if order.u16(tiff, entry + 2) == Some(3)
                    && order.u32(tiff, entry + 4) == Some(1)
                    && order.u16(tiff, entry + 8) == Some(COLOR_SPACE_UNCALIBRATED) =>
            {
                color_space_uncalibrated = true;
            }
            TAG_INTEROP_IFD
                if matches!(order.u16(tiff, entry + 2), Some(4 | 13))
                    && order.u32(tiff, entry + 4) == Some(1) =>
            {
                interop_ifd_offset = order
                    .u32(tiff, entry + 8)
                    .and_then(|v| usize::try_from(v).ok());
            }
            _ => {}
        }
    }
    color_space_uncalibrated
        && interop_ifd_offset
            .is_some_and(|offset| interop_ifd_declares_r03(tiff, order, offset, MAX_IFD_ENTRIES))
}

fn find_ifd_u32_tag(
    tiff: &[u8],
    order: ByteOrder,
    ifd_offset: usize,
    wanted_tag: u16,
) -> Option<u32> {
    const MAX_IFD_ENTRIES: usize = 64;
    let count = usize::from(order.u16(tiff, ifd_offset)?).min(MAX_IFD_ENTRIES);
    let entries_start = ifd_offset.checked_add(2)?;
    for index in 0..count {
        let entry = entries_start.checked_add(index.checked_mul(12)?)?;
        if order.u16(tiff, entry)? == wanted_tag {
            let ty = order.u16(tiff, entry + 2)?;
            let value_count = order.u32(tiff, entry + 4)?;
            if value_count == 1 && (ty == 4 || ty == 13) {
                return order.u32(tiff, entry + 8);
            }
        }
    }
    None
}

fn interop_ifd_declares_r03(
    tiff: &[u8],
    order: ByteOrder,
    interop_offset: usize,
    max_entries: usize,
) -> bool {
    const TAG_INTEROP_INDEX: u16 = 0x0001;
    let Some(interop_count) = order
        .u16(tiff, interop_offset)
        .map(|c| usize::from(c).min(max_entries))
    else {
        return false;
    };
    let Some(interop_entries_start) = interop_offset.checked_add(2) else {
        return false;
    };
    for index in 0..interop_count {
        let Some(entry) = index
            .checked_mul(12)
            .and_then(|off| interop_entries_start.checked_add(off))
        else {
            return false;
        };
        if order.u16(tiff, entry) != Some(TAG_INTEROP_INDEX) {
            continue;
        }
        if order.u16(tiff, entry + 2) != Some(2) {
            return false;
        }
        let Some(len) = order
            .u32(tiff, entry + 4)
            .and_then(|v| usize::try_from(v).ok())
        else {
            return false;
        };
        if len < 3 {
            return false;
        }
        let value_bytes = if len <= 4 {
            tiff.get(entry + 8..entry + 12)
        } else {
            let Some(val_offset) = order
                .u32(tiff, entry + 8)
                .and_then(|v| usize::try_from(v).ok())
            else {
                return false;
            };
            val_offset
                .checked_add(len)
                .and_then(|end| tiff.get(val_offset..end))
        };
        return value_bytes.is_some_and(|bytes| bytes.starts_with(b"R03"));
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

    fn build_dcf_exif(little_endian: bool, color_space: u16, interop_index: [u8; 4]) -> Vec<u8> {
        let put16 = |buf: &mut Vec<u8>, v: u16| {
            if little_endian {
                buf.extend_from_slice(&v.to_le_bytes());
            } else {
                buf.extend_from_slice(&v.to_be_bytes());
            }
        };
        let put32 = |buf: &mut Vec<u8>, v: u32| {
            if little_endian {
                buf.extend_from_slice(&v.to_le_bytes());
            } else {
                buf.extend_from_slice(&v.to_be_bytes());
            }
        };
        let mut tiff = Vec::new();
        tiff.extend_from_slice(if little_endian { b"II" } else { b"MM" });
        put16(&mut tiff, 42);
        put32(&mut tiff, 8);
        // IFD0: 1 entry -> ExifIFDPointer (0x8769) at 26.
        put16(&mut tiff, 1);
        put16(&mut tiff, 0x8769);
        put16(&mut tiff, 4);
        put32(&mut tiff, 1);
        put32(&mut tiff, 26);
        put32(&mut tiff, 0);
        // ExifIFD at 26: 2 entries -> ColorSpace (0xA001) + InteropIFDPointer (0xA005) at 56.
        put16(&mut tiff, 2);
        put16(&mut tiff, 0xA001);
        put16(&mut tiff, 3);
        put32(&mut tiff, 1);
        put16(&mut tiff, color_space);
        put16(&mut tiff, 0);
        put16(&mut tiff, 0xA005);
        put16(&mut tiff, 4);
        put32(&mut tiff, 1);
        put32(&mut tiff, 56);
        put32(&mut tiff, 0);
        // InteropIFD at 56: 1 entry -> InteropIndex (0x0001).
        put16(&mut tiff, 1);
        put16(&mut tiff, 0x0001);
        put16(&mut tiff, 2);
        put32(&mut tiff, 4);
        tiff.extend_from_slice(&interop_index);
        put32(&mut tiff, 0);

        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(&tiff);
        app1
    }

    #[test]
    fn dcf_adobe_rgb_detection_and_lossless_strip_refusal() {
        let le_adobe = build_dcf_exif(true, 0xFFFF, *b"R03\0");
        let be_adobe = build_dcf_exif(false, 0xFFFF, *b"R03\0");
        let le_srgb = build_dcf_exif(true, 1, *b"R98\0");
        let mismatch = build_dcf_exif(true, 1, *b"R03\0");

        assert!(super::exif_is_dcf_adobe_rgb(&le_adobe));
        assert!(super::exif_is_dcf_adobe_rgb(&be_adobe));
        assert!(!super::exif_is_dcf_adobe_rgb(&le_srgb));
        assert!(!super::exif_is_dcf_adobe_rgb(&mismatch));
        assert!(!super::exif_is_dcf_adobe_rgb(b"Exif\0\0II*\0"));

        let mut jpeg = vec![0xFF, 0xD8];
        jpeg.extend_from_slice(&make_segment(0xE1, &le_adobe));
        jpeg.extend_from_slice(&minimal_sof0());
        jpeg.extend_from_slice(&minimal_sos());
        jpeg.extend_from_slice(&[0x12, 0xFF, 0xD9]);
        assert_eq!(
            try_strip_jpeg_metadata(&jpeg),
            LosslessStripOutcome::Ineligible(LosslessStripSkipReason::DcfAdobeRgbColorSpace)
        );
    }
}
