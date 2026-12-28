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
    /// Four interleaved 16-bit floating-point linear channels in RGBA order.
    Rgba16Float,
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

    /// A representable wide-gamut 8-bit contract used to prove unsupported paths
    /// fail closed until wide-gamut surfaces are enabled.
    #[cfg(test)]
    pub(crate) const DISPLAY_P3_RGBA8: Self = Self {
        color_space: WorkingColorSpace::DisplayP3,
        pixel_format: WorkingPixelFormat::Rgba8Unorm,
    };

    /// A representable wide-gamut 16-bit float contract for future 10-bit/HDR
    /// pipelines; unsupported SDR surfaces continue to reject it cleanly.
    #[cfg(test)]
    pub(crate) const DISPLAY_P3_RGBA16F: Self = Self {
        color_space: WorkingColorSpace::DisplayP3,
        pixel_format: WorkingPixelFormat::Rgba16Float,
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
    /// Wide-gamut Display P3 output (D65 white point).
    DisplayP3,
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

/// Composite a straight sRGB pixel onto white paper in linear light.
/// Preview, PDF and printer tiles must see the same color before any proof.
#[must_use]
pub(crate) fn rgb_on_print_paper([r, g, b, a]: [u8; 4], linear: &[f32; 256]) -> [u8; 3] {
    match a {
        255 => [r, g, b],
        0 => [255; 3],
        alpha => {
            let coverage = f32::from(alpha) / 255.0;
            let paper = 1.0 - coverage;
            [r, g, b].map(|c| linear_to_srgb_byte(linear[usize::from(c)] * coverage + paper))
        }
    }
}

/// Convert linear IEC 61966-2-1 sRGB (D65) to linear Display P3 (D65).
#[cfg(test)]
#[must_use]
pub(crate) fn srgb_linear_to_display_p3_linear(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = rgb;
    [
        0.822_461_97 * r + 0.177_538_03 * g,
        0.033_194_2 * r + 0.966_805_8 * g,
        0.017_082_63 * r + 0.072_397_44 * g + 0.910_519_93 * b,
    ]
}

/// Convert linear Display P3 (D65) to linear IEC 61966-2-1 sRGB (D65).
#[cfg(test)]
#[must_use]
pub(crate) fn display_p3_linear_to_srgb_linear(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = rgb;
    [
        1.224_940_2 * r - 0.224_940_2 * g,
        -0.042_056_955 * r + 1.042_057 * g,
        -0.019_637_555 * r - 0.078_636_04 * g + 1.098_273_6 * b,
    ]
}

/// Minimum per-channel sRGB shift (`0..=255`) counted as out-of-gamut in soft-proofing.
const GAMUT_WARNING_CHANNEL_THRESHOLD: u8 = 12;

/// Rendering intent selectable for session-only Print preview soft-proofing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SoftProofIntent {
    /// Preserve in-gamut colors accurately and clip out-of-gamut colors.
    #[default]
    RelativeColorimetric,
    /// Compress wide-gamut tones gently into the output profile gamut.
    Perceptual,
}

impl SoftProofIntent {
    /// Ordered intent choices for Print preview controls.
    pub const ALL: [Self; 2] = [Self::RelativeColorimetric, Self::Perceptual];

    /// Localization key for this rendering intent.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::RelativeColorimetric => "Relative colorimetric",
            Self::Perceptual => "Perceptual",
        }
    }

    const fn to_moxcms(self) -> moxcms::RenderingIntent {
        match self {
            Self::RelativeColorimetric => moxcms::RenderingIntent::RelativeColorimetric,
            Self::Perceptual => moxcms::RenderingIntent::Perceptual,
        }
    }
}

/// Validated, bounded output ICC profile used exclusively for Print preview soft-proofing.
#[derive(Clone)]
pub(crate) struct SoftProofProfile {
    label: String,
    color_space: moxcms::DataColorSpace,
    profile: std::sync::Arc<moxcms::ColorProfile>,
}

impl SoftProofProfile {
    /// Built-in monochrome proofing target using a standard Gamma 2.2 Gray profile.
    #[must_use]
    pub(crate) fn grayscale_gamma_2_2() -> Self {
        Self {
            label: "Grayscale (2.2)".to_owned(),
            color_space: moxcms::DataColorSpace::Gray,
            profile: std::sync::Arc::new(moxcms::ColorProfile::new_gray_with_gamma(2.2)),
        }
    }

    /// Parse and validate bounded ICC profile bytes for soft-proofing.
    ///
    /// Supports RGB, CMYK, and Grayscale output profiles that pass structural
    /// bounds validation.
    pub(crate) fn from_icc_bytes(label: String, bytes: &[u8]) -> Result<Self, &'static str> {
        let Some(profile) = parse_bounded_icc_profile(bytes) else {
            return Err("invalid or oversized ICC profile");
        };
        let color_space = match profile.color_space {
            moxcms::DataColorSpace::Rgb
            | moxcms::DataColorSpace::Cmyk
            | moxcms::DataColorSpace::Gray => profile.color_space,
            _ => return Err("unsupported ICC color space"),
        };
        // Verify that both round-trip directions can be constructed before accepting.
        let _ = build_soft_proof_transforms(&profile, color_space, SoftProofIntent::default())?;
        Ok(Self {
            label,
            color_space,
            profile: std::sync::Arc::new(profile),
        })
    }

    /// Open a regular local `.icc`/`.icm` file without following a final symlink
    /// and parse it within the 10 MiB ICC ceiling.
    pub(crate) fn load_from_path(path: &std::path::Path) -> Result<Self, &'static str> {
        use std::io::Read;

        let source = crate::fs::ImageSource::open_regular(path)
            .map_err(|_| "could not open regular ICC file")?;
        let mut reader = source
            .clone_for_decode()
            .map_err(|_| "could not read ICC file")?;
        let mut bytes = Vec::new();
        let mut limited = reader
            .by_ref()
            .take((MAX_ICC_PROFILE_BYTES as u64).saturating_add(1));
        limited
            .read_to_end(&mut bytes)
            .map_err(|_| "could not read ICC file")?;
        if bytes.len() > MAX_ICC_PROFILE_BYTES {
            return Err("ICC profile exceeds 10 MiB limit");
        }
        let name = crate::prefetch::privacy_safe_file_name(path);
        Self::from_icc_bytes(name, &bytes)
    }

    /// Short display label combining filename and color space when loaded from disk.
    #[must_use]
    pub(crate) fn display_label(&self) -> String {
        let space = match self.color_space {
            moxcms::DataColorSpace::Rgb => "RGB",
            moxcms::DataColorSpace::Cmyk => "CMYK",
            moxcms::DataColorSpace::Gray => "Gray",
            _ => "ICC",
        };
        format!("{} ({space})", self.label)
    }
}

type SoftProofTransformPair = (
    std::sync::Arc<moxcms::Transform8BitExecutor>,
    std::sync::Arc<moxcms::Transform8BitExecutor>,
);

fn build_soft_proof_transforms(
    profile: &moxcms::ColorProfile,
    color_space: moxcms::DataColorSpace,
    intent: SoftProofIntent,
) -> Result<SoftProofTransformPair, &'static str> {
    let srgb = moxcms::ColorProfile::new_srgb();
    let target_layout = soft_proof_layout(color_space);
    let requested = intent.to_moxcms();
    let fallback = if requested == moxcms::RenderingIntent::Perceptual {
        moxcms::RenderingIntent::RelativeColorimetric
    } else {
        moxcms::RenderingIntent::Perceptual
    };
    let create_forward = |rendering_intent| {
        let opts = moxcms::TransformOptions {
            rendering_intent,
            ..moxcms::TransformOptions::default()
        };
        srgb.create_transform_8bit(moxcms::Layout::Rgba, profile, target_layout, opts)
    };
    let create_reverse = |rendering_intent| {
        let opts = moxcms::TransformOptions {
            rendering_intent,
            ..moxcms::TransformOptions::default()
        };
        profile.create_transform_8bit(target_layout, &srgb, moxcms::Layout::Rgba, opts)
    };
    let create_pair = |rendering_intent| {
        let forward =
            create_forward(rendering_intent).map_err(|_| "profile cannot transform from sRGB")?;
        let reverse = create_reverse(rendering_intent)
            .map_err(|_| "profile cannot transform back to sRGB")?;
        Ok((forward, reverse))
    };
    create_pair(requested).or_else(|_| create_pair(fallback))
}

const fn soft_proof_layout(space: moxcms::DataColorSpace) -> moxcms::Layout {
    match space {
        moxcms::DataColorSpace::Gray => moxcms::Layout::GrayAlpha,
        _ => moxcms::Layout::Rgba,
    }
}

const fn soft_proof_bytes_per_pixel(space: moxcms::DataColorSpace) -> usize {
    match space {
        moxcms::DataColorSpace::Gray => 2,
        _ => 4,
    }
}

/// Session-only Print preview soft-proofing configuration.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct SoftProofOptions {
    pub(crate) intent: SoftProofIntent,
    pub(crate) gamut_warning: bool,
}

/// Soft-proofed sRGB preview buffer plus measured out-of-gamut statistics.
pub(crate) struct SoftProofResult {
    pub(crate) rgba: Vec<u8>,
    pub(crate) out_of_gamut_pixels: usize,
    pub(crate) total_pixels: usize,
}

impl SoftProofResult {
    /// Percentage of pixels exceeding the gamut-shift threshold (`0.0..=100.0`).
    #[must_use]
    pub(crate) fn out_of_gamut_percent(&self) -> f32 {
        if self.total_pixels == 0 {
            return 0.0;
        }
        (self.out_of_gamut_pixels as f32 / self.total_pixels as f32) * 100.0
    }
}

/// Simulate printing straight sRGB RGBA8 pixels through `target` and back to
/// display sRGB, optionally highlighting out-of-gamut pixels.
pub(crate) fn soft_proof_srgb_rgba8(
    straight_srgb: &[u8],
    target: &SoftProofProfile,
    options: SoftProofOptions,
) -> Result<SoftProofResult, &'static str> {
    if !straight_srgb.len().is_multiple_of(4) {
        return Err("preview pixels are not packed RGBA");
    }
    let total_pixels = straight_srgb.len() / 4;
    if total_pixels == 0 {
        return Ok(SoftProofResult {
            rgba: Vec::new(),
            out_of_gamut_pixels: 0,
            total_pixels: 0,
        });
    }
    let (forward, reverse) =
        build_soft_proof_transforms(&target.profile, target.color_space, options.intent)?;

    let intermediate_len = total_pixels
        .checked_mul(soft_proof_bytes_per_pixel(target.color_space))
        .ok_or("soft-proof buffer overflow")?;
    let mut intermediate = vec![0_u8; intermediate_len];
    forward
        .transform(straight_srgb, &mut intermediate)
        .map_err(|_| "soft-proof forward transform failed")?;

    let mut proofed = vec![0_u8; straight_srgb.len()];
    reverse
        .transform(&intermediate, &mut proofed)
        .map_err(|_| "soft-proof display transform failed")?;

    let mut out_of_gamut_pixels = 0_usize;
    for (src, dst) in straight_srgb
        .as_chunks::<4>()
        .0
        .iter()
        .zip(proofed.as_chunks_mut::<4>().0.iter_mut())
    {
        // Restore original alpha (CMYK uses channel 3 for K ink).
        dst[3] = src[3];
        if src[3] == 0 {
            continue;
        }
        let max_delta = src[0]
            .abs_diff(dst[0])
            .max(src[1].abs_diff(dst[1]))
            .max(src[2].abs_diff(dst[2]));
        if max_delta >= GAMUT_WARNING_CHANNEL_THRESHOLD {
            out_of_gamut_pixels += 1;
            if options.gamut_warning {
                dst[0] = 224;
                dst[1] = 32;
                dst[2] = 208;
            }
        }
    }

    Ok(SoftProofResult {
        rgba: proofed,
        out_of_gamut_pixels,
        total_pixels,
    })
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
        assert!(!transform.accepts(WorkingColorEncoding::DISPLAY_P3_RGBA16F));
        assert_eq!(
            WorkingColorEncoding::DISPLAY_P3_RGBA16F.pixel_format(),
            WorkingPixelFormat::Rgba16Float
        );
        assert_ne!(OutputColorSpace::DisplayP3, OutputColorSpace::Srgb);
    }

    #[test]
    fn linear_srgb_and_display_p3_matrices_preserve_white_and_invert() {
        let white_p3 = super::srgb_linear_to_display_p3_linear([1.0, 1.0, 1.0]);
        for c in white_p3 {
            assert!((c - 1.0).abs() < 1e-5, "white shifted: {white_p3:?}");
        }
        let samples = [
            [1.0_f32, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.25, 0.6, 0.85],
        ];
        for srgb in samples {
            let p3 = super::srgb_linear_to_display_p3_linear(srgb);
            // Every sRGB primary lies strictly inside Display P3 (all components >= 0).
            assert!(p3.iter().all(|&c| c >= -1e-6), "out of P3: {p3:?}");
            let back = super::display_p3_linear_to_srgb_linear(p3);
            for (orig, rt) in srgb.into_iter().zip(back) {
                assert!(
                    (orig - rt).abs() < 1e-5,
                    "roundtrip mismatch: {srgb:?} -> {back:?}"
                );
            }
        }
    }

    #[test]
    fn linear_conversions_preserve_independent_d65_xyz_references() {
        // Two mutually inverse matrices can still map the wrong primaries.
        // Compare tristimulus values using the D65 matrices from CSS Color 4,
        // https://www.w3.org/TR/css-color-4/#color-conversion-code
        const SRGB: [[f64; 3]; 3] = [
            [0.412_390_799, 0.357_584_339, 0.180_480_788],
            [0.212_639_006, 0.715_168_679, 0.072_192_315],
            [0.019_330_819, 0.119_194_780, 0.950_532_152],
        ];
        const P3: [[f64; 3]; 3] = [
            [0.486_570_949, 0.265_667_693, 0.198_217_285],
            [0.228_974_564, 0.691_738_522, 0.079_286_914],
            [0.0, 0.045_113_382, 1.043_944_369],
        ];
        fn xyz(matrix: [[f64; 3]; 3], rgb: [f32; 3]) -> [f64; 3] {
            let [r, g, b] = rgb.map(f64::from);
            matrix.map(|[x, y, z]| x * r + y * g + z * b)
        }
        let decode = srgb_decode_table();
        for rgb in [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            // Mixed patches from the synthetic display fixture.
            [decode[210], decode[120], decode[35]],
            [decode[75], decode[160], decode[150]],
            [decode[207], decode[112], decode[185]],
            [decode[87], decode[146], decode[209]],
            [1.0; 3],
        ] {
            // The P3 primaries require out-of-range sRGB components. Clamping
            // them before the output transform must fail this comparison.
            for (reference, actual) in [
                (
                    xyz(SRGB, rgb),
                    xyz(P3, super::srgb_linear_to_display_p3_linear(rgb)),
                ),
                (
                    xyz(P3, rgb),
                    xyz(SRGB, super::display_p3_linear_to_srgb_linear(rgb)),
                ),
            ] {
                for (a, b) in reference.into_iter().zip(actual) {
                    assert!((a - b).abs() < 2e-7, "{rgb:?}: {reference:?} vs {actual:?}");
                }
            }
        }
    }

    #[test]
    fn neutral_ramp_matches_linear_light_before_and_after_premultiplication() {
        // Read positive binary16 values directly, independent of the upload encoder.
        fn unpack(bits: u16) -> f64 {
            assert!(bits <= 0x3c00, "expected a channel in [0, 1]");
            let exponent = i32::from(bits >> 10);
            let fraction = f64::from(bits & 1023);
            if exponent == 0 {
                fraction * 2_f64.powi(-24)
            } else {
                (1024.0 + fraction) * 2_f64.powi(exponent - 25)
            }
        }
        for alpha in [0_u8, 1, 128, 255] {
            let ramp: Vec<_> = (0..=255_u8).flat_map(|v| [v, v, v, alpha]).collect();
            let half = crate::gpu_image::premultiply_linear_rgba16f(&ramp).unwrap();
            let fallback = crate::gpu_image::premultiply_linear_rgba8(&ramp).unwrap();
            for code in 0..=255_u8 {
                let encoded = f64::from(code) / 255.0;
                let linear = if code <= 10 {
                    encoded / 12.92
                } else {
                    ((encoded + 0.055) / 1.055).powf(2.4)
                };
                let i = usize::from(code);
                assert!((f64::from(srgb_decode_table()[i]) - linear).abs() < 3e-7);
                let a = f64::from(alpha) / 255.0;
                for (channel, expected) in [linear * a, linear * a, linear * a, a]
                    .into_iter()
                    .enumerate()
                {
                    let j = i * 4 + channel;
                    let actual = unpack(u16::from_le_bytes([half[2 * j], half[2 * j + 1]]));
                    // Half a binary16 step, including the subnormal range, plus f32 rounding.
                    let tolerance = (expected / 2048.0).max(2_f64.powi(-25)) + expected * 1e-6;
                    assert!(
                        (actual - expected).abs() <= tolerance,
                        "code {code}, alpha {alpha}"
                    );
                    assert!((f64::from(fallback[j]) - expected * 255.0).abs() <= 0.5001);
                }
            }
        }
    }

    #[test]
    fn soft_proof_marks_only_the_visible_saturated_patch_for_each_intent() {
        let profile = super::SoftProofProfile::grayscale_gamma_2_2();
        let pixels = [
            128, 128, 128, 255, 255, 0, 0, 128, 255, 0, 0, 0, 255, 255, 255, 255,
        ];
        for intent in [
            super::SoftProofIntent::RelativeColorimetric,
            super::SoftProofIntent::Perceptual,
        ] {
            let proof = |gamut_warning| {
                super::soft_proof_srgb_rgba8(
                    &pixels,
                    &profile,
                    super::SoftProofOptions {
                        intent,
                        gamut_warning,
                    },
                )
                .unwrap()
            };
            let mut plain = proof(false);
            let marked = proof(true);
            assert_eq!(plain.out_of_gamut_pixels, 1);
            assert_eq!(marked.out_of_gamut_pixels, 1);
            assert!((marked.out_of_gamut_percent() - 25.0).abs() < f32::EPSILON);
            plain.rgba[4..7].copy_from_slice(&[224, 32, 208]);
            assert_eq!(marked.rgba, plain.rgba);
            assert_eq!(marked.rgba[7], 128);
            assert_eq!(marked.rgba[11], 0);
        }
    }

    #[test]
    fn soft_proof_roundtrips_srgb_flags_grayscale_gamut_and_rejects_bad_icc() {
        // sRGB through sRGB has zero out-of-gamut pixels and preserves alpha.
        let srgb_bytes = moxcms::ColorProfile::new_srgb().encode().unwrap();
        let srgb_target =
            super::SoftProofProfile::from_icc_bytes("sRGB.icc".to_owned(), &srgb_bytes).unwrap();
        assert_eq!(srgb_target.display_label(), "sRGB.icc (RGB)");
        let pixels = vec![240, 40, 20, 200, 100, 100, 100, 255];
        let same = super::soft_proof_srgb_rgba8(
            &pixels,
            &srgb_target,
            super::SoftProofOptions {
                intent: super::SoftProofIntent::RelativeColorimetric,
                gamut_warning: true,
            },
        )
        .unwrap();
        assert_eq!(same.out_of_gamut_pixels, 0);
        assert_eq!(same.rgba[3], 200);
        assert_eq!(same.rgba[7], 255);

        // Built-in Grayscale 2.2 shifts saturated red into neutral gray and marks it out-of-gamut.
        let gray_target = super::SoftProofProfile::grayscale_gamma_2_2();
        let proofed_plain = super::soft_proof_srgb_rgba8(
            &pixels,
            &gray_target,
            super::SoftProofOptions {
                intent: super::SoftProofIntent::Perceptual,
                gamut_warning: false,
            },
        )
        .unwrap();
        assert_eq!(proofed_plain.out_of_gamut_pixels, 1);
        assert!((proofed_plain.out_of_gamut_percent() - 50.0).abs() < 0.01);
        // Proofed red pixel becomes neutral (R == G == B) and keeps alpha 200.
        assert_eq!(proofed_plain.rgba[0], proofed_plain.rgba[1]);
        assert_eq!(proofed_plain.rgba[1], proofed_plain.rgba[2]);
        assert_eq!(proofed_plain.rgba[3], 200);

        // Gamut warning highlights the saturated pixel while leaving neutral gray untouched.
        let proofed_warn = super::soft_proof_srgb_rgba8(
            &pixels,
            &gray_target,
            super::SoftProofOptions {
                intent: super::SoftProofIntent::RelativeColorimetric,
                gamut_warning: true,
            },
        )
        .unwrap();
        assert_eq!(&proofed_warn.rgba[0..4], &[224, 32, 208, 200]);
        assert_eq!(proofed_warn.rgba[4], proofed_warn.rgba[5]);

        // Malformed ICC bytes fail closed cleanly.
        assert!(super::SoftProofProfile::from_icc_bytes("bad.icc".to_owned(), b"not-icc").is_err());

        // File loader reads valid local ICC profiles and rejects invalid ones.
        let dir = tempfile::tempdir().unwrap();
        let valid_path = dir.path().join("printer.icc");
        std::fs::write(&valid_path, &srgb_bytes).unwrap();
        let loaded = super::SoftProofProfile::load_from_path(&valid_path).unwrap();
        assert_eq!(loaded.display_label(), "printer.icc (RGB)");

        // Control/bidi characters and long filenames are sanitized.
        let unsafe_name = format!("bad\u{202E}{}.icc", "a".repeat(110));
        let unsafe_path = dir.path().join(&unsafe_name);
        std::fs::write(&unsafe_path, &srgb_bytes).unwrap();
        let loaded_unsafe = super::SoftProofProfile::load_from_path(&unsafe_path).unwrap();
        let label = loaded_unsafe.display_label();
        assert!(!label.contains('\u{202E}'));
        assert!(label.starts_with("bad?a"));
        assert!(label.chars().count() < 120);

        #[cfg(unix)]
        {
            let newline_path = dir.path().join("bad\ncontrol.icc");
            std::fs::write(&newline_path, &srgb_bytes).unwrap();
            let loaded_newline = super::SoftProofProfile::load_from_path(&newline_path).unwrap();
            let newline_label = loaded_newline.display_label();
            assert!(!newline_label.contains('\n'));
            assert_eq!(newline_label, "bad?control.icc (RGB)");
        }
    }

    #[test]
    fn soft_proof_falls_back_from_relative_colorimetric_to_perceptual_lut() {
        // Build a valid RGB output ICC profile containing ONLY Perceptual
        // (A2B0 / B2A0) mft2 identity LUTs so RelativeColorimetric fails in
        // moxcms unless soft-proofing falls back to Perceptual in both directions.
        let mut lut = Vec::new();
        lut.extend_from_slice(b"mft2"); // type signature
        lut.extend_from_slice(&0_u32.to_be_bytes()); // reserved
        lut.push(3); // input channels
        lut.push(3); // output channels
        lut.push(2); // grid points (2x2x2)
        lut.push(0); // padding
        // 3x3 identity matrix in s15Fixed16Number
        for &v in &[0x0001_0000_i32, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x0001_0000] {
            lut.extend_from_slice(&v.to_be_bytes());
        }
        lut.extend_from_slice(&2_u16.to_be_bytes()); // input table entries
        lut.extend_from_slice(&2_u16.to_be_bytes()); // output table entries
        // Input tables (3 * 2 u16): [0, 65535]
        for _ in 0..3 {
            lut.extend_from_slice(&0_u16.to_be_bytes());
            lut.extend_from_slice(&u16::MAX.to_be_bytes());
        }
        // CLUT (2^3 * 3 u16) mapping RGB corners directly to themselves.
        for r in [0_u16, u16::MAX] {
            for g in [0_u16, u16::MAX] {
                for b in [0_u16, u16::MAX] {
                    lut.extend_from_slice(&r.to_be_bytes());
                    lut.extend_from_slice(&g.to_be_bytes());
                    lut.extend_from_slice(&b.to_be_bytes());
                }
            }
        }
        // Output tables (3 * 2 u16): [0, 65535]
        for _ in 0..3 {
            lut.extend_from_slice(&0_u16.to_be_bytes());
            lut.extend_from_slice(&u16::MAX.to_be_bytes());
        }

        let mut icc = synthetic_icc_with_tags(&[(*b"A2B0", &lut), (*b"B2A0", &lut)]);
        // Header: version 2.4, device class = prtr (output), color space = RGB, PCS = Lab.
        icc[8..12].copy_from_slice(&0x0240_0000_u32.to_be_bytes());
        icc[12..16].copy_from_slice(b"prtr");
        icc[16..20].copy_from_slice(b"RGB ");
        icc[20..24].copy_from_slice(b"Lab ");
        icc[24..26].copy_from_slice(&2026_u16.to_be_bytes());
        icc[26..28].copy_from_slice(&1_u16.to_be_bytes());
        icc[28..30].copy_from_slice(&1_u16.to_be_bytes());
        // D50 illuminant XYZ in header bytes 68..80
        icc[68..72].copy_from_slice(&0x0000_F6D6_u32.to_be_bytes());
        icc[72..76].copy_from_slice(&0x0001_0000_u32.to_be_bytes());
        icc[76..80].copy_from_slice(&0x0000_D32D_u32.to_be_bytes());

        // Confirm moxcms itself rejects RelativeColorimetric on this profile
        // while accepting Perceptual, proving the fallback is exercised.
        let parsed = parse_bounded_icc_profile(&icc).expect("synthetic LUT ICC should parse");
        let srgb = moxcms::ColorProfile::new_srgb();
        let rel_opts = moxcms::TransformOptions {
            rendering_intent: moxcms::RenderingIntent::RelativeColorimetric,
            ..moxcms::TransformOptions::default()
        };
        assert!(
            srgb.create_transform_8bit(
                moxcms::Layout::Rgba,
                &parsed,
                moxcms::Layout::Rgba,
                rel_opts,
            )
            .is_err()
        );

        let profile =
            super::SoftProofProfile::from_icc_bytes("perceptual-only.icc".to_owned(), &icc)
                .expect("Perceptual-only LUT ICC should be accepted");
        let pixels = vec![128, 128, 128, 255];
        let result = super::soft_proof_srgb_rgba8(
            &pixels,
            &profile,
            super::SoftProofOptions {
                intent: super::SoftProofIntent::RelativeColorimetric,
                gamut_warning: false,
            },
        )
        .expect("RelativeColorimetric should fall back to Perceptual LUT");
        assert_eq!(result.rgba.len(), 4);
        assert_eq!(result.rgba[3], 255);
        let perceptual = super::soft_proof_srgb_rgba8(
            &pixels,
            &profile,
            super::SoftProofOptions {
                intent: super::SoftProofIntent::Perceptual,
                gamut_warning: false,
            },
        )
        .expect("Perceptual intent should use A2B0/B2A0 on both directions");
        assert_eq!(result.rgba, perceptual.rgba);
    }

    #[test]
    fn soft_proof_falls_back_symmetrically_and_rejects_mismatched_lut_pairs() {
        let mut lut = Vec::new();
        lut.extend_from_slice(b"mft2");
        lut.extend_from_slice(&0_u32.to_be_bytes());
        lut.push(3);
        lut.push(3);
        lut.push(2);
        lut.push(0);
        for &v in &[0x0001_0000_i32, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x0001_0000] {
            lut.extend_from_slice(&v.to_be_bytes());
        }
        lut.extend_from_slice(&2_u16.to_be_bytes());
        lut.extend_from_slice(&2_u16.to_be_bytes());
        for _ in 0..3 {
            lut.extend_from_slice(&0_u16.to_be_bytes());
            lut.extend_from_slice(&u16::MAX.to_be_bytes());
        }
        for r in [0_u16, u16::MAX] {
            for g in [0_u16, u16::MAX] {
                for b in [0_u16, u16::MAX] {
                    lut.extend_from_slice(&r.to_be_bytes());
                    lut.extend_from_slice(&g.to_be_bytes());
                    lut.extend_from_slice(&b.to_be_bytes());
                }
            }
        }
        for _ in 0..3 {
            lut.extend_from_slice(&0_u16.to_be_bytes());
            lut.extend_from_slice(&u16::MAX.to_be_bytes());
        }
        let build_icc = |tags: &[([u8; 4], &[u8])]| {
            let mut icc = synthetic_icc_with_tags(tags);
            icc[8..12].copy_from_slice(&0x0240_0000_u32.to_be_bytes());
            icc[12..16].copy_from_slice(b"prtr");
            icc[16..20].copy_from_slice(b"RGB ");
            icc[20..24].copy_from_slice(b"Lab ");
            icc[24..26].copy_from_slice(&2026_u16.to_be_bytes());
            icc[26..28].copy_from_slice(&1_u16.to_be_bytes());
            icc[28..30].copy_from_slice(&1_u16.to_be_bytes());
            icc[68..72].copy_from_slice(&0x0000_F6D6_u32.to_be_bytes());
            icc[72..76].copy_from_slice(&0x0001_0000_u32.to_be_bytes());
            icc[76..80].copy_from_slice(&0x0000_D32D_u32.to_be_bytes());
            icc
        };

        // RelativeColorimetric-only (A2B1/B2A1) profile still works when Perceptual is requested.
        let rel_only = build_icc(&[(*b"A2B1", &lut), (*b"B2A1", &lut)]);
        let profile = super::SoftProofProfile::from_icc_bytes("rel-only.icc".to_owned(), &rel_only)
            .expect("RelativeColorimetric-only LUT ICC should be accepted");
        let pixels = vec![128, 128, 128, 255];
        let rel = super::soft_proof_srgb_rgba8(
            &pixels,
            &profile,
            super::SoftProofOptions {
                intent: super::SoftProofIntent::RelativeColorimetric,
                gamut_warning: false,
            },
        )
        .expect("RelativeColorimetric should succeed");
        let perc = super::soft_proof_srgb_rgba8(
            &pixels,
            &profile,
            super::SoftProofOptions {
                intent: super::SoftProofIntent::Perceptual,
                gamut_warning: false,
            },
        )
        .expect("Perceptual should fall back symmetrically to RelativeColorimetric");
        assert_eq!(rel.rgba, perc.rgba);

        // Asymmetric (A2B1 forward + B2A0 reverse) must fail closed instead of mixing intents.
        let mismatched = build_icc(&[(*b"A2B1", &lut), (*b"B2A0", &lut)]);
        assert!(
            super::SoftProofProfile::from_icc_bytes("mismatched.icc".to_owned(), &mismatched)
                .is_err()
        );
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
