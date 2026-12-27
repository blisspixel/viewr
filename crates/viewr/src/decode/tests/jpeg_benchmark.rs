//! Synthetic comparison of the two background loaders. See docs/PERFORMANCE.md.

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

fn rgb_error(a: &DecodedImage, b: &DecodedImage) -> f64 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    assert_eq!(a.rgba.len(), b.rgba.len());
    let sum: u64 = a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .flat_map(|(a, b)| (0..3).map(move |i| u64::from(a[i].abs_diff(b[i]))))
        .sum();
    sum as f64 / (f64::from(a.width) * f64::from(a.height) * 3.0)
}

fn compare(size: (u32, u32), iterations: usize) {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("gradient.jpg");
    let (w, h) = size;
    std::fs::write(&path, super::synthetic_gradient_jpeg(w, h)).unwrap();
    let (full, us, _) = measure(&path, size, None, iterations);
    println!("{w}x{h} full {us} us {} RGBA bytes", full.rgba.len());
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
        // Common linear-light reference filter, outside the timed region.
        let preview = |source| {
            prepare_display_image_for_limits(source, edge, pixels, || false)
                .unwrap()
                .unwrap()
        };
        let a = preview(Arc::clone(&full));
        let b = preview(Arc::clone(&image));
        let error = rgb_error(&a, &b);
        println!(
            "{w}x{h} {name} {us} us {}x{} {} RGBA bytes {fallbacks}/{iterations} fallback RGB MAE {error:.3} at {}x{}",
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
    // Exercise both outcomes in CI. Opt in to the camera-size timing run.
    compare((320, 208), 1);
    compare((321, 208), 1);
    if std::env::var("VIEWR_TEST_JPEG_BENCH").as_deref() == Ok("1") {
        for size in [(6000, 4000), (9552, 6368), (6001, 4000)] {
            compare(size, 5);
        }
    }
}
