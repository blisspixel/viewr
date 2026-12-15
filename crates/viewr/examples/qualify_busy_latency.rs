//! Standalone desktop qualification harness for selected-photo latency while
//! filmstrip thumbnails are busy (#365).
//!
//! Kept strictly separate from deterministic `cargo test` correctness tests so
//! loaded CI runners never flake on wall-clock desktop timings.
//!
//! Usage:
//!   `cargo run --release --example qualify_busy_latency`

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use viewr::busy_latency::{BusyLatencyConfig, BusyLatencyMode, write_marked_jpeg};
use viewr::ephemeral::TempWorkspace;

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

fn folder_a_path(root: &Path, index: usize) -> PathBuf {
    root.join("folder-a").join(format!("photo-{index:03}.jpg"))
}

fn folder_b_path(root: &Path, index: usize) -> PathBuf {
    root.join("folder-b").join(format!("photo-{index:03}.jpg"))
}

fn build_path_ids(root: &Path) -> HashMap<PathBuf, u32> {
    let mut ids = HashMap::new();
    for index in 0..FOLDER_A_COUNT {
        let id = u32::try_from(index + 1).expect("folder A ID fits u32");
        ids.insert(folder_a_path(root, index), id);
    }
    for index in 0..FOLDER_B_COUNT {
        let id = u32::try_from(index + 33).expect("folder B ID fits u32");
        ids.insert(folder_b_path(root, index), id);
    }
    ids
}

fn generate_corpus(root: &Path) -> anyhow::Result<()> {
    std::fs::create_dir(root.join("folder-a"))?;
    std::fs::create_dir(root.join("folder-b"))?;
    let mut jobs = Vec::with_capacity(FOLDER_A_COUNT + FOLDER_B_COUNT);
    for index in 0..FOLDER_A_COUNT {
        let id = u32::try_from(index + 1).expect("folder A ID fits u32");
        jobs.push((folder_a_path(root, index), id));
    }
    for index in 0..FOLDER_B_COUNT {
        let id = u32::try_from(index + 33).expect("folder B ID fits u32");
        jobs.push((folder_b_path(root, index), id));
    }
    let workers = std::thread::available_parallelism()
        .map_or(4, std::num::NonZeroUsize::get)
        .min(jobs.len());
    let chunk_size = jobs.len().div_ceil(workers);
    std::thread::scope(|scope| -> anyhow::Result<()> {
        let mut handles = Vec::new();
        for chunk in jobs.chunks(chunk_size) {
            handles.push(scope.spawn(move || -> anyhow::Result<()> {
                for (path, id) in chunk {
                    write_marked_jpeg(path, IMAGE_WIDTH, IMAGE_HEIGHT, *id)?;
                }
                Ok(())
            }));
        }
        for handle in handles {
            handle.join().expect("corpus generator thread panicked")?;
        }
        Ok(())
    })
}

fn parse_mode(name: &str) -> anyhow::Result<BusyLatencyMode> {
    match name {
        "idle" => Ok(BusyLatencyMode::Idle),
        "busy_natural" => Ok(BusyLatencyMode::BusyNatural),
        "busy_held" => Ok(BusyLatencyMode::BusyHeld),
        "fast_abc" => Ok(BusyLatencyMode::FastAbc),
        "folder_switch" => Ok(BusyLatencyMode::FolderSwitch),
        other => anyhow::bail!("unknown mode: {other}"),
    }
}

fn run_child(mode_name: &str, cache_condition: &str, root: &Path) -> anyhow::Result<()> {
    let mode = parse_mode(mode_name)?;
    let path_ids = build_path_ids(root);
    let config = BusyLatencyConfig {
        mode,
        cache_condition: cache_condition.to_owned(),
        initial_path: folder_a_path(root, 0),
        initial_id: 1,
        path_ids,
        navigation_indices: NAVIGATION_INDICES.to_vec(),
        fast_abc_pairs: FAST_ABC_PAIRS.to_vec(),
        folder_switch_target: Some((folder_b_path(root, 0), 33)),
        hold_duration: Duration::from_millis(HOLD_MS),
        timeout: Duration::from_secs(PROBE_TIMEOUT_SECS),
    };
    let report = viewr::app::run_busy_latency_probe(config)?;
    println!("{}", report.to_json());
    Ok(())
}

fn spawn_mode(
    exe: &Path,
    mode: &str,
    cache_condition: &str,
    root: &Path,
) -> anyhow::Result<String> {
    let output = Command::new(exe)
        .arg("--child")
        .arg(mode)
        .arg(cache_condition)
        .arg(root)
        .output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        anyhow::bail!(
            "child {mode} ({cache_condition}) exited with {}: stdout={stdout} stderr={stderr}",
            output.status
        );
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout
        .lines()
        .rev()
        .find(|line| line.trim().starts_with('{'))
        .ok_or_else(|| anyhow::anyhow!("child {mode} emitted no JSON report"))?;
    Ok(line.trim().to_owned())
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--child") {
        let mode = args
            .get(2)
            .ok_or_else(|| anyhow::anyhow!("missing mode argument"))?;
        let cache = args
            .get(3)
            .ok_or_else(|| anyhow::anyhow!("missing cache condition argument"))?;
        let root = args
            .get(4)
            .ok_or_else(|| anyhow::anyhow!("missing root directory argument"))?;
        return run_child(mode, cache, Path::new(root));
    }

    let exe = std::env::current_exe()?;
    let modes = [
        "idle",
        "busy_natural",
        "busy_held",
        "fast_abc",
        "folder_switch",
    ];

    // First-launch pass: freshly generated JPEGs in a brand-new folder per mode
    // so each mode starts with a newly written file set and fresh process.
    for mode in modes {
        let ws = TempWorkspace::new(&format!("qualify-first-{mode}"))?;
        generate_corpus(ws.path())?;
        let report = spawn_mode(&exe, mode, "first_launch_new_files", ws.path())?;
        println!("{report}");
    }

    // Warmed pass: shared corpus warmed by an initial pass so OS page cache is
    // warm across every mode on the exact same files.
    let warmed_ws = TempWorkspace::new("qualify-warmed")?;
    generate_corpus(warmed_ws.path())?;
    let _ = spawn_mode(&exe, "idle", "warmup_discard", warmed_ws.path())?;
    for mode in modes {
        let report = spawn_mode(&exe, mode, "warmed_os_page_cache", warmed_ws.path())?;
        println!("{report}");
    }

    Ok(())
}
