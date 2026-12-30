//! Freedesktop Trash without home fallback or cross-device copies.
//!
//! The kernel makes the final boundary decision in both directions. No
//! alternate move implementation is allowed after renameat2 fails.
use super::{TrashFailure as Failure, TrashRestoreError};
use crate::fs::{DirectorySource, ImageSource};
use std::ffi::{OsStr, OsString};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

fn unavailable(error: &io::Error) -> Failure {
    match error.kind() {
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Failure::Denied,
        io::ErrorKind::ResourceBusy | io::ErrorKind::ExecutableFileBusy => Failure::Busy,
        _ => Failure::Unavailable,
    }
}

struct Volume {
    uid: u32,
    mount: u64,
}

impl Volume {
    fn open(parent: &DirectorySource) -> io::Result<Self> {
        Ok(Self {
            uid: fs::metadata("/proc/self")?.uid(),
            mount: parent.mount_id()?,
        })
    }

    fn directory(&self, path: &Path) -> io::Result<DirectorySource> {
        let dir = DirectorySource::open(path)?;
        if dir.mount_id()? != self.mount {
            return Err(io::ErrorKind::CrossesDevices.into());
        }
        Ok(dir)
    }

    fn private(&self, parent: &DirectorySource, name: &OsStr) -> io::Result<DirectorySource> {
        let path = parent.proc_path().join(name);
        match DirBuilder::new().mode(0o700).create(&path) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
            _ => {}
        }
        let dir = self.directory(&path)?;
        let meta = dir.metadata()?;
        if meta.uid() != self.uid || meta.mode() & 0o077 != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(dir)
    }
}

struct Trash {
    root: PathBuf,
    files: DirectorySource,
    info: DirectorySource,
    relative_to: Option<PathBuf>,
}

impl Trash {
    fn prepare(
        volume: &Volume,
        path: &Path,
        home: Option<PathBuf>,
        mounts: &[PathBuf],
    ) -> io::Result<Self> {
        let top = super::longest_mount_prefix(path, mounts).ok_or(io::ErrorKind::Unsupported)?;
        let candidates =
            super::candidate_trash_dirs_for_paths(&[path], home.clone(), mounts, volume.uid);
        let (root, relative_to) = if let Some(home) = home
            && super::longest_mount_prefix(&home, mounts) == Some(top)
        {
            (home, None)
        } else {
            let existing = candidates
                .into_iter()
                .find(|(_, base)| base.as_deref() == Some(top));
            let root =
                existing.map_or_else(|| top.join(format!(".Trash-{}", volume.uid)), |(p, _)| p);
            (root, Some(top.to_owned()))
        };
        if path.starts_with(&root) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let parent_path = root.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let parent = volume.directory(parent_path)?;
        if relative_to.is_some() && parent_path != top && parent.metadata()?.mode() & 0o1000 == 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let dir = volume.private(
            &parent,
            root.file_name().ok_or(io::ErrorKind::InvalidInput)?,
        )?;
        let files = volume.private(&dir, OsStr::new("files"))?;
        let info = volume.private(&dir, OsStr::new("info"))?;
        if !dir.matches_path(&root) || files.matches_path(&root.join("info")) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(Self {
            root,
            files,
            info,
            relative_to,
        })
    }

    fn receipt(&self, path: &Path) -> io::Result<String> {
        let value = match &self.relative_to {
            Some(base) => path
                .strip_prefix(base)
                .map_err(|_| io::ErrorKind::InvalidInput)?,
            None => path,
        };
        let mut record = String::from("[Trash Info]\nPath=");
        for &byte in value.as_os_str().as_bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
                record.push(char::from(byte));
            } else {
                use std::fmt::Write as _;
                write!(record, "%{byte:02X}").expect("writing to String");
            }
        }
        Ok(format!(
            "{record}\nDeletionDate={}\n",
            crate::fs::trash_local_time()?
        ))
    }

    fn insert(
        &self,
        path: &Path,
        source: &ImageSource,
        parent: &DirectorySource,
    ) -> Result<OsString, Failure> {
        let original = path.file_name().ok_or(Failure::Unavailable)?;
        let record = self.receipt(path).map_err(|e| unavailable(&e))?;
        for index in 0..256 {
            let mut name = original.to_owned();
            if index != 0 {
                name.push(format!(".{index}"));
            }
            // Leave space for the suffix on filesystems with NAME_MAX=255.
            if name.len() > 245 {
                name = format!("viewr-{}-{index}", std::process::id()).into();
            }
            let mut info_name = name.clone();
            info_name.push(".trashinfo");
            let pinned = self.info.proc_path().join(&info_name);
            let file = match OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&pinned)
            {
                Ok(file) => file,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(unavailable(&e)),
            };
            let discard = || {
                if crate::fs::regular_path_matches_file(&pinned, &file) {
                    let _ = self.info.unlink_regular_entry(&info_name);
                }
            };
            if let Err(e) = (&file)
                .write_all(record.as_bytes())
                .and_then(|()| file.sync_all())
            {
                discard();
                return Err(unavailable(&e));
            }
            let receipt = self.root.join("info").join(&info_name);
            if !crate::fs::regular_path_matches_file(&receipt, &file)
                || !self.files.matches_path(&self.root.join("files"))
                || super::verify_accepted_source(path, source).is_err()
                || !parent
                    .open_image_identity(original)
                    .is_ok_and(|entry| entry.same_object(source))
            {
                discard();
                return Err(Failure::Unavailable);
            }
            let result = parent.rename_noreplace_to(original, &self.files, &name);
            let moved = self
                .files
                .open_image_identity(&name)
                .is_ok_and(|entry| entry.same_object(source));
            if let Err(e) = result {
                if !source.same_object_at_path(path) {
                    return Err(Failure::Uncertain);
                }
                discard();
                if e.kind() == io::ErrorKind::AlreadyExists {
                    continue;
                }
                return Err(unavailable(&e));
            }
            if !moved
                || !matches!(fs::symlink_metadata(path),Err(e) if e.kind()==io::ErrorKind::NotFound)
            {
                return Err(Failure::Uncertain);
            }
            return Ok(receipt.into_os_string());
        }
        Err(Failure::Unavailable)
    }
}

pub(super) fn move_file(
    path: &Path,
    source: &ImageSource,
    home_trash: Option<PathBuf>,
) -> Result<OsString, Failure> {
    let parent = DirectorySource::open(path.parent().ok_or(Failure::Unavailable)?)
        .map_err(|e| unavailable(&e))?;
    let volume = Volume::open(&parent).map_err(|e| unavailable(&e))?;
    if source.mount_id().map_err(|e| unavailable(&e))? != volume.mount {
        return Err(Failure::Unavailable);
    }
    let mounts = super::parse_proc_mounts(&fs::read("/proc/mounts").map_err(|e| unavailable(&e))?);
    let trash = Trash::prepare(&volume, path, home_trash, &mounts).map_err(|e| unavailable(&e))?;
    trash.insert(path, source, &parent)
}

pub(super) fn restore(
    info_path: &Path,
    receipt: &fs::File,
    path: &Path,
    source: &ImageSource,
) -> Result<(), TrashRestoreError> {
    let invalid = TrashRestoreError::InvalidReceipt;
    let original = path.file_name().ok_or(invalid)?;
    let name = info_path.file_stem().ok_or(invalid)?;
    let info_dir = info_path.parent().ok_or(invalid)?;
    let root = info_dir.parent().ok_or(invalid)?;
    let map = |e: io::Error| match e.kind() {
        io::ErrorKind::Unsupported | io::ErrorKind::CrossesDevices => {
            TrashRestoreError::Unsupported
        }
        _ => super::restore_io_error(e.kind()),
    };
    let parent = DirectorySource::open(path.parent().ok_or(invalid)?).map_err(map)?;
    let volume = Volume::open(&parent).map_err(map)?;
    if source.mount_id().map_err(map)? != volume.mount {
        return Err(TrashRestoreError::Unsupported);
    }
    let files = volume.directory(&root.join("files")).map_err(map)?;
    let info = volume.directory(info_dir).map_err(map)?;
    let info_name = info_path.file_name().ok_or(invalid)?;
    let pinned = info.proc_path().join(info_name);
    if !crate::fs::regular_path_matches_file(&pinned, receipt) {
        return Err(invalid);
    }
    if receipt.metadata().map_err(map)?.nlink() != 1 {
        return Err(TrashRestoreError::AmbiguousReceipt);
    }
    if !files
        .open_image_identity(name)
        .is_ok_and(|entry| entry.same_object(source))
        || !parent.matches_path(path.parent().ok_or(invalid)?)
    {
        return Err(invalid);
    }
    if let Err(error) = files.rename_noreplace_to(name, &parent, original) {
        let still_in_trash = files
            .open_image_identity(name)
            .is_ok_and(|entry| entry.same_object(source));
        return Err(map(error).after_move_error(still_in_trash));
    }
    if !source.same_object_at_path(path) {
        return Err(invalid);
    }
    if crate::fs::regular_path_matches_file(&pinned, receipt) {
        let _ = info.unlink_regular_entry(info_name);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStringExt;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn volume_local_receipt_round_trip_never_uses_home_or_overwrites() {
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path().join("volume");
        let home = tmp.path().join("Trash");
        fs::create_dir(&top).unwrap();
        let parent = DirectorySource::open(&top).unwrap();
        let volume = Volume::open(&parent).unwrap();
        let path = top.join(OsString::from_vec(b"a %\n\xff.jpg".to_vec()));
        fs::write(&path, b"original").unwrap();
        let source = ImageSource::open(&path).unwrap();
        let trash = Trash::prepare(
            &volume,
            &path,
            Some(home.clone()),
            &[tmp.path().into(), top.clone()],
        )
        .unwrap();
        assert_eq!(trash.root, top.join(format!(".Trash-{}", volume.uid)));
        let occupied = trash.root.join("files").join(path.file_name().unwrap());
        fs::write(&occupied, b"older").unwrap();
        let id = trash.insert(&path, &source, &parent).unwrap();
        let receipt = Path::new(&id);
        assert!(
            fs::read_to_string(receipt)
                .unwrap()
                .contains("\nPath=a%20%25%0A%FF.jpg\nDeletionDate=")
        );
        let (item, handle) = super::super::open_trashinfo_file(receipt, Some(&top)).unwrap();
        assert_eq!(item.original_path(), path);
        assert!(super::super::trash_item_matches_source(&item, &source));
        assert!(!path.exists());
        assert!(!home.exists());
        let saved = receipt.with_extension("saved");
        fs::rename(receipt, &saved).unwrap();
        fs::write(receipt, b"unrelated").unwrap();
        assert_eq!(
            restore(receipt, &handle, &path, &source),
            Err(TrashRestoreError::InvalidReceipt)
        );
        assert_eq!(fs::read(receipt).unwrap(), b"unrelated");
        assert!(!path.exists());
        fs::remove_file(receipt).unwrap();
        fs::rename(saved, receipt).unwrap();
        fs::write(&path, b"newer").unwrap();
        assert_eq!(
            restore(receipt, &handle, &path, &source),
            Err(TrashRestoreError::DestinationOccupied)
        );
        assert_eq!(fs::read(&path).unwrap(), b"newer");
        fs::remove_file(&path).unwrap();
        restore(receipt, &handle, &path, &source).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert_eq!(fs::read(&occupied).unwrap(), b"older");
        assert!(!receipt.exists());
        assert!(!home.exists());
    }

    #[test]
    fn first_move_can_create_private_directory_inside_sticky_shared_trash() {
        let tmp = tempfile::tempdir().unwrap();
        let shared = tmp.path().join(".Trash");
        fs::create_dir(&shared).unwrap();
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o1777)).unwrap();
        let parent = DirectorySource::open(tmp.path()).unwrap();
        let volume = Volume::open(&parent).unwrap();
        let trash = Trash::prepare(
            &volume,
            &tmp.path().join("photo.jpg"),
            None,
            &[tmp.path().to_owned()],
        )
        .unwrap();
        assert_eq!(trash.root, shared.join(volume.uid.to_string()));
        assert_eq!(trash.info.metadata().unwrap().mode() & 0o777, 0o700);
    }

    #[test]
    fn unsafe_or_unprovable_destination_preserves_source_and_creates_no_receipt() {
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path().join("mounted");
        fs::create_dir(&top).unwrap();
        let parent = DirectorySource::open(&top).unwrap();
        let volume = Volume::open(&parent).unwrap();
        let path = top.join("a.jpg");
        fs::write(&path, b"original").unwrap();
        let mounts = [tmp.path().to_owned(), top.clone()];
        let home = tmp.path().join("Trash");
        let root = top.join(format!(".Trash-{}", volume.uid));
        let prepare = |v| Trash::prepare(v, &path, Some(home.clone()), &mounts);
        let different = Volume {
            mount: volume.mount + 1,
            ..volume
        };
        assert_eq!(
            prepare(&different).err().unwrap().kind(),
            io::ErrorKind::CrossesDevices
        );
        assert!(!root.exists());
        symlink(tmp.path(), &root).unwrap();
        assert!(prepare(&volume).is_err());
        fs::remove_file(&root).unwrap();
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(
            prepare(&volume).err().unwrap().kind(),
            io::ErrorKind::PermissionDenied
        );
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        symlink(tmp.path(), root.join("info")).unwrap();
        assert!(prepare(&volume).is_err());
        assert!(!home.exists());
        assert!(!tmp.path().join("a.jpg.trashinfo").exists());
        assert_eq!(fs::read(&path).unwrap(), b"original");
    }

    #[test]
    fn retry_after_interruption_uses_only_its_own_receipt() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let parent = DirectorySource::open(&root).unwrap();
        let volume = Volume::open(&parent).unwrap();
        let path = root.join("photo.ppm");
        let bytes = b"P6\n1 1\n255\n\x22\x44\x88";
        fs::write(&path, bytes).unwrap();
        let source = ImageSource::open(&path).unwrap();
        let bin = root.join("Trash");
        let trash = Trash::prepare(
            &volume,
            &path,
            Some(bin.clone()),
            std::slice::from_ref(&root),
        )
        .unwrap();

        // A process may exit between syncing the receipt and renaming
        // the source. The next attempt must leave that reservation alone.
        let stale = bin.join("info/photo.ppm.trashinfo");
        let record = trash.receipt(&path).unwrap();
        fs::write(&stale, &record).unwrap();
        let stale_file = fs::File::open(&stale).unwrap();
        let current = PathBuf::from(trash.insert(&path, &source, &parent).unwrap());
        assert_ne!(current, stale);
        assert!(!path.exists());
        assert_eq!(
            restore(&stale, &stale_file, &path, &source),
            Err(TrashRestoreError::InvalidReceipt)
        );
        assert!(!path.exists());

        let (item, handle) = super::super::open_trashinfo_file(&current, None).unwrap();
        assert_eq!(item.original_path(), path);
        assert!(super::super::trash_item_matches_source(&item, &source));
        restore(&current, &handle, &path, &source).unwrap();
        assert!(source.same_object_at_path(&path));
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(!current.exists());
        assert_eq!(fs::read_dir(bin.join("files")).unwrap().count(), 0);
        assert_eq!(fs::read_dir(bin.join("info")).unwrap().count(), 1);
        assert!(crate::fs::regular_path_matches_file(&stale, &stale_file));
        assert_eq!(fs::read_to_string(&stale).unwrap(), record);
    }

    #[test]
    fn home_receipt_collision_and_source_replacement_do_not_consume_a_different_file() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = DirectorySource::open(tmp.path()).unwrap();
        let volume = Volume::open(&parent).unwrap();
        let path = tmp.path().join("a.jpg");
        let home = tmp.path().join("Trash");
        fs::write(&path, b"original").unwrap();
        let source = ImageSource::open(&path).unwrap();
        let trash =
            Trash::prepare(&volume, &path, Some(home.clone()), &[tmp.path().into()]).unwrap();
        let occupied = home.join("info/a.jpg.trashinfo");
        fs::write(&occupied, b"existing").unwrap();
        fs::rename(&path, tmp.path().join("old")).unwrap();
        fs::write(&path, b"replacement").unwrap();
        assert_eq!(
            trash.insert(&path, &source, &parent),
            Err(Failure::Unavailable)
        );
        assert_eq!(fs::read_dir(home.join("info")).unwrap().count(), 1);
        assert_eq!(fs::read(&occupied).unwrap(), b"existing");
        assert_eq!(fs::read(&path).unwrap(), b"replacement");
        assert_eq!(fs::read_dir(home.join("files")).unwrap().count(), 0);
    }

    #[test]
    fn redirected_trash_preserves_the_source_and_prior_undo() {
        use super::super::{TrashReceiptCapture, restore_from_trash, source_bound_trash_with};
        use std::sync::Arc;
        let private = tempfile::tempdir().unwrap();
        let root = private.path().canonicalize().unwrap();
        let root = root.as_path();
        let data_path = root.join("parent/data");
        let data = data_path.as_path();
        fs::create_dir_all(data).unwrap();
        let move_to_trash = |path: &Path| {
            let source = Arc::new(ImageSource::open(path).unwrap());
            source_bound_trash_with(
                path,
                &source,
                || TrashReceiptCapture {
                    home_trash: Some(data.join("Trash")),
                },
                TrashReceiptCapture::move_and_bind,
            )
            .map_err(|error| error.category())
        };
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
    }
}
