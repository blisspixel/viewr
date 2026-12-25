//! Process-level tests for the versioned decode-worker protocol.

use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn worker_accepts_protocol_probe_then_framed_encoded_input() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_viewr-decode"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();

    viewr_protocol::write_decode_request(&mut stdin, viewr_protocol::PROBE_FORMAT, &[]).unwrap();
    stdin.flush().unwrap();
    assert_eq!(
        viewr_protocol::read_worker_response(&mut stdout).unwrap(),
        viewr_protocol::WorkerResponse::Probe
    );

    viewr_protocol::write_decode_request(&mut stdin, "avif", b"malformed image").unwrap();
    stdin.flush().unwrap();

    let response = viewr_protocol::read_worker_response(&mut stdout).unwrap();
    let viewr_protocol::WorkerResponse::Error(message) = response else {
        panic!("expected worker error response");
    };
    #[cfg(not(feature = "avif"))]
    {
        assert_eq!(
            viewr_protocol::FormatRefusal::parse(&message),
            Some(viewr_protocol::FormatRefusal::Avif)
        );
        assert!(message.contains("AVIF support requires"));
    }
    #[cfg(feature = "avif")]
    assert_ne!(message, "");
    assert!(message.len() < 512);
    assert!(!message.contains("malformed image"));

    drop(stdin);
    let status = child.wait().unwrap();
    assert!(status.success());
}

#[test]
fn worker_decodes_ranged_raw_preview_without_reading_sensor_payload() {
    use image::ExtendedColorType;
    use image::codecs::jpeg::JpegEncoder;
    use std::io::Read;

    let mut pixels = vec![0_u8; 16 * 12 * 3];
    for chunk in pixels.as_chunks_mut::<3>().0 {
        chunk.copy_from_slice(&[30, 120, 210]);
    }
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 92)
        .encode(&pixels, 16, 12, ExtendedColorType::Rgb8)
        .unwrap();

    // Build a 2 MiB RAF container whose preview JPEG sits at the very end.
    let mut raf = vec![0_u8; 2 * 1024 * 1024];
    raf[..16].copy_from_slice(b"FUJIFILMCCD-RAW ");
    let preview_offset = u32::try_from(raf.len()).unwrap();
    let preview_len = u32::try_from(jpeg.len()).unwrap();
    raf[84..88].copy_from_slice(&preview_offset.to_be_bytes());
    raf[88..92].copy_from_slice(&preview_len.to_be_bytes());
    raf.extend_from_slice(&jpeg);

    let mut child = Command::new(env!("CARGO_BIN_EXE_viewr-decode"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();

    let total_len = u64::try_from(raf.len()).unwrap();
    let prefix = &raf[..256];
    viewr_protocol::write_ranged_preview_start(&mut stdin, "raf", total_len, prefix).unwrap();
    stdin.flush().unwrap();

    let mut bytes_sent = prefix.len();
    let (width, height) = loop {
        match viewr_protocol::read_worker_response(&mut stdout).unwrap() {
            viewr_protocol::WorkerResponse::NeedRanges(ranges) => {
                let mut chunks = Vec::with_capacity(ranges.len());
                for range in ranges {
                    let start = usize::try_from(range.offset).unwrap();
                    let len = usize::try_from(range.len).unwrap();
                    bytes_sent += len;
                    chunks.push(viewr_protocol::RangeChunk {
                        offset: range.offset,
                        bytes: raf[start..start + len].to_vec(),
                    });
                }
                viewr_protocol::write_range_reply(&mut stdin, &chunks).unwrap();
                stdin.flush().unwrap();
            }
            viewr_protocol::WorkerResponse::PixelStream { width, height, .. } => {
                let mut rgba = vec![0_u8; viewr_protocol::checked_rgba_len(width, height).unwrap()];
                stdout.read_exact(&mut rgba).unwrap();
                viewr_protocol::write_ack(&mut stdin).unwrap();
                stdin.flush().unwrap();
                break (width, height);
            }
            other => panic!("unexpected ranged worker response: {other:?}"),
        }
    };

    assert_eq!((width, height), (16, 12));
    assert!(
        bytes_sent < 8 * 1024,
        "ranged RAW worker must avoid piping 2 MiB sensor payload; sent {bytes_sent} bytes"
    );

    drop(stdin);
    assert!(child.wait().unwrap().success());
}
