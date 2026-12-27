//! Disposable inputs for manual whole-loop culling qualification (#447).
//! This example only creates files. It never invokes Trash or drives the UI.

use std::fs::{self, File};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use anyhow::Context;
use viewr::busy_latency::encode_marked_jpeg;

const COUNT: u32 = 24;
const RAF_OFFSET: u32 = 2 * 1024 * 1024;

fn generate(root: &Path, width: u32, height: u32) -> anyhow::Result<()> {
    fs::create_dir(root).context("choose a new fixture directory under an existing parent")?;
    for id in 1..=COUNT {
        let raw = id.is_multiple_of(4);
        let extension = if raw { "raf" } else { "jpg" };
        let path = root.join(format!("photo-{id:02}.{extension}"));
        let jpeg = encode_marked_jpeg(width, height, id)?;
        let mut file = File::create_new(path)?;
        if raw {
            // Exercise bounded preview ranges, with no sensor data. Keep the
            // header layout aligned with the ranged worker protocol test.
            let mut header = [0_u8; 92];
            header[..16].copy_from_slice(b"FUJIFILMCCD-RAW ");
            header[84..88].copy_from_slice(&RAF_OFFSET.to_be_bytes());
            header[88..92].copy_from_slice(&u32::try_from(jpeg.len())?.to_be_bytes());
            file.write_all(&header)?;
            file.seek(SeekFrom::Start(u64::from(RAF_OFFSET)))?;
        }
        file.write_all(&jpeg)?;
        file.sync_all()?;
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let output = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .context("usage: gen_culling_fixtures <new-directory>")?;
    // Above 32 MiB decoded so eligible JPEG neighbors can exercise reduced IDCT.
    generate(&output, 3600, 2400)?;
    println!("Created 18 synthetic JPEGs and 6 RAF previews. Work on disposable copies.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use viewr::busy_latency::marker_rgb_for_id;
    use viewr_protocol::raw_preview::embedded_baseline_previews;

    #[test]
    fn mixed_folder_has_distinct_markers_and_refuses_reuse() {
        let workspace = viewr::ephemeral::TempWorkspace::new("culling").unwrap();
        let root = workspace.path().join("mixed");
        generate(&root, 160, 144).unwrap();
        assert!(generate(&root, 160, 144).is_err());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 24);
        for id in 1..=24 {
            let name = if id % 4 == 0 {
                format!("photo-{id:02}.raf")
            } else {
                format!("photo-{id:02}.jpg")
            };
            let bytes = fs::read(root.join(name)).unwrap();
            let jpeg = if id % 4 == 0 {
                let previews = embedded_baseline_previews("raf", &bytes);
                assert_eq!(previews.len(), 1);
                let preview = previews[0];
                assert_eq!(preview.offset, 2 * 1024 * 1024);
                assert_eq!(preview.offset + preview.len, bytes.len());
                &bytes[preview.offset..]
            } else {
                &bytes[..]
            };
            let pixels = image::load_from_memory(jpeg).unwrap().to_rgb8();
            assert_eq!(pixels.dimensions(), (160, 144));
            for (actual, expected) in pixels
                .get_pixel(32, 32)
                .0
                .into_iter()
                .zip(marker_rgb_for_id(id))
            {
                assert!(actual.abs_diff(expected) <= 4);
            }
        }
    }
}
