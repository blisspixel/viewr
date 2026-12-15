//! Ephemeral workspaces for tests and explicit local verification.
//!
//! Product paths prefer in-memory data and do not sweep the shared system temp
//! root. A workspace is created atomically at one unique path and removes only
//! that path when its owning value is dropped. An existing path is never reused
//! or deleted.

use std::io;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;

enum OwnedWorkspace {
    Managed(tempfile::TempDir),
    #[cfg(test)]
    Exact(PathBuf),
}

/// A uniquely created directory under the process temp root.
pub struct TempWorkspace {
    inner: OwnedWorkspace,
}

impl TempWorkspace {
    /// Create a uniquely named empty directory for short-lived work.
    ///
    /// # Errors
    /// Returns an I/O error if `prefix` is invalid or the directory cannot be
    /// created. A name collision fails without changing the existing path.
    pub fn new(prefix: &str) -> io::Result<Self> {
        if prefix.is_empty()
            || prefix.len() > 64
            || !prefix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "ephemeral workspace prefix must be 1..=64 ASCII letters, digits, '_' or '-'",
            ));
        }
        let dir = tempfile::Builder::new()
            .prefix(&format!("viewr_{prefix}_"))
            .tempdir()?;
        Ok(Self {
            inner: OwnedWorkspace::Managed(dir),
        })
    }

    #[cfg(test)]
    fn create(path: PathBuf) -> io::Result<Self> {
        std::fs::create_dir(&path)?;
        Ok(Self {
            inner: OwnedWorkspace::Exact(path),
        })
    }

    /// Borrow the workspace path.
    #[must_use]
    pub fn path(&self) -> &Path {
        match &self.inner {
            OwnedWorkspace::Managed(dir) => dir.path(),
            #[cfg(test)]
            OwnedWorkspace::Exact(path) => path.as_path(),
        }
    }
}

#[cfg(test)]
impl Drop for TempWorkspace {
    fn drop(&mut self) {
        if let OwnedWorkspace::Exact(path) = &self.inner {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TempWorkspace;
    use std::fs;
    use std::io;

    #[test]
    fn drop_removes_owned_directory() {
        let path = {
            let workspace = TempWorkspace::new("ephemeral_test").unwrap();
            let path = workspace.path().to_path_buf();
            fs::write(path.join("x.txt"), b"x").unwrap();
            assert!(path.is_dir());
            path
        };

        assert!(!path.exists(), "owned workspace must be gone after drop");
    }

    #[test]
    fn new_rejects_unsafe_prefixes() {
        let too_long = "a".repeat(65);
        for prefix in ["", "../escape", "a/b", r"a\b", "a.b", too_long.as_str()] {
            let error = TempWorkspace::new(prefix)
                .err()
                .expect("unsafe prefix must be rejected");
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{prefix:?}");
        }
    }

    #[test]
    fn exact_create_and_drop_removes_owned_directory() {
        let parent = tempfile::tempdir().unwrap();
        let path = parent.path().join("exact_workspace");
        {
            let workspace = TempWorkspace::create(path.clone()).unwrap();
            assert_eq!(workspace.path(), path.as_path());
            fs::write(workspace.path().join("x.txt"), b"x").unwrap();
            assert!(path.is_dir());
        }
        assert!(!path.exists(), "exact workspace must be gone after drop");
    }

    #[test]
    fn creation_collision_preserves_existing_directory() {
        let parent = tempfile::tempdir().unwrap();
        let path = parent.path().join("collision_target");
        fs::create_dir(&path).unwrap();
        let sentinel = path.join("keep.txt");
        fs::write(&sentinel, b"keep").unwrap();

        let result = TempWorkspace::create(path.clone());
        assert!(matches!(
            result,
            Err(ref error) if error.kind() == io::ErrorKind::AlreadyExists
        ));
        assert_eq!(fs::read(&sentinel).unwrap(), b"keep");
    }
}
