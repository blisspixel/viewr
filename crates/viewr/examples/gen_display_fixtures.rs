//! Synthetic monitor and soft-proof checks for #406, separate from release fixtures.
//! Run `cargo run --locked -p viewr --example gen_display_fixtures -- <new-directory>`.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use anyhow::Context;
use image::codecs::png::PngEncoder;
use image::{DynamicImage, ImageBuffer, ImageEncoder, Rgb, RgbImage, Rgba, RgbaImage};
use moxcms::ColorProfile;

// Display P3 code values and their clipped SDR references. Derived independently
// from the D65 primary chromaticities via XYZ, applying the IEC sRGB transfer
// function before quantization. The upper row exceeds sRGB, the lower fits.
const PATCHES: [([u8; 3], [u8; 3]); 8] = [
    ([255, 0, 0], [255, 0, 0]),
    ([0, 255, 0], [0, 255, 0]),
    ([0, 0, 255], [0, 0, 255]),
    ([210, 120, 35], [224, 114, 0]),
    ([128, 128, 128], [128, 128, 128]),
    ([75, 160, 150], [20, 162, 150]),
    ([207, 112, 185], [222, 105, 189]),
    ([87, 146, 209], [65, 148, 214]),
];

fn save(path: &Path, image: &DynamicImage, profile: &ColorProfile) -> anyhow::Result<()> {
    let mut icc = profile.encode()?;
    // moxcms writes the wall clock. Fix the six big-endian ICC date fields to
    // 2000-01-01 00:00:00 UTC so the same build produces identical PNGs.
    icc[24..36].copy_from_slice(&[7, 208, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0]);
    let mut encoder = PngEncoder::new(File::create_new(path)?);
    encoder.set_icc_profile(icc)?;
    encoder.write_image(
        image.as_bytes(),
        image.width(),
        image.height(),
        image.color().into(),
    )?;
    Ok(())
}

fn generate(root: &Path) -> anyhow::Result<()> {
    fs::create_dir(root).context("choose a new directory under an existing parent")?;
    let srgb = ColorProfile::new_srgb();
    let ramps = ImageBuffer::from_fn(1024, 256, |x, y| {
        let code = if y < 128 {
            (x * 65535 + 511) / 1023
        } else {
            x * 4
        };
        Rgb([code as u16; 3])
    });
    save(&root.join("01-ramps.png"), &ramps.into(), &srgb)?;

    for (name, profile, p3) in [
        ("02-display-p3.png", &ColorProfile::new_display_p3(), true),
        ("03-srgb-reference.png", &srgb, false),
    ] {
        let patches = RgbImage::from_fn(512, 256, |x, y| {
            let (source, reference) = PATCHES[(y / 128 * 4 + x / 128) as usize];
            Rgb(if p3 { source } else { reference })
        });
        save(&root.join(name), &patches.into(), profile)?;
    }

    // The hidden magenta must never bleed through a resampled green edge.
    let alpha = RgbaImage::from_fn(512, 256, |x, y| {
        if x < 256 {
            if x < y {
                Rgba([255, 0, 255, 0])
            } else {
                Rgba([0, 255, 0, 255])
            }
        } else {
            Rgba([0, 255, 0, (x - 256) as u8])
        }
    });
    save(&root.join("04-alpha.png"), &alpha.into(), &srgb)?;

    let texture = RgbImage::from_fn(512, 256, |x, y| {
        let side = 1 << (x / 128);
        Rgb([if (x / side + y / side).is_multiple_of(2) {
            0
        } else {
            255
        }; 3])
    });
    save(&root.join("05-texture.png"), &texture.into(), &srgb)?;

    // A single saturated red patch covers exactly one quarter of the image.
    let proof = RgbImage::from_fn(512, 512, |x, y| {
        let border = x.min(511 - x).min(y.min(511 - y));
        Rgb(match border {
            0..124 => [128; 3],
            124..128 => [0; 3],
            _ => [255, 0, 0],
        })
    });
    save(&root.join("06-proof.png"), &proof.into(), &srgb)
}

fn main() -> anyhow::Result<()> {
    let root = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .context("usage: gen_display_fixtures <new-directory>")?;
    generate(&root)?;
    println!("Created six synthetic display fixtures. Record hashes before testing.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use viewr::decode::{ColorProfileStatus, DecodedImage};

    #[test]
    fn encoded_samples_survive_png_and_match_sdr_references() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("display");
        generate(&root)?;
        assert!(generate(&root).is_err());
        assert_eq!(fs::read_dir(&root)?.count(), 6);
        let ramps = image::open(root.join("01-ramps.png"))?;
        let rows = ramps.as_rgb16().unwrap();
        for x in 0..1024 {
            assert_eq!(rows.get_pixel(x, 128).0, [x as u16 * 4; 3]);
            if x > 0 {
                assert!(rows.get_pixel(x, 0)[0] > rows.get_pixel(x - 1, 0)[0]);
            }
        }
        assert_eq!(rows.get_pixel(1023, 0).0, [u16::MAX; 3]);

        let p3 = DecodedImage::load(&root.join("02-display-p3.png"))?;
        assert_eq!(p3.color_profile, ColorProfileStatus::ConvertedToSrgb);
        let reference = image::open(root.join("03-srgb-reference.png"))?.to_rgba8();
        assert_eq!((p3.width, p3.height), reference.dimensions());
        assert_eq!(p3.rgba.len(), reference.as_raw().len());
        assert!(
            p3.rgba
                .iter()
                .zip(reference.as_raw())
                .all(|(a, b)| a.abs_diff(*b) <= 1)
        );

        let alpha = image::open(root.join("04-alpha.png"))?.to_rgba8();
        assert_eq!(alpha.get_pixel(0, 1).0, [255, 0, 255, 0]);
        assert_eq!(alpha.get_pixel(1, 1).0, [0, 255, 0, 255]);
        assert_eq!(alpha.get_pixel(384, 1).0, [0, 255, 0, 128]);
        let texture = image::open(root.join("05-texture.png"))?.to_rgb8();
        for i in 0..4 {
            let x = i * 128;
            assert_eq!(texture.get_pixel(x, 0).0, [0; 3]);
            assert_eq!(texture.get_pixel(x + (1 << i), 0).0, [255; 3]);
        }
        let proof = image::open(root.join("06-proof.png"))?.to_rgb8();
        assert_eq!(
            proof.pixels().filter(|p| p.0 == [255, 0, 0]).count(),
            256 * 256
        );
        Ok(())
    }
}
