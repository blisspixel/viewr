//! Compare background loaders with a test-only scanline experiment. See docs/PERFORMANCE.md.

use crate::busy_latency::LatencySummary;
use crate::decode::{DecodedImage, JpegScaleHint, choose_jpeg_dct_scale};
use crate::mosaic::prepare_display_image_for_limits;
use crate::performance::duration_us;
use crate::thumbs::THUMB_EDGE;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Instant;

fn measure(
    path: &Path,
    source: (u32, u32),
    hint: Option<JpegScaleHint>,
    iterations: usize,
) -> (Arc<DecodedImage>, u64, usize) {
    let current = AtomicU64::new(0);
    let scale = hint.and_then(|h| choose_jpeg_dct_scale(source.0, source.1, h));
    let mut times = Vec::new();
    let mut fallbacks = 0;
    let mut load = |record| {
        let start = Instant::now();
        let loaded = match hint {
            Some(h) => DecodedImage::load_background_scaled_if_current_with_hook(
                path,
                h,
                &current,
                0,
                || {},
            ),
            None => DecodedImage::load_background_if_current(path, &current, 0),
        }
        .unwrap()
        .expect("no cancellation");
        let elapsed = duration_us(start.elapsed());
        assert_eq!(loaded.reduced_from, scale.map(|_| source));
        let image = loaded.image;
        let expected = scale.map_or(source, |s| {
            let edge = |n: u32| (n as usize * s.numerator() / s.denominator()) as u32;
            (edge(source.0), edge(source.1))
        });
        assert_eq!((image.width, image.height), expected);
        if record {
            times.push(elapsed);
            fallbacks += usize::from(hint.is_some() && loaded.reduced_from.is_none());
        }
        image
    };
    // Discard a warm-up, dropping each result before the next load.
    drop(load(false));
    for _ in 1..iterations {
        drop(load(true));
    }
    let image = load(true);
    (
        image,
        LatencySummary::from_samples_us(&times).median_us,
        fallbacks,
    )
}

struct RgbError {
    mean: f64,
    p95: u8,
    p99: u8,
    max: u8,
}

// Pool the absolute 8-bit channel differences. A fixed histogram gives
// exact nearest-rank percentiles without a per-pixel allocation.
fn rgb_error(a: &[u8], b: &[u8]) -> RgbError {
    assert!(!a.is_empty() && a.len().is_multiple_of(4));
    assert_eq!(a.len(), b.len());
    let mut bins = [0_u64; 256];
    for (a, b) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        for channel in 0..3 {
            bins[usize::from(a[channel].abs_diff(b[channel]))] += 1;
        }
    }
    let count = bins.iter().sum::<u64>();
    let sum = bins
        .iter()
        .enumerate()
        .map(|(level, n)| level as u64 * n)
        .sum::<u64>();
    let percentile = |percent: u64| {
        let rank = (percent * count).div_ceil(100);
        let mut cumulative = 0;
        bins.iter()
            .position(|n| {
                cumulative += n;
                cumulative >= rank
            })
            .unwrap() as u8
    };
    RgbError {
        mean: sum as f64 / count as f64,
        p95: percentile(95),
        p99: percentile(99),
        max: percentile(100),
    }
}

#[test]
fn channel_error_counts_rgb_only_and_preserves_sparse_outliers() {
    let reference = [0, 0, 0, 255].repeat(100);
    let mut candidate = vec![0; 400];
    for pixel in candidate[95 * 4..].as_chunks_mut::<4>().0 {
        pixel[..3].fill(2);
    }
    candidate[99 * 4 + 1] = 242;
    let error = rgb_error(&reference, &candidate);
    assert_eq!((error.p95, error.p99, error.max), (0, 2, 242));
    assert!((error.mean - 0.9).abs() < f64::EPSILON);
}

fn detail_jpeg(width: u32, height: u32) -> Vec<u8> {
    // Each column doubles the pattern's stripe width from one to eight pixels.
    // The rows stress checkerboards, slanted edges and chromatic alternation.
    let chart = image::RgbImage::from_fn(width, height, |x, y| {
        let pitch = 1 << (4 * x / width);
        let color = match 3 * y / height {
            0 => {
                if (x / pitch + y / pitch).is_multiple_of(2) {
                    [16; 3]
                } else {
                    [239; 3]
                }
            }
            1 => {
                if ((x + y / 3) / pitch).is_multiple_of(2) {
                    [80; 3]
                } else {
                    [176; 3]
                }
            }
            _ => {
                if (x / pitch).is_multiple_of(2) {
                    [220, 48, 80]
                } else {
                    [16, 132, 184]
                }
            }
        };
        image::Rgb(color)
    });
    let mut bytes = Vec::new();
    chart
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
    bytes
}

fn save_preview(directory: &Path, stem: &str, image: &DecodedImage) {
    use image::ImageEncoder;
    let out = std::fs::File::create_new(directory.join(format!("{stem}.png"))).unwrap();
    image::codecs::png::PngEncoder::new(out)
        .write_image(
            &image.rgba,
            image.width,
            image.height,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
}

#[test]
fn comparison_png_preserves_preview_dimensions_and_samples() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("detail.jpg");
    std::fs::write(&source, detail_jpeg(320, 208)).unwrap();
    let (preview, _, fallbacks) = measure(
        &source,
        (320, 208),
        Some(JpegScaleHint::for_min_long_edge(THUMB_EDGE * 2)),
        1,
    );
    assert_eq!(fallbacks, 0);
    assert_eq!((preview.width, preview.height), (160, 104));
    save_preview(directory.path(), "hinted", &preview);
    let png = image::open(directory.path().join("hinted.png"))
        .unwrap()
        .into_rgba8();
    assert_eq!(png.dimensions(), (160, 104));
    assert_eq!(png.as_raw(), &preview.rgba);
}

// Experimental comparator for generated, untagged RGB JPEGs only. Decode
// native rows, then reduce in linear light without allocating a full source
// image. Keep only one RGB row and one partial target row outside the decoder.
fn scanline_preview(encoded: &[u8], source: (u32, u32), target: (u32, u32)) -> Vec<u8> {
    use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
    use zune_jpeg::{JpegDecoder, ScanlineReadStatus, ScanlineStatus};
    let options = DecoderOptions::default()
        .set_strict_mode(false)
        .set_max_width(source.0 as usize)
        .set_max_height(source.1 as usize)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(encoded), options);
    let mut session = decoder.scanline_output();
    assert_eq!(session.start().unwrap(), ScanlineStatus::Ready);
    let stride = source.0 as usize * 3;
    assert_eq!(session.output_row_bytes(), Some(stride));
    assert_eq!(session.output_height(), Some(source.1 as usize));
    let mut row = vec![0_u8; stride];
    let mut sums = vec![[0_f32; 4]; target.0 as usize];
    let mut result = Vec::with_capacity(target.0 as usize * target.1 as usize * 4);
    let linear = crate::color::srgb_decode_table();

    for y in 0..target.1 {
        sums.fill([0.0; 4]);
        for (sy, vertical) in contributors(y, source.1, target.1) {
            // Fractional boundaries share their last row with the next one.
            if session.output_scanline() == sy {
                assert_eq!(
                    session.read_scanlines(&mut row, stride).unwrap(),
                    ScanlineReadStatus::RowsProcessed { rows: 1 }
                );
            }
            assert_eq!(session.output_scanline(), sy + 1);
            for (x, sum) in (0..target.0).zip(&mut sums) {
                for (sx, horizontal) in contributors(x, source.0, target.0) {
                    let weight = vertical * horizontal;
                    for channel in 0..3 {
                        sum[channel] += linear[usize::from(row[sx * 3 + channel])] * weight;
                    }
                    sum[3] += weight;
                }
            }
        }
        for &[r, g, b, weight] in &sums {
            result.extend([r, g, b].map(|sum| crate::color::linear_to_srgb_byte(sum / weight)));
            result.push(255);
        }
    }
    assert_eq!(session.output_scanline(), source.1 as usize);
    assert_eq!(session.finish().unwrap(), ScanlineStatus::Complete);
    result
}

// Match the fractional source coverage in gpu_image::prepare_image_preview.
// Products fit u32 for the fixed synthetic chart sizes in this test.
fn contributors(index: u32, source: u32, target: u32) -> impl Iterator<Item = (usize, f32)> {
    let left = index * source;
    let right = left + source;
    let start = f64::from(left) / f64::from(target);
    let end = f64::from(right) / f64::from(target);
    (left / target..right.div_ceil(target)).map(move |n| {
        let overlap = end.min(f64::from(n + 1)) - start.max(f64::from(n));
        (n as usize, overlap as f32)
    })
}

// Time the common resize separately. The background loaders report decode
// latency alone. The scanline experiment combines in-memory decode and resize.
fn measure_resize(
    image: &Arc<DecodedImage>,
    edge: u32,
    pixels: u64,
    iterations: usize,
) -> (Arc<DecodedImage>, u64) {
    let resize = || {
        prepare_display_image_for_limits(Arc::clone(image), edge, pixels, || false)
            .unwrap()
            .unwrap()
    };
    drop(resize());
    let mut times = Vec::new();
    let mut sample_resize = || {
        let start = Instant::now();
        let preview = resize();
        times.push(duration_us(start.elapsed()));
        preview
    };
    for _ in 1..iterations {
        drop(sample_resize());
    }
    let preview = sample_resize();
    (preview, LatencySummary::from_samples_us(&times).median_us)
}

fn measure_scanlines(
    jpeg: &[u8],
    source: (u32, u32),
    reference: &DecodedImage,
    iterations: usize,
) -> u64 {
    let target = (reference.width, reference.height);
    drop(scanline_preview(jpeg, source, target));
    let mut times = Vec::new();
    for _ in 0..iterations {
        let start = Instant::now();
        let actual = scanline_preview(jpeg, source, target);
        times.push(duration_us(start.elapsed()));
        // Compare opaque alpha too. Avoid printing giant buffers on failure.
        assert!(
            actual == reference.rgba,
            "scanline mismatch at {source:?} -> {target:?}"
        );
    }
    LatencySummary::from_samples_us(&times).median_us
}

fn compare(size: (u32, u32), iterations: usize, pattern: &str, jpeg: &[u8], pairs: Option<&Path>) {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("source.jpg");
    let (w, h) = size;
    std::fs::write(&path, jpeg).unwrap();
    let (full, us, _) = measure(&path, size, None, iterations);
    println!(
        "{pattern} {w}x{h} full {us} us {} RGBA bytes",
        full.rgba.len()
    );
    let pixels = 4 * 1024 * 1024;
    for (name, hint, edge) in [
        (
            "thumb",
            JpegScaleHint::for_min_long_edge(THUMB_EDGE * 2),
            THUMB_EDGE,
        ),
        (
            "collage",
            JpegScaleHint::for_display_limits(4096, pixels),
            4096,
        ),
        ("neighbor", JpegScaleHint::for_neighbor_viewport(1920), 1920),
    ] {
        let (image, us, fallbacks) = measure(&path, size, Some(hint), iterations);
        if fallbacks > 0 {
            assert_eq!(image.rgba, full.rgba);
        }
        let (a, full_resize) = measure_resize(&full, edge, pixels, iterations);
        let (b, hinted_resize) = measure_resize(&image, edge, pixels, iterations);
        assert_eq!((a.width, a.height), (b.width, b.height));
        if size != (a.width, a.height) {
            let stream = measure_scanlines(jpeg, size, &a, iterations);
            let rows = 3 * w + 16 * a.width;
            println!(
                "{pattern} {w}x{h} {name} resize full {full_resize} us hinted {hinted_resize} us, scanline decode + resize {stream} us {} RGBA bytes + {rows} row bytes, exact",
                a.rgba.len()
            );
        }
        let RgbError {
            mean,
            p95,
            p99,
            max,
        } = rgb_error(&a.rgba, &b.rgba);
        if let Some(directory) = pairs {
            let stem = format!("{pattern}-{w}x{h}-{name}");
            save_preview(directory, &format!("{stem}-reference"), &a);
            save_preview(directory, &format!("{stem}-hinted"), &b);
        }
        println!(
            "{pattern} {w}x{h} {name} {us} us {}x{} {} RGBA bytes {fallbacks}/{iterations} fallback RGB MAE {mean:.3} p95 {p95} p99 {p99} max {max} at {}x{}",
            image.width,
            image.height,
            image.rgba.len(),
            a.width,
            a.height,
        );
    }
}

#[test]
fn jpeg_background_paths() {
    // Retain paired lossless inputs for external quality checks only on request.
    let output = (std::env::var("VIEWR_TEST_JPEG_PAIRS").as_deref() == Ok("1")).then(|| {
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        builder.prefix("viewr-jpeg-pairs-").tempdir().unwrap()
    });
    let pairs = output.as_ref().map(tempfile::TempDir::path);
    let gradient = |(w, h), n| {
        compare(
            (w, h),
            n,
            "gradient",
            &super::synthetic_gradient_jpeg(w, h),
            pairs,
        );
    };
    let detail = |(w, h), n| compare((w, h), n, "detail", &detail_jpeg(w, h), pairs);
    // Exercise both outcomes in CI. Opt in to the camera-size timing run.
    gradient((320, 208), 1);
    gradient((321, 208), 1);
    detail((320, 208), 1);
    if std::env::var("VIEWR_TEST_JPEG_BENCH").as_deref() == Ok("1") {
        for size in [(6000, 4000), (9552, 6368), (6001, 4000)] {
            gradient(size, 5);
        }
        detail((6000, 4000), 5);
    }
    if let Some(directory) = output {
        println!(
            "JPEG reference and hinted PNGs in {}",
            directory.keep().display()
        );
    }
}

fn filmstrip_pair(path: &Path, label: &str, fallback: bool, iterations: usize) {
    use crate::thumbs::{full_decode_thumb, generate_thumb};

    // Include file opening, preflight, decode and the worker's actual box
    // reduction and Triangle resize. Alternate order after the warm-up.
    let full = full_decode_thumb(path).unwrap();
    let hinted = generate_thumb(path).unwrap();
    assert_eq!(full.dimensions(), hinted.dimensions());
    assert_eq!(
        *full.dimensions().iter().max().unwrap(),
        THUMB_EDGE as usize
    );
    if fallback {
        assert_eq!(full, hinted);
    }
    let mut times = [Vec::new(), Vec::new()];
    for i in 0..iterations {
        for slot in [i % 2, 1 - i % 2] {
            let start = Instant::now();
            let actual = if slot == 0 {
                full_decode_thumb(path)
            } else {
                generate_thumb(path)
            }
            .unwrap();
            times[slot].push(duration_us(start.elapsed()));
            assert_eq!(&actual, if slot == 0 { &full } else { &hinted });
        }
    }
    let [full_us, hinted_us] =
        times.map(|samples| LatencySummary::from_samples_us(&samples).median_us);
    let RgbError {
        mean,
        p95,
        p99,
        max,
    } = rgb_error(full.rgba(), hinted.rgba());
    println!(
        "filmstrip {label} {:?} full {full_us} us hinted {hinted_us} us RGB MAE {mean:.3} p95 {p95} p99 {p99} max {max}",
        full.dimensions()
    );
}

#[test]
fn jpeg_filmstrip_paths() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("chart.jpg");
    let baseline = |w, h, fallback: bool, runs| {
        let chart = detail_jpeg(w, h);
        std::fs::write(&path, &chart).unwrap();
        let (_, _, count) = measure(
            &path,
            (w, h),
            Some(JpegScaleHint::for_min_long_edge(THUMB_EDGE * 2)),
            1,
        );
        assert_eq!(count, usize::from(fallback));
        filmstrip_pair(&path, &format!("detail {w}x{h}"), fallback, runs);
    };
    baseline(320, 208, false, 1);
    baseline(321, 208, true, 1);
    if std::env::var("VIEWR_TEST_JPEG_BENCH").as_deref() == Ok("1") {
        baseline(6000, 4000, false, 6);
        #[cfg(target_os = "linux")]
        if std::env::var("VIEWR_TEST_JPEGTRAN").as_deref() == Ok("1") {
            // Optional local fixture preparation only. Convert the chart's
            // coefficients into real progressive scans outside the timer.
            let progressive = directory.path().join("progressive.jpg");
            let status = std::process::Command::new("/usr/bin/jpegtran")
                .arg("-progressive")
                .stdin(std::fs::File::open(&path).unwrap())
                .stdout(std::fs::File::create_new(&progressive).unwrap())
                .status()
                .unwrap();
            assert!(status.success());
            let encoded = std::fs::read(&progressive).unwrap();
            let mut decoder = zune_jpeg::JpegDecoder::new(zune_core::bytestream::ZCursor::new(
                encoded.as_slice(),
            ));
            decoder.decode_headers().unwrap();
            assert!(decoder.info().unwrap().sof.is_progressive());
            assert_eq!(
                crate::thumbs::full_decode_thumb(&path).unwrap(),
                crate::thumbs::full_decode_thumb(&progressive).unwrap()
            );
            let current = AtomicU64::new(0);
            let loaded = DecodedImage::load_background_scaled_if_current_with_hook(
                &progressive,
                JpegScaleHint::for_min_long_edge(THUMB_EDGE * 2),
                &current,
                0,
                || {},
            )
            .unwrap()
            .unwrap();
            assert_eq!(loaded.reduced_from, None);
            assert_eq!((loaded.image.width, loaded.image.height), (6000, 4000));
            drop(loaded);
            filmstrip_pair(&progressive, "progressive detail 6000x4000", true, 6);
        }
        std::fs::write(&path, super::synthetic_gradient_jpeg(6000, 4000)).unwrap();
        let (_, _, count) = measure(
            &path,
            (6000, 4000),
            Some(JpegScaleHint::for_min_long_edge(THUMB_EDGE * 2)),
            1,
        );
        assert_eq!(count, 0);
        filmstrip_pair(&path, "gradient 6000x4000", false, 6);
        baseline(6001, 4000, true, 6);
    }
}
