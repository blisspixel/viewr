//! Best-effort, local-only facts for the Image Information panel.

use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use crate::decode::{DecodeProof, DecodeRoute};
use crate::locale::{Language, tr};

use crc32fast::Hasher;
use flate2::read::ZlibDecoder;
use little_exif::exif_tag::ExifTag;
use little_exif::exif_tag_format::ExifTagFormat;
use little_exif::filetype::FileExtension;
use little_exif::ifd::ExifTagGroup;
use little_exif::metadata::Metadata;
use little_exif::rational::uR64;

pub(crate) const MAX_EXIF_BYTES: u64 = 2 * 1024 * 1024;
const MAX_EXIF_ALLOCATION_BYTES: usize = 2 * 1024 * 1024;
const MAX_CONTAINER_SCAN_BYTES: u64 = 64 * 1024 * 1024;
const MAX_CONTAINER_CHUNKS: usize = 4096;
const MAX_EXIF_TAGS: usize = 4096;
const MAX_IFD_DIRECTORIES: usize = 64;
const MAX_TEXT_BYTES: usize = 1024;
const PNG_RAW_PROFILE_KEYWORD: &[u8] = b"Raw profile type exif";
const MAX_PNG_RAW_PROFILE_BYTES: u64 = (MAX_EXIF_BYTES + 7) * 2 + 32;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// Useful file and camera facts. Missing or malformed metadata leaves a field
/// empty and never prevents the image itself from opening.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent presence flags intentionally avoid retaining sensitive EXIF values"
)]
pub struct ImageDetails {
    /// Encoded file size on disk.
    pub file_bytes: Option<u64>,
    /// Human-readable container/codec name.
    pub format: Option<String>,
    /// Combined camera make and model in English.
    ///
    /// Display uses `localized_camera` so the selected language owns the join.
    pub camera: Option<String>,
    /// Cleaned EXIF make for the open image. Not written to disk.
    pub(crate) camera_make: Option<String>,
    /// Cleaned EXIF model for the open image. Not written to disk.
    pub(crate) camera_model: Option<String>,
    /// Lens model.
    pub lens: Option<String>,
    /// EXIF original capture timestamp.
    pub captured_at: Option<String>,
    /// Exposure time, such as `1/125 s`.
    pub exposure: Option<String>,
    /// Aperture, such as `f/2.8`.
    pub aperture: Option<String>,
    /// ISO sensitivity, such as `ISO 400`.
    pub iso: Option<String>,
    /// Focal length, such as `50 mm`.
    pub focal_length: Option<String>,
    /// Number of supported EXIF tags inspected within the fixed parser budget.
    pub exif_tag_count: usize,
    /// Whether any location-related EXIF tags are present.
    pub has_location: bool,
    /// Whether owner, artist, or copyright EXIF fields are present.
    pub has_owner_or_author: bool,
    /// Whether camera, lens, or image-specific identifiers are present.
    pub has_device_identifier: bool,
    /// Whether a description or comment is present.
    pub has_description_or_comment: bool,
    /// Whether an editing or encoding software field is present.
    pub has_software_history: bool,
    /// Whether EXIF carries an embedded thumbnail.
    pub has_embedded_thumbnail: bool,
    /// Whether opaque maker-specific data is present.
    pub has_maker_specific_data: bool,
}

/// Static Image Information fact for one opened image.
///
/// The time is this image's measured decode, rounded to 0.1 ms. The route
/// names the sandboxed worker or this process, matching the decoder that
/// produced the pixels.
#[must_use]
pub(crate) fn local_decode_line(language: Language, proof: DecodeProof) -> String {
    let template = match proof.route {
        DecodeRoute::SandboxedWorker => {
            tr!("Decoded locally in {time} ms, in the sandboxed worker. No network.")
        }
        DecodeRoute::InProcess => {
            tr!("Decoded locally in {time} ms, in this process. No network.")
        }
    };
    let time = language
        .localize_decimal_string(&crate::decode::format_decode_milliseconds(proof.duration));
    language
        .fill(template, &[("time", time.as_str())])
        .into_string()
}

impl ImageDetails {
    /// Exposure formatted for the given language.
    #[must_use]
    pub(crate) fn localized_exposure(&self, language: Language) -> Option<String> {
        self.exposure
            .as_deref()
            .map(|s| language.localize_decimal_string(s))
    }

    /// Aperture formatted for the given language.
    #[must_use]
    pub(crate) fn localized_aperture(&self, language: Language) -> Option<String> {
        self.aperture
            .as_deref()
            .map(|s| language.localize_decimal_string(s))
    }

    /// Focal length formatted for the given language.
    #[must_use]
    pub(crate) fn localized_focal_length(&self, language: Language) -> Option<String> {
        self.focal_length
            .as_deref()
            .map(|s| language.localize_decimal_string(s))
    }

    /// Camera make and model formatted for the given language.
    ///
    /// A model that already begins with the make stays the model alone.
    /// Otherwise each language fills `{make} {model}` once.
    #[must_use]
    pub(crate) fn localized_camera(&self, language: Language) -> Option<String> {
        combined_camera(
            language,
            self.camera_make.as_deref(),
            self.camera_model.as_deref(),
        )
    }

    /// ISO sensitivity formatted for the given language.
    ///
    /// The stored fact uses the English frame. Display fills the catalog again
    /// so each language owns the sentence and the count is inserted once.
    #[must_use]
    pub(crate) fn localized_iso(&self, language: Language) -> Option<String> {
        let stored = self.iso.as_deref()?;
        let value = stored.strip_prefix("ISO ").unwrap_or(stored);
        Some(format_iso_text(value, language))
    }

    /// Read file-system and supported EXIF facts without failing the open path.
    #[must_use]
    pub fn load(path: &Path) -> Self {
        let Ok(source) = crate::fs::ImageSource::open(path) else {
            return Self {
                format: extension_format_label(path).map(str::to_owned),
                ..Self::default()
            };
        };
        Self::load_from_source(path, &source)
    }

    /// Inspect facts through the retained handle that supplied the accepted pixels.
    #[must_use]
    pub(crate) fn load_from_source(path: &Path, source: &crate::fs::ImageSource) -> Self {
        Self::load_from_source_while(path, source, || true)
    }

    /// Inspect retained facts while cooperatively stopping superseded work.
    #[must_use]
    pub(crate) fn load_from_source_while(
        path: &Path,
        source: &crate::fs::ImageSource,
        mut keep_going: impl FnMut() -> bool,
    ) -> Self {
        if !source.version_is_current_while(&mut keep_going) {
            return Self::default();
        }
        let details = Self::load_from_source_within_witness_bracket(path, source, &mut keep_going);
        if source.version_is_current_while(&mut keep_going) {
            details
        } else {
            Self::default()
        }
    }

    /// Inspect retained facts inside an outer full-content witness bracket.
    ///
    /// Callers must run a leading and trailing `source.version_is_current_while`
    /// check around the complete batch before publishing these details.
    #[must_use]
    pub(crate) fn load_from_source_within_witness_bracket(
        path: &Path,
        source: &crate::fs::ImageSource,
        mut keep_going: impl FnMut() -> bool,
    ) -> Self {
        if !source.native_version_and_path_current_while(&mut keep_going) {
            return Self::default();
        }
        let mut details = Self {
            file_bytes: source
                .clone_for_decode()
                .ok()
                .and_then(|file| file.metadata().ok())
                .map(|metadata| metadata.len()),
            format: detected_format_from_source(path, source),
            ..Self::default()
        };
        let metadata = load_bounded_metadata_from_source_while(source, false, &mut keep_going);
        if !source.native_version_and_path_current_while(&mut keep_going) {
            return Self::default();
        }
        let Some(metadata) = metadata else {
            return details;
        };

        inspect_metadata(&mut details, &metadata);
        if source.native_version_and_path_current_while(&mut keep_going) {
            details
        } else {
            Self::default()
        }
    }
}

/// Run a multi-stage auxiliary inspection inside a single leading and trailing
/// full content-witness bracket so all stages share two full witness passes
/// instead of re-hashing the accepted source before and after every stage.
pub(crate) fn run_within_witness_bracket<T>(
    source: &crate::fs::ImageSource,
    mut keep_going: impl FnMut() -> bool,
    inspect: impl FnOnce() -> T,
    fail_closed: impl FnOnce() -> T,
) -> Option<T> {
    if !keep_going() {
        return None;
    }
    if !source.version_is_current_while(&mut keep_going) {
        return if keep_going() {
            Some(fail_closed())
        } else {
            None
        };
    }
    let output = inspect();
    if !keep_going() {
        return None;
    }
    if source.version_is_current_while(&mut keep_going) {
        Some(output)
    } else if keep_going() {
        Some(fail_closed())
    } else {
        None
    }
}

fn inspect_metadata(details: &mut ImageDetails, metadata: &Metadata) {
    let mut make = None;
    let mut model = None;
    for tag in metadata.into_iter().take(MAX_EXIF_TAGS) {
        details.exif_tag_count = details.exif_tag_count.saturating_add(1);
        details.has_location |= tag.get_group() == ExifTagGroup::GPS;
        match tag {
            ExifTag::Make(value) => make = clean_text(value),
            ExifTag::Model(value) => model = clean_text(value),
            ExifTag::LensModel(value) => details.lens = clean_text(value),
            ExifTag::DateTimeOriginal(value) => {
                details.captured_at = clean_text(value).map(normalize_exif_date);
            }
            ExifTag::ExposureTime(values) => {
                details.exposure = values
                    .first()
                    .and_then(|v| format_exposure(v, Language::English));
            }
            ExifTag::FNumber(values) => {
                details.aperture = values
                    .first()
                    .and_then(rational_value)
                    .map(|value| format_aperture(value, Language::English));
            }
            ExifTag::ISO(values) => {
                details.iso = values
                    .first()
                    .copied()
                    .map(|value| format_iso(value, Language::English));
            }
            ExifTag::FocalLength(values) => {
                details.focal_length = values
                    .first()
                    .and_then(rational_value)
                    .map(|value| format_focal_length(value, Language::English));
            }
            ExifTag::OwnerName(value) | ExifTag::Artist(value) | ExifTag::Copyright(value) => {
                details.has_owner_or_author |= clean_text(value).is_some();
            }
            ExifTag::SerialNumber(value)
            | ExifTag::LensSerialNumber(value)
            | ExifTag::ImageUniqueID(value) => {
                details.has_device_identifier |= clean_text(value).is_some();
            }
            ExifTag::ImageDescription(value) => {
                details.has_description_or_comment |= clean_text(value).is_some();
            }
            ExifTag::UserComment(value) => {
                details.has_description_or_comment |= user_comment_has_text(value);
            }
            ExifTag::Software(value) => {
                details.has_software_history |= clean_text(value).is_some();
            }
            ExifTag::ThumbnailOffset(offsets, data) => {
                details.has_embedded_thumbnail |=
                    !data.is_empty() || offsets.iter().any(|offset| *offset != 0);
            }
            ExifTag::ThumbnailLength(lengths) => {
                details.has_embedded_thumbnail |= lengths.iter().any(|length| *length != 0);
            }
            ExifTag::MakerNote(value) => {
                details.has_maker_specific_data |= !value.is_empty();
            }
            _ => {}
        }
    }
    details.camera_make = make;
    details.camera_model = model;
    details.camera = details.localized_camera(Language::English);
}

fn detected_format_from_source(path: &Path, source: &crate::fs::ImageSource) -> Option<String> {
    let guessed = source
        .clone_for_decode()
        .ok()
        .map(BufReader::new)
        .map(image::ImageReader::new)
        .and_then(|reader| reader.with_guessed_format().ok())
        .and_then(|reader| reader.format());
    match guessed {
        Some(image::ImageFormat::Tiff) => raw_extension_format_label(path)
            .map(str::to_owned)
            .or_else(|| Some(format_label(image::ImageFormat::Tiff))),
        Some(format) => Some(format_label(format)),
        None => extension_format_label(path).map(str::to_owned),
    }
}

fn raw_extension_format_label(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "dng" => Some("DNG"),
        "arw" => Some("ARW"),
        "cr2" => Some("CR2"),
        "cr3" => Some("CR3"),
        "nef" => Some("NEF"),
        "rw2" => Some("RW2"),
        "orf" => Some("ORF"),
        "raf" => Some("RAF"),
        _ => None,
    }
}

fn extension_format_label(path: &Path) -> Option<&'static str> {
    if let Some(raw_label) = raw_extension_format_label(path) {
        return Some(raw_label);
    }
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "jpg" | "jpeg" => Some("JPEG"),
        "png" => Some("PNG"),
        "gif" => Some("GIF"),
        "webp" => Some("WebP"),
        "bmp" => Some("BMP"),
        "tif" | "tiff" => Some("TIFF"),
        "ico" => Some("ICO"),
        "pnm" | "pbm" | "pgm" | "ppm" | "pam" => Some("PNM"),
        "tga" => Some("TGA"),
        "qoi" => Some("QOI"),
        "dds" => Some("DDS"),
        "hdr" => Some("HDR"),
        "exr" => Some("OpenEXR"),
        "ff" | "farbfeld" => Some("farbfeld"),
        "jxl" => Some("JPEG XL"),
        "svg" => Some("SVG"),
        "avif" => Some("AVIF"),
        "heic" | "heif" | "hif" => Some("HEIF"),
        _ => None,
    }
}

/// Parse supported EXIF containers without allowing metadata payloads to grow
/// past the viewer's fixed safety budget. Malformed, unsupported, or absent
/// metadata is intentionally indistinguishable from an empty metadata set.
pub(crate) fn load_bounded_metadata(path: &Path) -> Option<Metadata> {
    let file = crate::fs::open_file_no_atime(path).ok()?;
    load_bounded_metadata_from_file(file)
}

pub(crate) fn load_bounded_metadata_from_source(
    source: &crate::fs::ImageSource,
) -> Option<Metadata> {
    load_bounded_metadata_from_source_while(source, true, || true)
}

fn load_bounded_metadata_from_source_while(
    source: &crate::fs::ImageSource,
    verify_full_witness: bool,
    mut keep_going: impl FnMut() -> bool,
) -> Option<Metadata> {
    let check = |source: &crate::fs::ImageSource, keep_going: &mut _| {
        if verify_full_witness {
            source.version_is_current_while(keep_going)
        } else {
            source.native_version_and_path_current_while(keep_going)
        }
    };
    if !check(source, &mut keep_going) {
        return None;
    }
    let metadata = load_bounded_metadata_from_file(source.clone_for_decode().ok()?);
    check(source, &mut keep_going).then_some(metadata).flatten()
}

pub(crate) fn load_bounded_metadata_from_file(file: impl Read + Seek) -> Option<Metadata> {
    let tiff = read_bounded_exif_file(file)?;
    if !validate_tiff_payload(&tiff) {
        return None;
    }
    std::panic::catch_unwind(|| Metadata::new_from_vec(&tiff, FileExtension::TIFF))
        .ok()?
        .ok()
}

#[cfg(test)]
fn read_bounded_exif(path: &Path) -> Option<Vec<u8>> {
    let file = crate::fs::open_file_no_atime(path).ok()?;
    read_bounded_exif_file(file)
}

fn read_bounded_exif_file(file: impl Read + Seek) -> Option<Vec<u8>> {
    let mut reader = BufReader::new(file);
    let mut signature = [0_u8; 12];
    let signature_len = reader.read(&mut signature).ok()?;
    reader.rewind().ok()?;

    if signature_len >= 8 && &signature[..8] == PNG_SIGNATURE {
        return read_png_exif(&mut reader);
    }
    if signature_len >= 2 && signature[..2] == [0xff, 0xd8] {
        return read_jpeg_exif(&mut reader);
    }
    if signature_len >= 12 && &signature[..4] == b"RIFF" && &signature[8..12] == b"WEBP" {
        return read_webp_exif(&mut reader);
    }
    if signature_len >= 4 && (signature[..4] == *b"II*\0" || signature[..4] == *b"MM\0*") {
        return read_tiff_metadata(&mut reader);
    }
    None
}

fn read_png_exif(reader: &mut (impl Read + Seek)) -> Option<Vec<u8>> {
    reader.seek(SeekFrom::Start(8)).ok()?;
    let mut scanned = 8_u64;
    for _ in 0..MAX_CONTAINER_CHUNKS {
        let length = u64::from(read_u32_be(reader)?);
        let mut kind = [0_u8; 4];
        reader.read_exact(&mut kind).ok()?;
        add_scanned(&mut scanned, length.checked_add(12)?)?;
        if &kind == b"eXIf" {
            if length > MAX_EXIF_BYTES {
                return None;
            }
            let payload = read_exact_vec(reader, length)?;
            let expected_crc = read_u32_be(reader)?;
            if png_crc_matches(kind, &payload, expected_crc) {
                return normalize_tiff_payload(payload);
            }
            continue;
        }
        if matches!(&kind, b"tEXt" | b"zTXt" | b"iTXt") && length <= MAX_PNG_RAW_PROFILE_BYTES {
            let payload = read_exact_vec(reader, length)?;
            let expected_crc = read_u32_be(reader)?;
            if png_crc_matches(kind, &payload, expected_crc) && png_text_has_exif_keyword(&payload)
            {
                return read_png_text_exif(kind, &payload);
            }
            continue;
        }
        let skip = length.checked_add(4)?;
        reader
            .seek(SeekFrom::Current(i64::try_from(skip).ok()?))
            .ok()?;
        if &kind == b"IEND" {
            return None;
        }
    }
    None
}

fn png_text_has_exif_keyword(payload: &[u8]) -> bool {
    payload
        .iter()
        .position(|byte| *byte == 0)
        .and_then(|keyword_end| payload.get(..keyword_end))
        == Some(PNG_RAW_PROFILE_KEYWORD)
}

fn read_png_text_exif(kind: [u8; 4], payload: &[u8]) -> Option<Vec<u8>> {
    let keyword_end = payload.iter().position(|byte| *byte == 0)?;
    if payload.get(..keyword_end)? != PNG_RAW_PROFILE_KEYWORD {
        return None;
    }
    let text = match &kind {
        b"tEXt" => payload.get(keyword_end.checked_add(1)?..)?.to_vec(),
        b"zTXt" => {
            let method = *payload.get(keyword_end.checked_add(1)?)?;
            if method != 0 {
                return None;
            }
            inflate_png_text(payload.get(keyword_end.checked_add(2)?..)?)?
        }
        b"iTXt" => read_itxt_data(payload, keyword_end)?,
        _ => return None,
    };
    decode_png_raw_profile(&text)
}

fn read_itxt_data(payload: &[u8], keyword_end: usize) -> Option<Vec<u8>> {
    let control_start = keyword_end.checked_add(1)?;
    let compression_flag = *payload.get(control_start)?;
    let compression_method = *payload.get(control_start.checked_add(1)?)?;
    if !matches!(compression_flag, 0 | 1) || compression_method != 0 {
        return None;
    }

    let language_start = control_start.checked_add(2)?;
    let language_end = find_nul(payload, language_start)?;
    let translated_start = language_end.checked_add(1)?;
    let translated_end = find_nul(payload, translated_start)?;
    let text = payload.get(translated_end.checked_add(1)?..)?;
    if compression_flag == 0 {
        if u64::try_from(text.len()).ok()? > MAX_PNG_RAW_PROFILE_BYTES {
            return None;
        }
        Some(text.to_vec())
    } else {
        inflate_png_text(text)
    }
}

fn find_nul(bytes: &[u8], start: usize) -> Option<usize> {
    bytes
        .get(start..)?
        .iter()
        .position(|byte| *byte == 0)
        .and_then(|offset| start.checked_add(offset))
}

fn inflate_png_text(compressed: &[u8]) -> Option<Vec<u8>> {
    let mut output = Vec::new();
    let output_limit = MAX_PNG_RAW_PROFILE_BYTES.checked_add(1)?;
    ZlibDecoder::new(compressed)
        .take(output_limit)
        .read_to_end(&mut output)
        .ok()?;
    (u64::try_from(output.len()).ok()? <= MAX_PNG_RAW_PROFILE_BYTES).then_some(output)
}

fn decode_png_raw_profile(encoded: &[u8]) -> Option<Vec<u8>> {
    let encoded = encoded.strip_prefix(b"\nexif\n")?;
    let size_end = encoded.iter().position(|byte| *byte == b'\n')?;
    if size_end == 0 || size_end > 8 {
        return None;
    }
    let size_text = std::str::from_utf8(encoded.get(..size_end)?).ok()?.trim();
    if size_text.is_empty() || !size_text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let declared_size = size_text.parse::<u64>().ok()?;
    if declared_size == 0 || declared_size > MAX_EXIF_BYTES.checked_add(7)? {
        return None;
    }

    let capacity = usize::try_from(declared_size).ok()?;
    let mut decoded = Vec::new();
    decoded.try_reserve_exact(capacity).ok()?;
    let mut high_nibble = None;
    for byte in encoded.get(size_end.checked_add(1)?..)? {
        if byte.is_ascii_whitespace() {
            continue;
        }
        let nibble = hex_nibble(*byte)?;
        if let Some(high) = high_nibble.take() {
            if decoded.len() == capacity {
                return None;
            }
            decoded.push((high << 4) | nibble);
        } else {
            high_nibble = Some(nibble);
        }
    }
    if high_nibble.is_some() || decoded.len() != capacity {
        return None;
    }
    if decoded.pop() != Some(0) {
        return None;
    }
    normalize_tiff_payload(decoded)
}

const fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn png_crc_matches(kind: [u8; 4], payload: &[u8], expected: u32) -> bool {
    let mut hasher = Hasher::new();
    hasher.update(&kind);
    hasher.update(payload);
    hasher.finalize() == expected
}

fn read_jpeg_exif(reader: &mut (impl Read + Seek)) -> Option<Vec<u8>> {
    reader.seek(SeekFrom::Start(2)).ok()?;
    let mut scanned = 2_u64;
    for _ in 0..MAX_CONTAINER_CHUNKS {
        let mut marker_prefix = [0_u8; 1];
        reader.read_exact(&mut marker_prefix).ok()?;
        add_scanned(&mut scanned, 1)?;
        while marker_prefix[0] != 0xff {
            reader.read_exact(&mut marker_prefix).ok()?;
            add_scanned(&mut scanned, 1)?;
        }
        let mut marker = [0_u8; 1];
        reader.read_exact(&mut marker).ok()?;
        add_scanned(&mut scanned, 1)?;
        while marker[0] == 0xff {
            reader.read_exact(&mut marker).ok()?;
            add_scanned(&mut scanned, 1)?;
        }
        if matches!(marker[0], 0xd9 | 0xda) {
            return None;
        }
        if matches!(marker[0], 0x01 | 0xd0..=0xd8) {
            continue;
        }
        let segment_length = usize::from(read_u16_be(reader)?);
        add_scanned(&mut scanned, 2)?;
        let payload_length = segment_length.checked_sub(2)?;
        add_scanned(&mut scanned, u64::try_from(payload_length).ok()?)?;
        if marker[0] == 0xe1 {
            let payload = read_exact_vec(reader, u64::try_from(payload_length).ok()?)?;
            if payload.starts_with(b"Exif\0\0") {
                return normalize_tiff_payload(payload);
            }
        } else {
            reader
                .seek(SeekFrom::Current(i64::try_from(payload_length).ok()?))
                .ok()?;
        }
    }
    None
}

fn read_webp_exif(reader: &mut (impl Read + Seek)) -> Option<Vec<u8>> {
    reader.seek(SeekFrom::Start(12)).ok()?;
    let mut scanned = 12_u64;
    for _ in 0..MAX_CONTAINER_CHUNKS {
        let mut kind = [0_u8; 4];
        reader.read_exact(&mut kind).ok()?;
        let length = u64::from(read_u32_le(reader)?);
        let padded = length.checked_add(length % 2)?;
        add_scanned(&mut scanned, padded.checked_add(8)?)?;
        if &kind == b"EXIF" {
            if length > MAX_EXIF_BYTES {
                return None;
            }
            let payload = read_exact_vec(reader, length)?;
            return normalize_tiff_payload(payload);
        }
        reader
            .seek(SeekFrom::Current(i64::try_from(padded).ok()?))
            .ok()?;
    }
    None
}

fn read_exact_vec(reader: &mut impl Read, length: u64) -> Option<Vec<u8>> {
    let length = usize::try_from(length).ok()?;
    let mut payload = Vec::new();
    payload.try_reserve_exact(length).ok()?;
    payload.resize(length, 0);
    reader.read_exact(&mut payload).ok()?;
    Some(payload)
}

fn add_scanned(scanned: &mut u64, bytes: u64) -> Option<()> {
    *scanned = scanned.checked_add(bytes)?;
    (*scanned <= MAX_CONTAINER_SCAN_BYTES).then_some(())
}

fn read_tiff_metadata(reader: &mut (impl Read + Seek)) -> Option<Vec<u8>> {
    let file_len = reader.seek(SeekFrom::End(0)).ok()?;
    let header = read_tiff_range(reader, file_len, 0, 8)?;
    let endian = match header.get(..2)? {
        b"II" => TiffEndian::Little,
        b"MM" => TiffEndian::Big,
        _ => return None,
    };
    if endian.read_u16(header.get(2..4)?) != Some(42) {
        return None;
    }
    let first_ifd = endian.read_u32(header.get(4..8)?)?;
    if first_ifd == 0 {
        return None;
    }

    let mut pending = vec![first_ifd];
    let mut visited = std::collections::HashSet::new();
    let mut directories = Vec::new();
    let mut total_tags = 0_usize;
    let mut allocation_bytes = 0_usize;
    while let Some(old_offset) = pending.pop() {
        if old_offset == 0 {
            continue;
        }
        if !visited.insert(old_offset) || visited.len() > MAX_IFD_DIRECTORIES {
            return None;
        }
        let count_bytes = read_tiff_range(reader, file_len, u64::from(old_offset), 2)?;
        let entry_count = usize::from(endian.read_u16(&count_bytes)?);
        total_tags = total_tags.checked_add(entry_count)?;
        if total_tags > MAX_EXIF_TAGS {
            return None;
        }
        let directory_len = entry_count.checked_mul(12)?.checked_add(6)?;
        let directory = read_tiff_range(reader, file_len, u64::from(old_offset), directory_len)?;
        let entries_end = 2_usize.checked_add(entry_count.checked_mul(12)?)?;
        let mut entries = Vec::new();
        entries.try_reserve_exact(entry_count).ok()?;
        for raw in directory.get(2..entries_end)?.as_chunks::<12>().0 {
            let tag = endian.read_u16(raw)?;
            if is_tiff_pixel_data_tag(tag) {
                continue;
            }
            let format = endian.read_u16(raw.get(2..)?)?;
            let components = endian.read_u32(raw.get(4..)?)?;
            let value_bytes =
                tiff_component_bytes(format)?.checked_mul(usize::try_from(components).ok()?)?;
            let peak_bytes = value_bytes.checked_mul(3)?;
            allocation_bytes = allocation_bytes.checked_add(peak_bytes)?;
            if allocation_bytes > MAX_EXIF_ALLOCATION_BYTES {
                return None;
            }
            let value_field: [u8; 4] = raw.get(8..12)?.try_into().ok()?;
            let value = if matches!(tag, 0x8769 | 0x8825 | 0xa005) {
                if format != 4 || components != 1 || value_bytes != 4 {
                    return None;
                }
                let target = endian.read_u32(&value_field)?;
                if target == 0 {
                    return None;
                }
                pending.push(target);
                TiffSourceValue::Directory(target)
            } else if value_bytes > 4 {
                let source_offset = endian.read_u32(&value_field)?;
                let data =
                    read_tiff_range(reader, file_len, u64::from(source_offset), value_bytes)?;
                TiffSourceValue::External(data)
            } else {
                TiffSourceValue::Inline(value_field)
            };
            entries.push(TiffSourceEntry {
                tag,
                format,
                components,
                value,
            });
        }
        let next_ifd = endian.read_u32(directory.get(entries_end..entries_end.checked_add(4)?)?)?;
        if next_ifd != 0 {
            pending.push(next_ifd);
        }
        directories.push(TiffSourceDirectory {
            old_offset,
            entries,
            next_ifd,
        });
    }
    compact_tiff_metadata(endian, first_ifd, &directories)
}

struct TiffSourceEntry {
    tag: u16,
    format: u16,
    components: u32,
    value: TiffSourceValue,
}

enum TiffSourceValue {
    Inline([u8; 4]),
    External(Vec<u8>),
    Directory(u32),
}

struct TiffSourceDirectory {
    old_offset: u32,
    entries: Vec<TiffSourceEntry>,
    next_ifd: u32,
}

fn read_tiff_range(
    reader: &mut (impl Read + Seek),
    file_len: u64,
    offset: u64,
    length: usize,
) -> Option<Vec<u8>> {
    let length_u64 = u64::try_from(length).ok()?;
    if offset.checked_add(length_u64)? > file_len {
        return None;
    }
    reader.seek(SeekFrom::Start(offset)).ok()?;
    read_exact_vec(reader, length_u64)
}

const fn is_tiff_pixel_data_tag(tag: u16) -> bool {
    matches!(
        tag,
        0x0111 | 0x0117 | 0x0120 | 0x0121 | 0x0144 | 0x0145 | 0x014a | 0x0201 | 0x0202
    )
}

fn compact_tiff_metadata(
    endian: TiffEndian,
    first_ifd: u32,
    directories: &[TiffSourceDirectory],
) -> Option<Vec<u8>> {
    let mut directory_offsets = std::collections::HashMap::new();
    let mut output_len = 8_usize;
    for directory in directories {
        let new_offset = u32::try_from(output_len).ok()?;
        if directory_offsets
            .insert(directory.old_offset, new_offset)
            .is_some()
        {
            return None;
        }
        output_len = output_len
            .checked_add(2)?
            .checked_add(directory.entries.len().checked_mul(12)?)?
            .checked_add(4)?;
    }

    let mut external_offsets = Vec::new();
    external_offsets.try_reserve_exact(directories.len()).ok()?;
    for directory in directories {
        let mut offsets = Vec::new();
        offsets.try_reserve_exact(directory.entries.len()).ok()?;
        for entry in &directory.entries {
            if let TiffSourceValue::External(data) = &entry.value {
                output_len = output_len.checked_add(output_len % 2)?;
                let offset = u32::try_from(output_len).ok()?;
                output_len = output_len.checked_add(data.len())?;
                offsets.push(Some(offset));
            } else {
                offsets.push(None);
            }
        }
        external_offsets.push(offsets);
    }
    if u64::try_from(output_len).ok()? > MAX_EXIF_BYTES {
        return None;
    }

    let mut output = vec![0_u8; output_len];
    output[..2].copy_from_slice(match endian {
        TiffEndian::Little => b"II",
        TiffEndian::Big => b"MM",
    });
    output[2..4].copy_from_slice(&endian.u16_bytes(42));
    let compact_first = *directory_offsets.get(&first_ifd)?;
    output[4..8].copy_from_slice(&endian.u32_bytes(compact_first));

    for (directory_index, directory) in directories.iter().enumerate() {
        let start = usize::try_from(*directory_offsets.get(&directory.old_offset)?).ok()?;
        let entry_count = u16::try_from(directory.entries.len()).ok()?;
        output
            .get_mut(start..start.checked_add(2)?)?
            .copy_from_slice(&endian.u16_bytes(entry_count));
        let mut cursor = start.checked_add(2)?;
        for (entry_index, entry) in directory.entries.iter().enumerate() {
            let entry_end = cursor.checked_add(12)?;
            let target = output.get_mut(cursor..entry_end)?;
            target[..2].copy_from_slice(&endian.u16_bytes(entry.tag));
            target[2..4].copy_from_slice(&endian.u16_bytes(entry.format));
            target[4..8].copy_from_slice(&endian.u32_bytes(entry.components));
            match &entry.value {
                TiffSourceValue::Inline(value) => target[8..12].copy_from_slice(value),
                TiffSourceValue::Directory(old_target) => {
                    let new_target = *directory_offsets.get(old_target)?;
                    target[8..12].copy_from_slice(&endian.u32_bytes(new_target));
                }
                TiffSourceValue::External(data) => {
                    let data_offset = *external_offsets.get(directory_index)?.get(entry_index)?;
                    let data_offset = data_offset?;
                    target[8..12].copy_from_slice(&endian.u32_bytes(data_offset));
                    let data_start = usize::try_from(data_offset).ok()?;
                    output
                        .get_mut(data_start..data_start.checked_add(data.len())?)?
                        .copy_from_slice(data);
                }
            }
            cursor = entry_end;
        }
        let compact_next = if directory.next_ifd == 0 {
            0
        } else {
            *directory_offsets.get(&directory.next_ifd)?
        };
        output
            .get_mut(cursor..cursor.checked_add(4)?)?
            .copy_from_slice(&endian.u32_bytes(compact_next));
    }
    validate_tiff_payload(&output).then_some(output)
}

fn normalize_tiff_payload(mut payload: Vec<u8>) -> Option<Vec<u8>> {
    if payload.starts_with(b"Exif\0\0") {
        payload.drain(..6);
    }
    (u64::try_from(payload.len()).ok()? <= MAX_EXIF_BYTES
        && (payload.starts_with(b"II*\0") || payload.starts_with(b"MM\0*")))
    .then_some(payload)
}

#[derive(Clone, Copy)]
enum TiffEndian {
    Little,
    Big,
}

impl TiffEndian {
    fn read_u16(self, bytes: &[u8]) -> Option<u16> {
        let bytes: [u8; 2] = bytes.get(..2)?.try_into().ok()?;
        Some(match self {
            Self::Little => u16::from_le_bytes(bytes),
            Self::Big => u16::from_be_bytes(bytes),
        })
    }

    fn read_u32(self, bytes: &[u8]) -> Option<u32> {
        let bytes: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
        Some(match self {
            Self::Little => u32::from_le_bytes(bytes),
            Self::Big => u32::from_be_bytes(bytes),
        })
    }

    const fn u16_bytes(self, value: u16) -> [u8; 2] {
        match self {
            Self::Little => value.to_le_bytes(),
            Self::Big => value.to_be_bytes(),
        }
    }

    const fn u32_bytes(self, value: u32) -> [u8; 4] {
        match self {
            Self::Little => value.to_le_bytes(),
            Self::Big => value.to_be_bytes(),
        }
    }
}

/// Validate every allocation-driving TIFF field before handing the payload to
/// `little_exif`. A bounded input alone is insufficient because a four-byte
/// component count or cyclic IFD pointer can otherwise request unbounded work.
fn validate_tiff_payload(payload: &[u8]) -> bool {
    let Some(byte_order) = payload.get(..2) else {
        return false;
    };
    let endian = match byte_order {
        b"II" => TiffEndian::Little,
        b"MM" => TiffEndian::Big,
        _ => return false,
    };
    if endian.read_u16(payload.get(2..4).unwrap_or_default()) != Some(42) {
        return false;
    }
    let Some(first_ifd) = endian.read_u32(payload.get(4..8).unwrap_or_default()) else {
        return false;
    };
    if first_ifd == 0 {
        return false;
    }

    let mut validation = TiffValidation::new(first_ifd);
    while let Some((ifd_offset, group, generic_ifd_nr)) = validation.pending.pop() {
        if ifd_offset == 0 {
            continue;
        }
        if !validation.visited.insert(ifd_offset)
            || validation.visited.len() > MAX_IFD_DIRECTORIES
            || !validate_tiff_directory(
                payload,
                endian,
                ifd_offset,
                group,
                generic_ifd_nr,
                &mut validation,
            )
        {
            return false;
        }
    }
    true
}

struct TiffValidation {
    pending: Vec<(u32, ExifTagGroup, u32)>,
    visited: std::collections::HashSet<u32>,
    seen_ifd_keys: std::collections::HashSet<(u32, u8)>,
    total_tags: usize,
    allocation_bytes: usize,
}

impl TiffValidation {
    fn new(first_ifd: u32) -> Self {
        let mut seen_ifd_keys = std::collections::HashSet::new();
        seen_ifd_keys.insert((0, ifd_group_key(ExifTagGroup::GENERIC)));
        Self {
            pending: vec![(first_ifd, ExifTagGroup::GENERIC, 0)],
            visited: std::collections::HashSet::new(),
            seen_ifd_keys,
            total_tags: 0,
            allocation_bytes: 0,
        }
    }

    fn record_ifd_key(&mut self, generic_ifd_nr: u32, group: ExifTagGroup) -> bool {
        self.seen_ifd_keys
            .insert((generic_ifd_nr, ifd_group_key(group)))
    }

    fn add_tags(&mut self, count: usize) -> bool {
        self.total_tags = self.total_tags.saturating_add(count);
        self.total_tags <= MAX_EXIF_TAGS
    }

    fn add_allocation(&mut self, bytes: usize) -> bool {
        self.allocation_bytes = self.allocation_bytes.saturating_add(bytes);
        self.allocation_bytes <= MAX_EXIF_ALLOCATION_BYTES
    }
}

const fn ifd_group_key(group: ExifTagGroup) -> u8 {
    match group {
        ExifTagGroup::GENERIC => 0,
        ExifTagGroup::EXIF => 1,
        ExifTagGroup::GPS => 2,
        ExifTagGroup::INTEROP => 3,
    }
}

#[derive(Default)]
struct TiffExternalData {
    strip_offsets: Option<Vec<u32>>,
    strip_byte_counts: Option<Vec<u32>>,
    thumbnail_offset: Option<u32>,
    thumbnail_length: Option<u32>,
}

fn validate_tiff_directory(
    payload: &[u8],
    endian: TiffEndian,
    ifd_offset: u32,
    group: ExifTagGroup,
    generic_ifd_nr: u32,
    validation: &mut TiffValidation,
) -> bool {
    let Ok(ifd_start) = usize::try_from(ifd_offset) else {
        return false;
    };
    let Some(entry_count) = endian.read_u16(payload.get(ifd_start..).unwrap_or_default()) else {
        return false;
    };
    let entry_count = usize::from(entry_count);
    if !validation.add_tags(entry_count) {
        return false;
    }
    let Some(entries_start) = ifd_start.checked_add(2) else {
        return false;
    };
    let Some(entries_end) = entry_count
        .checked_mul(12)
        .and_then(|bytes| entries_start.checked_add(bytes))
    else {
        return false;
    };
    let Some(next_end) = entries_end.checked_add(4) else {
        return false;
    };
    if next_end > payload.len() {
        return false;
    }

    let mut external = TiffExternalData::default();
    for entry in payload[entries_start..entries_end].as_chunks::<12>().0 {
        if !validate_tiff_entry(
            payload,
            endian,
            entry,
            group,
            generic_ifd_nr,
            validation,
            &mut external,
        ) {
            return false;
        }
    }
    if !validate_tiff_external_references(payload, &external, validation) {
        return false;
    }
    let Some(next_ifd) = endian.read_u32(&payload[entries_end..next_end]) else {
        return false;
    };
    if next_ifd != 0 && group == ExifTagGroup::GENERIC {
        let Some(next_nr) = generic_ifd_nr.checked_add(1) else {
            return false;
        };
        if !validation.record_ifd_key(next_nr, ExifTagGroup::GENERIC) {
            return false;
        }
        validation
            .pending
            .push((next_ifd, ExifTagGroup::GENERIC, next_nr));
    }
    true
}

fn validate_tiff_entry(
    payload: &[u8],
    endian: TiffEndian,
    entry: &[u8],
    group: ExifTagGroup,
    generic_ifd_nr: u32,
    validation: &mut TiffValidation,
    external: &mut TiffExternalData,
) -> bool {
    let (Some(tag), Some(format), Some(components)) = (
        endian.read_u16(entry),
        endian.read_u16(&entry[2..]),
        endian.read_u32(&entry[4..]),
    ) else {
        return false;
    };
    let Some(value_bytes) = tiff_component_bytes(format).and_then(|component_bytes| {
        usize::try_from(components)
            .ok()
            .and_then(|count| count.checked_mul(component_bytes))
    }) else {
        return false;
    };
    if !value_bytes
        .checked_mul(3)
        .is_some_and(|peak| validation.add_allocation(peak))
    {
        return false;
    }

    let value_field = &entry[8..12];
    if value_bytes > 4 && !tiff_external_range_exists(payload, endian, value_field, value_bytes) {
        return false;
    }
    if matches!(tag, 0x8769 | 0x8825 | 0xa005) {
        if format != 4 || components != 1 || value_bytes != 4 {
            return false;
        }
        let Some(offset) = endian.read_u32(value_field).filter(|offset| *offset != 0) else {
            return false;
        };
        let sub_group = match tag {
            0x8769 => ExifTagGroup::EXIF,
            0x8825 => ExifTagGroup::GPS,
            0xa005 => ExifTagGroup::INTEROP,
            _ => unreachable!(),
        };
        // Reject duplicate sub-IFD pointers for the same (generic_ifd_nr, group)
        // before little_exif::Metadata::sort_data() can abort on a duplicate key.
        if !validation.record_ifd_key(generic_ifd_nr, sub_group) {
            return false;
        }
        validation.pending.push((offset, sub_group, generic_ifd_nr));
    }
    if !validate_little_exif_format_exceptions(
        payload,
        endian,
        tag,
        group,
        format,
        components,
        value_field,
        value_bytes,
    ) {
        return false;
    }

    if matches!(tag, 0x0111 | 0x0117 | 0x0201 | 0x0202) && group != ExifTagGroup::GENERIC {
        return false;
    }
    let values = || {
        tiff_u32_values(
            payload,
            endian,
            format,
            components,
            value_field,
            value_bytes,
        )
    };
    match tag {
        0x0111 => external.strip_offsets = values(),
        0x0117 => external.strip_byte_counts = values(),
        0x0201 => {
            external.thumbnail_offset = values().and_then(|values| single_tiff_value(&values));
        }
        0x0202 => {
            external.thumbnail_length = values().and_then(|values| single_tiff_value(&values));
        }
        _ => return true,
    }
    match tag {
        0x0111 => external.strip_offsets.is_some(),
        0x0117 => external.strip_byte_counts.is_some(),
        0x0201 => external.thumbnail_offset.is_some(),
        0x0202 => external.thumbnail_length.is_some(),
        _ => true,
    }
}

fn single_tiff_value(values: &[u32]) -> Option<u32> {
    (values.len() == 1).then(|| values[0])
}

/// Guard against `little_exif` panic paths in `decode_tag_with_format_exceptions`:
/// - An `INT8U` tag stored as `INT16U` asserts every value fits in `u8`.
/// - `GPSAltitudeRef` (`0x0005` in GPS IFD) stored as `STRING` indexes `raw_data[0]`.
#[allow(clippy::too_many_arguments)]
fn validate_little_exif_format_exceptions(
    payload: &[u8],
    endian: TiffEndian,
    tag: u16,
    group: ExifTagGroup,
    format: u16,
    components: u32,
    value_field: &[u8],
    value_bytes: usize,
) -> bool {
    let Ok(known_tag) = ExifTag::from_u16(tag, &group) else {
        return true;
    };
    if known_tag.format() == ExifTagFormat::INT8U {
        if format == 2 && group == ExifTagGroup::GPS && tag == 0x0005 && components == 0 {
            return false;
        }
        if format == 3 {
            let Some(raw) = tiff_value_slice(payload, endian, value_field, value_bytes) else {
                return false;
            };
            for chunk in raw.as_chunks::<2>().0 {
                let Some(value) = endian.read_u16(chunk) else {
                    return false;
                };
                if value > u16::from(u8::MAX) {
                    return false;
                }
            }
        }
    }
    true
}

fn tiff_value_slice<'a>(
    payload: &'a [u8],
    endian: TiffEndian,
    value_field: &'a [u8],
    value_bytes: usize,
) -> Option<&'a [u8]> {
    if value_bytes <= 4 {
        value_field.get(..value_bytes)
    } else {
        let offset = usize::try_from(endian.read_u32(value_field)?).ok()?;
        let end = offset.checked_add(value_bytes)?;
        payload.get(offset..end)
    }
}

fn tiff_external_range_exists(
    payload: &[u8],
    endian: TiffEndian,
    value_field: &[u8],
    value_bytes: usize,
) -> bool {
    endian
        .read_u32(value_field)
        .and_then(|offset| usize::try_from(offset).ok())
        .and_then(|offset| offset.checked_add(value_bytes))
        .is_some_and(|end| end <= payload.len())
}

fn validate_tiff_external_references(
    payload: &[u8],
    external: &TiffExternalData,
    validation: &mut TiffValidation,
) -> bool {
    match (&external.strip_offsets, &external.strip_byte_counts) {
        (Some(offsets), Some(counts)) if offsets.len() == counts.len() => {
            if !validate_external_tiff_data(
                payload,
                offsets.iter().copied().zip(counts.iter().copied()),
                validation,
            ) {
                return false;
            }
        }
        (None, None) => {}
        _ => return false,
    }
    match (external.thumbnail_offset, external.thumbnail_length) {
        (Some(offset), Some(length)) => {
            if !validate_external_tiff_data(payload, std::iter::once((offset, length)), validation)
            {
                return false;
            }
        }
        (None, None) => {}
        _ => return false,
    }
    true
}

const fn tiff_component_bytes(format: u16) -> Option<usize> {
    match format {
        1 | 2 | 6 | 7 => Some(1),
        3 | 8 => Some(2),
        4 | 9 | 11 => Some(4),
        5 | 10 | 12 => Some(8),
        _ => None,
    }
}

fn tiff_u32_values(
    payload: &[u8],
    endian: TiffEndian,
    format: u16,
    components: u32,
    value_field: &[u8],
    value_bytes: usize,
) -> Option<Vec<u32>> {
    if !matches!(format, 3 | 4) || value_bytes == 0 {
        return None;
    }
    let data = if value_bytes <= 4 {
        value_field.get(..value_bytes)?
    } else {
        let offset = usize::try_from(endian.read_u32(value_field)?).ok()?;
        payload.get(offset..offset.checked_add(value_bytes)?)?
    };
    let component_count = usize::try_from(components).ok()?;
    let mut values = Vec::new();
    values.try_reserve_exact(component_count).ok()?;
    if format == 3 {
        for bytes in data.as_chunks::<2>().0 {
            values.push(u32::from(endian.read_u16(bytes)?));
        }
    } else {
        for bytes in data.as_chunks::<4>().0 {
            values.push(endian.read_u32(bytes)?);
        }
    }
    (values.len() == component_count).then_some(values)
}

fn validate_external_tiff_data(
    payload: &[u8],
    regions: impl Iterator<Item = (u32, u32)>,
    validation: &mut TiffValidation,
) -> bool {
    for (offset, length) in regions {
        let (Ok(offset), Ok(length)) = (usize::try_from(offset), usize::try_from(length)) else {
            return false;
        };
        if offset
            .checked_add(length)
            .is_none_or(|end| end > payload.len())
        {
            return false;
        }
        if !validation.add_allocation(length) {
            return false;
        }
    }
    true
}

fn read_u16_be(reader: &mut impl Read) -> Option<u16> {
    let mut bytes = [0_u8; 2];
    reader.read_exact(&mut bytes).ok()?;
    Some(u16::from_be_bytes(bytes))
}

fn read_u32_be(reader: &mut impl Read) -> Option<u32> {
    let mut bytes = [0_u8; 4];
    reader.read_exact(&mut bytes).ok()?;
    Some(u32::from_be_bytes(bytes))
}

fn read_u32_le(reader: &mut impl Read) -> Option<u32> {
    let mut bytes = [0_u8; 4];
    reader.read_exact(&mut bytes).ok()?;
    Some(u32::from_le_bytes(bytes))
}

/// Whether any packed RGBA8 pixel stores an alpha byte below opaque.
///
/// Image Information uses this for the current decoded buffer. A trailing
/// partial pixel is ignored; callers pass a length that matches the dimensions.
#[must_use]
pub(crate) fn rgba_has_transparency(rgba: &[u8]) -> bool {
    let pixels = rgba.as_chunks::<4>().0;
    let (blocks, tail) = pixels.as_chunks::<16>();
    for block in blocks {
        let mut alpha_and = 255_u8;
        for pixel in block {
            alpha_and &= pixel[3];
        }
        if alpha_and < 255 {
            return true;
        }
    }
    tail.iter().any(|pixel| pixel[3] < 255)
}

const FILE_SIZE_BYTES: &str = "{count} B";
const FILE_SIZE_KIB: &str = "{count} KiB";
const FILE_SIZE_MIB: &str = "{count} MiB";
const FILE_SIZE_GIB: &str = "{count} GiB";

/// Format bytes using compact binary units and the active language's decimal separator.
///
/// Each language owns the frame. `B`, `KiB`, `MiB`, and `GiB` stay the unit
/// abbreviations. The count is inserted once and is not translated again.
#[must_use]
pub(crate) fn format_file_size(bytes: u64, language: Language) -> String {
    const _: () = crate::locale::assert_cataloged(FILE_SIZE_BYTES);
    const _: () = crate::locale::assert_cataloged(FILE_SIZE_KIB);
    const _: () = crate::locale::assert_cataloged(FILE_SIZE_MIB);
    const _: () = crate::locale::assert_cataloged(FILE_SIZE_GIB);
    const KIB: u64 = 1024;
    const MIB: u64 = KIB * 1024;
    const GIB: u64 = MIB * 1024;
    let (template, count) = if bytes >= GIB {
        (
            FILE_SIZE_GIB,
            language.format_decimal(bytes as f64 / GIB as f64, 2),
        )
    } else if bytes >= MIB {
        (
            FILE_SIZE_MIB,
            language.format_decimal(bytes as f64 / MIB as f64, 1),
        )
    } else if bytes >= KIB {
        (
            FILE_SIZE_KIB,
            language.format_decimal(bytes as f64 / KIB as f64, 1),
        )
    } else {
        (FILE_SIZE_BYTES, bytes.to_string())
    };
    language
        .fill(template, &[("count", count.as_str())])
        .into_string()
}

const FIXED_RATIO: &str = "{width}:{height}";

/// Join the two halves of a ratio once.
///
/// The colon stays in every language. A brace inside either half stays literal.
#[must_use]
pub(crate) fn fixed_ratio_text(language: Language, width: &str, height: &str) -> String {
    const _: () = crate::locale::assert_cataloged(FIXED_RATIO);
    language
        .fill(FIXED_RATIO, &[("width", width), ("height", height)])
        .into_string()
}

/// Reduced pixel aspect string in the selected language, such as `3:2`.
#[must_use]
pub(crate) fn localized_aspect_ratio(
    language: Language,
    width: u32,
    height: u32,
) -> Option<String> {
    if width == 0 || height == 0 {
        return None;
    }
    let divisor = greatest_common_divisor(width, height);
    let width = (width / divisor).to_string();
    let height = (height / divisor).to_string();
    Some(fixed_ratio_text(language, &width, &height))
}

/// Reduced pixel aspect string, such as `3:2`.
#[must_use]
pub fn aspect_ratio(width: u32, height: u32) -> Option<String> {
    localized_aspect_ratio(Language::English, width, height)
}

const MEGAPIXEL_ASPECT: &str = "{megapixels} MP · {aspect}";

/// Join a localized megapixel count to the reduced aspect ratio.
///
/// Each language owns the frame. `MP` stays the unit abbreviation. The aspect
/// ratio is inserted once and is not translated.
#[must_use]
pub(crate) fn megapixel_aspect_label(language: Language, megapixels: f64, aspect: &str) -> String {
    const _: () = crate::locale::assert_cataloged(MEGAPIXEL_ASPECT);
    let count = language.format_decimal(megapixels, 1);
    language
        .fill(
            MEGAPIXEL_ASPECT,
            &[("megapixels", count.as_str()), ("aspect", aspect)],
        )
        .into_string()
}

const CAPTURE_SETTINGS_SEPARATOR: &str = " · ";

/// Join already localized capture settings with the catalog separator.
///
/// The middle dot and its spaces stay in every language, matching the other
/// Image Information joins. Setting text is not scanned again.
#[must_use]
pub(crate) fn join_capture_settings(language: Language, parts: &[&str]) -> String {
    const _: () = crate::locale::assert_cataloged(CAPTURE_SETTINGS_SEPARATOR);
    parts.join(language.text(CAPTURE_SETTINGS_SEPARATOR))
}

fn format_label(format: image::ImageFormat) -> String {
    match format {
        image::ImageFormat::Jpeg => "JPEG",
        image::ImageFormat::Png => "PNG",
        image::ImageFormat::Gif => "GIF",
        image::ImageFormat::WebP => "WebP",
        image::ImageFormat::Pnm => "PNM",
        image::ImageFormat::Tiff => "TIFF",
        image::ImageFormat::Tga => "TGA",
        image::ImageFormat::Dds => "DDS",
        image::ImageFormat::Bmp => "BMP",
        image::ImageFormat::Ico => "ICO",
        image::ImageFormat::Hdr => "HDR",
        image::ImageFormat::OpenExr => "OpenEXR",
        image::ImageFormat::Farbfeld => "farbfeld",
        image::ImageFormat::Avif => "AVIF",
        image::ImageFormat::Qoi => "QOI",
        _ => return format!("{format:?}"),
    }
    .to_owned()
}

fn clean_text(value: &str) -> Option<String> {
    let value = value.trim_matches('\0').trim();
    (!value.is_empty() && value.len() <= MAX_TEXT_BYTES).then(|| value.to_owned())
}

const CAMERA_MAKE_MODEL: &str = "{make} {model}";

/// Join a cleaned make and model once. A brace inside either half stays literal.
fn camera_make_model(language: Language, make: &str, model: &str) -> String {
    const _: () = crate::locale::assert_cataloged(CAMERA_MAKE_MODEL);
    language
        .fill(CAMERA_MAKE_MODEL, &[("make", make), ("model", model)])
        .into_string()
}

fn combined_camera(language: Language, make: Option<&str>, model: Option<&str>) -> Option<String> {
    match (make, model) {
        (Some(make), Some(model)) if model.to_lowercase().starts_with(&make.to_lowercase()) => {
            Some(model.to_owned())
        }
        (Some(make), Some(model)) => Some(camera_make_model(language, make, model)),
        (Some(make), None) => Some(make.to_owned()),
        (None, Some(model)) => Some(model.to_owned()),
        (None, None) => None,
    }
}

fn normalize_exif_date(value: String) -> String {
    let mut bytes = value.into_bytes();
    if bytes.len() >= 10 && bytes.get(4) == Some(&b':') && bytes.get(7) == Some(&b':') {
        if let Some(b) = bytes.get_mut(4) {
            *b = b'-';
        }
        if let Some(b) = bytes.get_mut(7) {
            *b = b'-';
        }
    }
    String::from_utf8(bytes).unwrap_or_default()
}

fn rational_value(value: &uR64) -> Option<f64> {
    (value.denominator != 0).then(|| f64::from(value.clone()))
}

const APERTURE_VALUE: &str = "f/{value}";

/// Format aperture value, such as `f/2.8` or `f/2,8`.
///
/// Each language owns the frame. `f/` stays the aperture notation. The value
/// is inserted once and is not translated again.
#[must_use]
pub(crate) fn format_aperture(value: f64, language: Language) -> String {
    const _: () = crate::locale::assert_cataloged(APERTURE_VALUE);
    let stop = language.format_decimal(value, 1);
    language
        .fill(APERTURE_VALUE, &[("value", stop.as_str())])
        .into_string()
}

const FOCAL_LENGTH: &str = "{length} mm";

/// Format focal length value, such as `50.0 mm` or `50,0 mm`.
///
/// Each language owns the frame. `mm` stays the unit abbreviation. The length
/// is inserted once and is not translated again.
#[must_use]
pub(crate) fn format_focal_length(value: f64, language: Language) -> String {
    const _: () = crate::locale::assert_cataloged(FOCAL_LENGTH);
    let length = language.format_decimal(value, 1);
    language
        .fill(FOCAL_LENGTH, &[("length", length.as_str())])
        .into_string()
}

const ISO_SENSITIVITY: &str = "ISO {value}";

fn format_iso_text(value: &str, language: Language) -> String {
    const _: () = crate::locale::assert_cataloged(ISO_SENSITIVITY);
    language
        .fill(ISO_SENSITIVITY, &[("value", value)])
        .into_string()
}

/// Format an ISO sensitivity, such as `ISO 400`.
///
/// Each language owns the frame. `ISO` stays the sensitivity abbreviation.
/// The count is inserted once and is not translated again.
#[must_use]
pub(crate) fn format_iso(value: u16, language: Language) -> String {
    format_iso_text(&value.to_string(), language)
}

const EXPOSURE_FRACTION: &str = "1/{fraction} s";
const EXPOSURE_SECONDS: &str = "{seconds} s";

/// Format shutter speed / exposure time.
///
/// Each language owns the frame. The fraction and the seconds are inserted
/// once and are not translated again.
#[must_use]
pub(crate) fn format_exposure(value: &uR64, language: Language) -> Option<String> {
    const _: () = crate::locale::assert_cataloged(EXPOSURE_FRACTION);
    const _: () = crate::locale::assert_cataloged(EXPOSURE_SECONDS);
    let seconds = rational_value(value)?;
    if seconds <= 0.0 {
        return None;
    }
    if let Some(fraction) = unit_exposure_fraction(value) {
        let fraction = fraction.to_string();
        return Some(
            language
                .fill(EXPOSURE_FRACTION, &[("fraction", fraction.as_str())])
                .into_string(),
        );
    }
    let shown = language.format_decimal(seconds, 1);
    Some(
        language
            .fill(EXPOSURE_SECONDS, &[("seconds", shown.as_str())])
            .into_string(),
    )
}

/// `1/N` only when the stored rational is exactly that unit fraction.
///
/// Rounding the reciprocal would show 2/5 s as `1/2 s` and 4/5 s as `1/1 s`.
fn unit_exposure_fraction(value: &uR64) -> Option<u32> {
    let numerator = value.nominator;
    let denominator = value.denominator;
    if numerator == 0 || denominator <= numerator || !denominator.is_multiple_of(numerator) {
        return None;
    }
    Some(denominator / numerator)
}

/// A character-code prefix alone is not comment text.
fn user_comment_has_text(value: &[u8]) -> bool {
    let text = match value {
        [b'A', b'S', b'C', b'I', b'I', 0, 0, 0, rest @ ..]
        | [b'J', b'I', b'S', 0, 0, 0, 0, 0, rest @ ..]
        | [b'U', b'N', b'I', b'C', b'O', b'D', b'E', 0, rest @ ..]
        | [0, 0, 0, 0, 0, 0, 0, 0, rest @ ..] => rest,
        other => other,
    };
    text.iter()
        .any(|byte| !matches!(byte, 0 | b' ' | b'\t' | b'\n' | b'\r'))
}

const fn greatest_common_divisor(mut left: u32, mut right: u32) -> u32 {
    while right != 0 {
        let remainder = left % right;
        left = right;
        right = remainder;
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::{DecodeProof, DecodeRoute};
    use crate::ephemeral::TempWorkspace;
    use crate::locale::Language;
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::{Cursor, Write};
    use std::time::Duration;

    #[test]
    fn transparency_detection_requires_an_alpha_byte_below_opaque() {
        assert!(!rgba_has_transparency(&[]));
        assert!(!rgba_has_transparency(&[255, 255, 255, 255, 0, 0, 0, 255]));
        assert!(rgba_has_transparency(&[255, 0, 0, 254]));
        assert!(rgba_has_transparency(&[255, 0, 0, 0, 0, 0, 255, 255]));
        assert!(!rgba_has_transparency(&[1, 2, 3]));
        assert!(rgba_has_transparency(&[0, 0, 0, 0, 9]));
    }

    #[test]
    fn local_decode_line_names_the_route_and_rounds_to_a_tenth() {
        let in_process = DecodeProof {
            duration: Duration::from_micros(6_940),
            route: DecodeRoute::InProcess,
        };
        let worker = DecodeProof {
            duration: Duration::from_micros(6_950),
            route: DecodeRoute::SandboxedWorker,
        };
        assert_eq!(
            super::local_decode_line(Language::English, in_process),
            "Decoded locally in 6.9 ms, in this process. No network."
        );
        assert_eq!(
            super::local_decode_line(Language::English, worker),
            "Decoded locally in 7.0 ms, in the sandboxed worker. No network."
        );
        assert_eq!(
            super::local_decode_line(Language::Spanish, in_process),
            "Decodificado localmente en 6,9 ms, en este proceso. Sin red."
        );
        assert_eq!(
            super::local_decode_line(Language::Spanish, worker),
            "Decodificado localmente en 7,0 ms, en el proceso aislado. Sin red."
        );
        assert_eq!(
            super::local_decode_line(Language::French, in_process),
            "Décodé localement en 6,9 ms, dans ce processus. Aucun réseau."
        );
        assert_eq!(
            super::local_decode_line(Language::French, worker),
            "Décodé localement en 7,0 ms, dans le processus isolé. Aucun réseau."
        );
        assert_eq!(
            super::local_decode_line(Language::German, in_process),
            "Lokal in 6,9 ms dekodiert, in diesem Prozess. Kein Netzwerk."
        );
        assert_eq!(
            super::local_decode_line(Language::German, worker),
            "Lokal in 7,0 ms dekodiert, im isolierten Prozess. Kein Netzwerk."
        );
    }

    fn minimal_tiff(endian: TiffEndian) -> Vec<u8> {
        let mut bytes = match endian {
            TiffEndian::Little => b"II*\0".to_vec(),
            TiffEndian::Big => b"MM\0*".to_vec(),
        };
        match endian {
            TiffEndian::Little => bytes.extend_from_slice(&8_u32.to_le_bytes()),
            TiffEndian::Big => bytes.extend_from_slice(&8_u32.to_be_bytes()),
        }
        bytes.extend_from_slice(&[0; 6]);
        bytes
    }

    fn png_raw_profile(tiff: &[u8]) -> Vec<u8> {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut framed = b"Exif\0\0".to_vec();
        framed.extend_from_slice(tiff);
        framed.push(0);

        let mut encoded = b"\nexif\n".to_vec();
        encoded.extend_from_slice(format!("{:>8}\n", framed.len()).as_bytes());
        for byte in framed {
            encoded.push(HEX[usize::from(byte >> 4)]);
            encoded.push(HEX[usize::from(byte & 0x0f)]);
        }
        encoded.push(b'\n');
        encoded
    }

    fn compressed(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    fn text_chunk_payload(kind: [u8; 4], text: &[u8], compressed_text: bool) -> Vec<u8> {
        let mut payload = PNG_RAW_PROFILE_KEYWORD.to_vec();
        payload.push(0);
        match &kind {
            b"tEXt" => payload.extend_from_slice(text),
            b"zTXt" => {
                payload.push(0);
                payload.extend_from_slice(&compressed(text));
            }
            b"iTXt" => {
                payload.extend_from_slice(&[u8::from(compressed_text), 0]);
                payload.extend_from_slice(b"en\0EXIF\0");
                if compressed_text {
                    payload.extend_from_slice(&compressed(text));
                } else {
                    payload.extend_from_slice(text);
                }
            }
            _ => unreachable!("test helper only builds PNG text chunks"),
        }
        payload
    }

    fn append_png_chunk(png: &mut Vec<u8>, kind: [u8; 4], payload: &[u8], crc: Option<u32>) {
        png.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_be_bytes());
        png.extend_from_slice(&kind);
        png.extend_from_slice(payload);
        let calculated_crc = {
            let mut hasher = Hasher::new();
            hasher.update(&kind);
            hasher.update(payload);
            hasher.finalize()
        };
        png.extend_from_slice(&crc.unwrap_or(calculated_crc).to_be_bytes());
    }

    fn complex_tiff() -> Vec<u8> {
        fn entry(bytes: &mut Vec<u8>, tag: u16, format: u16, count: u32, value: u32) {
            bytes.extend_from_slice(&tag.to_le_bytes());
            bytes.extend_from_slice(&format.to_le_bytes());
            bytes.extend_from_slice(&count.to_le_bytes());
            bytes.extend_from_slice(&value.to_le_bytes());
        }

        let mut bytes = b"II*\0".to_vec();
        bytes.extend_from_slice(&8_u32.to_le_bytes());
        bytes.extend_from_slice(&6_u16.to_le_bytes());
        entry(&mut bytes, 0x010f, 2, 5, 86);
        entry(&mut bytes, 0x0111, 4, 2, 91);
        entry(&mut bytes, 0x0117, 4, 2, 99);
        entry(&mut bytes, 0x0201, 4, 1, 120);
        entry(&mut bytes, 0x0202, 4, 1, 4);
        entry(&mut bytes, 0xc001, 4, 2, 107);
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(b"Acme\0");
        bytes.extend_from_slice(&115_u32.to_le_bytes());
        bytes.extend_from_slice(&118_u32.to_le_bytes());
        bytes.extend_from_slice(&3_u32.to_le_bytes());
        bytes.extend_from_slice(&2_u32.to_le_bytes());
        bytes.extend_from_slice(&1_u32.to_le_bytes());
        bytes.extend_from_slice(&2_u32.to_le_bytes());
        bytes.extend_from_slice(b"abcdeWXYZ");
        bytes
    }

    #[test]
    fn file_size_and_aspect_labels_cover_boundaries() {
        assert_eq!(format_file_size(999, Language::English), "999 B");
        assert_eq!(format_file_size(1024, Language::English), "1.0 KiB");
        assert_eq!(format_file_size(1024 * 1024, Language::English), "1.0 MiB");
        assert_eq!(
            format_file_size(1024 * 1024 * 1024, Language::English),
            "1.00 GiB"
        );
        assert_eq!(aspect_ratio(6000, 4000).as_deref(), Some("3:2"));
        assert_eq!(aspect_ratio(1920, 1080).as_deref(), Some("16:9"));
        assert_eq!(aspect_ratio(0, 1080), None);
    }

    #[test]
    fn localized_aspect_ratio_fills_each_half_once() {
        for language in [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
        ] {
            assert_eq!(
                localized_aspect_ratio(language, 6_000, 4_000).as_deref(),
                Some("3:2")
            );
            assert_eq!(
                localized_aspect_ratio(language, 1_920, 1_080).as_deref(),
                Some("16:9")
            );
        }
        assert_eq!(localized_aspect_ratio(Language::English, 0, 1080), None);
        assert_eq!(
            fixed_ratio_text(Language::English, "keep {height}", "2"),
            "keep {height}:2"
        );
        let pseudo = localized_aspect_ratio(Language::Pseudo, 6_000, 4_000).expect("ratio");
        assert!(pseudo.contains('3'));
        assert!(pseudo.contains('2'));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{width}"));
        assert!(!pseudo.contains("{height}"));
    }

    #[test]
    fn megapixel_aspect_label_follows_the_selected_language() {
        assert_eq!(
            megapixel_aspect_label(Language::English, 24.0, "3:2"),
            "24.0 MP · 3:2"
        );
        assert_eq!(
            megapixel_aspect_label(Language::English, 2.0736, "16:9"),
            "2.1 MP · 16:9"
        );
        let photo = f64::from(6_000_u32) * f64::from(4_000_u32) / 1_000_000.0;
        let photo_aspect = aspect_ratio(6_000, 4_000).expect("6000x4000 reduces");
        assert_eq!(
            megapixel_aspect_label(Language::English, photo, &photo_aspect),
            "24.0 MP · 3:2"
        );
        let wide = f64::from(1_920_u32) * f64::from(1_080_u32) / 1_000_000.0;
        let wide_aspect = aspect_ratio(1_920, 1_080).expect("1920x1080 reduces");
        assert_eq!(
            megapixel_aspect_label(Language::English, wide, &wide_aspect),
            "2.1 MP · 16:9"
        );
        let braced = megapixel_aspect_label(Language::English, 24.0, "keep {brace}");
        assert!(braced.contains("keep {brace}"));
        assert!(!braced.contains("{megapixels}"));
        assert!(!braced.contains("{aspect}"));
        for language in [Language::Spanish, Language::French, Language::German] {
            let composed = megapixel_aspect_label(language, 24.0, "3:2");
            assert_eq!(composed, "24,0 MP · 3:2");
            assert!(language.text(super::MEGAPIXEL_ASPECT).contains('·'));
            assert!(!composed.contains("{megapixels}"));
            assert!(!composed.contains("{aspect}"));
        }
        let pseudo = megapixel_aspect_label(Language::Pseudo, 24.0, "keep {brace}");
        assert!(pseudo.contains("keep {brace}"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
    }

    #[test]
    fn capture_settings_join_with_the_catalog_separator() {
        let parts = ["1/125 s", "f/2.8", "ISO 400", "50.0 mm"];
        let expected = "1/125 s · f/2.8 · ISO 400 · 50.0 mm";
        for language in [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
        ] {
            assert_eq!(join_capture_settings(language, &parts), expected);
        }
        assert_eq!(
            join_capture_settings(Language::English, &["ISO 400"]),
            "ISO 400"
        );
        assert_eq!(join_capture_settings(Language::English, &[]), "");
        assert_eq!(
            join_capture_settings(Language::English, &["keep · ", "keep {dot}"]),
            "keep ·  · keep {dot}"
        );
        let pseudo = join_capture_settings(Language::Pseudo, &["1/125 s", "f/2.8"]);
        let (open, close) = crate::locale::PSEUDO_MARKS;
        assert!(pseudo.contains(&format!("{open} · {close}")));
        assert!(pseudo.contains("1/125 s"));
        assert!(pseudo.contains("f/2.8"));
        assert!(!pseudo.contains('{'));
    }

    #[test]
    fn file_size_follows_the_selected_language() {
        assert_eq!(format_file_size(999, Language::English), "999 B");
        assert_eq!(format_file_size(1024, Language::English), "1.0 KiB");
        assert_eq!(format_file_size(1536 * 1024, Language::English), "1.5 MiB");
        assert_eq!(
            format_file_size(1024 * 1024 * 1024, Language::English),
            "1.00 GiB"
        );
        for language in [Language::Spanish, Language::French, Language::German] {
            assert_eq!(format_file_size(999, language), "999 B");
            assert_eq!(format_file_size(1024, language), "1,0 KiB");
            assert_eq!(format_file_size(1536 * 1024, language), "1,5 MiB");
            assert_eq!(format_file_size(1024 * 1024 * 1024, language), "1,00 GiB");
            for template in [
                super::FILE_SIZE_BYTES,
                super::FILE_SIZE_KIB,
                super::FILE_SIZE_MIB,
                super::FILE_SIZE_GIB,
            ] {
                assert!(language.text(template).contains("{count}"));
                assert!(!language.text(template).contains("{count}{count}"));
            }
        }
        let pseudo = format_file_size(1536 * 1024, Language::Pseudo);
        assert!(pseudo.contains("1.5"));
        assert!(pseudo.contains("MiB"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{count}"));
    }

    #[test]
    fn aperture_follows_the_selected_language() {
        assert_eq!(format_aperture(2.8, Language::English), "f/2.8");
        assert_eq!(format_aperture(2.0, Language::English), "f/2.0");
        for language in [Language::Spanish, Language::French, Language::German] {
            assert_eq!(format_aperture(2.8, language), "f/2,8");
            assert!(language.text(super::APERTURE_VALUE).contains("f/{value}"));
        }
        let pseudo = format_aperture(2.8, Language::Pseudo);
        assert!(pseudo.contains("f/2.8"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{value}"));
    }

    #[test]
    fn focal_length_follows_the_selected_language() {
        assert_eq!(format_focal_length(50.0, Language::English), "50.0 mm");
        assert_eq!(format_focal_length(35.0, Language::English), "35.0 mm");
        for language in [Language::Spanish, Language::French, Language::German] {
            assert_eq!(format_focal_length(50.0, language), "50,0 mm");
            assert!(language.text(super::FOCAL_LENGTH).contains("{length} mm"));
        }
        let pseudo = format_focal_length(50.0, Language::Pseudo);
        assert!(pseudo.contains("50.0 mm"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{length}"));
    }

    #[test]
    fn exposure_follows_the_selected_language() {
        let fast = uR64 {
            nominator: 1,
            denominator: 125,
        };
        let slow = uR64 {
            nominator: 3,
            denominator: 2,
        };
        let zero = uR64 {
            nominator: 0,
            denominator: 1,
        };
        let missing = uR64 {
            nominator: 1,
            denominator: 0,
        };
        assert_eq!(
            format_exposure(&fast, Language::English).as_deref(),
            Some("1/125 s")
        );
        assert_eq!(
            format_exposure(&slow, Language::English).as_deref(),
            Some("1.5 s")
        );
        let two_fifths = uR64 {
            nominator: 2,
            denominator: 5,
        };
        let four_fifths = uR64 {
            nominator: 4,
            denominator: 5,
        };
        assert_eq!(
            format_exposure(&two_fifths, Language::English).as_deref(),
            Some("0.4 s")
        );
        assert_eq!(
            format_exposure(&four_fifths, Language::English).as_deref(),
            Some("0.8 s")
        );
        assert_eq!(
            format_exposure(&two_fifths, Language::German).as_deref(),
            Some("0,4 s")
        );
        assert_eq!(format_exposure(&zero, Language::English), None);
        assert_eq!(format_exposure(&missing, Language::English), None);
        for language in [Language::Spanish, Language::French, Language::German] {
            assert_eq!(format_exposure(&fast, language).as_deref(), Some("1/125 s"));
            assert_eq!(format_exposure(&slow, language).as_deref(), Some("1,5 s"));
        }
        let pseudo = format_exposure(&fast, Language::Pseudo).expect("fast exposure");
        assert!(pseudo.contains("1/125 s"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{fraction}"));
        let slow_pseudo = format_exposure(&slow, Language::Pseudo).expect("slow exposure");
        assert!(slow_pseudo.contains("1.5 s"));
        assert!(slow_pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!slow_pseudo.contains("{seconds}"));
    }

    #[test]
    fn iso_follows_the_selected_language() {
        assert_eq!(format_iso(400, Language::English), "ISO 400");
        assert_eq!(format_iso(100, Language::English), "ISO 100");
        for language in [Language::Spanish, Language::French, Language::German] {
            assert_eq!(format_iso(400, language), "ISO 400");
            assert_eq!(format_iso(100, language), "ISO 100");
        }
        let pseudo = format_iso(400, Language::Pseudo);
        assert!(pseudo.contains("ISO 400"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{value}"));
        let stored = ImageDetails {
            iso: Some("ISO 400".to_owned()),
            ..ImageDetails::default()
        };
        assert_eq!(
            stored.localized_iso(Language::English).as_deref(),
            Some("ISO 400")
        );
        assert_eq!(
            stored.localized_iso(Language::German).as_deref(),
            Some("ISO 400")
        );
        let displayed = stored.localized_iso(Language::Pseudo).expect("iso");
        assert!(displayed.contains("ISO 400"));
        assert!(displayed.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!displayed.contains("{value}"));
    }

    #[test]
    fn value_formatting_localizes_decimal_separators_across_languages() {
        for (language, sep) in [
            (Language::English, '.'),
            (Language::Spanish, ','),
            (Language::French, ','),
            (Language::German, ','),
        ] {
            assert_eq!(language.decimal_separator(), sep);

            assert_eq!(format_file_size(999, language), "999 B");
            assert_eq!(format_file_size(1024, language), format!("1{sep}0 KiB"));
            assert_eq!(
                format_file_size(1536 * 1024, language),
                format!("1{sep}5 MiB")
            );
            assert_eq!(
                format_file_size(1024 * 1024 * 1024, language),
                format!("1{sep}00 GiB")
            );

            assert_eq!(format_aperture(2.8, language), format!("f/2{sep}8"));
            assert_eq!(format_focal_length(50.0, language), format!("50{sep}0 mm"));
            assert_eq!(format_iso(400, language), "ISO 400");

            let fast = uR64 {
                nominator: 1,
                denominator: 125,
            };
            assert_eq!(format_exposure(&fast, language).as_deref(), Some("1/125 s"));

            let slow = uR64 {
                nominator: 3,
                denominator: 2,
            };
            assert_eq!(format_exposure(&slow, language), Some(format!("1{sep}5 s")));

            let details = ImageDetails {
                aperture: Some("f/2.8".into()),
                exposure: Some("1.5 s".into()),
                focal_length: Some("50.0 mm".into()),
                iso: Some("ISO 400".into()),
                ..ImageDetails::default()
            };
            assert_eq!(
                details.localized_aperture(language),
                Some(format!("f/2{sep}8"))
            );
            assert_eq!(
                details.localized_exposure(language),
                Some(format!("1{sep}5 s"))
            );
            assert_eq!(
                details.localized_focal_length(language),
                Some(format!("50{sep}0 mm"))
            );
            assert_eq!(details.localized_iso(language).as_deref(), Some("ISO 400"));
        }
    }

    #[test]
    fn camera_name_fills_each_half_once() {
        let details = ImageDetails {
            camera_make: Some("Acme".into()),
            camera_model: Some("Two".into()),
            ..ImageDetails::default()
        };
        for language in [
            Language::English,
            Language::Spanish,
            Language::French,
            Language::German,
        ] {
            assert_eq!(
                details.localized_camera(language).as_deref(),
                Some("Acme Two")
            );
        }
        let prefixed = ImageDetails {
            camera_make: Some("Acme".into()),
            camera_model: Some("Acme One".into()),
            ..ImageDetails::default()
        };
        assert_eq!(
            prefixed.localized_camera(Language::French).as_deref(),
            Some("Acme One")
        );
        assert_eq!(
            combined_camera(Language::English, Some("keep {model}"), Some("keep {make}"))
                .as_deref(),
            Some("keep {model} keep {make}")
        );
        let pseudo = combined_camera(Language::Pseudo, Some("Acme"), Some("Two")).expect("camera");
        assert!(pseudo.contains("Acme"));
        assert!(pseudo.contains("Two"));
        assert!(pseudo.contains(crate::locale::PSEUDO_MARKS.0));
        assert!(!pseudo.contains("{make}"));
        assert!(!pseudo.contains("{model}"));
    }

    #[test]
    fn camera_metadata_is_read_and_location_is_only_disclosed_as_present() {
        let workspace = TempWorkspace::new("image_details").unwrap();
        let path = workspace.path().join("details.jpg");
        image::RgbImage::from_pixel(4, 3, image::Rgb([1, 2, 3]))
            .save(&path)
            .unwrap();
        let mut metadata = Metadata::new();
        metadata.set_tag(ExifTag::Make("Acme".into()));
        metadata.set_tag(ExifTag::Model("Acme One".into()));
        metadata.set_tag(ExifTag::LensModel("Prime 50".into()));
        metadata.set_tag(ExifTag::DateTimeOriginal("2026:07:25 12:34:56".into()));
        metadata.set_tag(ExifTag::ExposureTime(vec![uR64 {
            nominator: 1,
            denominator: 125,
        }]));
        metadata.set_tag(ExifTag::FNumber(vec![uR64 {
            nominator: 28,
            denominator: 10,
        }]));
        metadata.set_tag(ExifTag::ISO(vec![400]));
        metadata.set_tag(ExifTag::FocalLength(vec![uR64 {
            nominator: 50,
            denominator: 1,
        }]));
        metadata.set_tag(ExifTag::GPSLatitude(vec![uR64 {
            nominator: 1,
            denominator: 1,
        }]));
        metadata.write_to_file(&path).unwrap();

        let details = ImageDetails::load(&path);
        assert_eq!(details.format.as_deref(), Some("JPEG"));
        assert_eq!(details.camera.as_deref(), Some("Acme One"));
        assert_eq!(details.lens.as_deref(), Some("Prime 50"));
        assert_eq!(details.captured_at.as_deref(), Some("2026-07-25 12:34:56"));
        assert_eq!(details.exposure.as_deref(), Some("1/125 s"));
        assert_eq!(details.aperture.as_deref(), Some("f/2.8"));
        assert_eq!(details.iso.as_deref(), Some("ISO 400"));
        assert_eq!(details.focal_length.as_deref(), Some("50.0 mm"));
        assert!(details.exif_tag_count >= 9);
        assert!(details.has_location);
        assert!(details.file_bytes.is_some_and(|bytes| bytes > 0));
    }

    #[test]
    fn privacy_summary_classifies_presence_without_retaining_sensitive_values() {
        let mut metadata = Metadata::new();
        metadata.set_tag(ExifTag::GPSLatitude(vec![uR64 {
            nominator: 1,
            denominator: 1,
        }]));
        metadata.set_tag(ExifTag::OwnerName("Private Owner".into()));
        metadata.set_tag(ExifTag::SerialNumber("PRIVATE-SERIAL".into()));
        metadata.set_tag(ExifTag::UserComment(b"private comment".to_vec()));
        metadata.set_tag(ExifTag::Software("Private Editor".into()));
        metadata.set_tag(ExifTag::ThumbnailLength(vec![128]));
        metadata.set_tag(ExifTag::MakerNote(b"private maker data".to_vec()));

        let mut details = ImageDetails::default();
        inspect_metadata(&mut details, &metadata);

        assert_eq!(details.exif_tag_count, 7);
        assert!(details.has_location);
        assert!(details.has_owner_or_author);
        assert!(details.has_device_identifier);
        assert!(details.has_description_or_comment);

        let mut charset_only = ImageDetails::default();
        let mut prefix = Metadata::new();
        prefix.set_tag(ExifTag::UserComment(b"ASCII\0\0\0".to_vec()));
        inspect_metadata(&mut charset_only, &prefix);
        assert!(!charset_only.has_description_or_comment);
        let mut prefixed = Metadata::new();
        prefixed.set_tag(ExifTag::UserComment(b"ASCII\0\0\0note".to_vec()));
        inspect_metadata(&mut charset_only, &prefixed);
        assert!(charset_only.has_description_or_comment);
        assert!(details.has_software_history);
        assert!(details.has_embedded_thumbnail);
        assert!(details.has_maker_specific_data);
        assert_eq!(details.camera, None);
        assert_eq!(details.lens, None);
    }

    #[test]
    fn accepted_source_details_fail_closed_after_a_later_path_replacement() {
        let workspace = TempWorkspace::new("image_details_source_binding").unwrap();
        let path = workspace.path().join("details.jpg");
        image::RgbImage::from_pixel(4, 3, image::Rgb([1, 2, 3]))
            .save(&path)
            .unwrap();
        let mut original_metadata = Metadata::new();
        original_metadata.set_tag(ExifTag::Model("Original Camera".into()));
        original_metadata.write_to_file(&path).unwrap();
        let source = crate::fs::ImageSource::open(&path).unwrap();

        std::fs::rename(&path, workspace.path().join("original.jpg")).unwrap();
        image::RgbImage::from_pixel(4, 3, image::Rgb([9, 8, 7]))
            .save(&path)
            .unwrap();
        let mut replacement_metadata = Metadata::new();
        replacement_metadata.set_tag(ExifTag::Model("Replacement Camera".into()));
        replacement_metadata.write_to_file(&path).unwrap();

        let details = ImageDetails::load_from_source(&path, &source);
        assert_eq!(details, ImageDetails::default());
    }

    #[test]
    fn accepted_source_details_reject_an_in_place_rewrite() {
        let workspace = TempWorkspace::new("image_details_source_version").unwrap();
        let path = workspace.path().join("details.jpg");
        let replacement = workspace.path().join("replacement.jpg");
        image::RgbImage::from_pixel(4, 3, image::Rgb([1, 2, 3]))
            .save(&path)
            .unwrap();
        let mut original_metadata = Metadata::new();
        original_metadata.set_tag(ExifTag::Model("Original Camera".into()));
        original_metadata.write_to_file(&path).unwrap();
        let source = crate::fs::ImageSource::open(&path).unwrap();

        image::RgbImage::from_pixel(4, 3, image::Rgb([9, 8, 7]))
            .save(&replacement)
            .unwrap();
        let mut replacement_metadata = Metadata::new();
        replacement_metadata.set_tag(ExifTag::Model("Replacement Camera".into()));
        replacement_metadata.write_to_file(&replacement).unwrap();
        std::fs::write(&path, std::fs::read(&replacement).unwrap()).unwrap();

        assert_eq!(
            source.matches_path(&path),
            crate::fs::ImageSourceMatch::Changed
        );
        let details = ImageDetails::load_from_source(&path, &source);
        assert_eq!(details, ImageDetails::default());
    }

    #[test]
    fn accepted_source_details_stop_at_a_superseded_version_boundary() {
        let workspace = TempWorkspace::new("image_details_cancellation").unwrap();
        let path = workspace.path().join("details.jpg");
        image::RgbImage::from_pixel(4, 3, image::Rgb([1, 2, 3]))
            .save(&path)
            .unwrap();
        let source = crate::fs::ImageSource::open(&path).unwrap();
        let checks = std::cell::Cell::new(0_u8);

        let details = ImageDetails::load_from_source_while(&path, &source, || {
            let next = checks.get().saturating_add(1);
            checks.set(next);
            next < 3
        });

        assert_eq!(checks.get(), 3);
        assert_eq!(details, ImageDetails::default());
    }

    #[test]
    fn png_raw_profile_metadata_written_by_little_exif_is_read() {
        let workspace = TempWorkspace::new("image_details_png_metadata").unwrap();
        let path = workspace.path().join("details.png");
        image::RgbImage::from_pixel(4, 3, image::Rgb([1, 2, 3]))
            .save(&path)
            .unwrap();
        let mut metadata = Metadata::new();
        metadata.set_tag(ExifTag::Make("Acme".into()));
        metadata.set_tag(ExifTag::Model("Two".into()));
        metadata.write_to_file(&path).unwrap();

        let details = ImageDetails::load(&path);
        assert_eq!(details.format.as_deref(), Some("PNG"));
        assert_eq!(details.camera.as_deref(), Some("Acme Two"));
    }

    #[test]
    fn malformed_or_absent_metadata_is_best_effort() {
        let details = ImageDetails::load(Path::new("missing-viewr-image.jpg"));
        assert_eq!(details.file_bytes, None);
        assert_eq!(details.camera, None);
        assert_eq!(details.exif_tag_count, 0);
        assert!(!details.has_location);
        assert_eq!(clean_text("\0  \0"), None);
        assert_eq!(
            combined_camera(Language::English, Some("A"), Some("B")).as_deref(),
            Some("A B")
        );
        assert_eq!(
            format_exposure(
                &uR64 {
                    nominator: 1,
                    denominator: 0
                },
                Language::English
            ),
            None
        );
        assert_eq!(clean_text(&"x".repeat(MAX_TEXT_BYTES + 1)), None);
    }

    #[test]
    fn metadata_formatting_handles_partial_and_edge_values() {
        assert_eq!(clean_text("\0 Camera \0").as_deref(), Some("Camera"));
        assert_eq!(
            combined_camera(Language::English, Some("Acme"), None).as_deref(),
            Some("Acme")
        );
        assert_eq!(
            combined_camera(Language::English, None, Some("One")).as_deref(),
            Some("One")
        );
        assert_eq!(combined_camera(Language::English, None, None), None);
        assert_eq!(normalize_exif_date("short".into()), "short");
        assert_eq!(
            normalize_exif_date("2026:07:25 12:34:56".into()),
            "2026-07-25 12:34:56"
        );
        assert_eq!(
            format_exposure(
                &uR64 {
                    nominator: 2,
                    denominator: 1,
                },
                Language::English
            )
            .as_deref(),
            Some("2.0 s")
        );
        assert_eq!(
            format_exposure(
                &uR64 {
                    nominator: 0,
                    denominator: 1,
                },
                Language::English
            ),
            None
        );
    }

    #[test]
    #[allow(deprecated)]
    fn all_supported_extension_and_detected_format_labels_are_stable() {
        let extension_cases = [
            ("image.JPG", "JPEG"),
            ("image.png", "PNG"),
            ("image.gif", "GIF"),
            ("image.webp", "WebP"),
            ("image.bmp", "BMP"),
            ("image.tiff", "TIFF"),
            ("image.ico", "ICO"),
            ("image.pam", "PNM"),
            ("image.tga", "TGA"),
            ("image.qoi", "QOI"),
            ("image.dds", "DDS"),
            ("image.hdr", "HDR"),
            ("image.exr", "OpenEXR"),
            ("image.farbfeld", "farbfeld"),
            ("image.jxl", "JPEG XL"),
            ("image.svg", "SVG"),
            ("image.avif", "AVIF"),
            ("image.heic", "HEIF"),
            ("image.dng", "DNG"),
            ("image.arw", "ARW"),
            ("image.cr2", "CR2"),
            ("image.cr3", "CR3"),
            ("image.nef", "NEF"),
            ("image.rw2", "RW2"),
            ("image.orf", "ORF"),
            ("image.raf", "RAF"),
        ];
        for (path, expected) in extension_cases {
            assert_eq!(extension_format_label(Path::new(path)), Some(expected));
        }
        assert_eq!(extension_format_label(Path::new("image.unknown")), None);
        assert_eq!(extension_format_label(Path::new("no-extension")), None);

        let format_cases = [
            (image::ImageFormat::Jpeg, "JPEG"),
            (image::ImageFormat::Png, "PNG"),
            (image::ImageFormat::Gif, "GIF"),
            (image::ImageFormat::WebP, "WebP"),
            (image::ImageFormat::Pnm, "PNM"),
            (image::ImageFormat::Tiff, "TIFF"),
            (image::ImageFormat::Tga, "TGA"),
            (image::ImageFormat::Dds, "DDS"),
            (image::ImageFormat::Bmp, "BMP"),
            (image::ImageFormat::Ico, "ICO"),
            (image::ImageFormat::Hdr, "HDR"),
            (image::ImageFormat::OpenExr, "OpenEXR"),
            (image::ImageFormat::Farbfeld, "farbfeld"),
            (image::ImageFormat::Avif, "AVIF"),
            (image::ImageFormat::Qoi, "QOI"),
            (image::ImageFormat::Pcx, "Pcx"),
        ];
        for (format, expected) in format_cases {
            assert_eq!(format_label(format), expected);
        }
    }

    #[test]
    fn format_uses_file_content_before_a_misleading_extension() {
        let workspace = TempWorkspace::new("image_details_format").unwrap();
        let path = workspace.path().join("actually-png.jpg");
        image::save_buffer_with_format(
            &path,
            &[1, 2, 3],
            1,
            1,
            image::ColorType::Rgb8,
            image::ImageFormat::Png,
        )
        .unwrap();

        assert_eq!(ImageDetails::load(&path).format.as_deref(), Some("PNG"));
    }

    #[test]
    fn oversized_png_exif_is_rejected_from_its_header_without_allocation() {
        let workspace = TempWorkspace::new("image_details_exif_bound").unwrap();
        let path = workspace.path().join("oversized.png");
        let mut bytes = PNG_SIGNATURE.to_vec();
        bytes.extend_from_slice(&u32::try_from(MAX_EXIF_BYTES + 1).unwrap().to_be_bytes());
        bytes.extend_from_slice(b"eXIf");
        std::fs::write(&path, bytes).unwrap();

        assert_eq!(read_bounded_exif(&path), None);
    }

    #[test]
    fn png_text_exif_variants_decode_with_crc_validation() {
        let tiff = minimal_tiff(TiffEndian::Little);
        let raw_profile = png_raw_profile(&tiff);
        for (kind, compressed_text) in [
            (*b"tEXt", false),
            (*b"zTXt", true),
            (*b"iTXt", false),
            (*b"iTXt", true),
        ] {
            let payload = text_chunk_payload(kind, &raw_profile, compressed_text);
            assert_eq!(read_png_text_exif(kind, &payload), Some(tiff.clone()));
        }

        let workspace = TempWorkspace::new("image_details_png_crc").unwrap();
        let path = workspace.path().join("metadata.png");
        let payload = text_chunk_payload(*b"zTXt", &raw_profile, true);
        let mut png = PNG_SIGNATURE.to_vec();
        append_png_chunk(&mut png, *b"zTXt", &payload, Some(0));
        append_png_chunk(&mut png, *b"zTXt", &payload, None);
        std::fs::write(&path, png).unwrap();
        assert_eq!(read_bounded_exif(&path), Some(tiff));
    }

    #[test]
    fn malformed_png_text_metadata_and_decompression_bombs_fail_closed() {
        assert_eq!(read_png_text_exif(*b"tEXt", b"missing separator"), None);
        assert_eq!(read_png_text_exif(*b"tEXt", b"Comment\0value"), None);
        assert_eq!(
            read_png_text_exif(*b"zTXt", b"Raw profile type exif\0\x01data"),
            None
        );
        assert_eq!(
            read_png_text_exif(*b"iTXt", b"Raw profile type exif\0\x02\0en\0EXIF\0data"),
            None
        );
        assert_eq!(
            read_png_text_exif(*b"iTXt", b"Raw profile type exif\0\x01\x01en\0EXIF\0data"),
            None
        );
        assert_eq!(
            read_png_text_exif(*b"iTXt", b"Raw profile type exif\0\0\0unterminated"),
            None
        );

        for malformed in [
            b"not a profile".as_slice(),
            b"\nexif\n\n00\n",
            b"\nexif\n123456789\n00\n",
            b"\nexif\n  nope  \n00\n",
            b"\nexif\n       0\n00\n",
            b"\nexif\n       2\n0\n",
            b"\nexif\n       2\nzz\n",
            b"\nexif\n       1\n0000\n",
            b"\nexif\n       2\n00\n",
        ] {
            assert_eq!(decode_png_raw_profile(malformed), None);
        }

        let oversized = vec![0_u8; usize::try_from(MAX_PNG_RAW_PROFILE_BYTES + 1).unwrap()];
        assert_eq!(inflate_png_text(&compressed(&oversized)), None);

        let workspace = TempWorkspace::new("image_details_png_work_bound").unwrap();
        let path = workspace.path().join("duplicate-raw-profile.png");
        let mut invalid = PNG_RAW_PROFILE_KEYWORD.to_vec();
        invalid.extend_from_slice(b"\0\0not-zlib");
        let valid = text_chunk_payload(
            *b"zTXt",
            &png_raw_profile(&minimal_tiff(TiffEndian::Little)),
            true,
        );
        let mut png = PNG_SIGNATURE.to_vec();
        append_png_chunk(&mut png, *b"zTXt", &invalid, None);
        append_png_chunk(&mut png, *b"zTXt", &valid, None);
        std::fs::write(&path, png).unwrap();
        assert_eq!(read_bounded_exif(&path), None);
    }

    #[test]
    fn jpeg_webp_and_tiff_container_readers_are_bounded_and_content_driven() {
        let tiff = minimal_tiff(TiffEndian::Little);
        let mut exif = b"Exif\0\0".to_vec();
        exif.extend_from_slice(&tiff);

        let mut jpeg = vec![0xff, 0xd8, 0, 0xff, 0xd0, 0xff, 0xe0, 0, 3, 7, 0xff, 0xe1];
        jpeg.extend_from_slice(&u16::try_from(exif.len() + 2).unwrap().to_be_bytes());
        jpeg.extend_from_slice(&exif);
        assert_eq!(read_jpeg_exif(&mut Cursor::new(jpeg)), Some(tiff.clone()));
        assert_eq!(
            read_jpeg_exif(&mut Cursor::new(vec![0xff, 0xd8, 0xff, 0xda])),
            None
        );
        assert_eq!(
            read_jpeg_exif(&mut Cursor::new(vec![0xff, 0xd8, 0xff, 0xe1, 0, 1])),
            None
        );

        let mut webp = b"RIFF\0\0\0\0WEBP".to_vec();
        webp.extend_from_slice(b"JUNK");
        webp.extend_from_slice(&3_u32.to_le_bytes());
        webp.extend_from_slice(b"abc\0");
        webp.extend_from_slice(b"EXIF");
        webp.extend_from_slice(&u32::try_from(exif.len()).unwrap().to_le_bytes());
        webp.extend_from_slice(&exif);
        assert_eq!(read_webp_exif(&mut Cursor::new(webp)), Some(tiff.clone()));

        assert_eq!(
            read_tiff_metadata(&mut Cursor::new(tiff.clone())),
            Some(tiff)
        );
        assert_eq!(read_tiff_metadata(&mut Cursor::new(b"not tiff")), None);
        let mut scanned = MAX_CONTAINER_SCAN_BYTES;
        assert_eq!(add_scanned(&mut scanned, 0), Some(()));
        assert_eq!(add_scanned(&mut scanned, 1), None);
        let mut overflowed = u64::MAX;
        assert_eq!(add_scanned(&mut overflowed, 1), None);
    }

    #[test]
    fn sparse_tiff_metadata_beyond_the_prefix_is_compacted_without_pixel_strips() {
        fn entry(file: &mut std::fs::File, tag: u16, format: u16, count: u32, value: u32) {
            file.write_all(&tag.to_le_bytes()).unwrap();
            file.write_all(&format.to_le_bytes()).unwrap();
            file.write_all(&count.to_le_bytes()).unwrap();
            file.write_all(&value.to_le_bytes()).unwrap();
        }

        let workspace = TempWorkspace::new("sparse_tiff_metadata").unwrap();
        let path = workspace.path().join("large.tiff");
        let first_ifd = 3 * 1024 * 1024_u32;
        let make_offset = first_ifd + 2 + 3 * 12 + 4;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        file.write_all(b"II*\0").unwrap();
        file.write_all(&first_ifd.to_le_bytes()).unwrap();
        file.seek(SeekFrom::Start(u64::from(first_ifd))).unwrap();
        file.write_all(&3_u16.to_le_bytes()).unwrap();
        entry(&mut file, 0x010f, 2, 5, make_offset);
        entry(&mut file, 0x0111, 4, 1, make_offset + 5);
        entry(&mut file, 0x0117, 4, 1, 4 * 1024 * 1024);
        file.write_all(&0_u32.to_le_bytes()).unwrap();
        file.write_all(b"Acme\0").unwrap();
        file.flush().unwrap();
        file.rewind().unwrap();

        let compact = read_tiff_metadata(&mut file).expect("bounded metadata should be retained");
        assert!(compact.len() < 64);
        assert!(validate_tiff_payload(&compact));
        assert_eq!(u16::from_le_bytes([compact[8], compact[9]]), 1);
        assert_eq!(u16::from_le_bytes([compact[10], compact[11]]), 0x010f);

        drop(file);
        let details = ImageDetails::load(&path);
        assert_eq!(details.camera.as_deref(), Some("Acme"));
    }

    #[test]
    fn tiff_preflight_accepts_valid_endianness_and_bounded_external_data() {
        assert!(validate_tiff_payload(&minimal_tiff(TiffEndian::Little)));
        assert!(validate_tiff_payload(&minimal_tiff(TiffEndian::Big)));

        let valid = complex_tiff();
        assert!(validate_tiff_payload(&valid));
        let mut bad_strip = valid.clone();
        bad_strip[91..95].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(!validate_tiff_payload(&bad_strip));
        let mut bad_thumbnail = valid;
        bad_thumbnail[54..58].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(!validate_tiff_payload(&bad_thumbnail));
    }

    #[test]
    fn tiff_preflight_rejects_hostile_allocation_counts_and_ifd_cycles() {
        let mut oversized_value = b"II*\0".to_vec();
        oversized_value.extend_from_slice(&8_u32.to_le_bytes());
        oversized_value.extend_from_slice(&1_u16.to_le_bytes());
        oversized_value.extend_from_slice(&0x010f_u16.to_le_bytes());
        oversized_value.extend_from_slice(&1_u16.to_le_bytes());
        oversized_value.extend_from_slice(&u32::MAX.to_le_bytes());
        oversized_value.extend_from_slice(&0_u32.to_le_bytes());
        oversized_value.extend_from_slice(&0_u32.to_le_bytes());
        assert!(!validate_tiff_payload(&oversized_value));

        let mut cycle = b"II*\0".to_vec();
        cycle.extend_from_slice(&8_u32.to_le_bytes());
        cycle.extend_from_slice(&1_u16.to_le_bytes());
        cycle.extend_from_slice(&0x8769_u16.to_le_bytes());
        cycle.extend_from_slice(&4_u16.to_le_bytes());
        cycle.extend_from_slice(&1_u32.to_le_bytes());
        cycle.extend_from_slice(&8_u32.to_le_bytes());
        cycle.extend_from_slice(&0_u32.to_le_bytes());
        assert!(!validate_tiff_payload(&cycle));
    }

    #[test]
    fn tiff_preflight_rejects_malformed_directories_types_and_reference_pairs() {
        for malformed in [
            Vec::new(),
            b"ZZ*\0\x08\0\0\0".to_vec(),
            b"II+\0\x08\0\0\0".to_vec(),
            b"II*\0".to_vec(),
            b"II*\0\0\0\0\0".to_vec(),
            b"II*\0\xff\xff\xff\xff".to_vec(),
        ] {
            assert!(!validate_tiff_payload(&malformed));
        }

        let mut too_many_tags = b"II*\0".to_vec();
        too_many_tags.extend_from_slice(&8_u32.to_le_bytes());
        too_many_tags.extend_from_slice(&u16::try_from(MAX_EXIF_TAGS + 1).unwrap().to_le_bytes());
        assert!(!validate_tiff_payload(&too_many_tags));

        let mut unknown_type = b"II*\0".to_vec();
        unknown_type.extend_from_slice(&8_u32.to_le_bytes());
        unknown_type.extend_from_slice(&1_u16.to_le_bytes());
        unknown_type.extend_from_slice(&0x010f_u16.to_le_bytes());
        unknown_type.extend_from_slice(&13_u16.to_le_bytes());
        unknown_type.extend_from_slice(&1_u32.to_le_bytes());
        unknown_type.extend_from_slice(&0_u32.to_le_bytes());
        unknown_type.extend_from_slice(&0_u32.to_le_bytes());
        assert!(!validate_tiff_payload(&unknown_type));

        let mut bad_pointer = unknown_type.clone();
        bad_pointer[10..12].copy_from_slice(&0x8769_u16.to_le_bytes());
        bad_pointer[12..14].copy_from_slice(&3_u16.to_le_bytes());
        assert!(!validate_tiff_payload(&bad_pointer));

        let mut unpaired_strip = b"II*\0".to_vec();
        unpaired_strip.extend_from_slice(&8_u32.to_le_bytes());
        unpaired_strip.extend_from_slice(&1_u16.to_le_bytes());
        unpaired_strip.extend_from_slice(&0x0111_u16.to_le_bytes());
        unpaired_strip.extend_from_slice(&4_u16.to_le_bytes());
        unpaired_strip.extend_from_slice(&1_u32.to_le_bytes());
        unpaired_strip.extend_from_slice(&8_u32.to_le_bytes());
        unpaired_strip.extend_from_slice(&0_u32.to_le_bytes());
        assert!(!validate_tiff_payload(&unpaired_strip));

        let mut directories = b"II*\0".to_vec();
        directories.extend_from_slice(&8_u32.to_le_bytes());
        for index in 0..=MAX_IFD_DIRECTORIES {
            directories.extend_from_slice(&0_u16.to_le_bytes());
            let next = if index == MAX_IFD_DIRECTORIES {
                0
            } else {
                u32::try_from(8 + (index + 1) * 6).unwrap()
            };
            directories.extend_from_slice(&next.to_le_bytes());
        }
        assert!(!validate_tiff_payload(&directories));

        // Valid TIFF 6.0 SHORT (type 3) StripOffsets/StripByteCounts must be accepted.
        let mut short_strip = b"II*\0".to_vec();
        short_strip.extend_from_slice(&8_u32.to_le_bytes());
        short_strip.extend_from_slice(&2_u16.to_le_bytes());
        // StripOffsets (0x0111), SHORT (3), count 1, inline value 38 (after IFD)
        short_strip.extend_from_slice(&0x0111_u16.to_le_bytes());
        short_strip.extend_from_slice(&3_u16.to_le_bytes());
        short_strip.extend_from_slice(&1_u32.to_le_bytes());
        short_strip.extend_from_slice(&38_u16.to_le_bytes());
        short_strip.extend_from_slice(&0_u16.to_le_bytes());
        // StripByteCounts (0x0117), SHORT (3), count 1, inline value 4
        short_strip.extend_from_slice(&0x0117_u16.to_le_bytes());
        short_strip.extend_from_slice(&3_u16.to_le_bytes());
        short_strip.extend_from_slice(&1_u32.to_le_bytes());
        short_strip.extend_from_slice(&4_u16.to_le_bytes());
        short_strip.extend_from_slice(&0_u16.to_le_bytes());
        short_strip.extend_from_slice(&0_u32.to_le_bytes()); // next IFD = 0
        short_strip.extend_from_slice(&[1, 2, 3, 4]); // 4-byte strip at offset 38
        assert!(validate_tiff_payload(&short_strip));
    }

    #[test]
    fn tiff_preflight_rejects_duplicate_sub_ifds_and_little_exif_panic_formats() {
        // Two ExifOffset (0x8769) tags in IFD0 pointing to distinct valid sub-IFDs
        // would panic inside little_exif::Metadata::sort_data() (abort in release).
        let mut duplicate_exif_ifd = b"II*\0".to_vec();
        duplicate_exif_ifd.extend_from_slice(&8_u32.to_le_bytes());
        duplicate_exif_ifd.extend_from_slice(&2_u16.to_le_bytes());
        for sub_offset in [38_u32, 44_u32] {
            duplicate_exif_ifd.extend_from_slice(&0x8769_u16.to_le_bytes());
            duplicate_exif_ifd.extend_from_slice(&4_u16.to_le_bytes());
            duplicate_exif_ifd.extend_from_slice(&1_u32.to_le_bytes());
            duplicate_exif_ifd.extend_from_slice(&sub_offset.to_le_bytes());
        }
        duplicate_exif_ifd.extend_from_slice(&0_u32.to_le_bytes()); // next IFD = 0
        // Two empty sub-IFDs at offsets 38 and 44.
        for _ in 0..2 {
            duplicate_exif_ifd.extend_from_slice(&0_u16.to_le_bytes());
            duplicate_exif_ifd.extend_from_slice(&0_u32.to_le_bytes());
        }
        assert!(!validate_tiff_payload(&duplicate_exif_ifd));
        assert!(
            load_bounded_metadata_from_file(std::io::Cursor::new(duplicate_exif_ifd)).is_none()
        );

        // GPSAltitudeRef (0x0005 in GPS IFD, expected INT8U) encoded as INT16U with
        // value 256 (> u8::MAX) would trigger assert_eq! inside little_exif.
        let mut gps_int16u_overflow = b"II*\0".to_vec();
        gps_int16u_overflow.extend_from_slice(&8_u32.to_le_bytes());
        gps_int16u_overflow.extend_from_slice(&1_u16.to_le_bytes());
        gps_int16u_overflow.extend_from_slice(&0x8825_u16.to_le_bytes()); // GPSInfo
        gps_int16u_overflow.extend_from_slice(&4_u16.to_le_bytes());
        gps_int16u_overflow.extend_from_slice(&1_u32.to_le_bytes());
        gps_int16u_overflow.extend_from_slice(&26_u32.to_le_bytes());
        gps_int16u_overflow.extend_from_slice(&0_u32.to_le_bytes());
        // GPS IFD at offset 26
        gps_int16u_overflow.extend_from_slice(&1_u16.to_le_bytes());
        gps_int16u_overflow.extend_from_slice(&0x0005_u16.to_le_bytes()); // GPSAltitudeRef
        gps_int16u_overflow.extend_from_slice(&3_u16.to_le_bytes()); // SHORT (INT16U)
        gps_int16u_overflow.extend_from_slice(&1_u32.to_le_bytes());
        gps_int16u_overflow.extend_from_slice(&256_u16.to_le_bytes());
        gps_int16u_overflow.extend_from_slice(&0_u16.to_le_bytes());
        gps_int16u_overflow.extend_from_slice(&0_u32.to_le_bytes());
        assert!(!validate_tiff_payload(&gps_int16u_overflow));
        assert!(
            load_bounded_metadata_from_file(std::io::Cursor::new(gps_int16u_overflow)).is_none()
        );

        // Empty STRING (0 components) on GPSAltitudeRef would index raw_data[0].
        let mut gps_empty_string = b"II*\0".to_vec();
        gps_empty_string.extend_from_slice(&8_u32.to_le_bytes());
        gps_empty_string.extend_from_slice(&1_u16.to_le_bytes());
        gps_empty_string.extend_from_slice(&0x8825_u16.to_le_bytes());
        gps_empty_string.extend_from_slice(&4_u16.to_le_bytes());
        gps_empty_string.extend_from_slice(&1_u32.to_le_bytes());
        gps_empty_string.extend_from_slice(&26_u32.to_le_bytes());
        gps_empty_string.extend_from_slice(&0_u32.to_le_bytes());
        gps_empty_string.extend_from_slice(&1_u16.to_le_bytes());
        gps_empty_string.extend_from_slice(&0x0005_u16.to_le_bytes());
        gps_empty_string.extend_from_slice(&2_u16.to_le_bytes()); // ASCII (STRING)
        gps_empty_string.extend_from_slice(&0_u32.to_le_bytes()); // 0 components
        gps_empty_string.extend_from_slice(&0_u32.to_le_bytes());
        gps_empty_string.extend_from_slice(&0_u32.to_le_bytes());
        assert!(!validate_tiff_payload(&gps_empty_string));
        assert!(load_bounded_metadata_from_file(std::io::Cursor::new(gps_empty_string)).is_none());

        // ThumbnailOffset (0x0201) hidden inside an EXIF sub-IFD must be rejected.
        let mut sub_ifd_thumb = b"II*\0".to_vec();
        sub_ifd_thumb.extend_from_slice(&8_u32.to_le_bytes());
        sub_ifd_thumb.extend_from_slice(&1_u16.to_le_bytes());
        sub_ifd_thumb.extend_from_slice(&0x8769_u16.to_le_bytes()); // ExifIFD
        sub_ifd_thumb.extend_from_slice(&4_u16.to_le_bytes());
        sub_ifd_thumb.extend_from_slice(&1_u32.to_le_bytes());
        sub_ifd_thumb.extend_from_slice(&26_u32.to_le_bytes());
        sub_ifd_thumb.extend_from_slice(&0_u32.to_le_bytes());
        // EXIF sub-IFD at offset 26
        sub_ifd_thumb.extend_from_slice(&1_u16.to_le_bytes());
        sub_ifd_thumb.extend_from_slice(&0x0201_u16.to_le_bytes()); // ThumbnailOffset
        sub_ifd_thumb.extend_from_slice(&4_u16.to_le_bytes());
        sub_ifd_thumb.extend_from_slice(&1_u32.to_le_bytes());
        sub_ifd_thumb.extend_from_slice(&44_u32.to_le_bytes());
        sub_ifd_thumb.extend_from_slice(&0_u32.to_le_bytes());
        assert!(!validate_tiff_payload(&sub_ifd_thumb));
    }

    #[test]
    fn local_decode_line_localizes_decimal_separator_across_languages() {
        let proof = DecodeProof {
            duration: std::time::Duration::from_micros(250),
            route: DecodeRoute::InProcess,
        };
        let english = local_decode_line(Language::English, proof);
        assert!(english.contains("0.3 ms"), "{english}");
        for language in [Language::Spanish, Language::French, Language::German] {
            let localized = local_decode_line(language, proof);
            assert!(
                localized.contains("0,3 ms"),
                "expected localized decimal comma for {language:?}: {localized}"
            );
        }
    }

    #[test]
    fn detected_format_prefers_dng_and_arw_over_tiff_magic() {
        let workspace = crate::ephemeral::TempWorkspace::new("raw_format_label").unwrap();
        let tiff_header = b"II*\0\x08\0\0\0\0\0\0\0\0\0";
        for (name, expected) in [
            ("sample.dng", "DNG"),
            ("sample.arw", "ARW"),
            ("sample.cr2", "CR2"),
            ("sample.cr3", "CR3"),
            ("sample.nef", "NEF"),
            ("sample.rw2", "RW2"),
            ("sample.orf", "ORF"),
            ("sample.raf", "RAF"),
        ] {
            let path = workspace.path().join(name);
            std::fs::write(&path, tiff_header).unwrap();
            let source = crate::fs::ImageSource::open_regular(&path).unwrap();
            assert_eq!(
                detected_format_from_source(&path, &source).as_deref(),
                Some(expected)
            );
        }
        // A misnamed PNG with a `.dng` extension keeps its sniffed PNG magic format.
        let png_as_dng = workspace.path().join("misnamed.dng");
        std::fs::write(&png_as_dng, b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").unwrap();
        let source = crate::fs::ImageSource::open_regular(&png_as_dng).unwrap();
        assert_eq!(
            detected_format_from_source(&png_as_dng, &source).as_deref(),
            Some("PNG")
        );
    }

    #[test]
    fn rgba_has_transparency_detects_alpha_across_blocks_tail_and_trailing_bytes() {
        let opaque = vec![255_u8; 40 * 4];
        assert!(!super::rgba_has_transparency(&opaque));

        // Trailing partial bytes do not trigger a false positive.
        let mut with_trailing = opaque.clone();
        with_trailing.extend_from_slice(&[10, 20, 0]);
        assert!(!super::rgba_has_transparency(&with_trailing));

        for pos in [0_usize, 15, 16, 31, 32, 39] {
            let mut transparent = opaque.clone();
            transparent[pos * 4 + 3] = 254;
            assert!(
                super::rgba_has_transparency(&transparent),
                "transparency at pixel {pos} was missed"
            );
        }
    }

    #[test]
    fn witness_bracket_runs_two_full_sha256_passes_and_fails_closed_on_rewrites() {
        use std::io::Write as _;
        use std::sync::atomic::{AtomicU64, Ordering};

        let workspace = TempWorkspace::new("witness_bracket").unwrap();
        let path = workspace.path().join("photo.jpg");
        let mut jpeg = Vec::new();
        image::RgbImage::from_pixel(16, 16, image::Rgb([12, 34, 56]))
            .write_to(
                &mut std::io::Cursor::new(&mut jpeg),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        std::fs::write(&path, &jpeg).unwrap();

        let source = crate::fs::ImageSource::open(&path).unwrap();
        let generation = AtomicU64::new(1);

        // Normal full auxiliary sequence uses exactly 2 full SHA-256 passes.
        crate::fs::reset_test_sha256_pass_count();
        let result = super::run_within_witness_bracket(
            &source,
            || generation.load(Ordering::Acquire) == 1,
            || {
                let anim =
                    crate::animated::DecodedAnimation::load_background_within_witness_bracket(
                        &path,
                        &source,
                        &generation,
                        1,
                    )
                    .unwrap();
                let pages = crate::pages::DecodedPages::load_background_within_witness_bracket(
                    &path,
                    &source,
                    &generation,
                    1,
                )
                .unwrap();
                let details = super::ImageDetails::load_from_source_within_witness_bracket(
                    &path,
                    &source,
                    || generation.load(Ordering::Acquire) == 1,
                );
                let rating =
                    crate::ratings::observe_source_within_witness_bracket(&source, &path, || {
                        generation.load(Ordering::Acquire) == 1
                    });
                (
                    anim.is_some(),
                    pages.is_some(),
                    details.file_bytes,
                    rating.capability,
                )
            },
            || {
                (
                    false,
                    false,
                    None,
                    crate::ratings::RatingWriteCapability::UnsafeSource,
                )
            },
        )
        .expect("current generation completes");
        assert_eq!(crate::fs::test_sha256_pass_count(), 2);
        assert_eq!(result.2, Some(jpeg.len() as u64));
        assert_eq!(
            result.3,
            crate::ratings::RatingWriteCapability::WritableJpeg
        );

        // Cancelled before leading check returns None without running inspect.
        let mut ran = false;
        let cancelled = super::run_within_witness_bracket(
            &source,
            || false,
            || {
                ran = true;
                1_u8
            },
            || 0_u8,
        );
        assert_eq!(cancelled, None);
        assert!(!ran);

        // Same-length in-place rewrite between stages fails closed at trailing check.
        let mut rewritten = jpeg.clone();
        let last = rewritten.len() - 1;
        rewritten[last] ^= 0x01;
        let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
        let between = super::run_within_witness_bracket(
            &source,
            || true,
            || {
                let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
                file.write_all(&rewritten).unwrap();
                file.set_modified(mtime).unwrap();
                1_u8
            },
            || 0_u8,
        );
        assert_eq!(between, Some(0));

        // Leading check after rewrite returns Some(fail_closed()) instead of None.
        let leading = super::run_within_witness_bracket(&source, || true, || 1_u8, || 0_u8);
        assert_eq!(leading, Some(0));
    }
}
