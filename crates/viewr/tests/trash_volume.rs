//! Exercise the public Linux move and restore paths without using desktop Trash.
#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::Path;
use std::process::Command;
use viewr::curate::{move_to_trash, restore_from_trash};

const CHILD: &str = "VIEWR_TEST_PRIVATE_TRASH_CHILD";

#[test]
fn redirected_trash_preserves_the_source_and_prior_undo() {
    // Isolate HOME and XDG_DATA_HOME before process startup. Environment
    // mutation in a multithreaded test runner could redirect unrelated tests.
    let root = std::env::current_dir().unwrap();
    if std::env::var_os(CHILD).as_deref() == Some(root.as_os_str()) {
        let data = root.join("parent/data");
        assert_eq!(std::env::var_os("XDG_DATA_HOME").unwrap(), data);
        assert_eq!(std::env::var_os("HOME").unwrap(), root);
        fs::create_dir(root.join("parent")).unwrap();
        fs::create_dir(&data).unwrap();
        exercise(&root, &data);
        return;
    }
    let private = tempfile::tempdir().unwrap();
    let home = private.path().canonicalize().unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .current_dir(&home)
        .env(CHILD, &home)
        .env("HOME", &home)
        .env("XDG_DATA_HOME", home.join("parent/data"))
        .args([
            "--exact",
            "redirected_trash_preserves_the_source_and_prior_undo",
            "--nocapture",
        ])
        .status()
        .unwrap();
    assert!(status.success());
    assert!(home.join("completed").is_file());
}

fn exercise(root: &Path, data: &Path) {
    let sandbox = tempfile::tempdir_in(root).unwrap();
    let first = sandbox.path().join("first.ppm");
    let second = sandbox.path().join("second.ppm");
    let bytes = b"P6\n1 1\n255\n\x22\x44\x88";
    for path in [&first, &second] {
        fs::write(path, bytes).unwrap();
    }
    let inode = first.metadata().unwrap().ino();
    let receipt = move_to_trash(&first).unwrap();
    let bin = data.join("Trash/files/first.ppm");
    assert!(!first.exists());
    assert_eq!(bin.metadata().unwrap().ino(), inode);

    let saved = sandbox.path().join("saved");
    let parent = root.join("parent");
    fs::rename(&parent, &saved).unwrap();
    // A redirected ancestor still leaves the final directory looking normal.
    // Exercise a real second device on hosted Linux and where available locally.
    let other = tempfile::tempdir_in("/dev/shm")
        .ok()
        .filter(|dir| dir.path().metadata().unwrap().dev() != root.metadata().unwrap().dev());
    if let Some(other) = &other {
        fs::create_dir(other.path().join("data")).unwrap();
        symlink(other.path(), &parent).unwrap();
        assert_eq!(move_to_trash(&second).unwrap_err(), "trash_unavailable");
        assert_eq!(fs::read(&second).unwrap(), bytes);
        assert_eq!(fs::read_dir(other.path().join("data")).unwrap().count(), 0);
        fs::remove_file(&parent).unwrap();
    } else {
        assert!(
            std::env::var_os("GITHUB_ACTIONS").is_none(),
            "hosted Linux requires two filesystems"
        );
        eprintln!("No separate writable /dev/shm available for the cross-device case");
    }

    // Reject a redirected Trash even when it points to the same mount.
    let decoy = tempfile::tempdir_in(root).unwrap();
    fs::create_dir(&parent).unwrap();
    fs::create_dir(data).unwrap();
    symlink(decoy.path(), data.join("Trash")).unwrap();
    assert_eq!(move_to_trash(&second).unwrap_err(), "trash_unavailable");
    assert_eq!(fs::read(&second).unwrap(), bytes);
    assert_eq!(fs::read_dir(decoy.path()).unwrap().count(), 0);
    fs::remove_file(data.join("Trash")).unwrap();
    fs::remove_dir(data).unwrap();
    fs::remove_dir(&parent).unwrap();
    fs::rename(saved, &parent).unwrap();

    fs::write(&first, b"collision").unwrap();
    assert!(restore_from_trash(&receipt).is_err());
    assert_eq!(fs::read(&first).unwrap(), b"collision");
    assert_eq!(fs::read(&bin).unwrap(), bytes);
    fs::remove_file(&first).unwrap();
    restore_from_trash(&receipt).unwrap();
    assert_eq!(first.metadata().unwrap().ino(), inode);
    assert_eq!(fs::read(&first).unwrap(), bytes);
    for dir in ["Trash/info", "Trash/files"] {
        assert_eq!(fs::read_dir(data.join(dir)).unwrap().count(), 0);
    }
    fs::write(root.join("completed"), b"ok").unwrap();
}
