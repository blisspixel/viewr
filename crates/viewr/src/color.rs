//! Explicit contracts between decoded source pixels, working pixels, and display output.
//!
//! The current shipping path is deliberately narrow: RGBA8 pixels encoded in
//! sRGB are presented to an sRGB surface. Opaque images are sampled through an
//! sRGB GPU texture. Any alpha below 255 is sampled from a display-only
//! premultiplied linear texture. Stored working pixels stay straight RGBA8.
//! Keeping that contract typed prevents a future wide-gamut or higher-precision
//! decoder from being accepted by the RGBA8 path and clipped implicitly.

/// Color space used by pixels after source-profile normalization.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkingColorSpace {
    /// IEC 61966-2-1 sRGB primaries and transfer function.
    Srgb,
    /// Display P3 primaries with the sRGB transfer function.
    DisplayP3,
}

/// In-memory representation of normalized working pixels.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkingPixelFormat {
    /// Four interleaved unsigned normalized 8-bit channels in RGBA order.
    Rgba8Unorm,
}

/// Complete interpretation required to consume a working pixel buffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorkingColorEncoding {
    color_space: WorkingColorSpace,
    pixel_format: WorkingPixelFormat,
}

impl WorkingColorEncoding {
    /// The current SDR working contract.
    pub const SRGB_RGBA8: Self = Self {
        color_space: WorkingColorSpace::Srgb,
        pixel_format: WorkingPixelFormat::Rgba8Unorm,
    };

    /// A representable wide-gamut contract used to prove unsupported paths fail
    /// closed. No shipping decoder or renderer produces or accepts it yet.
    #[cfg(test)]
    pub(crate) const DISPLAY_P3_RGBA8: Self = Self {
        color_space: WorkingColorSpace::DisplayP3,
        pixel_format: WorkingPixelFormat::Rgba8Unorm,
    };

    /// Return the color space represented by the component values.
    #[must_use]
    pub const fn color_space(self) -> WorkingColorSpace {
        self.color_space
    }

    /// Return the in-memory component layout and precision.
    #[must_use]
    pub const fn pixel_format(self) -> WorkingPixelFormat {
        self.pixel_format
    }
}

/// Color space expected by the presentation surface.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputColorSpace {
    /// Standard dynamic-range sRGB output.
    Srgb,
}

/// A renderer-owned transform from working pixels to one presentation target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OutputColorTransform {
    source: WorkingColorEncoding,
    destination: OutputColorSpace,
}

impl OutputColorTransform {
    /// Identity color transform implemented by sRGB texture sampling and an
    /// sRGB presentation surface.
    pub const SRGB_TO_SRGB: Self = Self {
        source: WorkingColorEncoding::SRGB_RGBA8,
        destination: OutputColorSpace::Srgb,
    };

    /// Return the only working encoding accepted by this transform.
    #[must_use]
    pub const fn source(self) -> WorkingColorEncoding {
        self.source
    }

    /// Return the presentation color space produced by this transform.
    #[must_use]
    pub const fn destination(self) -> OutputColorSpace {
        self.destination
    }

    pub(crate) fn accepts(self, source: WorkingColorEncoding) -> bool {
        self.source == source
    }
}

const MAX_ICC_PROFILE_BYTES: usize = 10 * 1024 * 1024;
// Allow legitimate CMYK/printer profiles that alias one 4 MiB CLUT across three
// rendering intents (<= 12 MiB) while stopping 256x overlapping tag bombs.
const MAX_ICC_REFERENCED_BYTES: usize = 16 * 1024 * 1024;
const MAX_ICC_TAG_COUNT: usize = 256;
const MAX_ICC_MLUC_RECORDS_PER_TAG: usize = 256;
const MAX_ICC_MLUC_RECORDS_TOTAL: usize = 512;
const MAX_ICC_MLUC_STRING_BYTES: usize = 256 * 1024;
// `moxcms` 0.8.2 `lut_inverse_interp16` computes `(length - 1 - num_of_polys) * 0xffff`
// and `(num_zeroes - 1) * 0xffff / (length - 1)` in signed `i32` and expects
// `l = a_0 - 1 >= 1`. Capping `curv` tables at 32,768 entries keeps both products
// within `i32::MAX` (`32_767 * 65_535 < i32::MAX`) and ensures `a_0 >= 2` for any
// `num_zeroes >= 2`.
const MAX_ICC_CURV_ENTRIES: usize = 32_768;

/// Validate an ICC profile's tag directory, `curv` tables, and text records before
/// handing untrusted bytes to `moxcms`.
///
/// Rejects duplicate tag signatures, excessive tag counts, out-of-bounds tag
/// slices, cumulative overlapping-tag amplification, `curv` tables that trigger
/// `i32` overflow or negative-index panics in `moxcms` inverse LUT interpolation,
/// and overlapping or oversized `mluc`/`text`/`desc` records.
#[must_use]
pub(crate) fn validate_icc_profile_structure(bytes: &[u8]) -> bool {
    if bytes.len() < 132 || bytes.len() > MAX_ICC_PROFILE_BYTES {
        return false;
    }
    let tag_count = usize::try_from(u32::from_be_bytes([
        bytes[128], bytes[129], bytes[130], bytes[131],
    ]))
    .unwrap_or(usize::MAX);
    if tag_count == 0 || tag_count > MAX_ICC_TAG_COUNT {
        return false;
    }
    let Some(table_end) = tag_count
        .checked_mul(12)
        .and_then(|table_bytes| 132_usize.checked_add(table_bytes))
    else {
        return false;
    };
    if table_end > bytes.len() {
        return false;
    }

    let mut seen_signatures = Vec::with_capacity(tag_count);
    let mut total_referenced_bytes = 0_usize;
    let mut total_mluc_records = 0_usize;
    let mut total_text_bytes = 0_usize;

    for index in 0..tag_count {
        let entry_offset = 132 + index * 12;
        let signature = u32::from_be_bytes([
            bytes[entry_offset],
            bytes[entry_offset + 1],
            bytes[entry_offset + 2],
            bytes[entry_offset + 3],
        ]);
        if seen_signatures.contains(&signature) {
            return false;
        }
        seen_signatures.push(signature);

        let Ok(offset) = usize::try_from(u32::from_be_bytes([
            bytes[entry_offset + 4],
            bytes[entry_offset + 5],
            bytes[entry_offset + 6],
            bytes[entry_offset + 7],
        ])) else {
            return false;
        };
        let Ok(size) = usize::try_from(u32::from_be_bytes([
            bytes[entry_offset + 8],
            bytes[entry_offset + 9],
            bytes[entry_offset + 10],
            bytes[entry_offset + 11],
        ])) else {
            return false;
        };
        let Some(end) = offset.checked_add(size) else {
            return false;
        };
        // Reject zero/undersized tag entries (`size < 4`): `moxcms` treats
        // `tag_size == 0` on TRC tags as extending to EOF, bypassing slice bounds.
        if offset < 128 || size < 4 || end > bytes.len() {
            return false;
        }
        let Some(next_referenced_bytes) = total_referenced_bytes.checked_add(size) else {
            return false;
        };
        if next_referenced_bytes > MAX_ICC_REFERENCED_BYTES {
            return false;
        }
        total_referenced_bytes = next_referenced_bytes;

        let tag = &bytes[offset..end];
        if tag.len() >= 4 {
            match &tag[..4] {
                b"mluc"
                    if !validate_icc_mluc_tag(
                        tag,
                        &mut total_mluc_records,
                        &mut total_text_bytes,
                    ) =>
                {
                    return false;
                }
                b"text" | b"desc" => {
                    let Some(next_text_bytes) = total_text_bytes.checked_add(tag.len()) else {
                        return false;
                    };
                    if next_text_bytes > MAX_ICC_MLUC_STRING_BYTES {
                        return false;
                    }
                    total_text_bytes = next_text_bytes;
                }
                b"curv" if !validate_icc_curv_tag(tag) => {
                    return false;
                }
                _ => {}
            }
        }
    }
    true
}

fn validate_icc_curv_tag(tag: &[u8]) -> bool {
    if tag.len() < 12 {
        return false;
    }
    let Ok(entry_count) = usize::try_from(u32::from_be_bytes([tag[8], tag[9], tag[10], tag[11]]))
    else {
        return false;
    };
    if entry_count > MAX_ICC_CURV_ENTRIES {
        return false;
    }
    let Some(required_len) = entry_count
        .checked_mul(2)
        .and_then(|bytes| 12_usize.checked_add(bytes))
    else {
        return false;
    };
    if required_len > tag.len() {
        return false;
    }
    if entry_count >= 2 {
        let mut num_zeroes = 0_usize;
        for chunk in tag[12..required_len].as_chunks::<2>().0 {
            if u16::from_be_bytes(*chunk) == 0 {
                num_zeroes += 1;
            } else {
                break;
            }
        }
        if num_zeroes >= 2 && ((num_zeroes - 1).saturating_mul(0xffff) / (entry_count - 1)) <= 1 {
            return false;
        }
    }
    true
}

fn validate_icc_mluc_tag(
    tag: &[u8],
    total_records: &mut usize,
    total_string_bytes: &mut usize,
) -> bool {
    if tag.len() < 16 {
        return false;
    }
    let Ok(record_count) = usize::try_from(u32::from_be_bytes([tag[8], tag[9], tag[10], tag[11]]))
    else {
        return false;
    };
    let Ok(record_size) = usize::try_from(u32::from_be_bytes([tag[12], tag[13], tag[14], tag[15]]))
    else {
        return false;
    };
    if record_count == 0 || record_count > MAX_ICC_MLUC_RECORDS_PER_TAG || record_size != 12 {
        return false;
    }
    let Some(next_total_records) = total_records.checked_add(record_count) else {
        return false;
    };
    if next_total_records > MAX_ICC_MLUC_RECORDS_TOTAL {
        return false;
    }
    *total_records = next_total_records;

    let Some(records_end) = record_count
        .checked_mul(record_size)
        .and_then(|bytes| 16_usize.checked_add(bytes))
    else {
        return false;
    };
    if records_end > tag.len() {
        return false;
    }

    for index in 0..record_count {
        let rec_offset = 16 + index * record_size;
        let Ok(str_len) = usize::try_from(u32::from_be_bytes([
            tag[rec_offset + 4],
            tag[rec_offset + 5],
            tag[rec_offset + 6],
            tag[rec_offset + 7],
        ])) else {
            return false;
        };
        let Ok(str_offset) = usize::try_from(u32::from_be_bytes([
            tag[rec_offset + 8],
            tag[rec_offset + 9],
            tag[rec_offset + 10],
            tag[rec_offset + 11],
        ])) else {
            return false;
        };
        let Some(str_end) = str_offset.checked_add(str_len) else {
            return false;
        };
        if str_end > tag.len() {
            return false;
        }
        let Some(next_string_bytes) = total_string_bytes.checked_add(str_len) else {
            return false;
        };
        if next_string_bytes > MAX_ICC_MLUC_STRING_BYTES {
            return false;
        }
        *total_string_bytes = next_string_bytes;
    }
    true
}

/// Parse an ICC profile only after its structure passes safety bounds.
#[must_use]
pub(crate) fn parse_bounded_icc_profile(bytes: &[u8]) -> Option<moxcms::ColorProfile> {
    if !validate_icc_profile_structure(bytes) {
        return None;
    }
    let options = moxcms::ParsingOptions {
        max_profile_size: MAX_ICC_PROFILE_BYTES.saturating_add(1),
        max_allowed_trc_size: MAX_ICC_CURV_ENTRIES,
        ..moxcms::ParsingOptions::default()
    };
    moxcms::ColorProfile::new_from_slice_with_options(bytes, options).ok()
}

/// Canonical IEC 61966-2-1 sRGB byte-to-linear LUT (`0..=255 -> 0.0..=1.0`).
#[must_use]
pub(crate) fn srgb_decode_table() -> &'static [f32; 256] {
    static TABLE: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|index| {
            let encoded = index as f32 / 255.0;
            if encoded <= 0.040_45 {
                encoded / 12.92
            } else {
                ((encoded + 0.055) / 1.055).powf(2.4)
            }
        })
    })
}

/// Convert a linear light component `[0.0, 1.0]` back to an IEC 61966-2-1 sRGB byte.
///
/// Uses a 16,384-step L1-cache-resident table so every byte in `0..=255` round-trips bit-exactly.
#[must_use]
pub(crate) fn linear_to_srgb_byte(linear: f32) -> u8 {
    const STEPS: usize = 16_384;
    static TABLE: std::sync::OnceLock<[u8; STEPS + 1]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        std::array::from_fn(|index| {
            let value = index as f32 / STEPS as f32;
            let encoded = if value <= 0.003_130_8 {
                value * 12.92
            } else {
                1.055 * value.powf(1.0 / 2.4) - 0.055
            };
            let rounded = (encoded * 255.0).round().clamp(0.0, 255.0);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            {
                rounded as u8
            }
        })
    });
    let index = (linear.clamp(0.0, 1.0) * STEPS as f32).round();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        table[index as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::{
        OutputColorSpace, OutputColorTransform, WorkingColorEncoding, WorkingColorSpace,
        WorkingPixelFormat, linear_to_srgb_byte, parse_bounded_icc_profile, srgb_decode_table,
        validate_icc_profile_structure,
    };

    fn synthetic_icc_with_tags(tags: &[([u8; 4], &[u8])]) -> Vec<u8> {
        let mut out = vec![0_u8; 128];
        out[36..40].copy_from_slice(b"acsp");
        out.extend_from_slice(&u32::try_from(tags.len()).unwrap().to_be_bytes());
        let mut payload_offset = 132 + tags.len() * 12;
        let mut payloads = Vec::new();
        for (sig, data) in tags {
            out.extend_from_slice(sig);
            out.extend_from_slice(&u32::try_from(payload_offset).unwrap().to_be_bytes());
            out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
            payloads.extend_from_slice(data);
            payload_offset += data.len();
        }
        out.extend_from_slice(&payloads);
        let len = u32::try_from(out.len()).unwrap();
        out[0..4].copy_from_slice(&len.to_be_bytes());
        out
    }

    #[test]
    fn bounded_icc_parser_accepts_standard_srgb_profile() {
        let srgb = moxcms::ColorProfile::new_srgb().encode().unwrap();
        assert!(validate_icc_profile_structure(&srgb));
        assert!(parse_bounded_icc_profile(&srgb).is_some());
    }

    #[test]
    fn bounded_icc_parser_rejects_duplicate_tag_signatures() {
        let tag_data = b"desc\0\0\0\0\0\0\0\x01\0";
        let icc = synthetic_icc_with_tags(&[(*b"A2B0", tag_data), (*b"A2B0", tag_data)]);
        assert!(!validate_icc_profile_structure(&icc));
        assert!(parse_bounded_icc_profile(&icc).is_none());
    }

    #[test]
    fn bounded_icc_parser_rejects_overlapping_mluc_memory_bomb() {
        // 64 records all pointing to the same 16 KiB UTF-16BE string = 1 MiB
        // decoded text, exceeding MAX_ICC_MLUC_STRING_BYTES (256 KiB).
        let record_count = 64_u32;
        let record_size = 12_u32;
        let string_offset = 16 + record_count * record_size;
        let string_len = 16_384_u32;
        let mut mluc = Vec::new();
        mluc.extend_from_slice(b"mluc\0\0\0\0");
        mluc.extend_from_slice(&record_count.to_be_bytes());
        mluc.extend_from_slice(&record_size.to_be_bytes());
        for _ in 0..record_count {
            mluc.extend_from_slice(b"enUS");
            mluc.extend_from_slice(&string_len.to_be_bytes());
            mluc.extend_from_slice(&string_offset.to_be_bytes());
        }
        mluc.resize(usize::try_from(string_offset + string_len).unwrap(), b'A');
        let icc = synthetic_icc_with_tags(&[(*b"desc", &mluc)]);
        assert!(!validate_icc_profile_structure(&icc));
        assert!(parse_bounded_icc_profile(&icc).is_none());

        // Non-12 record_size must be rejected because moxcms steps by hardcoded 12 bytes.
        let mut bad_stride = Vec::new();
        bad_stride.extend_from_slice(b"mluc\0\0\0\0");
        bad_stride.extend_from_slice(&1_u32.to_be_bytes());
        bad_stride.extend_from_slice(&24_u32.to_be_bytes());
        bad_stride.extend_from_slice(&[0_u8; 24]);
        let bad_stride_icc = synthetic_icc_with_tags(&[(*b"desc", &bad_stride)]);
        assert!(!validate_icc_profile_structure(&bad_stride_icc));

        // Zero record_count must be rejected because moxcms still parses record 0.
        let mut zero_count = Vec::new();
        zero_count.extend_from_slice(b"mluc\0\0\0\0");
        zero_count.extend_from_slice(&0_u32.to_be_bytes());
        zero_count.extend_from_slice(&12_u32.to_be_bytes());
        zero_count.extend_from_slice(&[0_u8; 12]);
        let zero_count_icc = synthetic_icc_with_tags(&[(*b"desc", &zero_count)]);
        assert!(!validate_icc_profile_structure(&zero_count_icc));
    }

    #[test]
    fn bounded_icc_parser_rejects_excessive_tag_count_and_truncated_headers() {
        assert!(!validate_icc_profile_structure(&[]));
        assert!(!validate_icc_profile_structure(&[0_u8; 131]));
        let mut huge_count = vec![0_u8; 132];
        huge_count[128..132].copy_from_slice(&300_u32.to_be_bytes());
        assert!(!validate_icc_profile_structure(&huge_count));
    }

    #[test]
    fn bounded_icc_parser_rejects_curv_overflow_overlapping_tags_and_text_amplification() {
        // 32,769-entry `curv` starting with two zeroes triggers `l = 0` OOB and
        // `i32` overflow in `moxcms` 0.8.2 `lut_inverse_interp16`.
        let entries = 32_769_u32;
        let mut bad_curv = Vec::with_capacity(12 + usize::try_from(entries).unwrap() * 2);
        bad_curv.extend_from_slice(b"curv\0\0\0\0");
        bad_curv.extend_from_slice(&entries.to_be_bytes());
        bad_curv.extend_from_slice(&[0_u8; 4]); // two leading 0_u16 entries
        bad_curv.resize(12 + usize::try_from(entries).unwrap() * 2, 0xff);
        let bad_curv_icc = synthetic_icc_with_tags(&[(*b"rTRC", &bad_curv)]);
        assert!(!validate_icc_profile_structure(&bad_curv_icc));
        assert!(parse_bounded_icc_profile(&bad_curv_icc).is_none());

        // Normal 256-entry `curv` starting with two zeroes remains valid.
        let mut ok_curv = Vec::new();
        ok_curv.extend_from_slice(b"curv\0\0\0\0");
        ok_curv.extend_from_slice(&256_u32.to_be_bytes());
        ok_curv.extend_from_slice(&[0_u8; 4]);
        ok_curv.resize(12 + 256 * 2, 0x80);
        let ok_curv_icc = synthetic_icc_with_tags(&[(*b"rTRC", &ok_curv)]);
        assert!(validate_icc_profile_structure(&ok_curv_icc));

        // Zero-length TRC tag entry (`size == 0`) must be rejected because `moxcms`
        // treats `tag_size == 0` as reading to EOF.
        let mut zero_size_trc = vec![0_u8; 128];
        zero_size_trc[36..40].copy_from_slice(b"acsp");
        zero_size_trc.extend_from_slice(&1_u32.to_be_bytes());
        let curv_offset = 132_u32 + 12;
        zero_size_trc.extend_from_slice(b"rTRC");
        zero_size_trc.extend_from_slice(&curv_offset.to_be_bytes());
        zero_size_trc.extend_from_slice(&0_u32.to_be_bytes());
        zero_size_trc.extend_from_slice(&bad_curv);
        let zero_len = u32::try_from(zero_size_trc.len()).unwrap();
        zero_size_trc[0..4].copy_from_slice(&zero_len.to_be_bytes());
        assert!(!validate_icc_profile_structure(&zero_size_trc));
        assert!(parse_bounded_icc_profile(&zero_size_trc).is_none());

        // Overlapping tags aliasing the same 4 MiB payload 5 times (20 MiB) exceed MAX_ICC_REFERENCED_BYTES.
        let payload_size = 4_u32 * 1024 * 1024;
        let mut aliased = vec![0_u8; 128];
        aliased[36..40].copy_from_slice(b"acsp");
        aliased.extend_from_slice(&5_u32.to_be_bytes());
        let data_offset = 132_u32 + 5 * 12;
        for sig in [b"A2B0", b"A2B1", b"A2B2", b"B2A0", b"B2A1"] {
            aliased.extend_from_slice(sig);
            aliased.extend_from_slice(&data_offset.to_be_bytes());
            aliased.extend_from_slice(&payload_size.to_be_bytes());
        }
        aliased.resize(usize::try_from(data_offset + payload_size).unwrap(), 0);
        let total_len = u32::try_from(aliased.len()).unwrap();
        aliased[0..4].copy_from_slice(&total_len.to_be_bytes());
        assert!(!validate_icc_profile_structure(&aliased));

        // Overlapping `text` tags aliasing a 100 KiB payload 3 times exceed 256 KiB text budget.
        let text_size = 100_u32 * 1024;
        let mut aliased_text = vec![0_u8; 128];
        aliased_text[36..40].copy_from_slice(b"acsp");
        aliased_text.extend_from_slice(&3_u32.to_be_bytes());
        let text_offset = 132_u32 + 3 * 12;
        for sig in [b"cprt", b"dmnd", b"dmdd"] {
            aliased_text.extend_from_slice(sig);
            aliased_text.extend_from_slice(&text_offset.to_be_bytes());
            aliased_text.extend_from_slice(&text_size.to_be_bytes());
        }
        aliased_text.extend_from_slice(b"text\0\0\0\0");
        aliased_text.resize(usize::try_from(text_offset + text_size).unwrap(), b'A');
        let text_total = u32::try_from(aliased_text.len()).unwrap();
        aliased_text[0..4].copy_from_slice(&text_total.to_be_bytes());
        assert!(!validate_icc_profile_structure(&aliased_text));
    }

    #[test]
    fn shipping_output_contract_is_exactly_srgb_rgba8_to_srgb() {
        let transform = OutputColorTransform::SRGB_TO_SRGB;

        assert_eq!(transform.source(), WorkingColorEncoding::SRGB_RGBA8);
        assert_eq!(transform.source().color_space(), WorkingColorSpace::Srgb);
        assert_eq!(
            transform.source().pixel_format(),
            WorkingPixelFormat::Rgba8Unorm
        );
        assert_eq!(transform.destination(), OutputColorSpace::Srgb);
        assert!(transform.accepts(WorkingColorEncoding::SRGB_RGBA8));
        assert!(!transform.accepts(WorkingColorEncoding::DISPLAY_P3_RGBA8));
    }

    #[test]
    fn srgb_linear_roundtrip_is_bit_exact_for_all_256_levels() {
        let decode = srgb_decode_table();
        for byte in 0..=255_u8 {
            assert_eq!(
                linear_to_srgb_byte(decode[usize::from(byte)]),
                byte,
                "sRGB byte {byte} did not round-trip bit-exactly through linear light"
            );
        }
    }
}
