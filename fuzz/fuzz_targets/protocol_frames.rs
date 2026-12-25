#![no_main]

use std::io::Cursor;

use arbitrary::{Arbitrary, Unstructured};
use libfuzzer_sys::fuzz_target;
use viewr_protocol::{
    ByteRange, CicpColor, MAX_RAW_PREFIX_BYTES, MAX_WORKER_ERROR_BYTES, RangeChunk,
    WorkerColorProfile, WorkerResponse, checked_rgba_len, read_ack, read_decode_request,
    read_range_reply, read_worker_request, read_worker_response, write_ack, write_decode_request,
    write_range_reply, write_ranged_preview_start, write_worker_response,
};

const MAX_FUZZ_INPUT_BYTES: usize = 1024 * 1024;

fuzz_target!(|data: &[u8]| {
    if data.len() > MAX_FUZZ_INPUT_BYTES {
        return;
    }

    let mut unstructured = Unstructured::new(data);
    let selector = u8::arbitrary(&mut unstructured).unwrap_or_default();
    let payload = unstructured.take_rest();

    match selector % 13 {
        0 => {
            let _ = read_decode_request(&mut Cursor::new(payload));
        }
        1 => round_trip_request(payload),
        2 => {
            let _ = read_worker_response(&mut Cursor::new(payload));
        }
        3 => round_trip_error(payload),
        4 => {
            let _ = read_ack(&mut Cursor::new(payload));
            let mut frame = Vec::new();
            write_ack(&mut frame).expect("Vec writes cannot fail");
            read_ack(&mut Cursor::new(frame)).expect("writer output must be readable");
        }
        5 => exercise_shape(payload),
        6 => round_trip_shape(payload),
        7 => round_trip_probe(),
        8 => exercise_raw_previews(payload),
        9 => {
            let _ = read_worker_request(&mut Cursor::new(payload));
            let _ = read_range_reply(&mut Cursor::new(payload));
        }
        10 => round_trip_ranged_frames(payload),
        11 => exercise_sparse_raw_previews(payload),
        _ => {
            let mut truncated = b"VWI2".to_vec();
            truncated.extend_from_slice(payload);
            let _ = read_decode_request(&mut Cursor::new(truncated));
        }
    }
});

fn round_trip_request(payload: &[u8]) {
    const FORMATS: [&str; 10] = [
        "avif", "heic", "dng", "arw", "cr2", "cr3", "nef", "raf", "orf", "rw2",
    ];
    let format = FORMATS[payload.first().copied().unwrap_or_default() as usize % FORMATS.len()];
    let encoded = payload.get(1..).unwrap_or_default();
    let mut frame = Vec::new();
    write_decode_request(&mut frame, format, encoded).expect("bounded request must encode");
    let decoded = read_decode_request(&mut Cursor::new(frame))
        .expect("writer output must be readable")
        .expect("writer emits one request");
    assert_eq!(decoded.format, format);
    assert_eq!(decoded.encoded, encoded);
}

fn exercise_raw_previews(payload: &[u8]) {
    const RAW_FORMATS: [&str; 8] = ["dng", "arw", "cr2", "cr3", "nef", "raf", "orf", "rw2"];
    let format =
        RAW_FORMATS[payload.first().copied().unwrap_or_default() as usize % RAW_FORMATS.len()];
    let data = payload.get(1..).unwrap_or_default();
    for candidate in viewr_protocol::raw_preview::embedded_baseline_previews(format, data) {
        let end = candidate
            .offset
            .checked_add(candidate.len)
            .expect("candidate range must not overflow");
        assert!(end <= data.len(), "candidate range out of bounds");
        assert!(checked_rgba_len(candidate.width, candidate.height).is_ok());
    }
}

fn round_trip_probe() {
    let expected = WorkerResponse::Probe;
    let mut frame = Vec::new();
    write_worker_response(&mut frame, &expected).expect("protocol probe must encode");
    assert_eq!(
        read_worker_response(&mut Cursor::new(frame)).expect("writer output must be readable"),
        expected
    );
}

fn round_trip_error(payload: &[u8]) {
    let mut message = String::new();
    for character in String::from_utf8_lossy(payload)
        .chars()
        .filter(|character| !character.is_control())
    {
        if message.len() + character.len_utf8() > MAX_WORKER_ERROR_BYTES {
            break;
        }
        message.push(character);
    }
    if message.is_empty() {
        return;
    }
    let expected = WorkerResponse::Error(message);
    let mut frame = Vec::new();
    write_worker_response(&mut frame, &expected).expect("bounded error must encode");
    assert_eq!(
        read_worker_response(&mut Cursor::new(frame)).expect("writer output must be readable"),
        expected
    );
}

fn exercise_shape(payload: &[u8]) {
    if let Some((width, height)) = dimensions(payload) {
        let _ = checked_rgba_len(width, height);
    }
}

fn round_trip_shape(payload: &[u8]) {
    let Some((width, height)) = dimensions(payload) else {
        return;
    };
    let color_profile = match payload.get(8).copied().unwrap_or_default() % 3 {
        0 => WorkerColorProfile::Unknown,
        1 => {
            let profile = payload.get(9..).unwrap_or_default();
            if profile.is_empty() || profile.len() > viewr_protocol::MAX_COLOR_PROFILE_BYTES {
                return;
            }
            WorkerColorProfile::Icc(profile.to_vec())
        }
        _ => WorkerColorProfile::Cicp(CicpColor {
            color_primaries: u16::from_le_bytes([
                payload.get(9).copied().unwrap_or_default(),
                payload.get(10).copied().unwrap_or_default(),
            ]),
            transfer_characteristics: u16::from_le_bytes([
                payload.get(11).copied().unwrap_or_default(),
                payload.get(12).copied().unwrap_or_default(),
            ]),
            matrix_coefficients: u16::from_le_bytes([
                payload.get(13).copied().unwrap_or_default(),
                payload.get(14).copied().unwrap_or_default(),
            ]),
            full_range: payload.get(15).copied().unwrap_or_default() & 1 == 1,
        }),
    };
    let expected = WorkerResponse::PixelStream {
        width,
        height,
        color_profile,
    };
    let mut frame = Vec::new();
    if write_worker_response(&mut frame, &expected).is_ok() {
        assert_eq!(
            read_worker_response(&mut Cursor::new(frame))
                .expect("valid shape frame must be readable"),
            expected
        );
    }
}

fn dimensions(payload: &[u8]) -> Option<(u32, u32)> {
    let bytes: [u8; 8] = payload.get(..8)?.try_into().ok()?;
    Some((
        u32::from_le_bytes(bytes[..4].try_into().ok()?),
        u32::from_le_bytes(bytes[4..].try_into().ok()?),
    ))
}

fn round_trip_ranged_frames(payload: &[u8]) {
    const RAW_FORMATS: [&str; 8] = ["dng", "arw", "cr2", "cr3", "nef", "raf", "orf", "rw2"];
    let format =
        RAW_FORMATS[payload.first().copied().unwrap_or_default() as usize % RAW_FORMATS.len()];
    let prefix = payload
        .get(1..)
        .unwrap_or_default()
        .get(..payload.len().saturating_sub(1).min(MAX_RAW_PREFIX_BYTES))
        .unwrap_or_default();
    let total_len = u64::try_from(prefix.len()).unwrap_or(0);
    let mut frame = Vec::new();
    if write_ranged_preview_start(&mut frame, format, total_len, prefix).is_ok() {
        let _ = read_worker_request(&mut Cursor::new(frame))
            .expect("valid ranged start frame must decode");
    }
    if !prefix.is_empty() {
        let ranges = vec![ByteRange {
            offset: 0,
            len: u64::try_from(prefix.len()).unwrap_or(1),
        }];
        let mut resp = Vec::new();
        write_worker_response(&mut resp, &WorkerResponse::NeedRanges(ranges.clone()))
            .expect("valid NeedRanges must encode");
        assert_eq!(
            read_worker_response(&mut Cursor::new(resp)).expect("NeedRanges must decode"),
            WorkerResponse::NeedRanges(ranges)
        );
        let chunks = vec![RangeChunk {
            offset: 0,
            bytes: prefix.to_vec(),
        }];
        let mut reply = Vec::new();
        write_range_reply(&mut reply, &chunks).expect("valid range reply must encode");
        assert_eq!(
            read_range_reply(&mut Cursor::new(reply)).expect("range reply must decode"),
            chunks
        );
    }
    let mut fb = Vec::new();
    write_worker_response(&mut fb, &WorkerResponse::FallbackWholeFile)
        .expect("FallbackWholeFile must encode");
    assert_eq!(
        read_worker_response(&mut Cursor::new(fb)).expect("FallbackWholeFile must decode"),
        WorkerResponse::FallbackWholeFile
    );
}

fn exercise_sparse_raw_previews(payload: &[u8]) {
    const RAW_FORMATS: [&str; 8] = ["dng", "arw", "cr2", "cr3", "nef", "raf", "orf", "rw2"];
    let format =
        RAW_FORMATS[payload.first().copied().unwrap_or_default() as usize % RAW_FORMATS.len()];
    let data = payload.get(1..).unwrap_or_default();
    let prefix_len = data.len().min(512);
    let mut sparse = viewr_protocol::raw_preview::SparseBytes::new(
        u64::try_from(data.len()).unwrap_or(0),
        data[..prefix_len].to_vec(),
    );
    for _ in 0..viewr_protocol::MAX_RANGE_ROUNDS {
        match viewr_protocol::raw_preview::plan_sparse_raw_previews(format, &sparse) {
            viewr_protocol::raw_preview::SparsePreviewPlan::NeedRanges(ranges) => {
                for range in ranges {
                    let Some(start) = usize::try_from(range.offset).ok() else {
                        return;
                    };
                    let Some(len) = usize::try_from(range.len).ok() else {
                        return;
                    };
                    let Some(slice) = start.checked_add(len).and_then(|end| data.get(start..end))
                    else {
                        return;
                    };
                    sparse.add_chunk(range.offset, slice.to_vec());
                }
            }
            viewr_protocol::raw_preview::SparsePreviewPlan::Ready(candidates) => {
                for candidate in candidates {
                    assert!(sparse.slice(candidate.offset, candidate.len).is_some());
                    assert!(checked_rgba_len(candidate.width, candidate.height).is_ok());
                }
                return;
            }
            viewr_protocol::raw_preview::SparsePreviewPlan::FallbackWholeFile
            | viewr_protocol::raw_preview::SparsePreviewPlan::NoPreview => return,
        }
    }
}
