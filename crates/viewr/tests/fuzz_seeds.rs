//! Stable validation for every successful decoder seed consumed by cargo-fuzz.

use std::collections::BTreeSet;

use viewr::decode::DecodedImage;
use viewr::fs::CORE_EXTENSIONS;

const DISTINCT_CORE_DECODERS: &[&str] = &[
    "jpg", "png", "gif", "webp", "bmp", "tiff", "ico", "qoi", "tga", "pnm", "hdr", "exr", "ff",
    "dds", "jxl", "svg",
];

fn decoder_seed_directory() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/decode_memory")
}

#[test]
fn malformed_fuzz_seeds_select_every_declared_core_extension() {
    let mut covered = BTreeSet::new();

    for entry in std::fs::read_dir(decoder_seed_directory()).expect("read decoder seed directory") {
        let entry = entry.expect("read decoder seed entry");
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("malformed-") && !name.starts_with("truncated-") {
            continue;
        }
        let bytes = std::fs::read(entry.path()).expect("read decoder seed");
        let (&selector, _) = bytes.split_first().expect("seed has selector");
        covered.insert(CORE_EXTENSIONS[usize::from(selector) % CORE_EXTENSIONS.len()]);
    }

    assert_eq!(
        covered,
        CORE_EXTENSIONS.iter().copied().collect(),
        "add a malformed seed whenever a core extension is added"
    );
}

#[test]
fn successful_fuzz_seeds_reach_every_distinct_core_decoder() {
    let mut covered = BTreeSet::new();

    for entry in std::fs::read_dir(decoder_seed_directory()).expect("read decoder seed directory") {
        let entry = entry.expect("read decoder seed entry");
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("valid-") {
            continue;
        }
        let bytes = std::fs::read(entry.path()).expect("read decoder seed");
        let (&selector, payload) = bytes.split_first().expect("seed has selector");
        let extension = CORE_EXTENSIONS[usize::from(selector) % CORE_EXTENSIONS.len()];
        assert_eq!(name, format!("valid-{extension}"));

        let decoded = DecodedImage::load_from_memory_with_extension(payload, extension)
            .unwrap_or_else(|error| panic!("{name} did not reach a successful decode: {error}"));
        assert!(decoded.width > 0 && decoded.height > 0, "{name}");
        covered.insert(extension);
    }

    assert_eq!(
        covered,
        DISTINCT_CORE_DECODERS.iter().copied().collect(),
        "add a successful seed whenever a distinct core decoder is added"
    );
}

#[test]
fn empty_jxl_blend_region_regression_decodes_without_panicking() {
    let bytes = std::fs::read(decoder_seed_directory().join("regression-jxl-empty-blend-region"))
        .expect("read JXL regression seed");
    let (&selector, payload) = bytes.split_first().expect("seed has selector");
    let extension = CORE_EXTENSIONS[usize::from(selector) % CORE_EXTENSIONS.len()];
    assert_eq!(extension, "jxl");

    // This stream clips one channel's frame region to zero area during frame
    // composition. Upstream borrowed a subgrid of the zero-width source grid
    // and panicked. Whatever this decodes to, it must not panic and must keep
    // the shape contract every accepted decode carries.
    for image in [
        DecodedImage::load_from_memory_with_extension(payload, extension),
        DecodedImage::load_from_memory(payload),
    ]
    .into_iter()
    .flatten()
    {
        assert_eq!(
            image.rgba.len(),
            image.width as usize * image.height as usize * 4,
            "accepted decode broke the shared shape policy"
        );
    }
}

#[test]
fn mismatched_jxl_lf_channel_lengths_are_rejected_without_panicking() {
    let bytes = std::fs::read(decoder_seed_directory().join("regression-jxl-lf-channel-lengths"))
        .expect("read JXL regression seed");
    let (&selector, payload) = bytes.split_first().expect("seed has selector");
    let extension = CORE_EXTENSIONS[usize::from(selector) % CORE_EXTENSIONS.len()];
    assert_eq!(extension, "jxl");

    // Adaptive LF smoothing indexes three channel buffers as one grid.
    // Upstream 0.12.4 asserts when their lengths differ. The frame is
    // rejected before that assert.
    for result in [
        DecodedImage::load_from_memory_with_extension(payload, extension),
        DecodedImage::load_from_memory(payload),
    ] {
        assert!(
            result.is_err(),
            "malformed JXL input with unequal LF channels was accepted"
        );
    }
}

#[test]
fn unused_jxl_lf_level_regression_is_rejected_without_panicking() {
    let bytes = std::fs::read(decoder_seed_directory().join("regression-jxl-unused-lf-level"))
        .expect("read JXL regression seed");
    let (&selector, payload) = bytes.split_first().expect("seed has selector");
    let extension = CORE_EXTENSIONS[usize::from(selector) % CORE_EXTENSIONS.len()];
    assert_eq!(extension, "jxl");

    for result in [
        DecodedImage::load_from_memory_with_extension(payload, extension),
        DecodedImage::load_from_memory(payload),
    ] {
        assert!(result.is_err(), "malformed JXL input was accepted");
    }
}

#[test]
fn jpeg_strip_fuzz_seeds_replay_and_remain_idempotent() {
    use viewr::jpeg_strip::{LosslessStripOutcome, try_strip_jpeg_metadata};

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/jpeg_strip");
    let mut stripped_count = 0_usize;
    let mut total = 0_usize;
    for entry in std::fs::read_dir(dir).expect("read jpeg_strip seed directory") {
        let entry = entry.expect("read jpeg_strip seed entry");
        let bytes = std::fs::read(entry.path()).expect("read jpeg_strip seed");
        total += 1;
        if let LosslessStripOutcome::Stripped {
            bytes: stripped, ..
        } = try_strip_jpeg_metadata(&bytes)
        {
            stripped_count += 1;
            assert!(stripped.starts_with(&[0xFF, 0xD8]));
            assert!(stripped.ends_with(&[0xFF, 0xD9]));
            assert!(stripped.len() <= bytes.len());
            assert_eq!(
                try_strip_jpeg_metadata(&stripped),
                LosslessStripOutcome::Stripped {
                    bytes: stripped,
                    removed_segments: 0,
                }
            );
        }
    }
    assert!(total >= 3, "expected jpeg_strip corpus seeds");
    assert!(
        stripped_count >= 1,
        "expected at least one stripped jpeg_strip seed"
    );
}

#[test]
fn ratings_xmp_fuzz_seeds_replay_without_panicking() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/ratings_xmp");
    let mut valid_xmp_count = 0_usize;
    let mut total = 0_usize;
    for entry in std::fs::read_dir(dir).expect("read ratings_xmp seed directory") {
        let entry = entry.expect("read ratings_xmp seed entry");
        let bytes = std::fs::read(entry.path()).expect("read ratings_xmp seed");
        total += 1;
        if entry.file_name().to_string_lossy().starts_with("valid-") {
            valid_xmp_count += 1;
        }
        viewr::ratings::fuzz_xmp_rating_bytes(&bytes);
    }
    assert!(total >= 4, "expected ratings_xmp corpus seeds");
    assert!(
        valid_xmp_count >= 2,
        "expected at least two valid ratings_xmp seeds"
    );
}
