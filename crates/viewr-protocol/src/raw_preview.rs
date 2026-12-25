//! Pure-Rust, zero-dependency embedded baseline JPEG preview extraction for
//! supported camera RAW containers (`DNG`, `ARW`, `CR2`, `CR3`, `NEF`, `RAF`,
//! `ORF`, `RW2`).
//!
//! Only baseline `SOF0` JPEG previews are ever accepted; sensor RAW planes and
//! lossless `SOF3` frames are rejected or ignored so full RAW develop remains
//! cleanly separated from preview viewing.

use std::collections::BTreeSet;

/// One bounds-checked, dimension-validated baseline JPEG preview inside a RAW
/// container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewCandidate {
    /// Byte offset of the JPEG preview within the container slice.
    pub offset: usize,
    /// Byte length of the JPEG preview within the container slice.
    pub len: usize,
    /// Baseline `SOF0` pixel width.
    pub width: u32,
    /// Baseline `SOF0` pixel height.
    pub height: u32,
    /// Optional container-level EXIF orientation tag (`1..=8`) from IFD0 / `CMT1`.
    pub container_orientation: Option<u8>,
}

const MAX_IFDS: usize = 32;
const MAX_ENTRIES: u16 = 64;
const MAX_VALUE_COUNT: u32 = 16;

const TIFF_MAGIC: u16 = 42;
const OLYMPUS_MAGIC_RO: u16 = 0x4F52;
const OLYMPUS_MAGIC_OR: u16 = 0x524F;
const OLYMPUS_MAGIC_RS: u16 = 0x5352;
const PANASONIC_MAGIC: u16 = 0x0055;

const TYPE_BYTE: u16 = 1;
const TYPE_SHORT: u16 = 3;
const TYPE_LONG: u16 = 4;
const TYPE_UNDEFINED: u16 = 7;
const TYPE_IFD: u16 = 13;

const TAG_PANASONIC_JPG_FROM_RAW: u16 = 0x002E;
const TAG_NEW_SUBFILE_TYPE: u16 = 254;
const TAG_COMPRESSION: u16 = 259;
const TAG_STRIP_OFFSETS: u16 = 273;
const TAG_ORIENTATION: u16 = 274;
const TAG_STRIP_BYTE_COUNTS: u16 = 279;
const TAG_SUB_IFD: u16 = 330;
const TAG_JPEG_INTERCHANGE_FORMAT: u16 = 513;
const TAG_JPEG_INTERCHANGE_FORMAT_LENGTH: u16 = 514;
const TAG_EXIF_IFD: u16 = 0x8769;
const TAG_OLYMPUS_CAMERA_SETTINGS: u16 = 0x2020;
const TAG_OLYMPUS_PREVIEW_START: u16 = 0x0101;
const TAG_OLYMPUS_PREVIEW_LENGTH: u16 = 0x0102;

const COMPRESSION_OLD_JPEG: u32 = 6;
const COMPRESSION_JPEG: u32 = 7;
const NEW_SUBFILE_REDUCED: u32 = 1;
const SOF0: u8 = 0xC0;

const RAF_HEADER: &[u8; 16] = b"FUJIFILMCCD-RAW ";
const RAF_OFFSET_AT: usize = 84;
const RAF_LEN_AT: usize = 88;
const RAF_MIN_DATA_OFFSET: usize = 92;

const CR3_MAX_FTYP_BYTES: usize = 1024;
const CR3_MAX_BOXES: usize = 256;
const CR3_MAX_BOX_DEPTH: u8 = 6;
const CR3_UUID_META: [u8; 16] = [
    0x85, 0xC0, 0xB6, 0x87, 0x82, 0x0F, 0x11, 0xE0, 0x81, 0x11, 0xF4, 0xCE, 0x46, 0x2B, 0x6A, 0x48,
];
const CR3_UUID_PRVW: [u8; 16] = [
    0xEA, 0xF4, 0x2B, 0x5E, 0x1C, 0x98, 0x4B, 0x88, 0xB9, 0xFB, 0xB7, 0xDC, 0x40, 0x6E, 0x4D, 0x16,
];

/// Extract all valid baseline `SOF0` JPEG preview candidates for `format`,
/// sorted largest area first.
#[must_use]
pub fn embedded_baseline_previews(format: &str, bytes: &[u8]) -> Vec<PreviewCandidate> {
    let mut found = match format {
        "dng" | "arw" => tiff_previews(bytes, TiffFlavor::ReducedOnly),
        "cr2" => tiff_previews(bytes, TiffFlavor::Cr2),
        "nef" => tiff_previews(bytes, TiffFlavor::Nef),
        "orf" => tiff_previews(bytes, TiffFlavor::Orf),
        "rw2" => tiff_previews(bytes, TiffFlavor::Rw2),
        "raf" => raf_previews(bytes),
        "cr3" => cr3_previews(bytes),
        _ => Vec::new(),
    };
    found.sort_by_key(|candidate| {
        std::cmp::Reverse(u64::from(candidate.width) * u64::from(candidate.height))
    });
    found
}

/// Validate a baseline `SOF0` JPEG stream and return its pixel dimensions.
///
/// Rejects progressive/lossless frames (`SOF2`/`SOF3`/etc.), truncated streams
/// lacking a tail EOI marker, marker/metadata bombs, non-interleaved multi-scan
/// frames, and any dimensions exceeding [`crate::checked_rgba_len`].
#[must_use]
pub fn baseline_size(jpeg: &[u8]) -> Option<(u32, u32)> {
    const MAX_JPEG_MARKERS: usize = 4096;
    const MAX_JPEG_METADATA_BYTES: usize = 16 * 1024 * 1024;

    if jpeg.first().copied() != Some(0xFF) || jpeg.get(1).copied() != Some(0xD8) {
        return None;
    }
    if !tail_has_eoi(jpeg) {
        return None;
    }
    let mut index = 2usize;
    let mut markers = 0usize;
    let mut metadata_bytes = 0usize;
    let mut dimensions: Option<(u32, u32)> = None;
    let mut frame_components: Option<u8> = None;
    while index + 1 < jpeg.len() {
        if jpeg.get(index).copied() != Some(0xFF) {
            return None;
        }
        while jpeg.get(index).copied() == Some(0xFF) {
            index += 1;
        }
        let marker = *jpeg.get(index)?;
        index += 1;
        markers += 1;
        if markers > MAX_JPEG_MARKERS {
            return None;
        }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        if marker == 0xD9 {
            return None;
        }
        let length = usize::from(u16::from_be_bytes(
            jpeg.get(index..index + 2)?.try_into().ok()?,
        ));
        if length < 2 || index.checked_add(length)? > jpeg.len() {
            return None;
        }
        if marker == 0xDA {
            // Reached Start of Scan (SOS). Require a single interleaved scan
            // covering all frame components so non-interleaved multi-scan
            // payloads cannot smuggle unbounded metadata markers after SOS.
            let total_components = frame_components?;
            if length < 3 {
                return None;
            }
            let scan_components = *jpeg.get(index + 2)?;
            if scan_components != total_components || scan_components == 0 {
                return None;
            }
            return dimensions;
        }
        if is_sof(marker) {
            if marker != SOF0 || length < 8 || dimensions.is_some() {
                return None;
            }
            let height = u32::from(u16::from_be_bytes(
                jpeg.get(index + 3..index + 5)?.try_into().ok()?,
            ));
            let width = u32::from(u16::from_be_bytes(
                jpeg.get(index + 5..index + 7)?.try_into().ok()?,
            ));
            let components = *jpeg.get(index + 7)?;
            if components == 0 {
                return None;
            }
            if crate::checked_rgba_len(width, height).is_err() {
                return None;
            }
            dimensions = Some((width, height));
            frame_components = Some(components);
        } else if (0xE0..=0xEF).contains(&marker) || marker == 0xFE {
            metadata_bytes = metadata_bytes.checked_add(length)?;
            if metadata_bytes > MAX_JPEG_METADATA_BYTES {
                return None;
            }
        }
        index = index.checked_add(length)?;
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TiffFlavor {
    ReducedOnly,
    Cr2,
    Nef,
    Orf,
    Rw2,
}

impl TiffFlavor {
    fn accepts_magic(self, magic: u16) -> bool {
        match self {
            Self::ReducedOnly | Self::Cr2 | Self::Nef => magic == TIFF_MAGIC,
            Self::Orf => matches!(
                magic,
                TIFF_MAGIC | OLYMPUS_MAGIC_RO | OLYMPUS_MAGIC_OR | OLYMPUS_MAGIC_RS
            ),
            Self::Rw2 => matches!(magic, TIFF_MAGIC | PANASONIC_MAGIC),
        }
    }
}

struct ParsedIfd {
    next: Option<usize>,
    child_ifds: Vec<usize>,
    orientation: Option<u8>,
    previews: Vec<(usize, usize)>,
}

fn tiff_previews(bytes: &[u8], flavor: TiffFlavor) -> Vec<PreviewCandidate> {
    let Some(le) = tiff_little_endian(bytes, flavor) else {
        return Vec::new();
    };
    let Some(first) = read_u32(bytes, 4, le).and_then(|offset| usize::try_from(offset).ok()) else {
        return Vec::new();
    };
    let mut queue = vec![first];
    let mut seen = BTreeSet::new();
    let mut seen_ranges = BTreeSet::new();
    let mut found = Vec::new();
    let mut ifd0_orientation: Option<u8> = None;

    while let Some(offset) = queue.pop() {
        if !seen.insert(offset) {
            continue;
        }
        if seen.len() > MAX_IFDS {
            break;
        }
        let Some(ifd) = parse_tiff_ifd(bytes, offset, le, flavor) else {
            continue;
        };
        if offset == first {
            ifd0_orientation = ifd.orientation;
        }
        if let Some(next) = ifd.next {
            queue.push(next);
        }
        queue.extend(ifd.child_ifds);
        for (start, len) in ifd.previews {
            if !seen_ranges.insert((start, len)) {
                continue;
            }
            if let Some(candidate) = validated_candidate(bytes, start, len, None) {
                found.push(candidate);
            }
        }
    }

    if let Some(orientation) = ifd0_orientation {
        for candidate in &mut found {
            candidate.container_orientation = Some(orientation);
        }
    }
    found
}

fn tiff_little_endian(bytes: &[u8], flavor: TiffFlavor) -> Option<bool> {
    let order = bytes.get(..2)?;
    let le = match order {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let magic = read_u16(bytes, 2, le)?;
    flavor.accepts_magic(magic).then_some(le)
}

struct IfdSpanTags {
    flavor: TiffFlavor,
    reduced: bool,
    compression: Option<u32>,
    jpeg_at: Option<u32>,
    jpeg_len: Option<u32>,
    strip_at: Option<u32>,
    strip_len: Option<u32>,
    strip_count: u32,
    olympus_preview_at: Option<u32>,
    olympus_preview_len: Option<u32>,
}

fn push_span_pair(out: &mut Vec<(usize, usize)>, at: Option<u32>, len: Option<u32>) -> bool {
    if let (Some(at), Some(len)) = (at, len)
        && let (Ok(at), Ok(len)) = (usize::try_from(at), usize::try_from(len))
    {
        out.push((at, len));
        return true;
    }
    false
}

fn collect_ifd_previews(tags: &IfdSpanTags, previews: &mut Vec<(usize, usize)>) {
    let is_jpeg_compressed = matches!(
        tags.compression,
        Some(COMPRESSION_OLD_JPEG | COMPRESSION_JPEG)
    );
    if matches!(tags.flavor, TiffFlavor::ReducedOnly) {
        if tags.reduced
            && is_jpeg_compressed
            && !push_span_pair(previews, tags.jpeg_at, tags.jpeg_len)
            && tags.strip_count == 1
        {
            push_span_pair(previews, tags.strip_at, tags.strip_len);
        }
        return;
    }
    if is_jpeg_compressed || tags.compression.is_none() {
        push_span_pair(previews, tags.jpeg_at, tags.jpeg_len);
    }
    if is_jpeg_compressed && tags.strip_count == 1 {
        push_span_pair(previews, tags.strip_at, tags.strip_len);
    }
    if tags.flavor == TiffFlavor::Orf {
        push_span_pair(previews, tags.olympus_preview_at, tags.olympus_preview_len);
    }
}

fn parse_tiff_ifd(bytes: &[u8], offset: usize, le: bool, flavor: TiffFlavor) -> Option<ParsedIfd> {
    let count = read_u16(bytes, offset, le)?;
    if count > MAX_ENTRIES {
        return None;
    }
    let table = offset.checked_add(2)?;
    let entry_bytes = usize::from(count).checked_mul(12)?;
    let next_at = table.checked_add(entry_bytes)?;
    bytes.get(table..next_at.checked_add(4)?)?;

    let mut tags = IfdSpanTags {
        flavor,
        reduced: false,
        compression: None,
        jpeg_at: None,
        jpeg_len: None,
        strip_at: None,
        strip_len: None,
        strip_count: 0,
        olympus_preview_at: None,
        olympus_preview_len: None,
    };
    let mut orientation = None;
    let mut child_ifds = Vec::new();
    let mut previews = Vec::new();

    for index in 0..count {
        let entry = table + usize::from(index) * 12;
        match read_u16(bytes, entry, le)? {
            TAG_NEW_SUBFILE_TYPE => {
                tags.reduced =
                    scalar(bytes, entry, le).is_some_and(|value| value & NEW_SUBFILE_REDUCED != 0);
            }
            TAG_COMPRESSION => tags.compression = scalar(bytes, entry, le),
            TAG_ORIENTATION => {
                orientation = scalar(bytes, entry, le)
                    .and_then(|value| u8::try_from(value).ok())
                    .filter(|value| (1..=8).contains(value));
            }
            TAG_JPEG_INTERCHANGE_FORMAT => tags.jpeg_at = scalar(bytes, entry, le),
            TAG_JPEG_INTERCHANGE_FORMAT_LENGTH => tags.jpeg_len = scalar(bytes, entry, le),
            TAG_STRIP_OFFSETS => {
                if let Some(values) = entry_values(bytes, entry, le) {
                    tags.strip_count = u32::try_from(values.len()).unwrap_or(0);
                    tags.strip_at = values.first().copied();
                }
            }
            TAG_STRIP_BYTE_COUNTS => {
                tags.strip_len =
                    entry_values(bytes, entry, le).and_then(|values| values.first().copied());
            }
            TAG_SUB_IFD => {
                if let Some(values) = entry_values(bytes, entry, le) {
                    child_ifds.extend(
                        values
                            .into_iter()
                            .map(usize::try_from)
                            .filter_map(Result::ok)
                            .filter(|value| *value != 0),
                    );
                }
            }
            TAG_EXIF_IFD | TAG_OLYMPUS_CAMERA_SETTINGS if flavor == TiffFlavor::Orf => {
                if let Some(ptr) = scalar(bytes, entry, le).and_then(|v| usize::try_from(v).ok())
                    && ptr != 0
                {
                    child_ifds.push(ptr);
                }
            }
            TAG_OLYMPUS_PREVIEW_START if flavor == TiffFlavor::Orf => {
                tags.olympus_preview_at = scalar(bytes, entry, le);
            }
            TAG_OLYMPUS_PREVIEW_LENGTH if flavor == TiffFlavor::Orf => {
                tags.olympus_preview_len = scalar(bytes, entry, le);
            }
            TAG_PANASONIC_JPG_FROM_RAW if flavor == TiffFlavor::Rw2 => {
                if let Some(span) = raw_byte_span(bytes, entry, le) {
                    previews.push(span);
                }
            }
            _ => {}
        }
    }

    let next = read_u32(bytes, next_at, le)
        .filter(|value| *value != 0)
        .and_then(|value| usize::try_from(value).ok());
    collect_ifd_previews(&tags, &mut previews);

    Some(ParsedIfd {
        next,
        child_ifds,
        orientation,
        previews,
    })
}

fn raw_byte_span(bytes: &[u8], entry: usize, le: bool) -> Option<(usize, usize)> {
    let kind = read_u16(bytes, entry + 2, le)?;
    if !matches!(kind, TYPE_BYTE | TYPE_UNDEFINED) {
        return None;
    }
    let count = read_u32(bytes, entry + 4, le)?;
    if count <= 4 {
        return None;
    }
    let offset = usize::try_from(read_u32(bytes, entry + 8, le)?).ok()?;
    let len = usize::try_from(count).ok()?;
    bytes.get(offset..offset.checked_add(len)?)?;
    Some((offset, len))
}

fn entry_values(bytes: &[u8], entry: usize, le: bool) -> Option<Vec<u32>> {
    let kind = read_u16(bytes, entry + 2, le)?;
    let count = read_u32(bytes, entry + 4, le)?;
    if count == 0 || count > MAX_VALUE_COUNT {
        return None;
    }
    let size = match kind {
        TYPE_SHORT => 2usize,
        TYPE_LONG | TYPE_IFD => 4,
        _ => return None,
    };
    let count_usize = usize::try_from(count).ok()?;
    let total = size.checked_mul(count_usize)?;
    let inline = bytes.get(entry + 8..entry + 12)?;
    let raw = if total <= 4 {
        inline.get(..total)?
    } else {
        let start = usize::try_from(read_u32(bytes, entry + 8, le)?).ok()?;
        bytes.get(start..start.checked_add(total)?)?
    };
    let mut values = Vec::with_capacity(count_usize);
    for index in 0..count_usize {
        let at = index * size;
        let value = if size == 2 {
            u32::from(read_u16(raw, at, le)?)
        } else {
            read_u32(raw, at, le)?
        };
        values.push(value);
    }
    Some(values)
}

fn scalar(bytes: &[u8], entry: usize, le: bool) -> Option<u32> {
    let mut values = entry_values(bytes, entry, le)?;
    if values.len() == 1 {
        values.pop()
    } else {
        None
    }
}

fn raf_previews(bytes: &[u8]) -> Vec<PreviewCandidate> {
    if bytes.get(..RAF_HEADER.len()) != Some(RAF_HEADER.as_slice()) {
        return Vec::new();
    }
    let Some(raw_offset) = read_u32(bytes, RAF_OFFSET_AT, false) else {
        return Vec::new();
    };
    let Some(raw_len) = read_u32(bytes, RAF_LEN_AT, false) else {
        return Vec::new();
    };
    let Ok(offset) = usize::try_from(raw_offset) else {
        return Vec::new();
    };
    let Ok(len) = usize::try_from(raw_len) else {
        return Vec::new();
    };
    if offset < RAF_MIN_DATA_OFFSET || len == 0 {
        return Vec::new();
    }
    validated_candidate(bytes, offset, len, None)
        .into_iter()
        .collect()
}

struct BmffBox {
    box_type: [u8; 4],
    payload_start: usize,
    box_end: usize,
}

fn read_bmff_box(bytes: &[u8], offset: usize, parent_end: usize) -> Option<BmffBox> {
    if offset.checked_add(8)? > parent_end || parent_end > bytes.len() {
        return None;
    }
    let size32 = u32::from_be_bytes(bytes.get(offset..offset + 4)?.try_into().ok()?);
    let box_type: [u8; 4] = bytes.get(offset + 4..offset + 8)?.try_into().ok()?;
    let (header_len, box_end) = match size32 {
        0 => (8usize, parent_end),
        1 => {
            if offset.checked_add(16)? > parent_end {
                return None;
            }
            let size64 = u64::from_be_bytes(bytes.get(offset + 8..offset + 16)?.try_into().ok()?);
            if size64 < 16 {
                return None;
            }
            let size = usize::try_from(size64).ok()?;
            (16usize, offset.checked_add(size)?)
        }
        2..=7 => return None,
        n => {
            let size = usize::try_from(n).ok()?;
            (8usize, offset.checked_add(size)?)
        }
    };
    if box_end > parent_end || box_end <= offset {
        return None;
    }
    let payload_start = offset.checked_add(header_len)?;
    if payload_start > box_end {
        return None;
    }
    Some(BmffBox {
        box_type,
        payload_start,
        box_end,
    })
}

fn cr3_ftyp_valid(bytes: &[u8]) -> Option<usize> {
    let ftyp = read_bmff_box(bytes, 0, bytes.len())?;
    if &ftyp.box_type != b"ftyp" {
        return None;
    }
    let payload = bytes.get(ftyp.payload_start..ftyp.box_end)?;
    if payload.len() < 8 || payload.len() > CR3_MAX_FTYP_BYTES {
        return None;
    }
    let major = payload.get(0..4)?;
    let compatible = payload
        .get(8..)?
        .as_chunks::<4>()
        .0
        .iter()
        .any(|b| b == b"crx ");
    if major != b"crx " && !compatible {
        return None;
    }
    Some(ftyp.box_end)
}

fn cr3_previews(bytes: &[u8]) -> Vec<PreviewCandidate> {
    let Some(start) = cr3_ftyp_valid(bytes) else {
        return Vec::new();
    };
    let mut stack = vec![(start, bytes.len(), 0u8)];
    let mut boxes_seen = 0usize;
    let mut seen_ranges = BTreeSet::new();
    let mut found = Vec::new();
    let mut orientation: Option<u8> = None;

    while let Some((cursor, container_end, depth)) = stack.last_mut() {
        if *cursor >= *container_end {
            stack.pop();
            continue;
        }
        boxes_seen += 1;
        if boxes_seen > CR3_MAX_BOXES {
            break;
        }
        let Some(bx) = read_bmff_box(bytes, *cursor, *container_end) else {
            stack.pop();
            continue;
        };
        *cursor = bx.box_end;

        let child_depth = depth.saturating_add(1);
        match &bx.box_type {
            b"moov" if child_depth <= CR3_MAX_BOX_DEPTH => {
                stack.push((bx.payload_start, bx.box_end, child_depth));
            }
            b"uuid" if child_depth <= CR3_MAX_BOX_DEPTH => {
                let Some(uuid_end) = bx
                    .payload_start
                    .checked_add(16)
                    .filter(|&end| end <= bx.box_end)
                else {
                    continue;
                };
                let Some(uuid) = bytes.get(bx.payload_start..uuid_end) else {
                    continue;
                };
                if uuid == CR3_UUID_META {
                    if uuid_end < bx.box_end {
                        stack.push((uuid_end, bx.box_end, child_depth));
                    }
                } else if uuid == CR3_UUID_PRVW {
                    let body_start = uuid_end;
                    let uuid_body = bytes.get(body_start..bx.box_end).unwrap_or_default();
                    // Canon CR3 embeds either nested boxes directly after the
                    // UUID or after an 8-byte FullBox/flags prefix.
                    let sub_start = if uuid_body.get(4..8).is_some_and(|tag| tag == b"PRVW") {
                        body_start
                    } else if uuid_body.get(12..16).is_some_and(|tag| tag == b"PRVW") {
                        body_start.saturating_add(8)
                    } else {
                        body_start
                    };
                    if sub_start < bx.box_end {
                        stack.push((sub_start, bx.box_end, child_depth));
                    }
                }
            }
            b"CMT1" => {
                if orientation.is_none()
                    && let Some(cmt) = bytes.get(bx.payload_start..bx.box_end)
                {
                    orientation = tiff_ifd0_orientation(cmt);
                }
            }
            b"PRVW" => {
                extract_cr3_jpeg_box(
                    bytes,
                    bx.payload_start,
                    bx.box_end,
                    12,
                    &mut seen_ranges,
                    &mut found,
                );
            }
            b"THMB" => {
                extract_cr3_jpeg_box(
                    bytes,
                    bx.payload_start,
                    bx.box_end,
                    8,
                    &mut seen_ranges,
                    &mut found,
                );
            }
            _ => {}
        }
    }

    if let Some(orient) = orientation {
        for candidate in &mut found {
            candidate.container_orientation = Some(orient);
        }
    }
    found
}

fn extract_cr3_jpeg_box(
    bytes: &[u8],
    payload_start: usize,
    box_end: usize,
    len_field_rel_offset: usize,
    seen_ranges: &mut BTreeSet<(usize, usize)>,
    found: &mut Vec<PreviewCandidate>,
) {
    let Some(header_end) = payload_start.checked_add(16).filter(|&end| end <= box_end) else {
        return;
    };
    let Some(header) = bytes.get(payload_start..header_end) else {
        return;
    };
    let Some(len_end) = len_field_rel_offset.checked_add(4) else {
        return;
    };
    let Some(len_bytes) = header.get(len_field_rel_offset..len_end) else {
        return;
    };
    let Ok(len_arr) = len_bytes.try_into() else {
        return;
    };
    let Ok(jpeg_len) = usize::try_from(u32::from_be_bytes(len_arr)) else {
        return;
    };
    if jpeg_len == 0 {
        return;
    }
    let jpeg_start = header_end;
    if jpeg_start
        .checked_add(jpeg_len)
        .is_none_or(|end| end > box_end)
    {
        return;
    }
    if !seen_ranges.insert((jpeg_start, jpeg_len)) {
        return;
    }
    if let Some(candidate) = validated_candidate(bytes, jpeg_start, jpeg_len, None) {
        found.push(candidate);
    }
}

fn tiff_ifd0_orientation(bytes: &[u8]) -> Option<u8> {
    let le = tiff_little_endian(bytes, TiffFlavor::Cr2)?;
    let first = usize::try_from(read_u32(bytes, 4, le)?).ok()?;
    let count = read_u16(bytes, first, le)?;
    if count > MAX_ENTRIES {
        return None;
    }
    let table = first.checked_add(2)?;
    let entry_bytes = usize::from(count).checked_mul(12)?;
    bytes.get(table..table.checked_add(entry_bytes)?)?;
    for index in 0..count {
        let entry = table + usize::from(index) * 12;
        if read_u16(bytes, entry, le)? == TAG_ORIENTATION {
            return scalar(bytes, entry, le)
                .and_then(|value| u8::try_from(value).ok())
                .filter(|value| (1..=8).contains(value));
        }
    }
    None
}

fn validated_candidate(
    bytes: &[u8],
    offset: usize,
    len: usize,
    container_orientation: Option<u8>,
) -> Option<PreviewCandidate> {
    let end = offset.checked_add(len)?;
    let jpeg = bytes.get(offset..end)?;
    let (width, height) = baseline_size(jpeg)?;
    Some(PreviewCandidate {
        offset,
        len,
        width,
        height,
        container_orientation,
    })
}

fn is_sof(marker: u8) -> bool {
    (0xC0..=0xCF).contains(&marker) && marker != 0xC4 && marker != 0xC8 && marker != 0xCC
}

fn tail_has_eoi(jpeg: &[u8]) -> bool {
    let start = jpeg.len().saturating_sub(4096);
    jpeg.get(start..)
        .is_some_and(|tail| tail.windows(2).any(|pair| pair == [0xFF, 0xD9]))
}

fn read_u16(bytes: &[u8], offset: usize, le: bool) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let raw: [u8; 2] = bytes.get(offset..end)?.try_into().ok()?;
    Some(if le {
        u16::from_le_bytes(raw)
    } else {
        u16::from_be_bytes(raw)
    })
}

fn read_u32(bytes: &[u8], offset: usize, le: bool) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let raw: [u8; 4] = bytes.get(offset..end)?.try_into().ok()?;
    Some(if le {
        u32::from_le_bytes(raw)
    } else {
        u32::from_be_bytes(raw)
    })
}

#[cfg(test)]
mod tests {
    use super::{
        CR3_UUID_META, CR3_UUID_PRVW, RAF_HEADER, baseline_size, embedded_baseline_previews,
        read_u16, read_u32,
    };

    /// Minimal valid baseline `SOF0` JPEG stream encoding `width x height`.
    fn synthetic_baseline_jpeg(width: u16, height: u16) -> Vec<u8> {
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08];
        jpeg.extend(height.to_be_bytes());
        jpeg.extend(width.to_be_bytes());
        jpeg.extend_from_slice(&[0x03, 0x01, 0x11, 0x00, 0x02, 0x11, 0x00, 0x03, 0x11, 0x00]);
        jpeg.extend_from_slice(&[
            0xFF, 0xDA, 0x00, 0x0C, 0x03, 0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x00, 0x3F, 0x00,
        ]);
        jpeg.extend_from_slice(&[0x00, 0xFF, 0xD9]);
        jpeg
    }

    fn endian_u16(le: bool, v: u16) -> [u8; 2] {
        if le { v.to_le_bytes() } else { v.to_be_bytes() }
    }

    fn endian_u32(le: bool, v: u32) -> [u8; 4] {
        if le { v.to_le_bytes() } else { v.to_be_bytes() }
    }

    fn tiff_entry(le: bool, tag: u16, kind: u16, count: u32, value: u32) -> [u8; 12] {
        let mut out = [0u8; 12];
        out[0..2].copy_from_slice(&endian_u16(le, tag));
        out[2..4].copy_from_slice(&endian_u16(le, kind));
        out[4..8].copy_from_slice(&endian_u32(le, count));
        if kind == 3 && count == 1 {
            out[8..10].copy_from_slice(&endian_u16(le, u16::try_from(value).unwrap()));
        } else {
            out[8..12].copy_from_slice(&endian_u32(le, value));
        }
        out
    }

    fn build_ifd(le: bool, entries: &[[u8; 12]], next: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(endian_u16(le, u16::try_from(entries.len()).unwrap()));
        for entry in entries {
            out.extend_from_slice(entry);
        }
        out.extend(endian_u32(le, next));
        out
    }

    fn bmff_box(tag: [u8; 4], payload: &[u8]) -> Vec<u8> {
        let size = u32::try_from(8 + payload.len()).unwrap();
        let mut out = Vec::with_capacity(usize::try_from(size).unwrap());
        out.extend_from_slice(&size.to_be_bytes());
        out.extend_from_slice(&tag);
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn tiff_formats_extract_largest_preview_and_orientation() {
        let small = synthetic_baseline_jpeg(16, 12);
        let large = synthetic_baseline_jpeg(64, 48);

        for le in [true, false] {
            let sub_at = 8 + 2 + 12 * 2 + 4;
            let small_at = sub_at + 2 + 12 * 3 + 4;
            let large_at = small_at + small.len();
            let ifd0 = build_ifd(
                le,
                &[
                    tiff_entry(le, 274, 3, 1, 6),
                    tiff_entry(le, 330, 4, 1, u32::try_from(sub_at).unwrap()),
                ],
                0,
            );
            let sub = build_ifd(
                le,
                &[
                    tiff_entry(le, 259, 3, 1, 6),
                    tiff_entry(le, 513, 4, 1, u32::try_from(large_at).unwrap()),
                    tiff_entry(le, 514, 4, 1, u32::try_from(large.len()).unwrap()),
                ],
                0,
            );
            let mut doc = Vec::new();
            doc.extend_from_slice(if le { b"II" } else { b"MM" });
            doc.extend_from_slice(&endian_u16(le, 42));
            doc.extend_from_slice(&endian_u32(le, 8));
            doc.extend_from_slice(&ifd0);
            doc.extend_from_slice(&sub);
            assert_eq!(doc.len(), small_at);
            doc.extend_from_slice(&small);
            doc.extend_from_slice(&large);

            for format in ["cr2", "nef"] {
                let candidates = embedded_baseline_previews(format, &doc);
                assert_eq!(candidates.len(), 1, "{format} le={le}");
                assert_eq!(candidates[0].width, 64);
                assert_eq!(candidates[0].height, 48);
                assert_eq!(candidates[0].container_orientation, Some(6));
            }
            // DNG/ARW require reduced subfile type tag; omitted here so stays empty.
            assert_eq!(embedded_baseline_previews("dng", &doc), []);
        }
    }

    #[test]
    fn orf_handles_olympus_magic_and_preview_tags() {
        let thumb = synthetic_baseline_jpeg(16, 12);
        let full = synthetic_baseline_jpeg(80, 60);
        let cam_at = 8 + 2 + 12 * 5 + 4;
        let thumb_at = cam_at + 2 + 12 * 2 + 4;
        let full_at = thumb_at + thumb.len();

        let ifd0 = build_ifd(
            true,
            &[
                tiff_entry(true, 274, 3, 1, 8),
                tiff_entry(true, 259, 3, 1, 6),
                tiff_entry(true, 513, 4, 1, u32::try_from(thumb_at).unwrap()),
                tiff_entry(true, 514, 4, 1, u32::try_from(thumb.len()).unwrap()),
                tiff_entry(true, 0x2020, 4, 1, u32::try_from(cam_at).unwrap()),
            ],
            0,
        );
        let cam = build_ifd(
            true,
            &[
                tiff_entry(true, 0x0101, 4, 1, u32::try_from(full_at).unwrap()),
                tiff_entry(true, 0x0102, 4, 1, u32::try_from(full.len()).unwrap()),
            ],
            0,
        );

        let mut orf = Vec::new();
        orf.extend_from_slice(b"IIRO");
        orf.extend_from_slice(&8u32.to_le_bytes());
        orf.extend_from_slice(&ifd0);
        orf.extend_from_slice(&cam);
        assert_eq!(orf.len(), thumb_at);
        orf.extend_from_slice(&thumb);
        orf.extend_from_slice(&full);

        let candidates = embedded_baseline_previews("orf", &orf);
        assert_eq!(candidates.len(), 2);
        assert_eq!((candidates[0].width, candidates[0].height), (80, 60));
        assert_eq!(candidates[0].container_orientation, Some(8));
    }

    #[test]
    fn rw2_handles_panasonic_magic_and_jpg_from_raw_tag() {
        let preview = synthetic_baseline_jpeg(72, 48);
        let jpeg_at = 8 + 2 + 12 * 2 + 4;
        let ifd0 = build_ifd(
            true,
            &[
                tiff_entry(true, 274, 3, 1, 3),
                tiff_entry(
                    true,
                    0x002E,
                    7,
                    u32::try_from(preview.len()).unwrap(),
                    u32::try_from(jpeg_at).unwrap(),
                ),
            ],
            0,
        );
        let mut rw2 = Vec::new();
        rw2.extend_from_slice(b"II\x55\x00");
        rw2.extend_from_slice(&8u32.to_le_bytes());
        rw2.extend_from_slice(&ifd0);
        assert_eq!(rw2.len(), jpeg_at);
        rw2.extend_from_slice(&preview);

        let candidates = embedded_baseline_previews("rw2", &rw2);
        assert_eq!(candidates.len(), 1);
        assert_eq!((candidates[0].width, candidates[0].height), (72, 48));
        assert_eq!(candidates[0].container_orientation, Some(3));
    }

    #[test]
    fn raf_extracts_big_endian_preview_and_rejects_bad_offsets() {
        let preview = synthetic_baseline_jpeg(96, 64);
        let mut raf = vec![0u8; 92];
        raf[..16].copy_from_slice(RAF_HEADER);
        let offset = 92u32;
        let len = u32::try_from(preview.len()).unwrap();
        raf[84..88].copy_from_slice(&offset.to_be_bytes());
        raf[88..92].copy_from_slice(&len.to_be_bytes());
        raf.extend_from_slice(&preview);

        let candidates = embedded_baseline_previews("raf", &raf);
        assert_eq!(candidates.len(), 1);
        assert_eq!((candidates[0].width, candidates[0].height), (96, 64));

        // Offset inside header (< 92) is refused.
        let mut bad = raf.clone();
        bad[84..88].copy_from_slice(&40u32.to_be_bytes());
        assert_eq!(embedded_baseline_previews("raf", &bad), []);
    }

    #[test]
    fn cr3_extracts_prvw_over_thmb_and_cmt1_orientation() {
        let thmb_jpeg = synthetic_baseline_jpeg(16, 12);
        let prvw_jpeg = synthetic_baseline_jpeg(128, 96);

        let mut cmt1_tiff = Vec::new();
        cmt1_tiff.extend_from_slice(b"II*\0");
        cmt1_tiff.extend_from_slice(&8u32.to_le_bytes());
        cmt1_tiff.extend_from_slice(&build_ifd(true, &[tiff_entry(true, 274, 3, 1, 6)], 0));
        let cmt1 = bmff_box(*b"CMT1", &cmt1_tiff);

        let mut thmb_payload = vec![0u8; 16];
        thmb_payload[4..6].copy_from_slice(&16u16.to_be_bytes());
        thmb_payload[6..8].copy_from_slice(&12u16.to_be_bytes());
        thmb_payload[8..12].copy_from_slice(&u32::try_from(thmb_jpeg.len()).unwrap().to_be_bytes());
        thmb_payload.extend_from_slice(&thmb_jpeg);
        let thmb = bmff_box(*b"THMB", &thmb_payload);

        let mut uuid_meta_payload = CR3_UUID_META.to_vec();
        uuid_meta_payload.extend_from_slice(&cmt1);
        uuid_meta_payload.extend_from_slice(&thmb);
        let uuid_meta = bmff_box(*b"uuid", &uuid_meta_payload);
        let moov = bmff_box(*b"moov", &uuid_meta);

        let mut prvw_payload = vec![0u8; 16];
        prvw_payload[6..8].copy_from_slice(&128u16.to_be_bytes());
        prvw_payload[8..10].copy_from_slice(&96u16.to_be_bytes());
        prvw_payload[12..16]
            .copy_from_slice(&u32::try_from(prvw_jpeg.len()).unwrap().to_be_bytes());
        prvw_payload.extend_from_slice(&prvw_jpeg);
        let prvw = bmff_box(*b"PRVW", &prvw_payload);

        let mut uuid_prvw_payload = CR3_UUID_PRVW.to_vec();
        uuid_prvw_payload.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 0]);
        uuid_prvw_payload.extend_from_slice(&prvw);
        let uuid_prvw = bmff_box(*b"uuid", &uuid_prvw_payload);

        let ftyp = bmff_box(*b"ftyp", b"crx \0\0\0\x01crx isom");
        let mut cr3 = Vec::new();
        cr3.extend_from_slice(&ftyp);
        cr3.extend_from_slice(&moov);
        cr3.extend_from_slice(&uuid_prvw);

        let candidates = embedded_baseline_previews("cr3", &cr3);
        assert_eq!(candidates.len(), 2);
        assert_eq!((candidates[0].width, candidates[0].height), (128, 96));
        assert_eq!((candidates[1].width, candidates[1].height), (16, 12));
        assert_eq!(candidates[0].container_orientation, Some(6));
        assert_eq!(candidates[1].container_orientation, Some(6));

        // Non-crx ftyp brand is rejected cleanly.
        let non_cr3 = bmff_box(*b"ftyp", b"heic\0\0\0\0mif1");
        assert_eq!(embedded_baseline_previews("cr3", &non_cr3), []);

        // Zero-length box / size < 8 stops cleanly without hanging.
        let mut bad_box = ftyp;
        bad_box.extend_from_slice(&[0, 0, 0, 4, b'm', b'o', b'o', b'v']);
        assert_eq!(embedded_baseline_previews("cr3", &bad_box), []);
    }

    #[test]
    fn overflowing_offsets_and_bad_jpeg_markers_do_not_panic() {
        assert_eq!(read_u16(&[1, 2, 3, 4], usize::MAX, true), None);
        assert_eq!(read_u32(&[1, 2, 3, 4], usize::MAX, false), None);

        let valid = synthetic_baseline_jpeg(4, 3);
        assert_eq!(baseline_size(&valid), Some((4, 3)));

        // Too many markers before SOS.
        let mut many_markers = vec![0xFF, 0xD8];
        for _ in 0..4100 {
            many_markers.extend_from_slice(&[0xFF, 0xE1, 0x00, 0x02]);
        }
        many_markers.extend_from_slice(&valid[2..]);
        assert_eq!(baseline_size(&many_markers), None);

        // Lossless SOF3 is rejected cleanly.
        let sof3 = [
            0xFF, 0xD8, 0xFF, 0xC3, 0x00, 0x0B, 0x08, 0x00, 0x10, 0x00, 0x10, 0x01, 0x01, 0x11,
            0x00, 0xFF, 0xD9,
        ];
        assert_eq!(baseline_size(&sof3), None);

        // Non-interleaved SOS rejected.
        let mut non_interleaved = valid.clone();
        let sos_pos = non_interleaved
            .windows(2)
            .position(|pair| pair == [0xFF, 0xDA])
            .unwrap();
        non_interleaved[sos_pos + 4] = 1;
        assert_eq!(baseline_size(&non_interleaved), None);

        // Short CR3 uuid box ending immediately after UUID must not peek into sibling boxes.
        let mut short_uuid = Vec::new();
        short_uuid.extend_from_slice(&24_u32.to_be_bytes());
        short_uuid.extend_from_slice(b"ftypcrx \x00\x00\x00\x00crx isom");
        let uuid_size = 8_u32 + 16_u32;
        let moov_size = 8_u32 + uuid_size + 8_u32;
        short_uuid.extend_from_slice(&moov_size.to_be_bytes());
        short_uuid.extend_from_slice(b"moov");
        short_uuid.extend_from_slice(&uuid_size.to_be_bytes());
        short_uuid.extend_from_slice(b"uuid");
        short_uuid.extend_from_slice(&CR3_UUID_PRVW);
        short_uuid.extend_from_slice(&8_u32.to_be_bytes());
        short_uuid.extend_from_slice(b"PRVW");
        assert_eq!(embedded_baseline_previews("cr3", &short_uuid), []);

        // Truncated uuid payload (< 16 bytes) and 4-byte uuid_body before a sibling PRVW box.
        let mut truncated_uuid = Vec::new();
        truncated_uuid.extend_from_slice(&24_u32.to_be_bytes());
        truncated_uuid.extend_from_slice(b"ftypcrx \x00\x00\x00\x00crx isom");
        let short_box = 8_u32 + 8_u32;
        let short_moov = 8_u32 + short_box + 8_u32;
        truncated_uuid.extend_from_slice(&short_moov.to_be_bytes());
        truncated_uuid.extend_from_slice(b"moov");
        truncated_uuid.extend_from_slice(&short_box.to_be_bytes());
        truncated_uuid.extend_from_slice(b"uuid");
        truncated_uuid.extend_from_slice(&CR3_UUID_PRVW[..8]);
        truncated_uuid.extend_from_slice(&8_u32.to_be_bytes());
        truncated_uuid.extend_from_slice(b"PRVW");
        assert_eq!(embedded_baseline_previews("cr3", &truncated_uuid), []);

        let mut four_byte_body = Vec::new();
        four_byte_body.extend_from_slice(&24_u32.to_be_bytes());
        four_byte_body.extend_from_slice(b"ftypcrx \x00\x00\x00\x00crx isom");
        let body_box = 8_u32 + 16_u32 + 4_u32;
        let body_moov = 8_u32 + body_box + 16_u32;
        four_byte_body.extend_from_slice(&body_moov.to_be_bytes());
        four_byte_body.extend_from_slice(b"moov");
        four_byte_body.extend_from_slice(&body_box.to_be_bytes());
        four_byte_body.extend_from_slice(b"uuid");
        four_byte_body.extend_from_slice(&CR3_UUID_PRVW);
        four_byte_body.extend_from_slice(&[0; 4]);
        four_byte_body.extend_from_slice(&16_u32.to_be_bytes());
        four_byte_body.extend_from_slice(b"PRVW\x00\x00\x00\x00\x00\x00\x00\x00");
        assert_eq!(embedded_baseline_previews("cr3", &four_byte_body), []);
    }
}
