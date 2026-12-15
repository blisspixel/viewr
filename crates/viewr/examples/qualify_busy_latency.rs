//! Standalone desktop qualification harness for selected-photo latency while
//! filmstrip thumbnails are busy (#365).
//!
//! Kept strictly separate from deterministic `cargo test` correctness tests so
//! loaded CI runners never flake on wall-clock desktop timings.
//!
//! Usage:
//!   `cargo run --release --locked --example qualify_busy_latency -- [--mode <mode>] [--warmed]`
//!
//! Modes: `idle`, `busy_natural`, `busy_held` (default), `fast_abc`, `folder_switch`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use viewr::busy_latency::{BusyLatencyConfig, BusyLatencyMode, encode_marked_jpeg};

const IMAGE_WIDTH: u32 = 3600;
const IMAGE_HEIGHT: u32 = 2400;
const FOLDER_A_COUNT: usize = 24;
const FOLDER_B_COUNT: usize = 8;
const HOLD_MS: u64 = 150;
const PROBE_TIMEOUT_SECS: u64 = 60;

// Spaced targets outside the neighbor prefetch window (NEIGHBORS_AHEAD=3,
// NEIGHBORS_BEHIND=1) so every measured step exercises a real foreground decode
// in Idle, BusyNatural, and BusyHeld on the exact same fixture.
const NAVIGATION_INDICES: &[usize] = &[6, 12, 18, 2, 8, 14, 20, 4, 10, 16];

// Fast A -> B -> C triplets across the folder (B issued, C issued 4 ms later
// while B is in flight). Indices are chosen outside the prior neighbor cache so
// both B and C require real decodes rather than instant RAM cache hits.
const FAST_ABC_PAIRS: &[(usize, usize)] = &[(5, 11), (17, 23), (6, 12), (18, 2), (8, 14)];

fn parse_mode(name: &str) -> anyhow::Result<BusyLatencyMode> {
    match name {
        "idle" => Ok(BusyLatencyMode::Idle),
        "busy_natural" => Ok(BusyLatencyMode::BusyNatural),
        "busy_held" => Ok(BusyLatencyMode::BusyHeld),
        "fast_abc" => Ok(BusyLatencyMode::FastAbc),
        "folder_switch" => Ok(BusyLatencyMode::FolderSwitch),
        other => anyhow::bail!(
            "unknown mode '{other}'; expected one of: idle, busy_natural, busy_held, fast_abc, folder_switch"
        ),
    }
}

fn generate_folder(dir: &Path, count: usize, id_base: u32) -> anyhow::Result<Vec<(PathBuf, u32)>> {
    let entries: Vec<(PathBuf, u32)> = (0..count)
        .map(|index| {
            let id = id_base + u32::try_from(index).expect("index fits u32");
            (dir.join(format!("photo-{index:03}.jpg")), id)
        })
        .collect();
    let workers = std::thread::available_parallelism()
        .map_or(4, std::num::NonZeroUsize::get)
        .min(entries.len().max(1));
    let chunk_size = entries.len().div_ceil(workers);
    std::thread::scope(|scope| -> anyhow::Result<()> {
        let mut handles = Vec::new();
        for chunk in entries.chunks(chunk_size) {
            handles.push(scope.spawn(move || -> anyhow::Result<()> {
                for (path, id) in chunk {
                    let bytes = encode_marked_jpeg(IMAGE_WIDTH, IMAGE_HEIGHT, *id)?;
                    std::fs::write(path, bytes)?;
                }
                Ok(())
            }));
        }
        for handle in handles {
            handle.join().expect("corpus generator thread panicked")?;
        }
        Ok(())
    })?;
    Ok(entries)
}

fn main() -> anyhow::Result<()> {
    let mut mode = BusyLatencyMode::BusyHeld;
    let mut warmed = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--mode" => {
                let value = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--mode requires a value"))?;
                mode = parse_mode(&value)?;
            }
            "--warmed" => warmed = true,
            other => anyhow::bail!("unexpected argument '{other}'"),
        }
    }

    let folder_a = tempfile::tempdir()?;
    let folder_b = tempfile::tempdir()?;
    let a_entries = generate_folder(folder_a.path(), FOLDER_A_COUNT, 1)?;
    let b_entries = generate_folder(folder_b.path(), FOLDER_B_COUNT, 33)?;

    if warmed {
        for (path, _) in a_entries.iter().chain(b_entries.iter()) {
            let _ = std::fs::read(path)?;
        }
    }

    let mut path_ids = HashMap::with_capacity(a_entries.len() + b_entries.len());
    for (path, id) in a_entries.iter().chain(b_entries.iter()) {
        path_ids.insert(path.clone(), *id);
    }

    let config = BusyLatencyConfig {
        mode,
        cache_condition: if warmed {
            "warmed_os_page_cache".into()
        } else {
            "first_launch_new_files".into()
        },
        initial_path: a_entries[0].0.clone(),
        initial_id: a_entries[0].1,
        path_ids,
        navigation_indices: NAVIGATION_INDICES.to_vec(),
        fast_abc_pairs: FAST_ABC_PAIRS.to_vec(),
        folder_switch_target: Some(b_entries[0].clone()),
        hold_duration: Duration::from_millis(HOLD_MS),
        timeout: Duration::from_secs(PROBE_TIMEOUT_SECS),
    };
    let report = viewr::app::run_busy_latency_probe(config)?;
    println!("{}", report.to_json());
    Ok(())
}
