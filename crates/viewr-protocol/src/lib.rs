//! Versioned IPC and decoded-image invariants shared by `viewr` and its worker.
//!
//! Encoded image bytes are framed with a validated format identifier rather than
//! a filesystem path. The main process opens user-selected files and the worker
//! therefore needs no dynamic filesystem grant.

pub mod raw_preview;

use std::io::{self, Read, Write};

const REQUEST_FRAME_MAGIC: [u8; 4] = *b"VWI2";
const RANGED_REQUEST_FRAME_MAGIC: [u8; 4] = *b"VWR2";
const RANGE_REPLY_FRAME_MAGIC: [u8; 4] = *b"VRC2";
const ACK_FRAME: [u8; 4] = *b"ACK2";
const RESPONSE_FRAME_MAGIC: [u8; 4] = *b"VRS2";
const REQUEST_FRAME_HEADER_BYTES: usize = 16;
const RESPONSE_FRAME_HEADER_BYTES: usize = 9;
/// Reserved format identifier for the package-level protocol handshake.
pub const PROBE_FORMAT: &str = "probe";
/// Largest format identifier accepted by the worker protocol.
pub const MAX_FORMAT_BYTES: usize = 16;
/// Largest encoded image accepted by the worker protocol.
pub const MAX_ENCODED_INPUT_BYTES: u64 = 512 * 1024 * 1024;
/// Largest initial prefix sent when starting a ranged RAW preview request.
pub const MAX_RAW_PREFIX_BYTES: usize = 1024 * 1024;
/// Maximum interactive range-request rounds permitted per RAW preview decode.
pub const MAX_RANGE_ROUNDS: usize = 4;
/// Maximum byte ranges requested or served in a single round.
pub const MAX_RANGES_PER_ROUND: usize = 16;
/// Maximum cumulative bytes requested or served across ranged preview rounds.
pub const MAX_TOTAL_RANGE_BYTES: u64 = 64 * 1024 * 1024;
/// Largest ICC profile carried across the worker boundary.
pub const MAX_COLOR_PROFILE_BYTES: usize = 10 * 1024 * 1024;
/// Largest decoder error carried across the worker boundary.
pub const MAX_WORKER_ERROR_BYTES: usize = 2048;
const PIXEL_STREAM_FIXED_BYTES: usize = 16;
const CICP_PAYLOAD_BYTES: usize = 7;
/// Largest typed response payload accepted by the worker protocol.
pub const MAX_RESPONSE_PAYLOAD_BYTES: usize = PIXEL_STREAM_FIXED_BYTES + MAX_COLOR_PROFILE_BYTES;
const RESPONSE_PIXEL_STREAM: u8 = 1;
const RESPONSE_ERROR: u8 = 2;
const RESPONSE_PROBE: u8 = 3;
const RESPONSE_NEED_RANGES: u8 = 4;
const RESPONSE_FALLBACK_WHOLE_FILE: u8 = 5;
const PROBE_PAYLOAD: [u8; 4] = *b"VWI2";
const FALLBACK_PAYLOAD: [u8; 4] = *b"FULL";
const NEED_RANGES_HEADER_BYTES: usize = 4;
const NEED_RANGE_ENTRY_BYTES: usize = 16;
const COLOR_PROFILE_UNKNOWN: u8 = 0;
const COLOR_PROFILE_ICC: u8 = 1;
const COLOR_PROFILE_CICP: u8 = 2;

/// Longest decoded image edge accepted at either side of the trust boundary.
pub const MAX_DECODE_DIMENSION: u32 = u16::MAX as u32;
/// Maximum decoded pixel count, equal to 512 MiB of tightly packed RGBA8.
pub const MAX_DECODE_PIXELS: u64 = 128 * 1024 * 1024;
/// Maximum byte length of a tightly packed decoded RGBA8 image.
pub const MAX_RGBA_BYTES: u64 = MAX_DECODE_PIXELS * 4;

/// One complete decode request received at the worker boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DecodeRequest {
    /// Lowercase ASCII image format identifier, such as `avif` or `heic`.
    pub format: String,
    /// Complete encoded image payload, bounded by [`MAX_ENCODED_INPUT_BYTES`].
    pub encoded: Vec<u8>,
}

/// One positional byte range requested from the retained source handle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ByteRange {
    /// Starting byte offset within the encoded container.
    pub offset: u64,
    /// Non-zero byte length to read from `offset`.
    pub len: u64,
}

/// One served byte range returned from the parent to the worker.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RangeChunk {
    /// Starting byte offset within the encoded container.
    pub offset: u64,
    /// Exact bytes read starting at `offset`.
    pub bytes: Vec<u8>,
}

/// One versioned request received at the worker boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorkerRequest {
    /// Standard whole-file decode or probe request (`VWI2`).
    Whole(DecodeRequest),
    /// Ranged embedded RAW preview start with declared file length and prefix (`VWR2`).
    RangedPreviewStart {
        /// Lowercase ASCII camera RAW format identifier (e.g. `cr3`, `arw`).
        format: String,
        /// Exact length of the container on disk, bounded by [`MAX_ENCODED_INPUT_BYTES`].
        total_len: u64,
        /// Initial prefix starting at byte 0, bounded by [`MAX_RAW_PREFIX_BYTES`].
        prefix: Vec<u8>,
    },
}

/// ITU-T H.273 coded color-volume metadata associated with decoded RGB pixels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CicpColor {
    /// Coded color-primaries value.
    pub color_primaries: u16,
    /// Coded transfer-characteristics value.
    pub transfer_characteristics: u16,
    /// Coded matrix-coefficients value used for the source-to-RGB conversion.
    pub matrix_coefficients: u16,
    /// Whether the encoded source used full-range component values.
    pub full_range: bool,
}

impl CicpColor {
    /// Whether the coded primaries and transfer function identify IEC sRGB.
    #[must_use]
    pub const fn is_srgb(self) -> bool {
        self.color_primaries == 1 && self.transfer_characteristics == 13
    }

    /// Whether the coded values identify Display P3 (P3-D65 primaries, sRGB TF).
    #[must_use]
    pub const fn is_display_p3(self) -> bool {
        self.color_primaries == 12 && self.transfer_characteristics == 13
    }
}

/// Bounded color-space evidence attached to a worker pixel stream.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorkerColorProfile {
    /// The decoder could not establish a trustworthy output color space.
    Unknown,
    /// An ICC profile that describes the decoded RGB component values.
    Icc(Vec<u8>),
    /// Coded color-volume metadata that describes the decoded RGB values.
    Cicp(CicpColor),
}

/// Why a decoded image shape is invalid at the process boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShapeError {
    /// Either edge is zero.
    ZeroDimension,
    /// An edge exceeds [`MAX_DECODE_DIMENSION`].
    DimensionLimit,
    /// The pixel count or byte length exceeds the bounded RGBA allocation.
    AllocationLimit,
}

/// Why the worker refuses a format before it decodes bytes.
///
/// The token in the error line is the contract. Rewording the detail that
/// follows it must not turn the failure into a generic retryable decode error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FormatRefusal {
    /// This build has no AVIF decoder.
    Avif,
    /// This build has no HEIC or HEIF decoder.
    Heic,
    /// Camera RAW viewing is deferred.
    Raw,
}

const FORMAT_REFUSAL_PREFIX: &str = "viewr-format ";

impl FormatRefusal {
    /// Token written immediately after the refusal prefix.
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::Avif => "avif",
            Self::Heic => "heic",
            Self::Raw => "raw",
        }
    }

    /// One worker error line: the prefix, the token, then the human detail.
    #[must_use]
    pub fn message(self, detail: &str) -> String {
        format!("{FORMAT_REFUSAL_PREFIX}{} {detail}", self.token())
    }

    /// Find a refusal token in a worker or open-failure line.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let lower = text.to_ascii_lowercase();
        let rest = lower.split(FORMAT_REFUSAL_PREFIX).nth(1)?;
        match rest.split_whitespace().next()? {
            "avif" => Some(Self::Avif),
            "heic" => Some(Self::Heic),
            "raw" => Some(Self::Raw),
            _ => None,
        }
    }
}

/// One complete response from the isolated decode worker.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorkerResponse {
    /// Tightly packed RGBA8 bytes follow this frame on the same stream.
    PixelStream {
        /// Decoded pixel width.
        width: u32,
        /// Decoded pixel height.
        height: u32,
        /// Color-space evidence for the decoded RGBA8 component values.
        color_profile: WorkerColorProfile,
    },
    /// A bounded, user-displayable decoder failure.
    Error(String),
    /// Exact acknowledgement of the encoded-input protocol handshake.
    Probe,
    /// Worker needs additional bounded positional byte ranges from the source handle.
    NeedRanges(Vec<ByteRange>),
    /// Worker requests fallback to a standard whole-file decode request.
    FallbackWholeFile,
}

impl std::fmt::Display for ShapeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::ZeroDimension => "image dimensions must be non-zero",
            Self::DimensionLimit | Self::AllocationLimit => "image dimensions exceed safety limit",
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for ShapeError {}

/// Validate decoded dimensions and return the exact tightly packed RGBA8 length.
///
/// # Errors
/// Returns [`ShapeError`] when either dimension is zero, a dimension exceeds
/// the protocol limit, or the resulting allocation would exceed the pixel or
/// address-space limit.
pub fn checked_rgba_len(width: u32, height: u32) -> Result<usize, ShapeError> {
    if width == 0 || height == 0 {
        return Err(ShapeError::ZeroDimension);
    }
    if width > MAX_DECODE_DIMENSION || height > MAX_DECODE_DIMENSION {
        return Err(ShapeError::DimensionLimit);
    }
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or(ShapeError::AllocationLimit)?;
    if pixels > MAX_DECODE_PIXELS {
        return Err(ShapeError::AllocationLimit);
    }
    pixels
        .checked_mul(4)
        .and_then(|bytes| usize::try_from(bytes).ok())
        .ok_or(ShapeError::AllocationLimit)
}

/// Write one versioned, length-prefixed encoded-image request.
///
/// # Errors
/// Returns an I/O error when the format or payload violates the protocol
/// bounds, or when the destination cannot accept the complete frame.
pub fn write_decode_request(
    writer: &mut impl Write,
    format: &str,
    encoded: &[u8],
) -> io::Result<()> {
    if !valid_format(format) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid worker format identifier",
        ));
    }
    let format_length = u8::try_from(format.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid worker format identifier",
        )
    })?;
    let encoded_length = u64::try_from(encoded.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "encoded input exceeds IPC safety limit",
        )
    })?;
    if encoded_length > MAX_ENCODED_INPUT_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "encoded input exceeds IPC safety limit",
        ));
    }

    writer.write_all(&REQUEST_FRAME_MAGIC)?;
    writer.write_all(&[format_length, 0, 0, 0])?;
    writer.write_all(&encoded_length.to_le_bytes())?;
    writer.write_all(format.as_bytes())?;
    writer.write_all(encoded)
}

/// Read one encoded-image request, returning `None` only for clean stream EOF.
///
/// # Errors
/// Returns an I/O error for a malformed, truncated, oversized, or unreadable
/// request. Allocation failure is reported instead of aborting the process.
pub fn read_decode_request(reader: &mut impl Read) -> io::Result<Option<DecodeRequest>> {
    let mut header = [0_u8; REQUEST_FRAME_HEADER_BYTES];
    match reader.read_exact(&mut header[..1]) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    reader.read_exact(&mut header[1..])?;
    if header[..4] != REQUEST_FRAME_MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unsupported worker protocol frame",
        ));
    }
    if header[5..8] != [0, 0, 0] {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid worker protocol header",
        ));
    }
    let format_length = usize::from(header[4]);
    if format_length == 0 || format_length > MAX_FORMAT_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid worker format identifier",
        ));
    }

    let encoded_length = u64::from_le_bytes(header[8..16].try_into().map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidData, "invalid worker protocol header")
    })?);
    if encoded_length > MAX_ENCODED_INPUT_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "encoded input exceeds IPC safety limit",
        ));
    }
    let encoded_length = usize::try_from(encoded_length).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "encoded input length is not representable",
        )
    })?;

    let mut format = vec![0_u8; format_length];
    reader.read_exact(&mut format)?;
    let format = String::from_utf8(format)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "worker format is not UTF-8"))?;
    if !valid_format(&format) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid worker format identifier",
        ));
    }

    let mut encoded = Vec::new();
    encoded.try_reserve_exact(encoded_length).map_err(|_| {
        io::Error::new(
            io::ErrorKind::OutOfMemory,
            "encoded input allocation failed",
        )
    })?;
    encoded.resize(encoded_length, 0);
    reader.read_exact(&mut encoded)?;
    Ok(Some(DecodeRequest { format, encoded }))
}

/// Write a ranged embedded RAW preview start frame (`VWR2`).
///
/// # Errors
/// Returns an I/O error if the format, file length, or prefix violates protocol
/// bounds or if writing fails.
pub fn write_ranged_preview_start(
    writer: &mut impl Write,
    format: &str,
    total_len: u64,
    prefix: &[u8],
) -> io::Result<()> {
    if !valid_format(format) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid worker format identifier",
        ));
    }
    let format_length = u8::try_from(format.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid worker format identifier",
        )
    })?;
    if total_len > MAX_ENCODED_INPUT_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "container length exceeds IPC safety limit",
        ));
    }
    if prefix.len() > MAX_RAW_PREFIX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "prefix exceeds ranged preview safety limit",
        ));
    }
    let prefix_length = u64::try_from(prefix.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "prefix length is not representable",
        )
    })?;
    if prefix_length > total_len {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "prefix exceeds declared container length",
        ));
    }
    writer.write_all(&RANGED_REQUEST_FRAME_MAGIC)?;
    writer.write_all(&[format_length, 0, 0, 0])?;
    writer.write_all(&total_len.to_le_bytes())?;
    writer.write_all(&prefix_length.to_le_bytes())?;
    writer.write_all(format.as_bytes())?;
    writer.write_all(prefix)
}

/// Read either a whole-file (`VWI2`) or ranged preview (`VWR2`) worker request.
///
/// Returns `Ok(None)` only on clean EOF at a frame boundary.
///
/// # Errors
/// Returns an I/O error for malformed, truncated, or oversized frames.
pub fn read_worker_request(reader: &mut impl Read) -> io::Result<Option<WorkerRequest>> {
    let mut header = [0_u8; REQUEST_FRAME_HEADER_BYTES];
    match reader.read_exact(&mut header[..1]) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    reader.read_exact(&mut header[1..])?;
    if header[5..8] != [0, 0, 0] {
        return Err(invalid_data("invalid worker protocol header"));
    }
    let format_length = usize::from(header[4]);
    if format_length == 0 || format_length > MAX_FORMAT_BYTES {
        return Err(invalid_data("invalid worker format identifier"));
    }
    let first_len = u64::from_le_bytes(
        header[8..16]
            .try_into()
            .map_err(|_| invalid_data("invalid worker protocol header"))?,
    );

    if header[..4] == REQUEST_FRAME_MAGIC {
        if first_len > MAX_ENCODED_INPUT_BYTES {
            return Err(invalid_data("encoded input exceeds IPC safety limit"));
        }
        let encoded_length = usize::try_from(first_len)
            .map_err(|_| invalid_data("encoded input length is not representable"))?;
        let format = read_format_string(reader, format_length)?;
        let encoded =
            read_bounded_bytes(reader, encoded_length, "encoded input allocation failed")?;
        return Ok(Some(WorkerRequest::Whole(DecodeRequest {
            format,
            encoded,
        })));
    }

    if header[..4] == RANGED_REQUEST_FRAME_MAGIC {
        let total_len = first_len;
        if total_len > MAX_ENCODED_INPUT_BYTES {
            return Err(invalid_data("container length exceeds IPC safety limit"));
        }
        let mut prefix_len_bytes = [0_u8; 8];
        reader.read_exact(&mut prefix_len_bytes)?;
        let prefix_len_u64 = u64::from_le_bytes(prefix_len_bytes);
        if prefix_len_u64 > total_len {
            return Err(invalid_data("prefix exceeds declared container length"));
        }
        let prefix_len = usize::try_from(prefix_len_u64)
            .map_err(|_| invalid_data("prefix length is not representable"))?;
        if prefix_len > MAX_RAW_PREFIX_BYTES {
            return Err(invalid_data("prefix exceeds ranged preview safety limit"));
        }
        let format = read_format_string(reader, format_length)?;
        let prefix = read_bounded_bytes(reader, prefix_len, "ranged prefix allocation failed")?;
        return Ok(Some(WorkerRequest::RangedPreviewStart {
            format,
            total_len,
            prefix,
        }));
    }

    Err(invalid_data("unsupported worker protocol frame"))
}

fn read_format_string(reader: &mut impl Read, format_length: usize) -> io::Result<String> {
    let mut format = vec![0_u8; format_length];
    reader.read_exact(&mut format)?;
    let format =
        String::from_utf8(format).map_err(|_| invalid_data("worker format is not UTF-8"))?;
    if !valid_format(&format) {
        return Err(invalid_data("invalid worker format identifier"));
    }
    Ok(format)
}

fn read_bounded_bytes(
    reader: &mut impl Read,
    length: usize,
    oom_message: &'static str,
) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(length)
        .map_err(|_| io::Error::new(io::ErrorKind::OutOfMemory, oom_message))?;
    bytes.resize(length, 0);
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Write a ranged-byte reply (`VRC2`) from parent to worker.
///
/// # Errors
/// Returns an I/O error if chunk count or total bytes violate protocol bounds
/// or if writing fails.
pub fn write_range_reply(writer: &mut impl Write, chunks: &[RangeChunk]) -> io::Result<()> {
    if chunks.is_empty() || chunks.len() > MAX_RANGES_PER_ROUND {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "range reply count violates IPC safety limit",
        ));
    }
    let mut total_bytes = 0_u64;
    for chunk in chunks {
        if chunk.bytes.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "range reply chunk must be non-empty",
            ));
        }
        let len = u64::try_from(chunk.bytes.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "range reply chunk length is not representable",
            )
        })?;
        let end = chunk.offset.checked_add(len).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "range reply offset overflows container bounds",
            )
        })?;
        if end > MAX_ENCODED_INPUT_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "range reply exceeds container safety limit",
            ));
        }
        total_bytes = total_bytes
            .checked_add(len)
            .filter(|&sum| sum <= MAX_TOTAL_RANGE_BYTES)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "range reply exceeds total byte safety limit",
                )
            })?;
    }
    let count = u8::try_from(chunks.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "range reply count violates IPC safety limit",
        )
    })?;
    writer.write_all(&RANGE_REPLY_FRAME_MAGIC)?;
    writer.write_all(&[count, 0, 0, 0])?;
    for chunk in chunks {
        writer.write_all(&chunk.offset.to_le_bytes())?;
        let len = u64::try_from(chunk.bytes.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "range reply chunk length is not representable",
            )
        })?;
        writer.write_all(&len.to_le_bytes())?;
        writer.write_all(&chunk.bytes)?;
    }
    Ok(())
}

/// Read and validate one ranged-byte reply (`VRC2`) on the worker side.
///
/// # Errors
/// Returns an I/O error for malformed, truncated, or oversized replies.
pub fn read_range_reply(reader: &mut impl Read) -> io::Result<Vec<RangeChunk>> {
    let mut header = [0_u8; 8];
    reader.read_exact(&mut header)?;
    if header[..4] != RANGE_REPLY_FRAME_MAGIC || header[5..8] != [0, 0, 0] {
        return Err(invalid_data("invalid range reply frame header"));
    }
    let count = usize::from(header[4]);
    if count == 0 || count > MAX_RANGES_PER_ROUND {
        return Err(invalid_data("range reply count violates IPC safety limit"));
    }
    let mut chunks = Vec::with_capacity(count);
    let mut total_bytes = 0_u64;
    for _ in 0..count {
        let mut entry = [0_u8; 16];
        reader.read_exact(&mut entry)?;
        let offset = u64::from_le_bytes(
            entry[0..8]
                .try_into()
                .map_err(|_| invalid_data("invalid range reply entry"))?,
        );
        let len = u64::from_le_bytes(
            entry[8..16]
                .try_into()
                .map_err(|_| invalid_data("invalid range reply entry"))?,
        );
        if len == 0 {
            return Err(invalid_data("range reply chunk must be non-empty"));
        }
        let end = offset
            .checked_add(len)
            .ok_or_else(|| invalid_data("range reply offset overflows container bounds"))?;
        if end > MAX_ENCODED_INPUT_BYTES {
            return Err(invalid_data("range reply exceeds container safety limit"));
        }
        total_bytes = total_bytes
            .checked_add(len)
            .filter(|&sum| sum <= MAX_TOTAL_RANGE_BYTES)
            .ok_or_else(|| invalid_data("range reply exceeds total byte safety limit"))?;
        let len_usize = usize::try_from(len)
            .map_err(|_| invalid_data("range reply chunk length is not representable"))?;
        let bytes = read_bounded_bytes(reader, len_usize, "range reply allocation failed")?;
        chunks.push(RangeChunk { offset, bytes });
    }
    Ok(chunks)
}

fn valid_format(format: &str) -> bool {
    !format.is_empty()
        && format.len() <= MAX_FORMAT_BYTES
        && format
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

/// Write one typed, length-prefixed worker response.
///
/// # Errors
/// Returns an I/O error when the response violates the protocol bounds or the
/// destination cannot accept the complete frame.
pub fn write_worker_response(writer: &mut impl Write, response: &WorkerResponse) -> io::Result<()> {
    let (tag, payload) = match response {
        WorkerResponse::PixelStream {
            width,
            height,
            color_profile,
        } => {
            checked_rgba_len(*width, *height)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error.to_string()))?;
            let metadata_length = match color_profile {
                WorkerColorProfile::Unknown => 0,
                WorkerColorProfile::Icc(profile) => {
                    if profile.is_empty() || profile.len() > MAX_COLOR_PROFILE_BYTES {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "worker ICC profile exceeds IPC safety limit",
                        ));
                    }
                    profile.len()
                }
                WorkerColorProfile::Cicp(_) => CICP_PAYLOAD_BYTES,
            };
            let mut payload = response_payload(PIXEL_STREAM_FIXED_BYTES + metadata_length)?;
            payload.extend_from_slice(&width.to_le_bytes());
            payload.extend_from_slice(&height.to_le_bytes());
            payload.push(match color_profile {
                WorkerColorProfile::Unknown => COLOR_PROFILE_UNKNOWN,
                WorkerColorProfile::Icc(_) => COLOR_PROFILE_ICC,
                WorkerColorProfile::Cicp(_) => COLOR_PROFILE_CICP,
            });
            payload.extend_from_slice(&[0, 0, 0]);
            payload.extend_from_slice(
                &u32::try_from(metadata_length)
                    .map_err(|_| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "worker color metadata exceeds IPC safety limit",
                        )
                    })?
                    .to_le_bytes(),
            );
            match color_profile {
                WorkerColorProfile::Unknown => {}
                WorkerColorProfile::Icc(profile) => payload.extend_from_slice(profile),
                WorkerColorProfile::Cicp(cicp) => {
                    payload.extend_from_slice(&cicp.color_primaries.to_le_bytes());
                    payload.extend_from_slice(&cicp.transfer_characteristics.to_le_bytes());
                    payload.extend_from_slice(&cicp.matrix_coefficients.to_le_bytes());
                    payload.push(u8::from(cicp.full_range));
                }
            }
            (RESPONSE_PIXEL_STREAM, payload)
        }
        WorkerResponse::Error(message) => {
            if !valid_worker_error(message) || message.len() > MAX_WORKER_ERROR_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "worker error is invalid or exceeds IPC safety limit",
                ));
            }
            let mut payload = response_payload(message.len())?;
            payload.extend_from_slice(message.as_bytes());
            (RESPONSE_ERROR, payload)
        }
        WorkerResponse::Probe => {
            let mut payload = response_payload(PROBE_PAYLOAD.len())?;
            payload.extend_from_slice(&PROBE_PAYLOAD);
            (RESPONSE_PROBE, payload)
        }
        WorkerResponse::NeedRanges(ranges) => (RESPONSE_NEED_RANGES, encode_need_ranges(ranges)?),
        WorkerResponse::FallbackWholeFile => {
            let mut payload = response_payload(FALLBACK_PAYLOAD.len())?;
            payload.extend_from_slice(&FALLBACK_PAYLOAD);
            (RESPONSE_FALLBACK_WHOLE_FILE, payload)
        }
    };
    if payload.len() > MAX_RESPONSE_PAYLOAD_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "worker response exceeds IPC safety limit",
        ));
    }
    let length = u32::try_from(payload.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "worker response exceeds IPC safety limit",
        )
    })?;
    writer.write_all(&RESPONSE_FRAME_MAGIC)?;
    writer.write_all(&[tag])?;
    writer.write_all(&length.to_le_bytes())?;
    writer.write_all(&payload)
}

fn response_payload(capacity: usize) -> io::Result<Vec<u8>> {
    let mut payload = Vec::new();
    payload.try_reserve_exact(capacity).map_err(|_| {
        io::Error::new(
            io::ErrorKind::OutOfMemory,
            "worker response allocation failed",
        )
    })?;
    Ok(payload)
}

/// Read and validate one typed, length-prefixed worker response.
///
/// # Errors
/// Returns an I/O error for a malformed, truncated, oversized, or unreadable
/// response.
pub fn read_worker_response(reader: &mut impl Read) -> io::Result<WorkerResponse> {
    let mut header = [0_u8; RESPONSE_FRAME_HEADER_BYTES];
    reader.read_exact(&mut header)?;
    if header[..4] != RESPONSE_FRAME_MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unsupported worker response frame",
        ));
    }
    let tag = header[4];
    let length = u32::from_le_bytes(header[5..9].try_into().map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidData, "invalid worker response header")
    })?) as usize;
    if !valid_response_length(tag, length) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "worker response exceeds IPC safety limit",
        ));
    }
    let mut payload = Vec::new();
    payload.try_reserve_exact(length).map_err(|_| {
        io::Error::new(
            io::ErrorKind::OutOfMemory,
            "worker response allocation failed",
        )
    })?;
    payload.resize(length, 0);
    reader.read_exact(&mut payload)?;

    match tag {
        RESPONSE_PIXEL_STREAM => parse_pixel_stream(payload),
        RESPONSE_ERROR => {
            let message = String::from_utf8(payload).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "worker error is not UTF-8")
            })?;
            if !valid_worker_error(&message) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "worker error is empty or contains control characters",
                ));
            }
            Ok(WorkerResponse::Error(message))
        }
        RESPONSE_PROBE if payload == PROBE_PAYLOAD => Ok(WorkerResponse::Probe),
        RESPONSE_NEED_RANGES => parse_need_ranges(&payload),
        RESPONSE_FALLBACK_WHOLE_FILE if payload == FALLBACK_PAYLOAD => {
            Ok(WorkerResponse::FallbackWholeFile)
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unknown worker response type",
        )),
    }
}

fn encode_need_ranges(ranges: &[ByteRange]) -> io::Result<Vec<u8>> {
    validate_byte_ranges(ranges, io::ErrorKind::InvalidInput)?;
    let count = u8::try_from(ranges.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "range request count violates IPC safety limit",
        )
    })?;
    let mut payload =
        response_payload(NEED_RANGES_HEADER_BYTES + ranges.len() * NEED_RANGE_ENTRY_BYTES)?;
    payload.extend_from_slice(&[count, 0, 0, 0]);
    for range in ranges {
        payload.extend_from_slice(&range.offset.to_le_bytes());
        payload.extend_from_slice(&range.len.to_le_bytes());
    }
    Ok(payload)
}

fn validate_byte_ranges(ranges: &[ByteRange], kind: io::ErrorKind) -> io::Result<()> {
    if ranges.is_empty() || ranges.len() > MAX_RANGES_PER_ROUND {
        return Err(io::Error::new(
            kind,
            "range request count violates IPC safety limit",
        ));
    }
    let mut total_bytes = 0_u64;
    let mut prev_end: Option<u64> = None;
    for range in ranges {
        if range.len == 0 {
            return Err(io::Error::new(
                kind,
                "requested byte range must be non-empty",
            ));
        }
        let end = range.offset.checked_add(range.len).ok_or_else(|| {
            io::Error::new(kind, "requested byte range overflows container bounds")
        })?;
        if end > MAX_ENCODED_INPUT_BYTES {
            return Err(io::Error::new(
                kind,
                "requested byte range exceeds container safety limit",
            ));
        }
        if prev_end.is_some_and(|prev| range.offset < prev) {
            return Err(io::Error::new(
                kind,
                "requested byte ranges must be strictly sorted and non-overlapping",
            ));
        }
        prev_end = Some(end);
        total_bytes = total_bytes
            .checked_add(range.len)
            .filter(|&sum| sum <= MAX_TOTAL_RANGE_BYTES)
            .ok_or_else(|| {
                io::Error::new(kind, "requested byte ranges exceed total byte safety limit")
            })?;
    }
    Ok(())
}

fn parse_need_ranges(payload: &[u8]) -> io::Result<WorkerResponse> {
    if payload.len() < NEED_RANGES_HEADER_BYTES || payload[1..4] != [0, 0, 0] {
        return Err(invalid_data("invalid range request payload"));
    }
    let count = usize::from(payload[0]);
    if count == 0
        || count > MAX_RANGES_PER_ROUND
        || payload.len() != NEED_RANGES_HEADER_BYTES + count * NEED_RANGE_ENTRY_BYTES
    {
        return Err(invalid_data("invalid range request count"));
    }
    let mut ranges = Vec::with_capacity(count);
    for chunk in payload[NEED_RANGES_HEADER_BYTES..]
        .as_chunks::<NEED_RANGE_ENTRY_BYTES>()
        .0
    {
        let offset = u64::from_le_bytes([
            chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
        ]);
        let len = u64::from_le_bytes([
            chunk[8], chunk[9], chunk[10], chunk[11], chunk[12], chunk[13], chunk[14], chunk[15],
        ]);
        ranges.push(ByteRange { offset, len });
    }
    validate_byte_ranges(&ranges, io::ErrorKind::InvalidData)?;
    Ok(WorkerResponse::NeedRanges(ranges))
}

fn parse_pixel_stream(mut payload: Vec<u8>) -> io::Result<WorkerResponse> {
    let header: &[u8; PIXEL_STREAM_FIXED_BYTES] = payload
        .get(..PIXEL_STREAM_FIXED_BYTES)
        .and_then(|header| header.try_into().ok())
        .ok_or_else(|| invalid_data("invalid worker pixel-stream header"))?;
    let width = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let height = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    checked_rgba_len(width, height)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    if header[9..12] != [0, 0, 0] {
        return Err(invalid_data("invalid worker color metadata header"));
    }
    let profile_tag = header[8];
    let metadata_length =
        u32::from_le_bytes([header[12], header[13], header[14], header[15]]) as usize;
    if metadata_length != payload.len() - PIXEL_STREAM_FIXED_BYTES {
        return Err(invalid_data("invalid worker color metadata length"));
    }
    let metadata = payload
        .get(PIXEL_STREAM_FIXED_BYTES..)
        .ok_or_else(|| invalid_data("invalid payload length"))?;
    let color_profile = match profile_tag {
        COLOR_PROFILE_UNKNOWN if metadata.is_empty() => WorkerColorProfile::Unknown,
        COLOR_PROFILE_ICC if !metadata.is_empty() && metadata.len() <= MAX_COLOR_PROFILE_BYTES => {
            payload.drain(..PIXEL_STREAM_FIXED_BYTES);
            WorkerColorProfile::Icc(payload)
        }
        COLOR_PROFILE_CICP if metadata.len() == CICP_PAYLOAD_BYTES => {
            WorkerColorProfile::Cicp(parse_cicp(metadata)?)
        }
        _ => return Err(invalid_data("invalid worker color metadata")),
    };
    Ok(WorkerResponse::PixelStream {
        width,
        height,
        color_profile,
    })
}

fn parse_cicp(metadata: &[u8]) -> io::Result<CicpColor> {
    let data: &[u8; 7] = metadata
        .try_into()
        .map_err(|_| invalid_data("invalid CICP length"))?;
    let full_range = match data[6] {
        0 => false,
        1 => true,
        _ => return Err(invalid_data("invalid CICP full-range flag")),
    };
    Ok(CicpColor {
        color_primaries: u16::from_le_bytes([data[0], data[1]]),
        transfer_characteristics: u16::from_le_bytes([data[2], data[3]]),
        matrix_coefficients: u16::from_le_bytes([data[4], data[5]]),
        full_range,
    })
}

fn invalid_data(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn valid_response_length(tag: u8, length: usize) -> bool {
    match tag {
        RESPONSE_PIXEL_STREAM => {
            (PIXEL_STREAM_FIXED_BYTES..=MAX_RESPONSE_PAYLOAD_BYTES).contains(&length)
        }
        RESPONSE_ERROR => (1..=MAX_WORKER_ERROR_BYTES).contains(&length),
        RESPONSE_PROBE => length == PROBE_PAYLOAD.len(),
        RESPONSE_NEED_RANGES => (NEED_RANGES_HEADER_BYTES + NEED_RANGE_ENTRY_BYTES
            ..=NEED_RANGES_HEADER_BYTES + MAX_RANGES_PER_ROUND * NEED_RANGE_ENTRY_BYTES)
            .contains(&length),
        RESPONSE_FALLBACK_WHOLE_FILE => length == FALLBACK_PAYLOAD.len(),
        _ => false,
    }
}

fn valid_worker_error(message: &str) -> bool {
    !message.is_empty() && !message.chars().any(char::is_control)
}

/// Acknowledge that the parent received the complete pixel stream.
///
/// # Errors
/// Returns an I/O error when the acknowledgement cannot be written completely.
pub fn write_ack(writer: &mut impl Write) -> io::Result<()> {
    writer.write_all(&ACK_FRAME)
}

/// Read and validate a pixel-stream acknowledgement.
///
/// # Errors
/// Returns an I/O error when the acknowledgement is missing, truncated, or
/// invalid.
pub fn read_ack(reader: &mut impl Read) -> io::Result<()> {
    let mut ack = [0_u8; ACK_FRAME.len()];
    reader.read_exact(&mut ack)?;
    if ack != ACK_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid worker acknowledgement",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        CicpColor, DecodeRequest, WorkerColorProfile, WorkerResponse, checked_rgba_len, read_ack,
        read_decode_request, read_worker_response, write_ack, write_decode_request,
        write_worker_response,
    };
    use std::io::{self, Cursor, Read, Write};

    fn response_frame(tag: u8, payload: &[u8]) -> Vec<u8> {
        let mut frame = b"VRS2".to_vec();
        frame.push(tag);
        frame.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_le_bytes());
        frame.extend_from_slice(payload);
        frame
    }

    struct FailingIo {
        writable_bytes: usize,
    }

    impl Write for FailingIo {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            if self.writable_bytes == 0 {
                return Err(io::Error::other("injected write failure"));
            }
            let written = buffer.len().min(self.writable_bytes);
            self.writable_bytes -= written;
            Ok(written)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Read for FailingIo {
        fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("injected read failure"))
        }
    }

    #[test]
    fn shape_validation_covers_zero_edges_limits_and_exact_length() {
        assert_eq!(checked_rgba_len(2, 3).unwrap(), 24);
        assert!(checked_rgba_len(0, 3).is_err());
        assert!(checked_rgba_len(u32::MAX, 1).is_err());
        assert!(checked_rgba_len(u16::MAX.into(), u16::MAX.into()).is_err());
    }

    #[test]
    fn decode_request_round_trips_format_and_binary_payload() {
        let expected = DecodeRequest {
            format: "avif".into(),
            encoded: vec![0, b'\n', 0xff, 42],
        };
        let mut frame = Vec::new();
        write_decode_request(&mut frame, &expected.format, &expected.encoded).unwrap();
        assert_eq!(
            read_decode_request(&mut Cursor::new(frame)).unwrap(),
            Some(expected)
        );
    }

    #[test]
    fn request_reader_rejects_bad_or_truncated_frames() {
        assert!(
            read_decode_request(&mut Cursor::new(Vec::new()))
                .unwrap()
                .is_none()
        );
        assert!(read_decode_request(&mut Cursor::new(b"BAD!\x04\0\0\0".to_vec())).is_err());
        assert!(read_decode_request(&mut Cursor::new(b"VWI2\x04\0\0\0".to_vec())).is_err());
    }

    #[test]
    fn requests_reject_invalid_formats_reserved_bytes_and_oversized_input() {
        for format in ["", "AVIF", "heic!", "abcdefghijklmnopq"] {
            assert!(write_decode_request(&mut Vec::new(), format, b"image").is_err());
        }

        let mut reserved = b"VWI2\x04\x01\0\0".to_vec();
        reserved.extend_from_slice(&0_u64.to_le_bytes());
        assert!(read_decode_request(&mut Cursor::new(reserved)).is_err());

        let mut oversized = b"VWI2\x04\0\0\0".to_vec();
        oversized.extend_from_slice(&(super::MAX_ENCODED_INPUT_BYTES + 1).to_le_bytes());
        oversized.extend_from_slice(b"avif");
        assert!(read_decode_request(&mut Cursor::new(oversized)).is_err());

        let mut invalid_format = b"VWI2\x04\0\0\0".to_vec();
        invalid_format.extend_from_slice(&0_u64.to_le_bytes());
        invalid_format.extend_from_slice(b"AVIF");
        assert!(read_decode_request(&mut Cursor::new(invalid_format)).is_err());
    }

    #[test]
    fn request_reader_rejects_truncated_format_and_payload() {
        for (format, payload) in [(b"avi".as_slice(), b"".as_slice()), (b"avif", b"xy")] {
            let mut frame = b"VWI2\x04\0\0\0".to_vec();
            frame.extend_from_slice(&3_u64.to_le_bytes());
            frame.extend_from_slice(format);
            frame.extend_from_slice(payload);
            assert!(read_decode_request(&mut Cursor::new(frame)).is_err());
        }
    }

    #[test]
    fn protocol_io_failures_propagate_without_partial_success() {
        assert!(read_decode_request(&mut FailingIo { writable_bytes: 0 }).is_err());
        for writable_bytes in [0, 4, 8, 16, 20] {
            assert!(
                write_decode_request(&mut FailingIo { writable_bytes }, "avif", b"image").is_err()
            );
        }

        let response = WorkerResponse::Error("failed".into());
        for writable_bytes in [0, 4, 5, 9] {
            assert!(write_worker_response(&mut FailingIo { writable_bytes }, &response).is_err());
        }
        assert!(write_ack(&mut FailingIo { writable_bytes: 0 }).is_err());
        assert!(read_ack(&mut Cursor::new(b"ACK".to_vec())).is_err());
    }

    #[test]
    fn acknowledgement_is_an_exact_versioned_frame() {
        let mut frame = Vec::new();
        write_ack(&mut frame).unwrap();
        read_ack(&mut Cursor::new(frame)).unwrap();
        assert!(read_ack(&mut Cursor::new(b"ACK0".to_vec())).is_err());
    }

    #[test]
    fn cicp_identifies_srgb_and_display_p3_without_guessing_hdr() {
        let srgb = CicpColor {
            color_primaries: 1,
            transfer_characteristics: 13,
            matrix_coefficients: 0,
            full_range: true,
        };
        let display_p3 = CicpColor {
            color_primaries: 12,
            transfer_characteristics: 13,
            matrix_coefficients: 0,
            full_range: true,
        };
        let hdr = CicpColor {
            color_primaries: 9,
            transfer_characteristics: 16,
            matrix_coefficients: 9,
            full_range: false,
        };
        assert!(srgb.is_srgb());
        assert!(!srgb.is_display_p3());
        assert!(display_p3.is_display_p3());
        assert!(!display_p3.is_srgb());
        assert!(!hdr.is_srgb());
        assert!(!hdr.is_display_p3());
    }

    #[test]
    fn typed_responses_round_trip_without_line_delimiters() {
        for expected in [
            WorkerResponse::PixelStream {
                width: 2,
                height: 3,
                color_profile: WorkerColorProfile::Unknown,
            },
            WorkerResponse::PixelStream {
                width: 2,
                height: 3,
                color_profile: WorkerColorProfile::Icc(vec![0, 1, 2, 0xff]),
            },
            WorkerResponse::PixelStream {
                width: 2,
                height: 3,
                color_profile: WorkerColorProfile::Cicp(CicpColor {
                    color_primaries: 9,
                    transfer_characteristics: 16,
                    matrix_coefficients: 9,
                    full_range: true,
                }),
            },
            WorkerResponse::Error("decoder failed without desynchronizing".into()),
            WorkerResponse::Probe,
        ] {
            let mut frame = Vec::new();
            write_worker_response(&mut frame, &expected).unwrap();
            assert_eq!(
                read_worker_response(&mut Cursor::new(frame)).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn response_reader_rejects_bad_truncated_and_oversized_frames() {
        assert!(read_worker_response(&mut Cursor::new(b"BAD!\x02\x01\0\0\0x".to_vec())).is_err());
        assert!(read_worker_response(&mut Cursor::new(b"VRS2\x02\x04\0\0\0x".to_vec())).is_err());
        let oversized_error = u32::try_from(super::MAX_WORKER_ERROR_BYTES + 1).unwrap();
        let mut frame = b"VRS2\x02".to_vec();
        frame.extend_from_slice(&oversized_error.to_le_bytes());
        assert!(read_worker_response(&mut Cursor::new(frame)).is_err());
    }

    #[test]
    fn response_writer_rejects_invalid_or_oversized_payloads() {
        for response in [
            WorkerResponse::PixelStream {
                width: 0,
                height: 1,
                color_profile: WorkerColorProfile::Unknown,
            },
            WorkerResponse::Error(String::new()),
            WorkerResponse::Error("forged\nsecond line".into()),
            WorkerResponse::Error("x".repeat(super::MAX_WORKER_ERROR_BYTES + 1)),
            WorkerResponse::PixelStream {
                width: 1,
                height: 1,
                color_profile: WorkerColorProfile::Icc(Vec::new()),
            },
            WorkerResponse::PixelStream {
                width: 1,
                height: 1,
                color_profile: WorkerColorProfile::Icc(vec![0; super::MAX_COLOR_PROFILE_BYTES + 1]),
            },
        ] {
            assert!(write_worker_response(&mut Vec::new(), &response).is_err());
        }
    }

    #[test]
    fn response_reader_rejects_invalid_typed_payloads() {
        let mut invalid_shape = Vec::new();
        invalid_shape.extend_from_slice(&0_u32.to_le_bytes());
        invalid_shape.extend_from_slice(&1_u32.to_le_bytes());
        invalid_shape.extend_from_slice(&[0; 8]);

        let mut invalid_reserved = Vec::new();
        invalid_reserved.extend_from_slice(&1_u32.to_le_bytes());
        invalid_reserved.extend_from_slice(&1_u32.to_le_bytes());
        invalid_reserved.extend_from_slice(&[super::COLOR_PROFILE_UNKNOWN, 1, 0, 0]);
        invalid_reserved.extend_from_slice(&0_u32.to_le_bytes());

        let mut invalid_cicp_flag = Vec::new();
        invalid_cicp_flag.extend_from_slice(&1_u32.to_le_bytes());
        invalid_cicp_flag.extend_from_slice(&1_u32.to_le_bytes());
        invalid_cicp_flag.extend_from_slice(&[super::COLOR_PROFILE_CICP, 0, 0, 0]);
        invalid_cicp_flag.extend_from_slice(&7_u32.to_le_bytes());
        invalid_cicp_flag.extend_from_slice(&[1, 0, 13, 0, 0, 0, 2]);

        let mut mismatched_metadata_length = invalid_cicp_flag.clone();
        mismatched_metadata_length[12..16].copy_from_slice(&6_u32.to_le_bytes());

        for frame in [
            response_frame(super::RESPONSE_ERROR, &[]),
            response_frame(super::RESPONSE_PIXEL_STREAM, &[0; 15]),
            response_frame(super::RESPONSE_PIXEL_STREAM, &invalid_shape),
            response_frame(super::RESPONSE_PIXEL_STREAM, &invalid_reserved),
            response_frame(super::RESPONSE_PIXEL_STREAM, &invalid_cicp_flag),
            response_frame(super::RESPONSE_PIXEL_STREAM, &mismatched_metadata_length),
            response_frame(super::RESPONSE_ERROR, &[0xff]),
            response_frame(super::RESPONSE_ERROR, b"forged\nsecond line"),
            response_frame(super::RESPONSE_PROBE, b"wrong"),
            response_frame(99, b"unknown"),
        ] {
            assert!(read_worker_response(&mut Cursor::new(frame)).is_err());
        }
    }

    #[test]
    fn format_refusal_token_survives_a_reworded_detail() {
        let message = super::FormatRefusal::Heic.message("HEIC photos need another build");
        assert_eq!(
            super::FormatRefusal::parse(&message),
            Some(super::FormatRefusal::Heic)
        );
        assert_eq!(
            super::FormatRefusal::parse("worker error: viewr-format raw still deferred"),
            Some(super::FormatRefusal::Raw)
        );
        assert_eq!(
            super::FormatRefusal::parse("viewr-format avif"),
            Some(super::FormatRefusal::Avif)
        );
        assert_eq!(super::FormatRefusal::parse("a plain decode error"), None);
    }

    #[test]
    fn ranged_preview_frames_round_trip_and_reject_invalid_bounds() {
        let mut frame = Vec::new();
        super::write_ranged_preview_start(&mut frame, "cr3", 40_000_000, b"prefix-bytes").unwrap();
        let request = super::read_worker_request(&mut Cursor::new(&frame))
            .unwrap()
            .unwrap();
        assert_eq!(
            request,
            super::WorkerRequest::RangedPreviewStart {
                format: "cr3".into(),
                total_len: 40_000_000,
                prefix: b"prefix-bytes".to_vec(),
            }
        );

        let ranges = vec![
            super::ByteRange {
                offset: 1_048_576,
                len: 4096,
            },
            super::ByteRange {
                offset: 12_000_000,
                len: 65_536,
            },
        ];
        let mut resp_buf = Vec::new();
        write_worker_response(&mut resp_buf, &WorkerResponse::NeedRanges(ranges.clone())).unwrap();
        assert_eq!(
            read_worker_response(&mut Cursor::new(&resp_buf)).unwrap(),
            WorkerResponse::NeedRanges(ranges)
        );

        let mut fallback_buf = Vec::new();
        write_worker_response(&mut fallback_buf, &WorkerResponse::FallbackWholeFile).unwrap();
        assert_eq!(
            read_worker_response(&mut Cursor::new(&fallback_buf)).unwrap(),
            WorkerResponse::FallbackWholeFile
        );

        let chunks = vec![super::RangeChunk {
            offset: 4096,
            bytes: vec![0xFF, 0xD8, 0xFF, 0xD9],
        }];
        let mut reply_buf = Vec::new();
        super::write_range_reply(&mut reply_buf, &chunks).unwrap();
        assert_eq!(
            super::read_range_reply(&mut Cursor::new(&reply_buf)).unwrap(),
            chunks
        );

        // Reject out-of-bounds, empty, and oversized requests/replies.
        assert!(super::write_ranged_preview_start(&mut Vec::new(), "cr3", 4, b"12345").is_err());
        assert!(
            write_worker_response(&mut Vec::new(), &WorkerResponse::NeedRanges(Vec::new()))
                .is_err()
        );
        assert!(
            write_worker_response(
                &mut Vec::new(),
                &WorkerResponse::NeedRanges(vec![super::ByteRange { offset: 0, len: 0 }])
            )
            .is_err()
        );
        assert!(super::write_range_reply(&mut Vec::new(), &[]).is_err());
    }

    #[test]
    fn ranged_preview_rejects_unsorted_duplicate_and_overlapping_ranges() {
        // Unsorted, duplicate, and overlapping ranges must be rejected.
        assert!(
            write_worker_response(
                &mut Vec::new(),
                &WorkerResponse::NeedRanges(vec![
                    super::ByteRange {
                        offset: 2048,
                        len: 64,
                    },
                    super::ByteRange {
                        offset: 1024,
                        len: 64,
                    },
                ])
            )
            .is_err()
        );
        assert!(
            write_worker_response(
                &mut Vec::new(),
                &WorkerResponse::NeedRanges(vec![
                    super::ByteRange {
                        offset: 1024,
                        len: 128,
                    },
                    super::ByteRange {
                        offset: 1100,
                        len: 64,
                    },
                ])
            )
            .is_err()
        );
        assert!(
            write_worker_response(
                &mut Vec::new(),
                &WorkerResponse::NeedRanges(vec![
                    super::ByteRange {
                        offset: 1024,
                        len: 64,
                    },
                    super::ByteRange {
                        offset: 1024,
                        len: 64,
                    },
                ])
            )
            .is_err()
        );
    }
}
