#![no_main]

use libfuzzer_sys::fuzz_target;
use viewr::jpeg_strip::{LosslessStripOutcome, try_strip_jpeg_metadata};

const MAX_FUZZ_INPUT_BYTES: usize = 1024 * 1024;

fuzz_target!(|data: &[u8]| {
    if data.len() > MAX_FUZZ_INPUT_BYTES {
        return;
    }

    if let LosslessStripOutcome::Stripped { bytes, .. } = try_strip_jpeg_metadata(data) {
        assert!(bytes.starts_with(&[0xFF, 0xD8]));
        assert!(bytes.ends_with(&[0xFF, 0xD9]));
        assert!(bytes.len() <= data.len());
        assert_eq!(
            try_strip_jpeg_metadata(&bytes),
            LosslessStripOutcome::Stripped {
                bytes,
                removed_segments: 0,
            }
        );
    }
});
