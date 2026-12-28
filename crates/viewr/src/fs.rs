//! Filesystem helpers: recognizing image files and ordering them the way people
//! expect, so `img2` comes before `img10`. These are pure functions, fully
//! unit-tested, and never block the UI thread when used by the scanner.

use std::cmp::Ordering;
use std::ffi::OsStr;
#[cfg(target_os = "windows")]
use std::ffi::OsString;
use std::io;
use std::io::{Read, Seek, SeekFrom};
use std::iter::Peekable;
use std::path::{Path, PathBuf};
use std::str::Chars;
use std::sync::{Mutex, MutexGuard};

pub(crate) const MAX_FOLDER_IMAGES: usize = 100_000;
pub(crate) const MAX_FOLDER_PATH_BYTES: usize = 64 * 1024 * 1024;
const MAX_ACCEPTED_SOURCE_BYTES: u64 = viewr_protocol::MAX_ENCODED_INPUT_BYTES;

#[derive(Debug)]
pub(crate) enum ScanImagesError {
    Io(io::Error),
    Cancelled,
    LimitExceeded,
    PathBudgetExceeded,
    WorkerStopped,
}

impl std::fmt::Display for ScanImagesError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => error.fmt(formatter),
            Self::Cancelled => formatter.write_str("folder scan was superseded"),
            Self::LimitExceeded => formatter.write_str("folder image limit exceeded"),
            Self::PathBudgetExceeded => {
                formatter.write_str("folder path-data safety limit exceeded")
            }
            Self::WorkerStopped => formatter.write_str("folder scan worker stopped unexpectedly"),
        }
    }
}

impl std::error::Error for ScanImagesError {}

/// Result of comparing an accepted decode source with a current pathname entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImageSourceMatch {
    /// The current regular entry is the same filesystem object.
    Same,
    /// The pathname now identifies a different regular object.
    Changed,
    /// No entry currently exists at the pathname.
    Missing,
    /// The current entry is a link, reparse point, directory, or other unsupported type.
    Unsupported,
    /// The operating system would not provide trustworthy identity evidence.
    Unavailable,
}

#[cfg(unix)]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct FileIdentity {
    device: u64,
    inode: u64,
}

#[cfg(target_os = "windows")]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct FileIdentity {
    volume: u64,
    file_id: [u8; 16],
}

/// Opaque identity evidence captured while a regular folder entry is scanned.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScanProvenance {
    identity: FileIdentity,
    version: FileVersion,
}

impl ScanProvenance {
    /// Opaque identity of the underlying filesystem object.
    #[must_use]
    pub(crate) fn identity(self) -> FileIdentity {
        self.identity
    }

    /// Whether two scan records name the same filesystem object.
    ///
    /// Rename updates version evidence while preserving object identity, so a
    /// folder refresh can follow the object to its new pathname.
    #[must_use]
    pub(crate) fn same_object(self, other: Self) -> bool {
        self.identity == other.identity
    }

    fn modified_cmp(self, other: Self) -> Ordering {
        modified_time_cmp(self.version, other.version)
    }
}

/// Persisted default ordering for images discovered in a folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FolderSort {
    /// Show the most recently modified image first.
    #[default]
    Latest,
    /// Use natural filename order. An equal number keeps the shorter digit run
    /// first, and names that still match use byte order.
    Name,
}

impl FolderSort {
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Latest => "Latest First",
            Self::Name => "Name",
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Latest => "latest",
            Self::Name => "name",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "latest" => Some(Self::Latest),
            "name" => Some(Self::Name),
            _ => None,
        }
    }
}

/// Identity plus version for the folder currently being browsed.
///
/// Adding, renaming, or removing a child changes directory version evidence
/// without replacing the directory object. The session watcher uses that
/// change to rescan membership.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct DirectoryStamp {
    identity: FileIdentity,
    version: FileVersion,
    child_count: u32,
}

const DIRECTORY_STAMP_FAST_COUNT_THRESHOLD: u32 = 256;
const DIRECTORY_STAMP_PERIODIC_RECOUNT_TICKS: u32 = 8;

/// Snapshot the ordinary directory at `path` without following its final component.
#[cfg(test)]
#[must_use]
pub(crate) fn directory_stamp(path: &Path) -> Option<DirectoryStamp> {
    let source = DirectorySource::open(path).ok()?;
    let metadata = source.file.metadata().ok()?;
    metadata_is_plain_directory(&metadata).then_some(())?;
    let mut child_count = 0_u32;
    for entry in std::fs::read_dir(path).ok()? {
        // A single unreadable child must not make the whole stamp unavailable.
        // Count the attempt so a disappearing entry still changes membership.
        let _ = entry;
        child_count = child_count.saturating_add(1);
    }
    Some(DirectoryStamp {
        identity: source.identity,
        version: file_version(&source.file, &metadata).ok()?,
        child_count,
    })
}

/// Version-first directory stamp for periodic coherence polling.
///
/// For folders with more than 256 entries, skips the full `read_dir` walk on
/// ticks where the directory's native identity and version (`mtime`/`ctime`)
/// match `previous`, while still recounting on every 8th tick to catch
/// coarse-timestamp same-tick mutations.
#[must_use]
pub(crate) fn directory_stamp_for_watch(
    path: &Path,
    previous: Option<DirectoryStamp>,
    poll_tick: u32,
) -> Option<DirectoryStamp> {
    let source = DirectorySource::open(path).ok()?;
    let metadata = source.file.metadata().ok()?;
    metadata_is_plain_directory(&metadata).then_some(())?;
    let version = file_version(&source.file, &metadata).ok()?;
    if let Some(prev) = previous
        && prev.identity == source.identity
        && prev.version == version
        && prev.child_count > DIRECTORY_STAMP_FAST_COUNT_THRESHOLD
        && !poll_tick.is_multiple_of(DIRECTORY_STAMP_PERIODIC_RECOUNT_TICKS)
    {
        return Some(prev);
    }
    let mut child_count = 0_u32;
    for entry in std::fs::read_dir(path).ok()? {
        let _ = entry;
        child_count = child_count.saturating_add(1);
    }
    let after = DirectorySource::open(path).ok()?;
    let after_meta = after.file.metadata().ok()?;
    metadata_is_plain_directory(&after_meta).then_some(())?;
    let after_version = file_version(&after.file, &after_meta).ok()?;
    if after.identity != source.identity || after_version != version {
        return None;
    }
    Some(DirectoryStamp {
        identity: source.identity,
        version,
        child_count,
    })
}

/// One automatically discovered image and the object identity observed at scan time.
#[derive(Clone)]
pub(crate) struct ScannedImage {
    path: PathBuf,
    provenance: ScanProvenance,
}

impl ScannedImage {
    #[must_use]
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    #[must_use]
    pub(crate) const fn provenance(&self) -> ScanProvenance {
        self.provenance
    }

    #[must_use]
    pub(crate) fn into_parts(self) -> (PathBuf, ScanProvenance) {
        (self.path, self.provenance)
    }
}

#[cfg(unix)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct FileVersion {
    length: u64,
    modified_seconds: i64,
    modified_nanoseconds: i64,
    changed_seconds: i64,
    changed_nanoseconds: i64,
}

#[cfg(unix)]
fn modified_time_cmp(left: FileVersion, right: FileVersion) -> Ordering {
    (left.modified_seconds, left.modified_nanoseconds)
        .cmp(&(right.modified_seconds, right.modified_nanoseconds))
}

#[cfg(target_os = "windows")]
#[derive(Clone, Copy, PartialEq, Eq)]
struct FileVersion {
    length: u64,
    last_write_time: i64,
    change_time: i64,
}

#[cfg(target_os = "windows")]
fn modified_time_cmp(left: FileVersion, right: FileVersion) -> Ordering {
    left.last_write_time.cmp(&right.last_write_time)
}

const SHA256_BYTES: usize = 32;
pub(crate) const CONTENT_WITNESS_CHUNK_BYTES: usize = 64 * 1024;

#[cfg(target_os = "windows")]
struct Sha256Algorithm(windows_sys::Win32::Security::Cryptography::BCRYPT_ALG_HANDLE);

#[cfg(target_os = "windows")]
impl Sha256Algorithm {
    #[allow(unsafe_code)] // opens one SHA-256 provider through Windows CNG
    fn open() -> io::Result<Self> {
        use windows_sys::Win32::Security::Cryptography::{
            BCRYPT_SHA256_ALGORITHM, BCryptOpenAlgorithmProvider,
        };

        let mut algorithm = std::ptr::null_mut();
        // SAFETY: `algorithm` is writable handle storage, the SHA-256 identifier
        // is process-lifetime data, and no provider string is supplied.
        let status = unsafe {
            BCryptOpenAlgorithmProvider(
                &raw mut algorithm,
                BCRYPT_SHA256_ALGORITHM,
                std::ptr::null(),
                0,
            )
        };
        if status < 0 {
            return Err(cng_status_error(status));
        }
        if algorithm.is_null() {
            return Err(io::Error::other(
                "SHA-256 provider returned no algorithm handle",
            ));
        }
        Ok(Self(algorithm))
    }

    #[allow(unsafe_code)] // reads one fixed-size property from a live CNG provider
    fn property_u32(&self, name: windows_sys::core::PCWSTR) -> io::Result<u32> {
        use std::mem::size_of;
        use windows_sys::Win32::Security::Cryptography::BCryptGetProperty;

        let expected = u32::try_from(size_of::<u32>()).unwrap_or(u32::MAX);
        let mut output = 0_u32;
        let mut returned = 0_u32;
        // SAFETY: The provider handle is live, `output` has exactly the stated
        // capacity, and CNG does not retain any supplied pointer.
        let status = unsafe {
            BCryptGetProperty(
                self.0,
                name,
                std::ptr::from_mut(&mut output).cast(),
                expected,
                &raw mut returned,
                0,
            )
        };
        if status < 0 {
            return Err(cng_status_error(status));
        }
        if returned != expected {
            return Err(io::Error::other(
                "SHA-256 provider returned an invalid property size",
            ));
        }
        Ok(output)
    }
}

#[cfg(target_os = "windows")]
impl Drop for Sha256Algorithm {
    #[allow(unsafe_code)] // releases one exclusively owned Windows CNG provider handle
    fn drop(&mut self) {
        // SAFETY: This wrapper exclusively owns the successful provider handle.
        unsafe {
            windows_sys::Win32::Security::Cryptography::BCryptCloseAlgorithmProvider(self.0, 0);
        }
    }
}

#[cfg(target_os = "windows")]
struct Sha256Hash {
    handle: windows_sys::Win32::Security::Cryptography::BCRYPT_HASH_HANDLE,
    _object: Vec<u8>,
}

#[cfg(target_os = "windows")]
impl Sha256Hash {
    #[allow(unsafe_code)] // creates one SHA-256 state object through Windows CNG
    fn new(algorithm: &Sha256Algorithm) -> io::Result<Self> {
        use windows_sys::Win32::Security::Cryptography::{
            BCRYPT_HASH_LENGTH, BCRYPT_OBJECT_LENGTH, BCryptCreateHash,
        };

        let digest_bytes = algorithm.property_u32(BCRYPT_HASH_LENGTH)?;
        if usize::try_from(digest_bytes).ok() != Some(SHA256_BYTES) {
            return Err(io::Error::other(
                "SHA-256 provider returned an invalid digest size",
            ));
        }
        let object_bytes = usize::try_from(algorithm.property_u32(BCRYPT_OBJECT_LENGTH)?)
            .ok()
            .filter(|bytes| (1..=1024 * 1024).contains(bytes))
            .ok_or_else(|| io::Error::other("SHA-256 provider returned an invalid object size"))?;
        let mut object = Vec::new();
        object
            .try_reserve_exact(object_bytes)
            .map_err(|_| io::Error::other("SHA-256 object allocation failed"))?;
        object.resize(object_bytes, 0);

        let mut hash = std::ptr::null_mut();
        // SAFETY: The provider is live, `hash` is writable handle storage, and
        // the object buffer remains stable and owned by the resulting wrapper.
        let status = unsafe {
            BCryptCreateHash(
                algorithm.0,
                &raw mut hash,
                object.as_mut_ptr(),
                u32::try_from(object.len()).unwrap_or(u32::MAX),
                std::ptr::null(),
                0,
                0,
            )
        };
        if status < 0 {
            return Err(cng_status_error(status));
        }
        if hash.is_null() {
            return Err(io::Error::other("SHA-256 provider returned no hash handle"));
        }
        Ok(Self {
            handle: hash,
            _object: object,
        })
    }

    #[allow(unsafe_code)] // submits one initialized byte slice to a live CNG hash
    fn update(&self, bytes: &[u8]) -> io::Result<()> {
        use windows_sys::Win32::Security::Cryptography::BCryptHashData;

        let length = u32::try_from(bytes.len())
            .map_err(|_| io::Error::other("SHA-256 input chunk is too large"))?;
        // SAFETY: The hash handle is live and `bytes` remains initialized for
        // the duration of this synchronous call.
        let status = unsafe { BCryptHashData(self.handle, bytes.as_ptr(), length, 0) };
        if status < 0 {
            Err(cng_status_error(status))
        } else {
            Ok(())
        }
    }

    #[allow(unsafe_code)] // writes one fixed-size SHA-256 result from a live CNG hash
    fn finish(&self) -> io::Result<[u8; SHA256_BYTES]> {
        use windows_sys::Win32::Security::Cryptography::BCryptFinishHash;

        let mut digest = [0_u8; SHA256_BYTES];
        // SAFETY: The hash handle is live and `digest` is writable storage of
        // the exact provider-reported SHA-256 digest length.
        let status = unsafe {
            BCryptFinishHash(
                self.handle,
                digest.as_mut_ptr(),
                u32::try_from(digest.len()).unwrap_or(u32::MAX),
                0,
            )
        };
        if status < 0 {
            Err(cng_status_error(status))
        } else {
            Ok(digest)
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for Sha256Hash {
    #[allow(unsafe_code)] // releases one exclusively owned Windows CNG hash handle
    fn drop(&mut self) {
        // SAFETY: This wrapper exclusively owns the successful hash handle, and
        // `_object` remains allocated until after this destructor returns.
        unsafe {
            windows_sys::Win32::Security::Cryptography::BCryptDestroyHash(self.handle);
        }
    }
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)] // converts one CNG NTSTATUS into the corresponding OS error
fn cng_status_error(status: i32) -> io::Error {
    use windows_sys::Win32::Foundation::RtlNtStatusToDosError;

    // SAFETY: `status` came from a CNG call; conversion retains no pointers.
    let code = unsafe { RtlNtStatusToDosError(status) };
    io::Error::from_raw_os_error(i32::try_from(code).unwrap_or(i32::MAX))
}

/// Live ownership of the filesystem object used to produce accepted image pixels.
///
/// The open handle prevents object-identifier reuse while the source is presented,
/// cached, or prepared for a guarded action. Identity values and paths are deliberately never exposed.
/// An accepted source may also retain an in-memory SHA-256 of its bytes. That
/// digest is not an identifier and is never logged or written.
#[cfg(unix)]
fn file_version_matches_for_rename(left: FileVersion, right: FileVersion) -> bool {
    left.length == right.length
        && left.modified_seconds == right.modified_seconds
        && left.modified_nanoseconds == right.modified_nanoseconds
}

#[cfg(target_os = "windows")]
fn file_version_matches_for_rename(left: FileVersion, right: FileVersion) -> bool {
    left.length == right.length && left.last_write_time == right.last_write_time
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RangedContentWitness {
    ranges: Vec<(u64, u64)>,
    expected_total_len: u64,
    digest: [u8; SHA256_BYTES],
}

pub(crate) struct ImageSource {
    file: std::fs::File,
    cursor: Mutex<()>,
    identity: Option<FileIdentity>,
    version: Option<FileVersion>,
    content_digest: Option<[u8; SHA256_BYTES]>,
    ranged_witness: Option<Box<RangedContentWitness>>,
    accepted_path: Option<PathBuf>,
    markable: bool,
}

/// Serialized reader for one retained source handle.
///
/// `File::try_clone` duplicates a handle but shares its cursor on supported
/// platforms. Retaining this guard for the reader lifetime prevents concurrent
/// seeks from corrupting accepted-source decode, inspection, or export reads.
pub(crate) struct ImageSourceReader<'a> {
    file: std::fs::File,
    _cursor: MutexGuard<'a, ()>,
}

/// Read-only source used for cancellable folder-rating discovery.
///
/// It exposes retained bytes and native identity/version validation, but cannot
/// authorize writes, exports, or destructive actions. Those boundaries require
/// a full [`ImageSource`] content witness.
pub(crate) struct RatingScanSource(ImageSource);

/// Retained native identity for a pathname selected as a Save As destination.
///
/// Destination consent binds to the existing filesystem object, not to bytes
/// displayed by viewr. This type therefore exposes no reader and performs no
/// full-file content witness on the UI thread.
pub(crate) struct PathIdentitySource(ImageSource);

impl PathIdentitySource {
    fn from_opened_file(file: std::fs::File) -> io::Result<Self> {
        let opened = file.metadata()?;
        if !metadata_is_markable_regular(&opened) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Save As destination must be an ordinary file",
            ));
        }
        let identity = file_identity(&file, &opened)?;
        let version = file_version(&file, &opened)?;
        Ok(Self(ImageSource {
            file,
            cursor: Mutex::new(()),
            identity: Some(identity),
            version: Some(version),
            content_digest: None,
            ranged_witness: None,
            accepted_path: None,
            markable: true,
        }))
    }
}

impl std::ops::Deref for ImageSourceReader<'_> {
    type Target = std::fs::File;

    fn deref(&self) -> &Self::Target {
        &self.file
    }
}

impl Read for ImageSourceReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.file.read(buffer)
    }
}

impl Seek for ImageSourceReader<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.file.seek(position)
    }
}

/// Retained identity of the directory selected as a Save As parent.
pub(crate) struct DirectorySource {
    file: std::fs::File,
    identity: FileIdentity,
    #[cfg(target_os = "windows")]
    supports_file_id_info: std::sync::atomic::AtomicBool,
}

impl std::fmt::Debug for ImageSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ImageSource")
            .field("markable", &(self.markable && self.identity.is_some()))
            .finish_non_exhaustive()
    }
}

impl ImageSource {
    #[cfg(target_os = "linux")]
    pub(crate) fn mount_id(&self) -> io::Result<u64> {
        file_mount_id(&self.file)
    }

    /// Open one source object for decoding and retain its identity handle.
    ///
    /// A directly selected final symlink remains viewable for compatibility, but
    /// is never markable because its displayed target and Trash entry differ.
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        Self::open_while(path, || true)
    }

    /// Open one source while cooperatively stopping superseded background work.
    pub(crate) fn open_while(path: &Path, keep_going: impl FnMut() -> bool) -> io::Result<Self> {
        Self::open_with_witness_while(path, true, keep_going)
    }

    /// Open a camera RAW preview container without hashing the full sensor file up front.
    ///
    /// Callers must attach either a ranged preview witness or full-file witness before
    /// publishing pixels or authorizing any check on this source.
    pub(crate) fn open_preview_while(
        path: &Path,
        keep_going: impl FnMut() -> bool,
    ) -> io::Result<Self> {
        Self::open_with_witness_while(path, false, keep_going)
    }

    fn open_with_witness_while(
        path: &Path,
        capture_content_witness: bool,
        mut keep_going: impl FnMut() -> bool,
    ) -> io::Result<Self> {
        ensure_source_work_current(&mut keep_going)?;
        let entry = std::fs::symlink_metadata(path)?;
        let markable = metadata_is_markable_regular(&entry);
        let file = if markable {
            open_regular_no_follow(path)?
        } else if entry.file_type().is_symlink() || entry.is_file() {
            open_file_no_atime(path).or_else(|error| {
                if error.kind() == io::ErrorKind::PermissionDenied {
                    std::fs::File::open(path)
                } else {
                    Err(error)
                }
            })?
        } else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "image source must be a regular file",
            ));
        };
        Self::from_opened_file(
            file,
            markable,
            Some(path.to_path_buf()),
            capture_content_witness,
            keep_going,
        )
    }

    /// Open a regular object without following its final path component.
    pub(crate) fn open_regular(path: &Path) -> io::Result<Self> {
        Self::open_regular_while(path, || true)
    }

    /// Open a regular object while cooperatively stopping superseded work.
    pub(crate) fn open_regular_while(
        path: &Path,
        keep_going: impl FnMut() -> bool,
    ) -> io::Result<Self> {
        Self::from_opened_file(
            open_regular_no_follow(path)?,
            true,
            Some(path.to_path_buf()),
            true,
            keep_going,
        )
    }

    /// Open a regular camera RAW preview container without hashing up front.
    pub(crate) fn open_regular_preview_while(
        path: &Path,
        keep_going: impl FnMut() -> bool,
    ) -> io::Result<Self> {
        Self::from_opened_file(
            open_regular_no_follow(path)?,
            true,
            Some(path.to_path_buf()),
            false,
            keep_going,
        )
    }

    /// Open an automatically discovered entry without following its final link
    /// and require the same filesystem object observed by the folder scan.
    #[cfg(test)]
    pub(crate) fn open_scanned(path: &Path, provenance: ScanProvenance) -> io::Result<Self> {
        Self::open_scanned_while(path, provenance, || true)
    }

    /// Open a scanned entry while cooperatively stopping superseded work.
    pub(crate) fn open_scanned_while(
        path: &Path,
        provenance: ScanProvenance,
        keep_going: impl FnMut() -> bool,
    ) -> io::Result<Self> {
        Self::open_scanned_with_witness_while(path, provenance, true, keep_going)
    }

    /// Open a scanned camera RAW preview container without hashing up front.
    pub(crate) fn open_scanned_preview_while(
        path: &Path,
        provenance: ScanProvenance,
        keep_going: impl FnMut() -> bool,
    ) -> io::Result<Self> {
        Self::open_scanned_with_witness_while(path, provenance, false, keep_going)
    }

    fn open_scanned_with_witness_while(
        path: &Path,
        provenance: ScanProvenance,
        capture_content_witness: bool,
        mut keep_going: impl FnMut() -> bool,
    ) -> io::Result<Self> {
        ensure_source_work_current(&mut keep_going)?;
        let file = open_regular_no_follow(path)?;
        let source = Self::from_opened_file(
            file,
            true,
            Some(path.to_path_buf()),
            capture_content_witness,
            &mut keep_going,
        )?;
        ensure_source_work_current(&mut keep_going)?;
        if source.identity != Some(provenance.identity)
            || source.version != Some(provenance.version)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "scanned image source changed before it was opened",
            ));
        }
        Ok(source)
    }

    /// Return scan-compatible identity evidence for this retained regular source.
    #[must_use]
    pub(crate) fn scan_provenance(&self) -> Option<ScanProvenance> {
        self.markable.then_some(())?;
        self.identity
            .zip(self.version)
            .map(|(identity, version)| ScanProvenance { identity, version })
    }

    /// Snapshot the retained handle's current identity and version. Restore
    /// uses this after a completed Trash round trip because rename operations
    /// legitimately change version evidence while preserving object identity.
    #[must_use]
    pub(crate) fn current_scan_provenance(&self) -> Option<ScanProvenance> {
        self.markable.then_some(())?;
        let metadata = self.file.metadata().ok()?;
        metadata_is_markable_regular(&metadata).then_some(())?;
        Some(ScanProvenance {
            identity: file_identity(&self.file, &metadata).ok()?,
            version: file_version(&self.file, &metadata).ok()?,
        })
    }

    /// Reopen the current regular pathname and require it to be this retained
    /// object, producing a fresh independent cursor and version snapshot.
    pub(crate) fn reopen_current_regular(&self, path: &Path) -> io::Result<Self> {
        let refreshed = Self::open_regular(path)?;
        if self.same_object(&refreshed) {
            Ok(refreshed)
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "restored path does not name the retained source object",
            ))
        }
    }

    /// Reopen a renamed regular pathname only when it is still the exact same
    /// filesystem object with the exact same retained content witness.
    pub(crate) fn reopen_renamed_same_content(&self, path: &Path) -> io::Result<Self> {
        if let Some(witness) = &self.ranged_witness {
            let mut refreshed = Self::open_regular_preview_while(path, || true)?;
            if !self.same_object(&refreshed) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "restored path does not name the retained source object",
                ));
            }
            let Some(expected_version) = self.version else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "retained source has no version metadata",
                ));
            };
            let Some(refreshed_version) = refreshed.version else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "renamed source has no version metadata",
                ));
            };
            if !file_version_matches_for_rename(expected_version, refreshed_version) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "renamed path length or modification time changed from the retained source",
                ));
            }
            let current_digest = sha256_ranges_while(
                &refreshed.file,
                &witness.ranges,
                witness.expected_total_len,
                || true,
            )?;
            if current_digest == witness.digest {
                refreshed.ranged_witness = Some(witness.clone());
                return Ok(refreshed);
            }
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "renamed path content changed from the retained source",
            ));
        }
        let refreshed = self.reopen_current_regular(path)?;
        if self.content_digest.is_some() && self.content_digest == refreshed.content_digest {
            Ok(refreshed)
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "renamed path content changed from the retained source",
            ))
        }
    }

    /// Attach a full-file SHA-256 witness computed from bytes already read from this handle.
    pub(crate) fn set_full_witness(&mut self, digest: [u8; SHA256_BYTES]) {
        self.content_digest = Some(digest);
        self.ranged_witness = None;
    }

    /// Attach a validated ranged SHA-256 witness over the exact `(offset, len)` ranges read for a RAW preview.
    pub(crate) fn set_ranged_witness(
        &mut self,
        ranges: Vec<(u64, u64)>,
        expected_total_len: u64,
        digest: [u8; SHA256_BYTES],
    ) -> io::Result<()> {
        let max_ranges = 1_usize.saturating_add(
            viewr_protocol::MAX_RANGE_ROUNDS * viewr_protocol::MAX_RANGES_PER_ROUND,
        );
        let max_witness_bytes = u64::try_from(viewr_protocol::MAX_RAW_PREFIX_BYTES)
            .unwrap_or(u64::MAX)
            .saturating_add(viewr_protocol::MAX_TOTAL_RANGE_BYTES);
        if expected_total_len == 0 || expected_total_len > MAX_ACCEPTED_SOURCE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "ranged content witness total length is out of bounds",
            ));
        }
        if ranges.is_empty() || ranges.len() > max_ranges {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "ranged content witness range count is out of bounds",
            ));
        }
        let mut sorted = Vec::with_capacity(ranges.len());
        let mut total_bytes = 0_u64;
        for &(offset, len) in &ranges {
            if len == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "ranged content witness contains an empty range",
                ));
            }
            let end = offset
                .checked_add(len)
                .filter(|&end| end <= expected_total_len)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "ranged content witness range exceeds container bounds",
                    )
                })?;
            total_bytes = total_bytes
                .checked_add(len)
                .filter(|&sum| sum <= max_witness_bytes)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "ranged content witness exceeds byte safety limit",
                    )
                })?;
            sorted.push((offset, end));
        }
        sorted.sort_unstable();
        for pair in sorted.windows(2) {
            if pair[1].0 < pair[0].1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "ranged content witness contains overlapping ranges",
                ));
            }
        }
        self.content_digest = None;
        self.ranged_witness = Some(Box::new(RangedContentWitness {
            ranges,
            expected_total_len,
            digest,
        }));
        Ok(())
    }

    /// Duplicate the underlying file handle for scoped single-owner ranged preview reads.
    pub(crate) fn try_clone_file(&self) -> io::Result<std::fs::File> {
        let mut file = self.file.try_clone()?;
        file.seek(SeekFrom::Start(0))?;
        Ok(file)
    }

    fn from_opened_file(
        file: std::fs::File,
        markable: bool,
        accepted_path: Option<PathBuf>,
        capture_content_witness: bool,
        mut keep_going: impl FnMut() -> bool,
    ) -> io::Result<Self> {
        ensure_source_work_current(&mut keep_going)?;
        let opened = file.metadata()?;
        if !opened.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "image source must resolve to a regular file",
            ));
        }
        if markable && !metadata_is_markable_regular(&opened) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "image source changed while it was opened",
            ));
        }
        if opened.len() > MAX_ACCEPTED_SOURCE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "image source exceeds the encoded input limit",
            ));
        }
        let identity = file_identity(&file, &opened).ok();
        let version = file_version(&file, &opened).ok();
        let content_digest = if capture_content_witness {
            Some(sha256_file_while(
                &file,
                MAX_ACCEPTED_SOURCE_BYTES,
                &mut keep_going,
            )?)
        } else {
            None
        };
        ensure_source_work_current(&mut keep_going)?;
        Ok(Self {
            file,
            cursor: Mutex::new(()),
            identity,
            version,
            content_digest,
            ranged_witness: None,
            accepted_path,
            markable,
        })
    }

    /// Duplicate and rewind the accepted source while owning its shared cursor.
    pub(crate) fn clone_for_decode(&self) -> io::Result<ImageSourceReader<'_>> {
        let cursor = self
            .cursor
            .lock()
            .map_err(|_| io::Error::other("image source reader lock was poisoned"))?;
        let mut file = self.file.try_clone()?;
        file.seek(SeekFrom::Start(0))?;
        Ok(ImageSourceReader {
            file,
            _cursor: cursor,
        })
    }

    /// Whether all available version evidence still matches the accepted object.
    #[must_use]
    pub(crate) fn version_is_current(&self) -> bool {
        self.version_is_current_while(|| true)
    }

    /// Check version evidence while cooperatively stopping superseded work.
    #[must_use]
    pub(crate) fn version_is_current_while(&self, mut keep_going: impl FnMut() -> bool) -> bool {
        self.retained_version_is_current_while(&mut keep_going)
            && self.accepted_path.as_deref().is_none_or(|path| {
                !self.markable
                    || self.matches_path_inner(path, false, true, &mut keep_going)
                        == ImageSourceMatch::Same
            })
    }

    /// Check native handle and pathname version evidence without recomputing
    /// the full content witness. Intended only for early exits inside an outer
    /// leading-and-trailing [`Self::version_is_current_while`] bracket.
    #[must_use]
    pub(crate) fn native_version_and_path_current_while(
        &self,
        mut keep_going: impl FnMut() -> bool,
    ) -> bool {
        self.native_version_is_current_while(&mut keep_going)
            && self.accepted_path.as_deref().is_none_or(|path| {
                !self.markable
                    || self.matches_path_inner(path, false, true, &mut keep_going)
                        == ImageSourceMatch::Same
            })
    }

    /// Whether an error-producing source is still current for error reporting.
    ///
    /// If a content or ranged witness was already attached before the error,
    /// verifies the full witness; otherwise falls back to the native version
    /// and pathname check so genuine worker/format errors (such as
    /// `FormatRefusal::Raw` on previewless RAW files > 1 MiB) are not
    /// swallowed as source changes.
    #[must_use]
    pub(crate) fn error_source_is_current_while(
        &self,
        mut keep_going: impl FnMut() -> bool,
    ) -> bool {
        if self.content_digest.is_some() || self.ranged_witness.is_some() {
            self.version_is_current_while(&mut keep_going)
        } else {
            self.native_version_and_path_current_while(&mut keep_going)
        }
    }

    fn native_version_is_current_while(&self, keep_going: &mut impl FnMut() -> bool) -> bool {
        let Some(expected_version) = self.version else {
            return false;
        };
        if !keep_going() {
            return false;
        }
        let Ok(_cursor) = self.cursor.lock() else {
            return false;
        };
        let matches = self.file.metadata().is_ok_and(|metadata| {
            file_version(&self.file, &metadata).is_ok_and(|current| current == expected_version)
        });
        matches && keep_going()
    }

    fn retained_version_is_current_while(&self, keep_going: &mut impl FnMut() -> bool) -> bool {
        let Some(expected_version) = self.version else {
            return false;
        };
        if self.content_digest.is_none() && self.ranged_witness.is_none() {
            return false;
        }
        if !keep_going() {
            return false;
        }
        let Ok(_cursor) = self.cursor.lock() else {
            return false;
        };
        let version_matches = || {
            self.file.metadata().is_ok_and(|metadata| {
                file_version(&self.file, &metadata).is_ok_and(|current| current == expected_version)
            })
        };
        let content_matches = if let Some(expected_digest) = self.content_digest {
            sha256_file_while(&self.file, MAX_ACCEPTED_SOURCE_BYTES, &mut *keep_going)
                .is_ok_and(|digest| digest == expected_digest)
        } else if let Some(witness) = &self.ranged_witness {
            sha256_ranges_while(
                &self.file,
                &witness.ranges,
                witness.expected_total_len,
                &mut *keep_going,
            )
            .is_ok_and(|digest| digest == witness.digest)
        } else {
            false
        };
        version_matches() && content_matches && version_matches() && keep_going()
    }

    /// Whether another retained source names the exact same filesystem object.
    #[must_use]
    pub(crate) fn same_object(&self, other: &Self) -> bool {
        self.identity
            .zip(other.identity)
            .is_some_and(|(left, right)| left == right)
    }

    /// Modification time of the retained object, read from its open handle.
    pub(crate) fn modified_time(&self) -> io::Result<std::time::SystemTime> {
        self.file.metadata()?.modified()
    }

    /// Put a modification time on the retained object.
    ///
    /// Unix uses the no-follow descriptor already held for this source, which
    /// can stamp a file the owner cannot open for writing. Windows reopens
    /// `path` for attribute access only, refuses a reparse point, and stamps
    /// only when that handle is still this object.
    pub(crate) fn restore_modified_time(
        &self,
        path: &Path,
        modified: std::time::SystemTime,
    ) -> io::Result<()> {
        #[cfg(not(target_os = "windows"))]
        {
            let _ = path;
            self.file
                .set_times(std::fs::FileTimes::new().set_modified(modified))?;
        }
        #[cfg(target_os = "windows")]
        {
            let file = open_timestamp_no_follow(path)?;
            let metadata = file.metadata()?;
            if !metadata_is_markable_regular(&metadata) {
                return Err(io::Error::other(
                    "timestamp handle is not the verified regular file",
                ));
            }
            let identity = file_identity(&file, &metadata)?;
            if self.identity != Some(identity) {
                return Err(io::Error::other(
                    "timestamp handle does not name the verified file",
                ));
            }
            file.set_times(std::fs::FileTimes::new().set_modified(modified))?;
        }
        if self.modified_time()? != modified {
            return Err(io::Error::other("modification time was not restored"));
        }
        Ok(())
    }

    /// Re-read length and timestamps after this process changed only the
    /// retained object's time or mode. The accepted content witness stays.
    #[cfg(test)]
    pub(crate) fn refresh_version(&mut self) -> io::Result<()> {
        let metadata = self.file.metadata()?;
        self.version = Some(file_version(&self.file, &metadata)?);
        Ok(())
    }

    /// Set the retained object's permission bits from its open handle.
    #[cfg(all(unix, test))]
    pub(crate) fn set_mode(&self, mode: u32) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;

        self.file
            .set_permissions(std::fs::Permissions::from_mode(mode))
    }

    /// Permission bits of the retained object, from its open handle.
    #[cfg(all(unix, test))]
    pub(crate) fn mode(&self) -> io::Result<u32> {
        use std::os::unix::fs::MetadataExt;

        Ok(self.file.metadata()?.mode() & 0o777)
    }

    /// Extra directory entries share this inode. Rating writes refuse that object
    /// so a rename cannot silently change another name.
    #[must_use]
    #[allow(clippy::unused_self)] // Windows nlink is not a rating-write gate
    pub(crate) fn extra_hard_links(&self) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            self.file
                .metadata()
                .map_or(true, |metadata| metadata.nlink() != 1)
        }
        #[cfg(not(unix))]
        {
            false
        }
    }

    #[cfg(test)]
    pub(crate) fn open_without_identity_for_test(path: &Path) -> io::Result<Self> {
        let mut source = Self::open(path)?;
        source.identity = None;
        source.version = None;
        Ok(source)
    }

    /// Compare this retained source with the current final pathname entry without
    /// following a link or accepting a non-regular object.
    #[must_use]
    pub(crate) fn matches_path(&self, path: &Path) -> ImageSourceMatch {
        self.matches_path_while(path, || true)
    }

    /// Compare only retained native identity and version evidence.
    ///
    /// This bounded check is suitable for non-mutating UI handoffs. Operations
    /// that publish or mutate accepted image bytes must use [`Self::matches_path`]
    /// from owned background work.
    #[must_use]
    pub(crate) fn matches_path_native(&self, path: &Path) -> ImageSourceMatch {
        self.matches_path_inner(path, false, true, &mut || true)
    }

    /// Compare a pathname while cooperatively stopping superseded work.
    #[must_use]
    pub(crate) fn matches_path_while(
        &self,
        path: &Path,
        mut keep_going: impl FnMut() -> bool,
    ) -> ImageSourceMatch {
        self.matches_path_inner(path, true, true, &mut keep_going)
    }

    /// Compare `path` using native identity and version evidence only.
    ///
    /// Callers must enclose this in leading and trailing full content-witness
    /// checks before granting write capability.
    #[must_use]
    pub(crate) fn matches_path_native_while(
        &self,
        path: &Path,
        mut keep_going: impl FnMut() -> bool,
    ) -> ImageSourceMatch {
        self.matches_path_inner(path, false, true, &mut keep_going)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn open_verified_file_while(
        &self,
        path: &Path,
        mut keep_going: impl FnMut() -> bool,
    ) -> Result<std::fs::File, ImageSourceMatch> {
        if !keep_going() {
            return Err(ImageSourceMatch::Unavailable);
        }
        if !self.markable {
            return Err(ImageSourceMatch::Unsupported);
        }
        let Some(expected_identity) = self.identity else {
            return Err(ImageSourceMatch::Unavailable);
        };
        let Some(expected_version) = self.version else {
            return Err(ImageSourceMatch::Unavailable);
        };
        let entry = std::fs::symlink_metadata(path).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                ImageSourceMatch::Missing
            } else {
                ImageSourceMatch::Unavailable
            }
        })?;
        if !metadata_is_markable_regular(&entry) {
            return Err(ImageSourceMatch::Unsupported);
        }
        let file = open_regular_no_follow(path).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                ImageSourceMatch::Missing
            } else {
                ImageSourceMatch::Unavailable
            }
        })?;
        match self.verify_open_file_while(
            &file,
            expected_identity,
            expected_version,
            true,
            &mut keep_going,
        ) {
            ImageSourceMatch::Same => Ok(file),
            other => Err(other),
        }
    }

    fn matches_path_inner(
        &self,
        path: &Path,
        require_content_match: bool,
        classify_entry_before_open: bool,
        keep_going: &mut impl FnMut() -> bool,
    ) -> ImageSourceMatch {
        if !keep_going() {
            return ImageSourceMatch::Unavailable;
        }
        if !self.markable {
            return ImageSourceMatch::Unsupported;
        }
        let Some(expected_identity) = self.identity else {
            return ImageSourceMatch::Unavailable;
        };
        let Some(expected_version) = self.version else {
            return ImageSourceMatch::Unavailable;
        };
        if classify_entry_before_open {
            let entry = match std::fs::symlink_metadata(path) {
                Ok(entry) => entry,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return ImageSourceMatch::Missing;
                }
                Err(_) => return ImageSourceMatch::Unavailable,
            };
            if !metadata_is_markable_regular(&entry) {
                return ImageSourceMatch::Unsupported;
            }
        }
        let file = match open_regular_no_follow(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return ImageSourceMatch::Missing;
            }
            Err(_) => return ImageSourceMatch::Unavailable,
        };
        self.verify_open_file_while(
            &file,
            expected_identity,
            expected_version,
            require_content_match,
            keep_going,
        )
    }

    fn verify_open_file_while(
        &self,
        file: &std::fs::File,
        expected_identity: FileIdentity,
        expected_version: FileVersion,
        require_content_match: bool,
        keep_going: &mut impl FnMut() -> bool,
    ) -> ImageSourceMatch {
        let opened = match file.metadata() {
            Ok(opened) if metadata_is_markable_regular(&opened) => opened,
            Ok(_) => return ImageSourceMatch::Unsupported,
            Err(_) => return ImageSourceMatch::Unavailable,
        };
        match (file_identity(file, &opened), file_version(file, &opened)) {
            (Ok(identity), Ok(version))
                if identity == expected_identity && version == expected_version => {}
            (Ok(_), Ok(_)) => return ImageSourceMatch::Changed,
            _ => return ImageSourceMatch::Unavailable,
        }
        if require_content_match {
            if !keep_going() {
                return ImageSourceMatch::Unavailable;
            }
            match self.content_matches_while(file, keep_going) {
                Ok(true) => {}
                Ok(false) => return ImageSourceMatch::Changed,
                Err(_) => return ImageSourceMatch::Unavailable,
            }
        }
        if !keep_going() {
            return ImageSourceMatch::Unavailable;
        }
        let refreshed = match file.metadata() {
            Ok(refreshed) if metadata_is_markable_regular(&refreshed) => refreshed,
            Ok(_) => return ImageSourceMatch::Unsupported,
            Err(_) => return ImageSourceMatch::Unavailable,
        };
        match (
            file_identity(file, &refreshed),
            file_version(file, &refreshed),
        ) {
            (Ok(identity), Ok(version))
                if identity == expected_identity && version == expected_version =>
            {
                ImageSourceMatch::Same
            }
            (Ok(_), Ok(_)) => ImageSourceMatch::Changed,
            _ => ImageSourceMatch::Unavailable,
        }
    }

    fn content_matches_while(
        &self,
        file: &std::fs::File,
        keep_going: &mut impl FnMut() -> bool,
    ) -> io::Result<bool> {
        if let Some(expected_digest) = self.content_digest {
            return sha256_file_while(file, MAX_ACCEPTED_SOURCE_BYTES, keep_going)
                .map(|digest| digest == expected_digest);
        }
        if let Some(witness) = &self.ranged_witness {
            return sha256_ranges_while(
                file,
                &witness.ranges,
                witness.expected_total_len,
                keep_going,
            )
            .map(|digest| digest == witness.digest);
        }
        Err(io::Error::other("accepted source has no content witness"))
    }

    /// Whether `path` currently names the retained filesystem object, ignoring
    /// version fields that can legitimately change when that object is renamed.
    ///
    /// Rating replacement uses this only for the exact backup pathname created
    /// by its platform transaction; source-path decisions continue to require
    /// `matches_path`.
    #[must_use]
    pub(crate) fn same_object_at_path(&self, path: &Path) -> bool {
        if !self.markable {
            return false;
        }
        let Some(expected_identity) = self.identity else {
            return false;
        };
        let Ok(entry) = std::fs::symlink_metadata(path) else {
            return false;
        };
        if !metadata_is_markable_regular(&entry) {
            return false;
        }
        let Ok(file) = open_regular_no_follow(path) else {
            return false;
        };
        let Ok(opened) = file.metadata() else {
            return false;
        };
        metadata_is_markable_regular(&opened)
            && file_identity(&file, &opened).is_ok_and(|identity| identity == expected_identity)
    }

    #[cfg(target_os = "windows")]
    fn matches_opened_identity(&self, file: &std::fs::File, metadata: &std::fs::Metadata) -> bool {
        if !self.markable {
            return false;
        }
        let Some(expected_identity) = self.identity else {
            return false;
        };
        metadata_is_markable_regular(metadata)
            && file_identity(file, metadata).is_ok_and(|identity| identity == expected_identity)
    }

    #[cfg(target_os = "windows")]
    fn matches_opened_identity_and_version(
        &self,
        file: &std::fs::File,
        metadata: &std::fs::Metadata,
    ) -> bool {
        if !self.markable {
            return false;
        }
        let Some(expected_identity) = self.identity else {
            return false;
        };
        let Some(expected_version) = self.version else {
            return false;
        };
        metadata_is_markable_regular(metadata)
            && file_identity(file, metadata).is_ok_and(|identity| identity == expected_identity)
            && file_version(file, metadata).is_ok_and(|version| version == expected_version)
    }
}

impl RatingScanSource {
    /// Open a read-only rating source, retaining scan provenance when available.
    pub(crate) fn open_while(
        path: &Path,
        provenance: Option<ScanProvenance>,
        keep_going: impl FnMut() -> bool,
    ) -> io::Result<Self> {
        let source = if let Some(provenance) = provenance {
            ImageSource::open_scanned_with_witness_while(path, provenance, false, keep_going)?
        } else {
            ImageSource::open_with_witness_while(path, false, keep_going)?
        };
        Ok(Self(source))
    }

    /// Duplicate and rewind the retained source for bounded header inspection.
    pub(crate) fn clone_for_read(&self) -> io::Result<ImageSourceReader<'_>> {
        self.0.clone_for_decode()
    }

    /// Validate native identity and version evidence without granting write authority.
    #[must_use]
    pub(crate) fn native_version_is_current_while(
        &self,
        mut keep_going: impl FnMut() -> bool,
    ) -> bool {
        self.0.native_version_is_current_while(&mut keep_going)
            && self.0.accepted_path.as_deref().is_none_or(|path| {
                !self.0.markable
                    // The no-follow handle is checked for regular type, native
                    // identity, and version below. Rating discovery only needs
                    // Same versus not-Same, so an earlier pathname stat adds
                    // no authority and doubles metadata work for large folders.
                    || self.0.matches_path_inner(path, false, false, &mut keep_going)
                        == ImageSourceMatch::Same
            })
    }
}

impl PathIdentitySource {
    /// Compare the destination pathname using native identity/version evidence.
    #[must_use]
    pub(crate) fn matches_path(&self, path: &Path) -> ImageSourceMatch {
        self.0.matches_path_native(path)
    }

    /// Whether this destination is the exact accepted source filesystem object.
    #[must_use]
    pub(crate) fn same_object(&self, source: &ImageSource) -> bool {
        self.0.same_object(source)
    }
}

impl DirectorySource {
    #[cfg(target_os = "linux")]
    pub(crate) fn mount_id(&self) -> io::Result<u64> {
        file_mount_id(&self.file)
    }

    /// Open a canonical directory without following its final component.
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        let entry = std::fs::symlink_metadata(path)?;
        if !metadata_is_plain_directory(&entry) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Save As parent must be an ordinary directory",
            ));
        }
        let file = open_directory_no_follow(path)?;
        let opened = file.metadata()?;
        if !metadata_is_plain_directory(&opened) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Save As parent changed while it was opened",
            ));
        }
        #[cfg(target_os = "windows")]
        let (identity, supports_file_id_info) = file_identity_probe(&file)?;
        #[cfg(not(target_os = "windows"))]
        let identity = file_identity(&file, &opened)?;
        Ok(Self {
            file,
            identity,
            #[cfg(target_os = "windows")]
            supports_file_id_info: std::sync::atomic::AtomicBool::new(supports_file_id_info),
        })
    }

    #[allow(
        clippy::unused_self,
        reason = "retained directory tracks volume FileIdInfo support on Windows while Unix uses uniform stat metadata"
    )]
    pub(crate) fn file_identity(
        &self,
        file: &std::fs::File,
        metadata: &std::fs::Metadata,
    ) -> io::Result<FileIdentity> {
        #[cfg(target_os = "windows")]
        {
            use std::sync::atomic::Ordering;
            let _ = metadata;
            if !self.supports_file_id_info.load(Ordering::Relaxed) {
                return file_identity_by_handle(file);
            }
            match file_identity_probe(file) {
                Ok((identity, supports)) => {
                    if !supports {
                        self.supports_file_id_info.store(false, Ordering::Relaxed);
                    }
                    Ok(identity)
                }
                Err(err) => Err(err),
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            file_identity(file, metadata)
        }
    }

    pub(crate) fn scan_entry_provenance(&self, name: &OsStr) -> io::Result<ScanProvenance> {
        let file = self.open_regular(name)?;
        let opened = file.metadata()?;
        if !metadata_is_markable_regular(&opened) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a markable regular file",
            ));
        }
        // A directory probe cannot choose a child's identity representation.
        // Decode opens the child independently using this same identity/version pair.
        let identity = file_identity(&file, &opened)?;
        let version = file_version(&file, &opened)?;
        Ok(ScanProvenance { identity, version })
    }

    fn open_regular(&self, name: &OsStr) -> io::Result<std::fs::File> {
        open_regular_at(&self.file, name)
    }

    /// Open a retained regular destination identity without following its final
    /// entry, re-resolving the parent pathname, or hashing its contents.
    pub(crate) fn open_image_identity(&self, name: &OsStr) -> io::Result<PathIdentitySource> {
        PathIdentitySource::from_opened_file(self.open_regular(name)?)
    }

    #[cfg(unix)]
    fn validate_single_component_name(name: &OsStr) -> io::Result<std::ffi::CString> {
        use std::os::unix::ffi::OsStrExt;

        let raw = name.as_bytes();
        if raw.is_empty() || raw == b"." || raw == b".." || raw.contains(&b'/') || raw.contains(&0)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid single-component filename for handle-relative operation",
            ));
        }
        std::ffi::CString::new(raw)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "filename contains NUL"))
    }

    /// Remove a regular entry directly within this retained directory object
    /// without re-traversing the parent pathname.
    #[cfg(unix)]
    #[allow(unsafe_code)] // one audited handle-relative unlinkat boundary
    pub(crate) fn unlink_regular_entry(&self, name: &OsStr) -> io::Result<()> {
        use std::os::unix::io::AsRawFd;

        let c_name = Self::validate_single_component_name(name)?;
        // SAFETY: `self.file` is an open directory fd owned by `self`, `c_name`
        // is a valid NUL-terminated single-component name, and `flags = 0`
        // unlinks only a non-directory entry inside `self.file`.
        if unsafe { libc::unlinkat(self.file.as_raw_fd(), c_name.as_ptr(), 0) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Rename one entry directly within this retained directory object without
    /// re-traversing the parent pathname.
    #[cfg(unix)]
    #[allow(unsafe_code)] // one audited handle-relative renameat boundary
    pub(crate) fn rename_entry_at(&self, old_name: &OsStr, new_name: &OsStr) -> io::Result<()> {
        use std::os::unix::io::AsRawFd;

        let c_old = Self::validate_single_component_name(old_name)?;
        let c_new = Self::validate_single_component_name(new_name)?;
        let fd = self.file.as_raw_fd();
        // SAFETY: `fd` is an open directory fd owned by `self`, and both
        // `c_old` and `c_new` are valid NUL-terminated single-component names.
        if unsafe { libc::renameat(fd, c_old.as_ptr(), fd, c_new.as_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) fn metadata(&self) -> io::Result<std::fs::Metadata> {
        self.file.metadata()
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn proc_path(&self) -> PathBuf {
        use std::os::fd::AsRawFd;
        PathBuf::from(format!("/proc/self/fd/{}", self.file.as_raw_fd()))
    }

    /// Trash and Undo must never degrade to copy, link or overwrite.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) fn rename_noreplace_to(
        &self,
        old_name: &OsStr,
        destination: &Self,
        new_name: &OsStr,
    ) -> io::Result<()> {
        let old = Self::validate_single_component_name(old_name)?;
        let new = Self::validate_single_component_name(new_name)?;
        if self.try_rename_noreplace_at(destination, &old, &new)? {
            Ok(())
        } else {
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    #[cfg(target_os = "linux")]
    #[allow(unsafe_code)] // one audited handle-relative renameat2 syscall boundary
    fn try_rename_noreplace_at(
        &self,
        destination: &Self,
        c_old: &std::ffi::CString,
        c_new: &std::ffi::CString,
    ) -> io::Result<bool> {
        use std::os::unix::io::AsRawFd;

        let fd = self.file.as_raw_fd();
        // SAFETY: Both directory handles remain borrowed for the call and
        // `c_old` and `c_new` are valid NUL-terminated single-component names.
        // `RENAME_NOREPLACE` performs an atomic no-overwrite rename.
        let status = unsafe {
            libc::syscall(
                libc::SYS_renameat2,
                fd,
                c_old.as_ptr(),
                destination.file.as_raw_fd(),
                c_new.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        if status == 0 {
            return Ok(true);
        }
        let err = io::Error::last_os_error();
        if matches!(
            err.raw_os_error(),
            Some(libc::ENOSYS | libc::EINVAL | libc::ENOTSUP)
        ) {
            return Ok(false);
        }
        Err(err)
    }

    #[cfg(target_os = "macos")]
    #[allow(unsafe_code)] // one audited handle-relative renameatx_np boundary
    fn try_rename_noreplace_at(
        &self,
        destination: &Self,
        c_old: &std::ffi::CString,
        c_new: &std::ffi::CString,
    ) -> io::Result<bool> {
        use std::os::unix::io::AsRawFd;

        let fd = self.file.as_raw_fd();
        // SAFETY: Both directory handles remain borrowed for the call and
        // `c_old` and `c_new` are valid NUL-terminated single-component names.
        // `RENAME_EXCL` performs an atomic no-overwrite rename.
        let status = unsafe {
            libc::renameatx_np(
                fd,
                c_old.as_ptr(),
                destination.file.as_raw_fd(),
                c_new.as_ptr(),
                libc::RENAME_EXCL,
            )
        };
        if status == 0 {
            return Ok(true);
        }
        let err = io::Error::last_os_error();
        if matches!(
            err.raw_os_error(),
            Some(libc::ENOSYS | libc::EINVAL | libc::ENOTSUP | libc::EOPNOTSUPP)
        ) {
            return Ok(false);
        }
        Err(err)
    }

    #[cfg(all(unix, not(target_os = "linux"), not(target_os = "macos")))]
    fn try_rename_noreplace_at(
        &self,
        _destination: &Self,
        _c_old: &std::ffi::CString,
        _c_new: &std::ffi::CString,
    ) -> io::Result<bool> {
        Ok(false)
    }

    /// Install `old_name` at `new_name` within this retained directory object
    /// without overwriting an existing entry. Uses atomic no-replace rename
    /// (`renameat2` / `renameatx_np`) when supported, falling back to `linkat`
    /// plus handle-relative unlink only when the filesystem rejects it.
    #[cfg(unix)]
    #[allow(unsafe_code)] // one audited handle-relative linkat fallback boundary
    pub(crate) fn install_noclobber_at(
        &self,
        old_name: &OsStr,
        new_name: &OsStr,
    ) -> io::Result<()> {
        use std::os::unix::io::AsRawFd;

        let c_old = Self::validate_single_component_name(old_name)?;
        let c_new = Self::validate_single_component_name(new_name)?;
        if self.try_rename_noreplace_at(self, &c_old, &c_new)? {
            return Ok(());
        }
        let fd = self.file.as_raw_fd();
        // SAFETY: `fd` is an open directory fd owned by `self`, both `c_old`
        // and `c_new` are valid NUL-terminated single-component names, and
        // `flags = 0` performs a non-symlink-following link within `fd` that
        // fails with `EEXIST` if `new_name` already exists.
        if unsafe { libc::linkat(fd, c_old.as_ptr(), fd, c_new.as_ptr(), 0) } != 0 {
            return Err(io::Error::last_os_error());
        }
        if let Err(err) = self.unlink_regular_entry(old_name) {
            log::warn!("could not remove temporary file after link install: {err}");
        }
        Ok(())
    }

    /// Whether `path` still resolves to the retained directory object.
    #[must_use]
    pub(crate) fn matches_path(&self, path: &Path) -> bool {
        let Ok(entry) = std::fs::symlink_metadata(path) else {
            return false;
        };
        if !metadata_is_plain_directory(&entry) {
            return false;
        }
        let Ok(file) = open_directory_no_follow(path) else {
            return false;
        };
        let Ok(opened) = file.metadata() else {
            return false;
        };
        metadata_is_plain_directory(&opened)
            && self
                .file_identity(&file, &opened)
                .is_ok_and(|identity| identity == self.identity)
    }
}

/// Whether `path` still names the exact retained regular file without
/// following its final component.
#[must_use]
pub(crate) fn regular_path_matches_file(path: &Path, retained: &std::fs::File) -> bool {
    let Ok(retained_metadata) = retained.metadata() else {
        return false;
    };
    if !metadata_is_markable_regular(&retained_metadata) {
        return false;
    }
    let Ok(candidate) = open_regular_no_follow(path) else {
        return false;
    };
    let Ok(candidate_metadata) = candidate.metadata() else {
        return false;
    };
    metadata_is_markable_regular(&candidate_metadata)
        && matches!(
            (
                file_identity(retained, &retained_metadata),
                file_identity(&candidate, &candidate_metadata)
            ),
            (Ok(expected), Ok(actual)) if expected == actual
        )
}

#[cfg(target_os = "windows")]
fn metadata_is_markable_regular(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

    metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
}

#[cfg(target_os = "windows")]
fn metadata_is_plain_directory(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

    metadata.is_dir() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
}

#[cfg(not(target_os = "windows"))]
fn metadata_is_markable_regular(metadata: &std::fs::Metadata) -> bool {
    metadata.is_file()
}

#[cfg(not(target_os = "windows"))]
fn metadata_is_plain_directory(metadata: &std::fs::Metadata) -> bool {
    metadata.is_dir()
}

#[cfg(unix)]
fn open_regular_no_follow(path: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;

    let open_with = |flags| {
        let mut options = std::fs::OpenOptions::new();
        options.read(true).custom_flags(flags);
        options.open(path)
    };

    #[cfg(target_os = "linux")]
    {
        let base_flags = libc::O_NOFOLLOW | libc::O_NONBLOCK;
        open_with(base_flags | libc::O_NOATIME).or_else(|error| {
            if error.kind() == io::ErrorKind::PermissionDenied {
                open_with(base_flags)
            } else {
                Err(error)
            }
        })
    }

    #[cfg(not(target_os = "linux"))]
    {
        open_with(libc::O_NOFOLLOW | libc::O_NONBLOCK)
    }
}

#[cfg(unix)]
fn open_directory_no_follow(path: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;

    let mut options = std::fs::OpenOptions::new();
    options
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW);
    options.open(path)
}

fn validate_single_entry_name(name: &OsStr) -> io::Result<()> {
    let bytes = name.as_encoded_bytes();
    if bytes.is_empty() || bytes == b"." || bytes == b".." || bytes.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "folder entry name must be a single path component",
        ));
    }
    if bytes.contains(&b'/') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "folder entry name must not contain path separators",
        ));
    }
    #[cfg(target_os = "windows")]
    if bytes.contains(&b'\\') || bytes.contains(&b':') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "folder entry name must not contain Windows separators or stream syntax",
        ));
    }
    Ok(())
}

#[cfg(unix)]
#[allow(unsafe_code)] // one audited handle-relative, no-follow folder-entry open
fn open_regular_at(directory: &std::fs::File, name: &OsStr) -> io::Result<std::fs::File> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;

    validate_single_entry_name(name)?;
    let name = CString::new(name.as_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "folder entry name contains an interior NUL",
        )
    })?;
    let open_with = |flags| {
        // SAFETY: `directory` owns a live directory descriptor, `name` is a
        // NUL-terminated single entry name from `read_dir`, and a successful
        // descriptor is transferred immediately into `File` ownership.
        let descriptor = unsafe { libc::openat(directory.as_raw_fd(), name.as_ptr(), flags) };
        if descriptor < 0 {
            Err(io::Error::last_os_error())
        } else {
            // SAFETY: `openat` returned a new owned descriptor on success.
            Ok(unsafe { std::fs::File::from_raw_fd(descriptor) })
        }
    };
    let base_flags = libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK;
    #[cfg(target_os = "linux")]
    {
        open_with(base_flags | libc::O_NOATIME).or_else(|error| {
            if error.kind() == io::ErrorKind::PermissionDenied {
                open_with(base_flags)
            } else {
                Err(error)
            }
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        open_with(base_flags)
    }
}

/// Open a regular file without following a final symlink or reparse point.
pub(crate) fn open_regular_file_no_follow(path: &Path) -> io::Result<std::fs::File> {
    let entry = std::fs::symlink_metadata(path)?;
    if !metadata_is_markable_regular(&entry) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path must be an ordinary regular file",
        ));
    }
    let file = open_regular_no_follow(path)?;
    let opened = file.metadata()?;
    if !metadata_is_markable_regular(&opened) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path changed from a regular file while opening",
        ));
    }
    Ok(file)
}

/// Build the per-user configuration file path for a persisted preference.
///
/// Only absolute `APPDATA`, `XDG_CONFIG_HOME`, and `HOME` values are accepted
/// so relative environment paths cannot redirect reads or writes into the
/// current working directory.
#[must_use]
pub(crate) fn config_file_path(file_name: &str) -> Option<PathBuf> {
    if !matches!(file_name, "appearance" | "folder-sort" | "language") {
        return None;
    }
    #[cfg(target_os = "windows")]
    {
        return std::env::var_os("APPDATA")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .map(|path| path.join("viewr").join(file_name));
    }
    #[cfg(target_os = "macos")]
    {
        return std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .map(|path| {
                path.join("Library")
                    .join("Application Support")
                    .join("viewr")
                    .join(file_name)
            });
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(path) = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
        {
            return Some(path.join("viewr").join(file_name));
        }
        return std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .map(|path| path.join(".config").join("viewr").join(file_name));
    }
    #[allow(unreachable_code)]
    None
}

/// Error returned by Windows handle-bound replacement with backup.
#[cfg(target_os = "windows")]
#[derive(Debug)]
pub(crate) enum ReplaceWithBackupError {
    /// Target changed or became a non-regular entry before anything moved.
    SourceChanged,
    /// Underlying OS error during open or rename.
    Io(io::Error),
}

/// Error returned by Windows handle-bound identity-checked deletion.
#[cfg(target_os = "windows")]
#[derive(Debug)]
pub(crate) enum HandleDeleteError {
    Missing,
    Changed,
    Unsupported,
    OperationFailed(io::Error),
}

/// Error returned by Windows handle-bound identity-checked rename.
#[cfg(target_os = "windows")]
#[derive(Debug)]
pub(crate) enum HandleRenameError {
    IdentityMismatch,
    UnsupportedTarget,
    Io(io::Error),
}

#[cfg(target_os = "windows")]
fn open_delete_no_follow(path: &Path) -> io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, SYNCHRONIZE,
    };

    std::fs::OpenOptions::new()
        .access_mode(DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(target_os = "windows")]
fn is_file_info_ex_unsupported(error: &io::Error) -> bool {
    use windows_sys::Win32::Foundation::{ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED};

    matches!(
        error
            .raw_os_error()
            .and_then(|code| u32::try_from(code).ok()),
        Some(ERROR_INVALID_FUNCTION | ERROR_NOT_SUPPORTED)
    )
}

#[cfg(target_os = "windows")]
enum HandleRenameAttemptError {
    /// Volume does not support `FileRenameInfoEx` (non-NTFS such as FAT32/exFAT)
    /// and handle-bound `FileRenameInfo` also failed.
    NonNtfsFallback { error: io::Error },
    /// Standard OS error (including NTFS `ERROR_INVALID_PARAMETER`, which must
    /// never downgrade to symlink-following `ReplaceFileW`).
    Io(io::Error),
}

/// Rename an already-open Windows handle without re-resolving its source path.
///
/// Prefers `FileRenameInfoEx` with `FILE_RENAME_FLAG_POSIX_SEMANTICS`, which
/// works while another handle retains `FILE_SHARE_DELETE` and replaces a
/// reparse point entry itself when `replace_if_exists` is set. Falls back to
/// `FileRenameInfo` on non-NTFS volumes (FAT32/exFAT) using the same open handle.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)] // one audited handle-bound Windows rename boundary
fn rename_open_handle_no_follow(
    file: &std::fs::File,
    destination: &Path,
    replace_if_exists: bool,
) -> Result<(), HandleRenameAttemptError> {
    use std::mem::{offset_of, size_of};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_RENAME_INFO, FILE_RENAME_INFO_0, FileRenameInfo, FileRenameInfoEx,
        SetFileInformationByHandle,
    };

    const FILE_RENAME_FLAG_REPLACE_IF_EXISTS: u32 = 0x0000_0001;
    const FILE_RENAME_FLAG_POSIX_SEMANTICS: u32 = 0x0000_0002;

    let wide_target = destination.as_os_str().encode_wide().collect::<Vec<u16>>();
    if wide_target.is_empty() || wide_target.contains(&0) {
        return Err(HandleRenameAttemptError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            "target path is empty or contains an interior NUL",
        )));
    }
    let name_bytes = wide_target
        .len()
        .checked_mul(size_of::<u16>())
        .and_then(|bytes| u32::try_from(bytes).ok())
        .ok_or_else(|| {
            HandleRenameAttemptError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                "target path is too long",
            ))
        })?;
    let header_name_offset = offset_of!(FILE_RENAME_INFO, FileName);
    let total_bytes = header_name_offset
        .checked_add(usize::try_from(name_bytes).unwrap_or(usize::MAX))
        .and_then(|n| n.checked_add(size_of::<u16>()))
        .ok_or_else(|| {
            HandleRenameAttemptError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                "target path is too long",
            ))
        })?;
    let buffer_len = u32::try_from(total_bytes).map_err(|_| {
        HandleRenameAttemptError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            "target path is too long",
        ))
    })?;
    let word_count = total_bytes.div_ceil(size_of::<usize>());
    let mut aligned_buf = vec![0_usize; word_count];
    let info_ptr = aligned_buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    let flags = FILE_RENAME_FLAG_POSIX_SEMANTICS
        | if replace_if_exists {
            FILE_RENAME_FLAG_REPLACE_IF_EXISTS
        } else {
            0
        };
    // SAFETY: `aligned_buf` is `usize`-aligned (meeting `FILE_RENAME_INFO`'s
    // alignment) and has length >= `header_name_offset + name_bytes + 2`.
    // `SetFileInformationByHandle` reads `buffer_len` bytes synchronously while
    // `file` and `aligned_buf` remain alive.
    let succeeded = unsafe {
        (*info_ptr).Anonymous = FILE_RENAME_INFO_0 { Flags: flags };
        (*info_ptr).RootDirectory = std::ptr::null_mut();
        (*info_ptr).FileNameLength = name_bytes;
        let dest_name = std::ptr::addr_of_mut!((*info_ptr).FileName).cast::<u16>();
        std::ptr::copy_nonoverlapping(wide_target.as_ptr(), dest_name, wide_target.len());
        *dest_name.add(wide_target.len()) = 0;

        SetFileInformationByHandle(
            file.as_raw_handle() as HANDLE,
            FileRenameInfoEx,
            aligned_buf.as_ptr().cast(),
            buffer_len,
        )
    };
    if succeeded != 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if is_file_info_ex_unsupported(&error) {
        // SAFETY: Same buffer and open handle; zero all 4 bytes of the union
        // first so `ReplaceIfExists` leaves no uninitialized padding bytes.
        let fallback_ok = unsafe {
            (*info_ptr).Anonymous = FILE_RENAME_INFO_0 { Flags: 0 };
            (*info_ptr).Anonymous.ReplaceIfExists = u8::from(replace_if_exists);
            SetFileInformationByHandle(
                file.as_raw_handle() as HANDLE,
                FileRenameInfo,
                aligned_buf.as_ptr().cast(),
                buffer_len,
            )
        };
        if fallback_ok != 0 {
            return Ok(());
        }
        return Err(HandleRenameAttemptError::NonNtfsFallback {
            error: io::Error::last_os_error(),
        });
    }
    Err(HandleRenameAttemptError::Io(error))
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)] // one audited handle-bound Windows deletion boundary
fn delete_open_handle(file: &std::fs::File) -> io::Result<()> {
    use std::mem::size_of;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO,
        FILE_DISPOSITION_INFO_EX, FileDispositionInfo, FileDispositionInfoEx,
        SetFileInformationByHandle,
    };

    let info_ex = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    };
    // SAFETY: `file` is a valid handle opened with `DELETE` access, and
    // `info_ex` is a properly aligned `FILE_DISPOSITION_INFO_EX` read synchronously.
    let succeeded = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle() as HANDLE,
            FileDispositionInfoEx,
            (&raw const info_ex).cast(),
            u32::try_from(size_of::<FILE_DISPOSITION_INFO_EX>()).unwrap_or(4),
        )
    };
    if succeeded != 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if is_file_info_ex_unsupported(&error) {
        let info = FILE_DISPOSITION_INFO { DeleteFile: 1 };
        // SAFETY: Same valid handle; `FILE_DISPOSITION_INFO` is the documented
        // non-NTFS fallback for marking an open handle for deletion.
        let fallback_ok = unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle() as HANDLE,
                FileDispositionInfo,
                (&raw const info).cast(),
                u32::try_from(size_of::<FILE_DISPOSITION_INFO>()).unwrap_or(1),
            )
        };
        if fallback_ok != 0 {
            return Ok(());
        }
        return Err(io::Error::last_os_error());
    }
    Err(error)
}

/// Atomically replace an existing Windows file without following a symlink
/// swapped into `target`.
///
/// Uses `SetFileInformationByHandle(FileRenameInfoEx)` with
/// `FILE_RENAME_FLAG_REPLACE_IF_EXISTS | FILE_RENAME_FLAG_POSIX_SEMANTICS`,
/// which replaces a reparse point entry itself (never opening through a
/// symlink, unlike `ReplaceFileW`) and succeeds while the caller retains an
/// open `FILE_SHARE_DELETE` identity handle to `target`. On non-NTFS volumes
/// that do not support `FileRenameInfoEx` (FAT32/exFAT, which lack symlinks),
/// falls back to `ReplaceFileW` only after re-checking `target` is not a
/// reparse point.
#[cfg(target_os = "windows")]
pub(crate) fn replace_file_no_follow(target: &Path, replacement: &Path) -> io::Result<()> {
    let replacement_file = open_delete_no_follow(replacement)?;
    let result = rename_open_handle_no_follow(&replacement_file, target, true);
    drop(replacement_file);
    match result {
        Ok(()) => Ok(()),
        Err(HandleRenameAttemptError::NonNtfsFallback { error }) => {
            if std::fs::symlink_metadata(target)
                .is_ok_and(|meta| metadata_is_markable_regular(&meta))
            {
                replace_file(target, replacement, None)
            } else {
                Err(error)
            }
        }
        Err(HandleRenameAttemptError::Io(error)) => Err(error),
    }
}

/// Replace an existing Windows file while retaining a backup at `backup`,
/// binding every rename to non-following open handles checked against
/// `expected_source`.
///
/// Unlike `ReplaceFileW`, this never follows a symlink swapped into `target`
/// and never overwrites an existing entry at `backup`.
#[cfg(target_os = "windows")]
pub(crate) fn replace_file_no_follow_with_backup(
    target: &Path,
    replacement: &Path,
    backup: &Path,
    expected_source: &ImageSource,
) -> Result<(), ReplaceWithBackupError> {
    let target_file = open_delete_no_follow(target).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            ReplaceWithBackupError::SourceChanged
        } else {
            ReplaceWithBackupError::Io(error)
        }
    })?;
    let target_meta = target_file.metadata().map_err(ReplaceWithBackupError::Io)?;
    if !expected_source.matches_opened_identity_and_version(&target_file, &target_meta) {
        return Err(ReplaceWithBackupError::SourceChanged);
    }

    let replacement_file =
        open_delete_no_follow(replacement).map_err(ReplaceWithBackupError::Io)?;
    let replacement_meta = replacement_file
        .metadata()
        .map_err(ReplaceWithBackupError::Io)?;
    if !metadata_is_markable_regular(&replacement_meta) {
        return Err(ReplaceWithBackupError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            "replacement candidate is not a regular file",
        )));
    }

    if let Err(attempt_error) = rename_open_handle_no_follow(&target_file, backup, false) {
        drop(replacement_file);
        drop(target_file);
        return match attempt_error {
            HandleRenameAttemptError::NonNtfsFallback { error } => {
                let backup_is_vacant = std::fs::symlink_metadata(backup)
                    .is_err_and(|err| err.kind() == io::ErrorKind::NotFound);
                if backup_is_vacant && expected_source.same_object_at_path(target) {
                    replace_file(target, replacement, Some(backup))
                        .map_err(ReplaceWithBackupError::Io)
                } else {
                    Err(ReplaceWithBackupError::Io(error))
                }
            }
            HandleRenameAttemptError::Io(error) => Err(ReplaceWithBackupError::Io(error)),
        };
    }

    if let Err(attempt_error) = rename_open_handle_no_follow(&replacement_file, target, false) {
        // Move our still-open original handle back to `target` before returning.
        let _ = rename_open_handle_no_follow(&target_file, target, false);
        let error = match attempt_error {
            HandleRenameAttemptError::NonNtfsFallback { error }
            | HandleRenameAttemptError::Io(error) => error,
        };
        return Err(ReplaceWithBackupError::Io(error));
    }

    Ok(())
}

/// Rename a regular Windows file only if its no-follow open handle matches
/// `expected`'s native object identity. Never overwrites an existing destination.
#[cfg(target_os = "windows")]
pub(crate) fn rename_regular_file_if_same_object(
    source_path: &Path,
    destination: &Path,
    expected: &ImageSource,
) -> Result<(), HandleRenameError> {
    let file = open_delete_no_follow(source_path).map_err(HandleRenameError::Io)?;
    let metadata = file.metadata().map_err(HandleRenameError::Io)?;
    if !metadata_is_markable_regular(&metadata) {
        return Err(HandleRenameError::UnsupportedTarget);
    }
    if !expected.matches_opened_identity(&file, &metadata) {
        return Err(HandleRenameError::IdentityMismatch);
    }
    rename_open_handle_no_follow(&file, destination, false).map_err(|err| match err {
        HandleRenameAttemptError::NonNtfsFallback { error }
        | HandleRenameAttemptError::Io(error) => HandleRenameError::Io(error),
    })
}

/// Delete a regular Windows file through its own no-follow open handle only
/// after verifying its object identity (and optionally version) matches `expected`.
#[cfg(target_os = "windows")]
pub(crate) fn delete_regular_file_if_same_object(
    path: &Path,
    expected: &ImageSource,
    require_version: bool,
) -> Result<(), HandleDeleteError> {
    let file = open_delete_no_follow(path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            HandleDeleteError::Missing
        } else {
            HandleDeleteError::OperationFailed(error)
        }
    })?;
    let metadata = file
        .metadata()
        .map_err(HandleDeleteError::OperationFailed)?;
    if !metadata_is_markable_regular(&metadata) {
        return Err(HandleDeleteError::Unsupported);
    }
    let matched = if require_version {
        expected.matches_opened_identity_and_version(&file, &metadata)
    } else {
        expected.matches_opened_identity(&file, &metadata)
    };
    if !matched {
        return Err(HandleDeleteError::Changed);
    }
    delete_open_handle(&file).map_err(HandleDeleteError::OperationFailed)
}

/// Atomically replace an existing Windows file, optionally retaining a backup.
///
/// Retained strictly as a private fallback inside `fs.rs` for non-NTFS volumes
/// (FAT32/exFAT) that lack reparse points and `FileRenameInfoEx`.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)] // one audited failure-atomic Windows replacement boundary
fn replace_file(target: &Path, replacement: &Path, backup: Option<&Path>) -> io::Result<()> {
    use std::iter;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;

    let target = target
        .as_os_str()
        .encode_wide()
        .chain(iter::once(0))
        .collect::<Vec<_>>();
    let replacement = replacement
        .as_os_str()
        .encode_wide()
        .chain(iter::once(0))
        .collect::<Vec<_>>();
    let backup = backup.map(|path| {
        path.as_os_str()
            .encode_wide()
            .chain(iter::once(0))
            .collect::<Vec<_>>()
    });
    let backup_pointer = backup.as_ref().map_or(std::ptr::null(), Vec::as_ptr);
    // SAFETY: All three paths are stable, NUL-terminated UTF-16 buffers for the
    // duration of the call. Flags are zero, and no reserved pointers are used.
    let succeeded = unsafe {
        ReplaceFileW(
            target.as_ptr(),
            replacement.as_ptr(),
            backup_pointer,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if succeeded == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(target_os = "windows")]
fn open_timestamp_no_follow(path: &Path) -> io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES,
    };

    let mut options = std::fs::OpenOptions::new();
    options
        .access_mode(FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    options.open(path)
}

#[cfg(target_os = "windows")]
fn open_regular_no_follow(path: &Path) -> io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    let mut options = std::fs::OpenOptions::new();
    options
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    options.open(path)
}

#[cfg(target_os = "windows")]
fn open_directory_no_follow(path: &Path) -> io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    let mut options = std::fs::OpenOptions::new();
    options
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
    options.open(path)
}

/// Query only the Recycle Bin of a local drive whose volume GUID also
/// names both the retained file and the original parent. This rejects
/// nested mounts, drive remaps and providers without a stable volume name.
/// None means no supported volume could be established.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)] // read-only volume and Recycle Bin queries
pub(crate) fn windows_recycle_bin_status(path: &Path, source: &ImageSource) -> Option<i32> {
    use std::os::windows::io::AsRawHandle;
    use std::path::{Component, Prefix};
    use windows_sys::Win32::Storage::FileSystem::{
        GetDriveTypeW, GetFinalPathNameByHandleW, GetVolumeNameForVolumeMountPointW,
        VOLUME_NAME_GUID,
    };
    use windows_sys::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};

    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return None;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return None;
    };
    if components.next() != Some(Component::RootDir) {
        return None;
    }
    let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: root is a terminated drive root for the duration of each call.
    let drive = unsafe { GetDriveTypeW(root.as_ptr()) };
    if !matches!(drive, DRIVE_FIXED | DRIVE_REMOVABLE) {
        return None;
    }
    let mut volume = [0_u16; 64];
    // SAFETY: volume is writable for the supplied count of UTF-16 units.
    if unsafe {
        GetVolumeNameForVolumeMountPointW(root.as_ptr(), volume.as_mut_ptr(), volume.len() as u32)
    } == 0
    {
        return None;
    }
    let volume = &volume[..volume.iter().position(|&v| v == 0)?];
    if volume.last() != Some(&u16::from(b'\\')) {
        return None;
    }
    let parent = DirectorySource::open(path.parent()?).ok()?;
    for file in [&source.file, &parent.file] {
        let mut name = vec![0_u16; 32_768];
        // SAFETY: file owns a live handle and name is writable for the
        // supplied UTF-16 capacity. A short buffer fails closed below.
        let len = unsafe {
            GetFinalPathNameByHandleW(
                file.as_raw_handle(),
                name.as_mut_ptr(),
                name.len() as u32,
                VOLUME_NAME_GUID,
            )
        } as usize;
        if len >= name.len() || !name[..len].starts_with(volume) {
            return None;
        }
    }
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        i64Size: 0,
        i64NumItems: 0,
    };
    // SAFETY: root remains terminated and info is initialized, writable
    // and sized for the target architecture. Neither pointer escapes.
    Some(unsafe { SHQueryRecycleBinW(root.as_ptr(), &raw mut info) })
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)] // queries one documented u32 case-sensitivity flag on an open directory handle
fn directory_is_case_sensitive(directory: &std::fs::File) -> bool {
    use std::mem::size_of;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Storage::FileSystem::{
        FileCaseSensitiveInfo, GetFileInformationByHandleEx,
    };

    const FILE_CS_FLAG_CASE_SENSITIVE_DIR: u32 = 0x0000_0001;
    let mut flags: u32 = 0;
    // SAFETY: `directory` is an open directory handle and `flags` matches
    // `FILE_CASE_SENSITIVE_INFO` (one `u32` `Flags` field).
    let ok = unsafe {
        GetFileInformationByHandleEx(
            directory.as_raw_handle() as HANDLE,
            FileCaseSensitiveInfo,
            (&raw mut flags).cast(),
            u32::try_from(size_of::<u32>()).unwrap_or(4),
        )
    };
    ok != 0 && (flags & FILE_CS_FLAG_CASE_SENSITIVE_DIR) != 0
}

#[cfg(target_os = "windows")]
fn open_regular_at(directory: &std::fs::File, name: &OsStr) -> io::Result<std::fs::File> {
    open_entry_at(directory, name, EntryAccess::Metadata)
}

/// Open an automatically selected profile one component at a time. Each
/// checked directory handle anchors the next lookup even if a parent moves.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)] // read-only drive type check before automatic profile lookup
pub(crate) fn open_local_display_profile(path: &Path) -> Option<std::fs::File> {
    use std::path::{Component, Prefix};
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;

    const DRIVE_FIXED: u32 = 3;
    let mut components = path.components();
    let Component::Prefix(prefix) = components.next()? else {
        return None;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return None;
    };
    if components.next()? != Component::RootDir {
        return None;
    }
    let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: root is a live NUL-terminated UTF-16 drive root.
    if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
        return None;
    }
    let Component::Normal(file_name) = components.next_back()? else {
        return None;
    };
    let mut root_path = PathBuf::from(prefix.as_os_str());
    root_path.push(r"\");
    let mut dir = open_directory_no_follow(&root_path).ok()?;
    for component in components {
        let Component::Normal(name) = component else {
            return None;
        };
        dir = open_entry_at(&dir, name, EntryAccess::Directory).ok()?;
        if !metadata_is_plain_directory(&dir.metadata().ok()?) {
            return None;
        }
    }
    let file = open_entry_at(&dir, file_name, EntryAccess::Read).ok()?;
    metadata_is_markable_regular(&file.metadata().ok()?).then_some(file)
}

#[cfg(target_os = "windows")]
#[derive(Clone, Copy)]
enum EntryAccess {
    Metadata,
    Directory,
    Read,
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)] // one audited handle-relative, no-follow folder-entry open
fn open_entry_at(
    directory: &std::fs::File,
    name: &OsStr,
    access: EntryAccess,
) -> io::Result<std::fs::File> {
    use std::mem::{MaybeUninit, size_of};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
    use windows_sys::Wdk::Storage::FileSystem::{
        FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_REPARSE_POINT,
        FILE_SYNCHRONOUS_IO_NONALERT, NtCreateFile,
    };
    use windows_sys::Win32::Foundation::{HANDLE, RtlNtStatusToDosError, UNICODE_STRING};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_NORMAL, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, SYNCHRONIZE,
    };
    use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

    let (rights, kind) = match access {
        EntryAccess::Metadata => (0, FILE_NON_DIRECTORY_FILE),
        EntryAccess::Directory => (FILE_TRAVERSE, FILE_DIRECTORY_FILE),
        EntryAccess::Read => (FILE_READ_DATA, FILE_NON_DIRECTORY_FILE),
    };
    validate_single_entry_name(name)?;
    let mut name = name.encode_wide().collect::<Vec<_>>();
    let byte_length = name
        .len()
        .checked_mul(size_of::<u16>())
        .and_then(|length| u16::try_from(length).ok())
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "folder entry name is too long")
        })?;
    let unicode_name = UNICODE_STRING {
        Length: byte_length,
        MaximumLength: byte_length,
        Buffer: name.as_mut_ptr(),
    };
    let obj_attributes = if directory_is_case_sensitive(directory) {
        0
    } else {
        0x40
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: u32::try_from(size_of::<OBJECT_ATTRIBUTES>())
            .map_err(|_| io::Error::other("object attribute structure is too large"))?,
        RootDirectory: directory.as_raw_handle() as HANDLE,
        ObjectName: &raw const unicode_name,
        Attributes: obj_attributes,
        SecurityDescriptor: std::ptr::null(),
        SecurityQualityOfService: std::ptr::null(),
    };
    let mut handle: HANDLE = std::ptr::null_mut();
    let mut status_block = MaybeUninit::<IO_STATUS_BLOCK>::zeroed();
    // SAFETY: The directory handle, UTF-16 name, object attributes, output
    // handle, and status storage remain valid for the synchronous call. The
    // root handle scopes resolution to the enumerated directory object, and
    // the create options require the selected entry kind and never follow reparse points.
    let status = unsafe {
        NtCreateFile(
            &raw mut handle,
            rights | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
            &raw const attributes,
            status_block.as_mut_ptr(),
            std::ptr::null(),
            FILE_ATTRIBUTE_NORMAL,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            FILE_OPEN,
            kind | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            std::ptr::null(),
            0,
        )
    };
    if status < 0 {
        // SAFETY: Converting an NTSTATUS returned by `NtCreateFile` is a pure
        // platform error-code translation.
        let code = unsafe { RtlNtStatusToDosError(status) };
        return Err(io::Error::from_raw_os_error(
            i32::try_from(code).unwrap_or(i32::MAX),
        ));
    }
    if handle.is_null() {
        return Err(io::Error::other(
            "handle-relative folder entry open returned no handle",
        ));
    }
    // SAFETY: A successful `NtCreateFile` returned a new owned file handle.
    Ok(unsafe { std::fs::File::from_raw_handle(handle) })
}

#[cfg(unix)]
#[allow(
    clippy::unnecessary_wraps,
    reason = "shared platform identity boundary is fallible on Windows and callers handle one Result contract"
)]
fn file_identity(_file: &std::fs::File, metadata: &std::fs::Metadata) -> io::Result<FileIdentity> {
    use std::os::unix::fs::MetadataExt;

    Ok(FileIdentity {
        device: metadata.dev(),
        inode: metadata.ino(),
    })
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)] // one audited read-only Win32 file-identity query with feature detection
fn file_identity_probe(file: &std::fs::File) -> io::Result<(FileIdentity, bool)> {
    use std::mem::{MaybeUninit, size_of};
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ID_INFO, FileIdInfo, GetFileInformationByHandleEx,
    };

    let mut info = MaybeUninit::<FILE_ID_INFO>::uninit();
    let size = u32::try_from(size_of::<FILE_ID_INFO>())
        .map_err(|_| io::Error::other("file identity structure is too large"))?;
    // SAFETY: `file` owns a valid handle for the duration of the call. `info`
    // points to writable storage of exactly `size` bytes, and the API does not
    // retain either pointer.
    let succeeded = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if succeeded != 0 {
        // SAFETY: A successful call initialized the complete FILE_ID_INFO buffer.
        let info = unsafe { info.assume_init() };
        if info.FileId.Identifier != [0u8; 16] {
            return Ok((
                FileIdentity {
                    volume: info.VolumeSerialNumber,
                    file_id: info.FileId.Identifier,
                },
                true,
            ));
        }
    }

    // Fallback for SMB shares, NAS volumes (Samba, TrueNAS, Synology, QNAP), and non-NTFS
    // filesystems where FileIdInfo returns ERROR_INVALID_PARAMETER (87) or ERROR_NOT_SUPPORTED (50).
    let identity = file_identity_by_handle(file)?;
    Ok((identity, false))
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)] // one audited read-only Win32 file-identity fallback query
fn file_identity_by_handle(file: &std::fs::File) -> io::Result<FileIdentity> {
    use std::mem::MaybeUninit;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };

    let mut by_handle = MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // SAFETY: `file` owns a valid handle. `by_handle` points to writable storage of
    // exactly size_of::<BY_HANDLE_FILE_INFORMATION>() bytes.
    let succeeded =
        unsafe { GetFileInformationByHandle(file.as_raw_handle(), by_handle.as_mut_ptr()) };
    if succeeded != 0 {
        // SAFETY: A successful call initialized the complete BY_HANDLE_FILE_INFORMATION buffer.
        let info = unsafe { by_handle.assume_init() };
        let mut file_id = [0u8; 16];
        file_id[..4].copy_from_slice(&info.nFileIndexHigh.to_ne_bytes());
        file_id[4..8].copy_from_slice(&info.nFileIndexLow.to_ne_bytes());
        if file_id == [0u8; 16] {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "filesystem returned zero file id",
            ));
        }
        return Ok(FileIdentity {
            volume: u64::from(info.dwVolumeSerialNumber),
            file_id,
        });
    }

    Err(io::Error::last_os_error())
}

#[cfg(target_os = "windows")]
fn file_identity(file: &std::fs::File, _metadata: &std::fs::Metadata) -> io::Result<FileIdentity> {
    file_identity_probe(file).map(|(identity, _)| identity)
}

#[cfg(unix)]
#[allow(
    clippy::unnecessary_wraps,
    reason = "shared platform version boundary is fallible on Windows and callers handle one Result contract"
)]
fn file_version(_file: &std::fs::File, metadata: &std::fs::Metadata) -> io::Result<FileVersion> {
    use std::os::unix::fs::MetadataExt;

    Ok(FileVersion {
        length: metadata.len(),
        modified_seconds: metadata.mtime(),
        modified_nanoseconds: metadata.mtime_nsec(),
        changed_seconds: metadata.ctime(),
        changed_nanoseconds: metadata.ctime_nsec(),
    })
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)] // one audited read-only Win32 file-version query
fn file_version(file: &std::fs::File, metadata: &std::fs::Metadata) -> io::Result<FileVersion> {
    use std::mem::{MaybeUninit, size_of};
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandle,
        GetFileInformationByHandleEx,
    };

    let mut info = MaybeUninit::<FILE_BASIC_INFO>::uninit();
    let size = u32::try_from(size_of::<FILE_BASIC_INFO>())
        .map_err(|_| io::Error::other("file version structure is too large"))?;
    // SAFETY: `file` owns a valid handle for the call. `info` provides exactly
    // `size` writable bytes, and the API retains no pointer.
    let succeeded = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileBasicInfo,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if succeeded != 0 {
        // SAFETY: A successful call initialized the complete FILE_BASIC_INFO value.
        let info = unsafe { info.assume_init() };
        return Ok(FileVersion {
            length: metadata.len(),
            last_write_time: info.LastWriteTime,
            change_time: info.ChangeTime,
        });
    }

    // Fallback for SMB shares and non-NTFS volumes where FileBasicInfo is unsupported.
    let mut by_handle = MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // SAFETY: `file` owns a valid handle. `by_handle` points to writable storage of
    // exactly size_of::<BY_HANDLE_FILE_INFORMATION>() bytes.
    let succeeded =
        unsafe { GetFileInformationByHandle(file.as_raw_handle(), by_handle.as_mut_ptr()) };
    if succeeded != 0 {
        // SAFETY: A successful call initialized the complete BY_HANDLE_FILE_INFORMATION buffer.
        let info = unsafe { by_handle.assume_init() };
        let last_write_time = (i64::from(info.ftLastWriteTime.dwHighDateTime) << 32)
            | i64::from(info.ftLastWriteTime.dwLowDateTime);
        let creation_time = (i64::from(info.ftCreationTime.dwHighDateTime) << 32)
            | i64::from(info.ftCreationTime.dwLowDateTime);
        return Ok(FileVersion {
            length: metadata.len(),
            last_write_time,
            change_time: creation_time,
        });
    }

    Err(io::Error::last_os_error())
}

#[cfg(test)]
fn sha256_file(file: &std::fs::File) -> io::Result<[u8; SHA256_BYTES]> {
    sha256_file_while(file, MAX_ACCEPTED_SOURCE_BYTES, || true)
}

trait WitnessDigest {
    fn absorb(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn finalize_digest(&mut self) -> io::Result<[u8; SHA256_BYTES]>;
}

#[cfg(target_os = "windows")]
impl WitnessDigest for Sha256Hash {
    fn absorb(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.update(bytes)
    }

    fn finalize_digest(&mut self) -> io::Result<[u8; SHA256_BYTES]> {
        self.finish()
    }
}

/// In-tree SHA-256 for platforms without the Windows CNG witness.
///
/// Linux change time can stay unchanged across a same-length rewrite that
/// lands inside one coarse timestamp tick. This digest closes that gap without
/// adding a hashing crate. It is a content witness, not a password hash.
#[cfg(any(test, not(target_os = "windows")))]
struct ContentSha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffered: usize,
    bytes: u64,
}

#[cfg(any(test, not(target_os = "windows")))]
impl ContentSha256 {
    fn new() -> Self {
        Self {
            state: [
                0x6a09_e667,
                0xbb67_ae85,
                0x3c6e_f372,
                0xa54f_f53a,
                0x510e_527f,
                0x9b05_688c,
                0x1f83_d9ab,
                0x5be0_cd19,
            ],
            buffer: [0; 64],
            buffered: 0,
            bytes: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        if self.buffered != 0 {
            let space = self.buffer.len() - self.buffered;
            let take = space.min(data.len());
            self.buffer[self.buffered..self.buffered + take].copy_from_slice(&data[..take]);
            self.buffered += take;
            data = &data[take..];
            if self.buffered == self.buffer.len() {
                compress_block(&mut self.state, &self.buffer);
                self.buffered = 0;
                self.bytes = self.bytes.saturating_add(64);
            }
        }
        let (blocks, remainder) = data.as_chunks::<64>();
        for block in blocks {
            compress_block(&mut self.state, block);
            self.bytes = self.bytes.saturating_add(64);
        }
        if !remainder.is_empty() {
            self.buffer[..remainder.len()].copy_from_slice(remainder);
            self.buffered = remainder.len();
        }
    }

    fn finish(&mut self) -> [u8; SHA256_BYTES] {
        let total_bytes = self
            .bytes
            .saturating_add(u64::try_from(self.buffered).unwrap_or(0));
        let bit_len = total_bytes.saturating_mul(8);
        self.buffer[self.buffered] = 0x80;
        self.buffered += 1;
        if self.buffered > 56 {
            self.buffer[self.buffered..].fill(0);
            compress_block(&mut self.state, &self.buffer);
            self.buffer.fill(0);
        } else {
            self.buffer[self.buffered..].fill(0);
        }
        self.buffer[56..].copy_from_slice(&bit_len.to_be_bytes());
        compress_block(&mut self.state, &self.buffer);
        let mut digest = [0_u8; SHA256_BYTES];
        for (index, word) in self.state.iter().enumerate() {
            let start = index * 4;
            digest[start..start + 4].copy_from_slice(&word.to_be_bytes());
        }
        digest
    }
}

#[cfg(any(test, not(target_os = "windows")))]
#[allow(clippy::unreadable_literal)]
const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

#[cfg(any(test, not(target_os = "windows")))]
fn compress_block(state: &mut [u32; 8], block: &[u8; 64]) {
    #[cfg(all(target_arch = "x86_64", not(target_os = "windows")))]
    {
        static HAS_X86_SHA: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *HAS_X86_SHA.get_or_init(|| {
            std::arch::is_x86_feature_detected!("sha")
                && std::arch::is_x86_feature_detected!("sse4.1")
                && std::arch::is_x86_feature_detected!("ssse3")
        }) {
            // SAFETY: Runtime feature detection above confirmed SHA, SSE4.1,
            // and SSSE3 support before invoking the target-feature function.
            #[allow(unsafe_code)] // invokes SHA-NI block compression after CPU feature detection
            unsafe {
                compress_block_x86_sha(state, block);
            }
            return;
        }
    }
    #[cfg(all(target_arch = "aarch64", not(target_os = "windows")))]
    {
        static HAS_AARCH64_SHA2: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *HAS_AARCH64_SHA2.get_or_init(|| std::arch::is_aarch64_feature_detected!("sha2")) {
            // SAFETY: Runtime feature detection above confirmed Armv8 SHA-2
            // support before invoking the target-feature function.
            #[allow(unsafe_code)] // invokes Armv8 SHA-2 compression after CPU feature detection
            unsafe {
                compress_block_aarch64_sha2(state, block);
            }
            return;
        }
    }
    compress_block_scalar(state, block);
}

#[cfg(all(target_arch = "x86_64", not(target_os = "windows")))]
#[target_feature(enable = "sha,sse4.1,ssse3")]
fn compress_block_x86_sha(state: &mut [u32; 8], block: &[u8; 64]) {
    use std::arch::x86_64::{
        _mm_add_epi32, _mm_alignr_epi8, _mm_extract_epi32, _mm_set_epi32, _mm_sha256msg1_epu32,
        _mm_sha256msg2_epu32, _mm_sha256rnds2_epu32, _mm_shuffle_epi32,
    };

    let load_be = |start: usize| {
        let word = |offset: usize| {
            u32::from_be_bytes([
                block[offset],
                block[offset + 1],
                block[offset + 2],
                block[offset + 3],
            ])
            .cast_signed()
        };
        _mm_set_epi32(
            word(start + 12),
            word(start + 8),
            word(start + 4),
            word(start),
        )
    };
    let k_vec = |start: usize| {
        _mm_set_epi32(
            SHA256_K[start + 3].cast_signed(),
            SHA256_K[start + 2].cast_signed(),
            SHA256_K[start + 1].cast_signed(),
            SHA256_K[start].cast_signed(),
        )
    };

    let mut state0 = _mm_set_epi32(
        state[0].cast_signed(),
        state[1].cast_signed(),
        state[4].cast_signed(),
        state[5].cast_signed(),
    );
    let mut state1 = _mm_set_epi32(
        state[2].cast_signed(),
        state[3].cast_signed(),
        state[6].cast_signed(),
        state[7].cast_signed(),
    );

    let mut w0 = load_be(0);
    let mut w1 = load_be(16);
    let mut w2 = load_be(32);
    let mut w3 = load_be(48);

    macro_rules! four_rounds {
        ($msg:expr, $k_start:expr) => {{
            let wk = _mm_add_epi32($msg, k_vec($k_start));
            state1 = _mm_sha256rnds2_epu32(state1, state0, wk);
            let wk_hi = _mm_shuffle_epi32(wk, 0x0E);
            state0 = _mm_sha256rnds2_epu32(state0, state1, wk_hi);
        }};
    }

    for group in 0..16 {
        let current = match group % 4 {
            0 => w0,
            1 => w1,
            2 => w2,
            _ => w3,
        };
        four_rounds!(current, group * 4);
        if group < 12 {
            let (m0, m1, m2, m3) = match group % 4 {
                0 => (w0, w1, w2, w3),
                1 => (w1, w2, w3, w0),
                2 => (w2, w3, w0, w1),
                _ => (w3, w0, w1, w2),
            };
            let t = _mm_sha256msg1_epu32(m0, m1);
            let w9_12 = _mm_alignr_epi8(m3, m2, 4);
            let next = _mm_sha256msg2_epu32(_mm_add_epi32(t, w9_12), m3);
            match group % 4 {
                0 => w0 = next,
                1 => w1 = next,
                2 => w2 = next,
                _ => w3 = next,
            }
        }
    }

    state[0] = state[0].wrapping_add(_mm_extract_epi32::<3>(state0).cast_unsigned());
    state[1] = state[1].wrapping_add(_mm_extract_epi32::<2>(state0).cast_unsigned());
    state[2] = state[2].wrapping_add(_mm_extract_epi32::<3>(state1).cast_unsigned());
    state[3] = state[3].wrapping_add(_mm_extract_epi32::<2>(state1).cast_unsigned());
    state[4] = state[4].wrapping_add(_mm_extract_epi32::<1>(state0).cast_unsigned());
    state[5] = state[5].wrapping_add(_mm_extract_epi32::<0>(state0).cast_unsigned());
    state[6] = state[6].wrapping_add(_mm_extract_epi32::<1>(state1).cast_unsigned());
    state[7] = state[7].wrapping_add(_mm_extract_epi32::<0>(state1).cast_unsigned());
}

#[cfg(all(target_arch = "aarch64", not(target_os = "windows")))]
#[target_feature(enable = "sha2")]
fn compress_block_aarch64_sha2(state: &mut [u32; 8], block: &[u8; 64]) {
    use std::arch::aarch64::{
        vaddq_u32, vdupq_n_u32, vgetq_lane_u32, vsetq_lane_u32, vsha256h2q_u32, vsha256hq_u32,
        vsha256su0q_u32, vsha256su1q_u32,
    };

    let pack = |words: [u32; 4]| {
        let v = vdupq_n_u32(0);
        let v = vsetq_lane_u32::<0>(words[0], v);
        let v = vsetq_lane_u32::<1>(words[1], v);
        let v = vsetq_lane_u32::<2>(words[2], v);
        vsetq_lane_u32::<3>(words[3], v)
    };
    let load_be = |start: usize| {
        let word = |offset: usize| {
            u32::from_be_bytes([
                block[offset],
                block[offset + 1],
                block[offset + 2],
                block[offset + 3],
            ])
        };
        pack([
            word(start),
            word(start + 4),
            word(start + 8),
            word(start + 12),
        ])
    };

    let mut abcd = pack([state[0], state[1], state[2], state[3]]);
    let mut efgh = pack([state[4], state[5], state[6], state[7]]);
    let mut w = [load_be(0), load_be(16), load_be(32), load_be(48)];

    for group in 0..16 {
        let k_start = group * 4;
        let k_vec = pack([
            SHA256_K[k_start],
            SHA256_K[k_start + 1],
            SHA256_K[k_start + 2],
            SHA256_K[k_start + 3],
        ]);
        let wk = vaddq_u32(w[group % 4], k_vec);
        let prev_abcd = abcd;
        abcd = vsha256hq_u32(prev_abcd, efgh, wk);
        efgh = vsha256h2q_u32(efgh, prev_abcd, wk);
        if group < 12 {
            let t = vsha256su0q_u32(w[group % 4], w[(group + 1) % 4]);
            w[group % 4] = vsha256su1q_u32(t, w[(group + 2) % 4], w[(group + 3) % 4]);
        }
    }

    state[0] = state[0].wrapping_add(vgetq_lane_u32::<0>(abcd));
    state[1] = state[1].wrapping_add(vgetq_lane_u32::<1>(abcd));
    state[2] = state[2].wrapping_add(vgetq_lane_u32::<2>(abcd));
    state[3] = state[3].wrapping_add(vgetq_lane_u32::<3>(abcd));
    state[4] = state[4].wrapping_add(vgetq_lane_u32::<0>(efgh));
    state[5] = state[5].wrapping_add(vgetq_lane_u32::<1>(efgh));
    state[6] = state[6].wrapping_add(vgetq_lane_u32::<2>(efgh));
    state[7] = state[7].wrapping_add(vgetq_lane_u32::<3>(efgh));
}

#[cfg(any(test, not(target_os = "windows")))]
#[allow(clippy::many_single_char_names)]
fn compress_block_scalar(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut schedule = [0_u32; 64];
    for (index, word) in schedule.iter_mut().enumerate().take(16) {
        let start = index * 4;
        let mut bytes = [0_u8; 4];
        bytes.copy_from_slice(&block[start..start + 4]);
        *word = u32::from_be_bytes(bytes);
    }
    for index in 16..64 {
        let s0 = schedule[index - 15].rotate_right(7)
            ^ schedule[index - 15].rotate_right(18)
            ^ (schedule[index - 15] >> 3);
        let s1 = schedule[index - 2].rotate_right(17)
            ^ schedule[index - 2].rotate_right(19)
            ^ (schedule[index - 2] >> 10);
        schedule[index] = schedule[index - 16]
            .wrapping_add(s0)
            .wrapping_add(schedule[index - 7])
            .wrapping_add(s1);
    }
    let mut a = state[0];
    let mut b = state[1];
    let mut c = state[2];
    let mut d = state[3];
    let mut e = state[4];
    let mut f = state[5];
    let mut g = state[6];
    let mut h = state[7];
    for index in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let choose = (e & f) ^ (!e & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(choose)
            .wrapping_add(SHA256_K[index])
            .wrapping_add(schedule[index]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let majority = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(majority);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }
    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

#[cfg(any(test, not(target_os = "windows")))]
impl WitnessDigest for ContentSha256 {
    fn absorb(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.update(bytes);
        Ok(())
    }

    fn finalize_digest(&mut self) -> io::Result<[u8; SHA256_BYTES]> {
        Ok(self.finish())
    }
}

#[cfg(test)]
thread_local! {
    static TEST_SHA256_PASS_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn reset_test_sha256_pass_count() {
    TEST_SHA256_PASS_COUNT.with(|count| count.set(0));
}

#[cfg(test)]
pub(crate) fn test_sha256_pass_count() -> usize {
    TEST_SHA256_PASS_COUNT.with(std::cell::Cell::get)
}

fn sha256_file_while(
    file: &std::fs::File,
    max_bytes: u64,
    mut keep_going: impl FnMut() -> bool,
) -> io::Result<[u8; SHA256_BYTES]> {
    #[cfg(test)]
    TEST_SHA256_PASS_COUNT.with(|count| count.set(count.get().saturating_add(1)));
    #[cfg(target_os = "windows")]
    {
        let algorithm = Sha256Algorithm::open()?;
        let hash = Sha256Hash::new(&algorithm)?;
        digest_witness(file, max_bytes, &mut keep_going, hash)
    }
    #[cfg(not(target_os = "windows"))]
    {
        digest_witness(file, max_bytes, &mut keep_going, ContentSha256::new())
    }
}

fn digest_witness(
    file: &std::fs::File,
    max_bytes: u64,
    keep_going: &mut impl FnMut() -> bool,
    mut hash: impl WitnessDigest,
) -> io::Result<[u8; SHA256_BYTES]> {
    ensure_source_work_current(keep_going)?;
    let declared_bytes = file.metadata()?.len();
    if declared_bytes > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "image source exceeds the content-witness limit",
        ));
    }
    let mut reader = file.try_clone()?;
    reader.seek(SeekFrom::Start(0))?;
    let digest = (|| {
        let mut buffer = vec![0_u8; CONTENT_WITNESS_CHUNK_BYTES];
        let mut remaining = declared_bytes;
        while remaining != 0 {
            ensure_source_work_current(keep_going)?;
            let buffer_bytes = u64::try_from(buffer.len()).unwrap_or(u64::MAX);
            let chunk = usize::try_from(remaining.min(buffer_bytes))
                .map_err(|_| io::Error::other("content-witness chunk is not representable"))?;
            let read = reader.read(&mut buffer[..chunk])?;
            ensure_source_work_current(keep_going)?;
            if read == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "image source shrank while its content witness was computed",
                ));
            }
            hash.absorb(&buffer[..read])?;
            let read = u64::try_from(read)
                .map_err(|_| io::Error::other("content-witness read is not representable"))?;
            remaining = remaining
                .checked_sub(read)
                .ok_or_else(|| io::Error::other("content-witness read exceeded its bound"))?;
        }
        ensure_source_work_current(keep_going)?;
        let mut extra = [0_u8; 1];
        if reader.read(&mut extra)? != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "image source grew while its content witness was computed",
            ));
        }
        ensure_source_work_current(keep_going)?;
        hash.finalize_digest()
    })();
    let rewind = reader.seek(SeekFrom::Start(0));
    match (digest, rewind) {
        (Err(error), _) | (Ok(_), Err(error)) => Err(error),
        (Ok(digest), Ok(_)) => Ok(digest),
    }
}

/// Incremental streaming SHA-256 hasher using the platform witness backend.
#[cfg(target_os = "windows")]
pub(crate) struct WitnessHasher {
    // Field order matters: `hash` must be dropped before `_algorithm`.
    hash: Sha256Hash,
    _algorithm: Sha256Algorithm,
}

#[cfg(target_os = "windows")]
impl WitnessHasher {
    pub(crate) fn new() -> io::Result<Self> {
        let algorithm = Sha256Algorithm::open()?;
        let hash = Sha256Hash::new(&algorithm)?;
        Ok(Self {
            hash,
            _algorithm: algorithm,
        })
    }

    pub(crate) fn update(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.hash.absorb(bytes)
    }

    pub(crate) fn finish(mut self) -> io::Result<[u8; SHA256_BYTES]> {
        self.hash.finalize_digest()
    }
}

/// Incremental streaming SHA-256 hasher using the platform witness backend.
#[cfg(not(target_os = "windows"))]
pub(crate) struct WitnessHasher(ContentSha256);

#[cfg(not(target_os = "windows"))]
impl WitnessHasher {
    #[allow(
        clippy::unnecessary_wraps,
        reason = "Windows CNG provider initialization is fallible and callers share one Result contract"
    )]
    pub(crate) fn new() -> io::Result<Self> {
        Ok(Self(ContentSha256::new()))
    }

    pub(crate) fn update(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.absorb(bytes)
    }

    pub(crate) fn finish(mut self) -> io::Result<[u8; SHA256_BYTES]> {
        self.0.finalize_digest()
    }
}

/// Hash a slice sequence with the platform's hardware-accelerated SHA-256 witness.
pub(crate) fn sha256_slices(slices: &[&[u8]]) -> io::Result<[u8; SHA256_BYTES]> {
    let mut hash = WitnessHasher::new()?;
    for slice in slices {
        hash.update(slice)?;
    }
    hash.finish()
}

fn sha256_ranges_while(
    file: &std::fs::File,
    ranges: &[(u64, u64)],
    expected_total_len: u64,
    mut keep_going: impl FnMut() -> bool,
) -> io::Result<[u8; SHA256_BYTES]> {
    #[cfg(target_os = "windows")]
    {
        let algorithm = Sha256Algorithm::open()?;
        let hash = Sha256Hash::new(&algorithm)?;
        digest_ranges_witness(file, ranges, expected_total_len, &mut keep_going, hash)
    }
    #[cfg(not(target_os = "windows"))]
    {
        digest_ranges_witness(
            file,
            ranges,
            expected_total_len,
            &mut keep_going,
            ContentSha256::new(),
        )
    }
}

fn digest_ranges_witness(
    file: &std::fs::File,
    ranges: &[(u64, u64)],
    expected_total_len: u64,
    keep_going: &mut impl FnMut() -> bool,
    mut hash: impl WitnessDigest,
) -> io::Result<[u8; SHA256_BYTES]> {
    ensure_source_work_current(keep_going)?;
    let declared_bytes = file.metadata()?.len();
    if declared_bytes > MAX_ACCEPTED_SOURCE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "image source exceeds the content-witness limit",
        ));
    }
    if declared_bytes != expected_total_len {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "image source length changed from the ranged content witness",
        ));
    }
    let mut reader = file.try_clone()?;
    let digest = (|| {
        let mut buffer = vec![0_u8; CONTENT_WITNESS_CHUNK_BYTES];
        for &(offset, len) in ranges {
            if offset
                .checked_add(len)
                .is_none_or(|end| end > declared_bytes)
            {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "ranged content witness exceeds current file size",
                ));
            }
            reader.seek(SeekFrom::Start(offset))?;
            let mut remaining = len;
            while remaining != 0 {
                ensure_source_work_current(keep_going)?;
                let buffer_bytes = u64::try_from(buffer.len()).unwrap_or(u64::MAX);
                let chunk = usize::try_from(remaining.min(buffer_bytes))
                    .map_err(|_| io::Error::other("content-witness chunk is not representable"))?;
                let read = reader.read(&mut buffer[..chunk])?;
                ensure_source_work_current(keep_going)?;
                if read == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "image source shrank while ranged content witness was computed",
                    ));
                }
                hash.absorb(&buffer[..read])?;
                let read_u64 = u64::try_from(read)
                    .map_err(|_| io::Error::other("content-witness read is not representable"))?;
                remaining = remaining
                    .checked_sub(read_u64)
                    .ok_or_else(|| io::Error::other("content-witness read exceeded its bound"))?;
            }
        }
        ensure_source_work_current(keep_going)?;
        hash.finalize_digest()
    })();
    let rewind = reader.seek(SeekFrom::Start(0));
    match (digest, rewind) {
        (Err(error), _) | (Ok(_), Err(error)) => Err(error),
        (Ok(digest), Ok(_)) => Ok(digest),
    }
}

fn ensure_source_work_current(keep_going: &mut impl FnMut() -> bool) -> io::Result<()> {
    if keep_going() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "image source work was superseded",
        ))
    }
}

/// File extensions decoded by the always-on pure-Rust core.
///
/// This is public so decode fuzzing and capability reporting consume the same
/// source of truth as folder navigation.
pub const CORE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff", "ico", "qoi", "tga", "ppm", "pgm",
    "pbm", "pnm", "hdr", "exr", "ff", "dds", "jxl", "svg",
];

/// Desktop MIME association for each always-on core extension.
///
/// Packaging checks derive their advertised MIME set from this table, keeping
/// Linux file associations tied to the decoder extension source of truth.
pub const CORE_MIME_ASSOCIATIONS: &[(&str, &str)] = &[
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("png", "image/png"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("bmp", "image/bmp"),
    ("tif", "image/tiff"),
    ("tiff", "image/tiff"),
    ("ico", "image/vnd.microsoft.icon"),
    ("qoi", "image/qoi"),
    ("tga", "image/x-tga"),
    ("ppm", "image/x-portable-pixmap"),
    ("pgm", "image/x-portable-graymap"),
    ("pbm", "image/x-portable-bitmap"),
    ("pnm", "image/x-portable-anymap"),
    ("hdr", "image/vnd.radiance"),
    ("exr", "image/x-exr"),
    ("ff", "image/x-farbfeld"),
    ("dds", "image/vnd.ms-dds"),
    ("jxl", "image/jxl"),
    ("svg", "image/svg+xml"),
];

/// Formats decoded only by the `viewr-decode` worker (C-backed or deferred).
/// Listed so folder navigation includes them. AVIF/HEIC success depends on a
/// co-located worker binary and its Cargo features. Camera RAW stays a
/// documented error through 1.0 (see `docs/FORMATS.md`).
const WORKER_EXTENSIONS: &[&str] = &[
    "avif", "heic", "heif", "cr2", "cr3", "nef", "arw", "dng", "rw2", "orf", "raf",
];

/// Iterate over every recognized image extension without maintaining a second
/// dialog-specific list.
pub fn supported_extensions() -> impl Iterator<Item = &'static str> {
    CORE_EXTENSIONS.iter().chain(WORKER_EXTENSIONS).copied()
}

/// Return `true` if `path` has an extension viewr knows about (core or worker).
///
/// `AppleDouble` sidecars are metadata files copied beside a photo. Their names
/// start with `._` and reuse the photo's extension, so extension alone would
/// put them in the folder between real images.
#[must_use]
pub fn is_supported_image(path: &Path) -> bool {
    if is_apple_double_sidecar(path) {
        return false;
    }
    extension_kind(path).is_some()
}

/// `._photo.jpg` is the `AppleDouble` record for `photo.jpg`, not a second image.
#[must_use]
pub(crate) fn is_apple_double_sidecar(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.as_encoded_bytes().starts_with(b"._"))
}

/// Return `true` if the file must be decoded in the isolated worker process.
#[must_use]
pub fn is_worker_format(path: &Path) -> bool {
    matches!(extension_kind(path), Some(ExtensionKind::Worker))
}

/// Return `true` if the file is a core pure-Rust format.
#[must_use]
pub fn is_core_format(path: &Path) -> bool {
    matches!(extension_kind(path), Some(ExtensionKind::Core))
}

/// Camera RAW extensions that stay in a folder.
///
/// Opening a folder does not start on one when another photo is present.
/// Supported extensions may still show an embedded baseline JPEG preview
/// once opened.
const DEFERRED_RAW_EXTENSIONS: &[&str] = &["cr2", "cr3", "nef", "arw", "dng", "rw2", "orf", "raf"];

/// Return `true` when the file is a deferred camera RAW photo.
///
/// These names stay in the folder so navigation can land on them. Opening a
/// folder does not start on one when a showable photo is also present.
#[must_use]
pub fn is_deferred_camera_raw(path: &Path) -> bool {
    raw_extension(path)
        .is_some_and(|extension| DEFERRED_RAW_EXTENSIONS.contains(&extension.as_str()))
}

/// Return `true` when opening this file may show an embedded baseline preview.
///
/// The preview is still not a sensor decode. Folder start keeps treating the
/// file as deferred because a RAW file with no usable preview cannot be shown.
#[must_use]
pub fn is_embedded_preview_candidate(path: &Path) -> bool {
    is_deferred_camera_raw(path)
}

fn raw_extension(path: &Path) -> Option<String> {
    if is_apple_double_sidecar(path) {
        return None;
    }
    let extension = path.extension().and_then(|value| value.to_str())?;
    Some(extension.to_ascii_lowercase())
}

/// Return whether a pathname is definitely absent without treating other
/// metadata failures or an unsupported entry kind as deletion.
#[must_use]
pub(crate) fn path_is_definitely_missing(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .is_err_and(|error| error_kind_is_definitely_missing(error.kind()))
}

const fn error_kind_is_definitely_missing(kind: io::ErrorKind) -> bool {
    matches!(kind, io::ErrorKind::NotFound)
}

/// Resolve a file path the same way the platform trash integration does.
///
/// Only the parent directory is canonicalized. The final component is kept
/// intact so a symlink itself remains the selected item rather than silently
/// changing the operation to its target.
///
/// # Errors
/// Returns an I/O error for an empty path, a filesystem root, an unavailable
/// current directory, or a parent directory that cannot be canonicalized.
pub fn canonical_file_path(path: &Path) -> io::Result<PathBuf> {
    if path.as_os_str().is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "path is empty"));
    }
    let target = if path.is_relative() {
        std::env::current_dir()?.join(path)
    } else {
        path.to_owned()
    };
    let parent = target.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "the filesystem root is not a file path",
        )
    })?;
    let canonical_parent = parent.canonicalize()?;
    let file_name = target
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    Ok(canonical_parent.join(file_name))
}

pub(crate) fn canonical_existing_file_path(path: &Path) -> io::Result<PathBuf> {
    let canonical = canonical_file_path(path)?;
    #[cfg(target_os = "windows")]
    {
        let parent = canonical.parent().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "path has no parent directory")
        })?;
        let requested = canonical
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
        Ok(parent.join(actual_windows_file_name(parent, requested)?))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(canonical)
    }
}

#[cfg(target_os = "windows")]
fn actual_windows_file_name(parent: &Path, requested: &OsStr) -> io::Result<OsString> {
    let mut exact_match = None;
    let mut folded_match = None;
    let mut folded_ambiguous = false;
    for entry in std::fs::read_dir(parent)? {
        let name = entry?.file_name();
        if name == requested {
            exact_match = Some(name);
        } else if windows_os_str_eq_ignore_case(&name, requested) {
            if folded_match.is_some() {
                folded_ambiguous = true;
            } else {
                folded_match = Some(name);
            }
        }
    }
    if let Some(name) = exact_match {
        return Ok(name);
    }
    if folded_ambiguous {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "multiple directory entries match the path casing",
        ));
    }
    Ok(folded_match.unwrap_or_else(|| requested.to_owned()))
}

/// Whether two catalog paths name the same file for selection and reconciliation.
///
/// Exact path equality always matches. Windows also accepts a case difference in
/// the full path, because a file dialog and `read_dir` can spell one file
/// differently. This does not walk the directory or open the file. On a
/// case-sensitive Windows directory, the first matching spelling wins.
#[must_use]
pub(crate) fn catalog_paths_match(left: &Path, right: &Path) -> bool {
    #[cfg(windows)]
    {
        left == right || windows_os_str_eq_ignore_case(left.as_os_str(), right.as_os_str())
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)] // one audited Win32 ordinal filename comparison
fn windows_os_str_eq_ignore_case(left: &OsStr, right: &OsStr) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};

    let left = left.encode_wide().collect::<Vec<_>>();
    let right = right.encode_wide().collect::<Vec<_>>();
    let (Ok(left_len), Ok(right_len)) = (i32::try_from(left.len()), i32::try_from(right.len()))
    else {
        return false;
    };
    // SAFETY: Both pointers reference initialized UTF-16 buffers for the exact
    // explicit lengths supplied. `CompareStringOrdinal` does not retain them.
    unsafe {
        CompareStringOrdinal(left.as_ptr(), left_len, right.as_ptr(), right_len, 1) == CSTR_EQUAL
    }
}

/// Read and naturally sort the supported regular files in `directory`.
///
/// A failure to open the directory is returned so sandboxed callers can ask
/// the user for explicit directory access. Entries that disappear or become
/// unreadable during the scan are skipped, which keeps one unrelated race from
/// invalidating an otherwise usable folder. Symlinks are excluded so automatic
/// browsing never follows an entry outside the selected directory; a directly
/// selected file retains the separate [`canonical_file_path`] behavior.
///
/// # Errors
/// Returns the filesystem error from opening `directory`.
pub fn scan_images(directory: &Path) -> io::Result<Vec<PathBuf>> {
    scan_images_with_limit(directory, MAX_FOLDER_IMAGES, MAX_FOLDER_PATH_BYTES, || true).map_err(
        |error| match error {
            ScanImagesError::Io(error) => error,
            ScanImagesError::Cancelled => {
                io::Error::new(io::ErrorKind::Interrupted, "folder scan was superseded")
            }
            ScanImagesError::LimitExceeded => {
                io::Error::new(io::ErrorKind::InvalidData, "folder image limit exceeded")
            }
            ScanImagesError::PathBudgetExceeded => io::Error::new(
                io::ErrorKind::InvalidData,
                "folder path-data safety limit exceeded",
            ),
            ScanImagesError::WorkerStopped => {
                io::Error::other("folder scan worker stopped unexpectedly")
            }
        },
    )
}

#[cfg(test)]
pub(crate) fn scan_images_while(
    directory: &Path,
    keep_going: impl FnMut() -> bool,
) -> Result<Vec<PathBuf>, ScanImagesError> {
    scan_images_with_limit(
        directory,
        MAX_FOLDER_IMAGES,
        MAX_FOLDER_PATH_BYTES,
        keep_going,
    )
}

#[cfg(test)]
pub(crate) fn scan_image_entries_while(
    directory: &Path,
    keep_going: impl FnMut() -> bool,
) -> Result<Vec<ScannedImage>, ScanImagesError> {
    scan_image_entries_sorted_while(directory, FolderSort::Name, keep_going)
}

pub(crate) fn scan_image_entries_sorted_while(
    directory: &Path,
    sort: FolderSort,
    keep_going: impl FnMut() -> bool,
) -> Result<Vec<ScannedImage>, ScanImagesError> {
    scan_image_entries_with_limit(
        directory,
        MAX_FOLDER_IMAGES,
        MAX_FOLDER_PATH_BYTES,
        sort,
        keep_going,
    )
}

fn scan_images_with_limit(
    directory: &Path,
    max_files: usize,
    max_path_bytes: usize,
    keep_going: impl FnMut() -> bool,
) -> Result<Vec<PathBuf>, ScanImagesError> {
    scan_image_entries_with_limit(
        directory,
        max_files,
        max_path_bytes,
        FolderSort::Name,
        keep_going,
    )
    .map(|entries| entries.into_iter().map(|entry| entry.path).collect())
}

fn scan_image_entries_with_limit(
    directory: &Path,
    max_files: usize,
    max_path_bytes: usize,
    sort: FolderSort,
    keep_going: impl FnMut() -> bool,
) -> Result<Vec<ScannedImage>, ScanImagesError> {
    scan_image_entries_sorted_with_hook(
        directory,
        max_files,
        max_path_bytes,
        sort,
        keep_going,
        || {},
    )
}

fn scan_image_entries_sorted_with_hook(
    directory: &Path,
    max_files: usize,
    max_path_bytes: usize,
    sort: FolderSort,
    mut keep_going: impl FnMut() -> bool,
    after_directory_open: impl FnOnce(),
) -> Result<Vec<ScannedImage>, ScanImagesError> {
    if !keep_going() {
        return Err(ScanImagesError::Cancelled);
    }
    let directory = directory.canonicalize().map_err(ScanImagesError::Io)?;
    let directory_source = DirectorySource::open(&directory).map_err(ScanImagesError::Io)?;
    after_directory_open();
    let entries = std::fs::read_dir(&directory).map_err(ScanImagesError::Io)?;
    if !directory_source.matches_path(&directory) {
        return Err(ScanImagesError::Io(io::Error::new(
            io::ErrorKind::InvalidData,
            "folder changed while its entries were opened",
        )));
    }
    let mut files = Vec::new();
    let mut path_bytes = 0_usize;
    for entry in entries {
        if !keep_going() {
            return Err(ScanImagesError::Cancelled);
        }
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        if !is_supported_image(&path) {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() {
            continue;
        }
        let Ok(provenance) = directory_source.scan_entry_provenance(&entry.file_name()) else {
            continue;
        };
        if files.len() == max_files {
            return Err(ScanImagesError::LimitExceeded);
        }
        path_bytes = path_bytes
            .checked_add(path.as_os_str().as_encoded_bytes().len())
            .filter(|bytes| *bytes <= max_path_bytes)
            .ok_or(ScanImagesError::PathBudgetExceeded)?;
        files.push(ScannedImage { path, provenance });
    }
    if !keep_going() {
        return Err(ScanImagesError::Cancelled);
    }
    let completed_sort = sort_while(&mut files, &mut keep_going, |a, b| {
        folder_entry_cmp(
            sort,
            &a.path,
            Some(a.provenance),
            &b.path,
            Some(b.provenance),
        )
    });
    if !completed_sort || !keep_going() {
        return Err(ScanImagesError::Cancelled);
    }
    Ok(files)
}

pub(crate) fn folder_entry_cmp(
    sort: FolderSort,
    left_path: &Path,
    left_provenance: Option<ScanProvenance>,
    right_path: &Path,
    right_provenance: Option<ScanProvenance>,
) -> Ordering {
    let by_name = || match (left_path.file_name(), right_path.file_name()) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(left), Some(right)) => {
            // Lossy text keeps human order for ordinary names. The original
            // name breaks a tie, including names that are not Unicode, so a
            // refresh does not follow directory enumeration order.
            let left_text = left.to_string_lossy();
            let right_text = right.to_string_lossy();
            natural_cmp(&left_text, &right_text).then_with(|| left.cmp(right))
        }
    };
    match sort {
        FolderSort::Name => by_name(),
        FolderSort::Latest => match (left_provenance, right_provenance) {
            (Some(left), Some(right)) => right.modified_cmp(left).then_with(by_name),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => by_name(),
        },
    }
}

fn sort_while<T>(
    values: &mut [T],
    keep_going: &mut impl FnMut() -> bool,
    mut compare: impl FnMut(&T, &T) -> Ordering,
) -> bool {
    let mut cancelled = false;
    values.sort_by(|left, right| {
        if cancelled || !keep_going() {
            cancelled = true;
            Ordering::Equal
        } else {
            compare(left, right)
        }
    });
    !cancelled
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExtensionKind {
    Core,
    Worker,
}

fn extension_kind(path: &Path) -> Option<ExtensionKind> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)?;
    if CORE_EXTENSIONS.contains(&ext.as_str()) {
        Some(ExtensionKind::Core)
    } else if WORKER_EXTENSIONS.contains(&ext.as_str()) {
        Some(ExtensionKind::Worker)
    } else {
        None
    }
}

/// Compare two file names the way a human reads them.
///
/// Runs of digits compare by numeric value, so `img2` orders before `img10`.
/// An equal value keeps the shorter run first, so `img2` also orders before
/// `img02`. Letters compare case-insensitively. Names that match under those
/// rules use byte order, so a folder refresh does not follow directory
/// enumeration order.
#[must_use]
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) => {
                if ca.is_ascii_digit() && cb.is_ascii_digit() {
                    let (left, left_len) = take_number(&mut ai);
                    let (right, right_len) = take_number(&mut bi);
                    match left.cmp(&right).then(left_len.cmp(&right_len)) {
                        Ordering::Equal => {}
                        non_eq => return non_eq,
                    }
                } else {
                    match ca.to_ascii_lowercase().cmp(&cb.to_ascii_lowercase()) {
                        Ordering::Equal => {
                            ai.next();
                            bi.next();
                        }
                        non_eq => return non_eq,
                    }
                }
            }
        }
    }
}

/// Consume a run of ASCII digits and return its value and width.
///
/// The value saturates instead of panicking on a run longer than `u64`. The
/// width still distinguishes a saturated run from a shorter one.
fn take_number(it: &mut Peekable<Chars>) -> (u64, u32) {
    let mut n: u64 = 0;
    let mut width: u32 = 0;
    while let Some(d) = it.peek().and_then(|c| c.to_digit(10)) {
        n = n.saturating_mul(10).saturating_add(u64::from(d));
        width = width.saturating_add(1);
        it.next();
    }
    (n, width)
}

/// Whether `name` is a Windows reserved DOS device name (`CON`, `PRN`, `AUX`,
/// `NUL`, `CONIN$`, `CONOUT$`, `COM1`-`COM9`, `COM¹`-`COM³`, `LPT1`-`LPT9`,
/// `LPT¹`-`LPT³`, with any extension, ADS colon, or trailing spaces) or ends
/// with a trailing dot or space, which Win32 path normalization mangles when a
/// `\\?\` verbatim prefix is stripped.
#[cfg_attr(
    not(target_os = "windows"),
    allow(
        dead_code,
        reason = "exercised on Windows and by cross-platform unit tests"
    )
)]
#[must_use]
pub(crate) fn is_windows_reserved_filename(name: &OsStr) -> bool {
    let text = name.to_string_lossy();
    if text.is_empty() || text.ends_with('.') || text.ends_with(' ') || text.contains(':') {
        return true;
    }
    let stem = text
        .split(['.', ':'])
        .next()
        .unwrap_or(text.as_ref())
        .trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "COM\u{00b9}"
            | "COM\u{00b2}"
            | "COM\u{00b3}"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
            | "LPT\u{00b9}"
            | "LPT\u{00b2}"
            | "LPT\u{00b3}"
    )
}

/// Convert a Windows verbatim path (`\\?\C:\...` or `\\?\UNC\...`) into an
/// ordinary path suitable for Windows Shell APIs (`IFileOperation`,
/// `SHOpenWithDialog`), keeping the verbatim prefix intact when stripping it
/// would misroute a reserved DOS device name, trailing dot/space, or `> MAX_PATH`
/// path.
#[cfg(target_os = "windows")]
pub(crate) fn windows_shell_path(path: &Path) -> PathBuf {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Component, Prefix};

    let mut components = path.components();
    let mut out = std::ffi::OsString::new();
    let mut needs_separator = false;
    let mut stripped_verbatim = false;
    match components.next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::VerbatimDisk(letter) => {
                stripped_verbatim = true;
                out.push(format!("{}:", char::from(letter)));
            }
            Prefix::VerbatimUNC(host, share) => {
                stripped_verbatim = true;
                out.push(r"\\");
                out.push(host);
                out.push(r"\");
                out.push(share);
            }
            _ => out.push(prefix.as_os_str()),
        },
        Some(Component::RootDir) => {
            out.push(r"\");
            needs_separator = false;
        }
        Some(component) => {
            out.push(component.as_os_str());
            needs_separator = true;
        }
        None => {}
    }
    for component in components {
        match component {
            Component::RootDir => {
                out.push(r"\");
                needs_separator = false;
            }
            Component::Normal(part) => {
                if stripped_verbatim && is_windows_reserved_filename(part) {
                    return path.to_path_buf();
                }
                if needs_separator {
                    out.push(r"\");
                }
                out.push(part);
                needs_separator = true;
            }
            component => {
                if needs_separator {
                    out.push(r"\");
                }
                out.push(component.as_os_str());
                needs_separator = true;
            }
        }
    }
    if stripped_verbatim && out.encode_wide().count() > 259 {
        return path.to_path_buf();
    }
    PathBuf::from(out)
}

/// Open a file while making a best-effort attempt to avoid updating its
/// access time (`atime`). This is a privacy-first measure to prevent the OS
/// from leaving a forensic trail that the file was read.
pub fn open_file_no_atime(path: &Path) -> io::Result<std::fs::File> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut options = std::fs::OpenOptions::new();
        options
            .read(true)
            .custom_flags(libc::O_NOATIME | libc::O_NONBLOCK);
        match options.open(path) {
            Ok(file) => return Ok(file),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {}
            Err(error) => return Err(error),
        }
        let mut fallback = std::fs::OpenOptions::new();
        fallback.read(true).custom_flags(libc::O_NONBLOCK);
        fallback.open(path)
    }

    #[cfg(all(unix, not(target_os = "linux")))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut options = std::fs::OpenOptions::new();
        options.read(true).custom_flags(libc::O_NONBLOCK);
        options.open(path)
    }

    #[cfg(not(unix))]
    {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        options.open(path)
    }
}

/// Bind mounts can share a device number. Use the mounted object
/// referenced by the retained descriptor, even if its path was rebound.
#[cfg(target_os = "linux")]
fn file_mount_id(file: &std::fs::File) -> io::Result<u64> {
    use std::os::fd::AsRawFd;
    let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", file.as_raw_fd()))?;
    info.lines()
        .find_map(|s| s.strip_prefix("mnt_id:")?.trim().parse().ok())
        .ok_or_else(|| io::ErrorKind::Unsupported.into())
}

/// Local wall time required by the freedesktop Trash specification.
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
pub(crate) fn trash_local_time() -> io::Result<String> {
    let mut local = std::mem::MaybeUninit::<libc::tm>::uninit();
    // SAFETY: time accepts a null output. localtime_r writes the borrowed
    // tm before returning non-null. No pointer escapes this call.
    let local = unsafe {
        let now = libc::time(std::ptr::null_mut());
        if now == -1 || libc::localtime_r(&raw const now, local.as_mut_ptr()).is_null() {
            return Err(io::Error::last_os_error());
        }
        local.assume_init()
    };
    Ok(format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        local.tm_year + 1900,
        local.tm_mon + 1,
        local.tm_mday,
        local.tm_hour,
        local.tm_min,
        local.tm_sec
    ))
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    use super::canonical_existing_file_path;
    #[cfg(unix)]
    use super::scan_image_entries_sorted_with_hook;
    use super::{
        CORE_EXTENSIONS, CORE_MIME_ASSOCIATIONS, FolderSort, canonical_file_path,
        catalog_paths_match, error_kind_is_definitely_missing, folder_entry_cmp, is_core_format,
        is_deferred_camera_raw, is_embedded_preview_candidate, is_supported_image,
        is_worker_format, natural_cmp, scan_image_entries_sorted_while, scan_image_entries_while,
        scan_images, scan_images_while, scan_images_with_limit, sort_while, supported_extensions,
    };
    use crate::ephemeral::TempWorkspace;
    use std::cmp::Ordering;
    use std::fs;
    use std::io::{self, Read, Seek, SeekFrom, Write};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Barrier};

    #[test]
    fn preference_names_cannot_redirect_config_paths() {
        for name in [
            "",
            ".",
            "..",
            "../appearance",
            "/language",
            r"C:\folder-sort",
            "other",
        ] {
            assert_eq!(super::config_file_path(name), None);
        }
    }

    #[test]
    fn recognizes_common_images() {
        assert!(is_supported_image(Path::new("a.jpg")));
        assert!(is_supported_image(Path::new("A.PNG")));
        assert!(is_supported_image(Path::new("x.jxl")));
        assert!(is_supported_image(Path::new("/some/dir/photo.webp")));
        assert!(is_core_format(Path::new("a.svg")));
    }

    #[test]
    fn recognizes_worker_formats_for_browsing() {
        assert!(is_supported_image(Path::new("shot.avif")));
        assert!(is_supported_image(Path::new("phone.HEIC")));
        assert!(is_supported_image(Path::new("raw.CR2")));
        assert!(is_worker_format(Path::new("shot.avif")));
        assert!(!is_core_format(Path::new("shot.avif")));
        assert!(!is_worker_format(Path::new("a.png")));
    }

    #[test]
    fn deferred_camera_raw_stays_browsable_and_is_not_a_starting_photo() {
        for extension in ["cr2", "cr3", "nef", "arw", "dng", "rw2", "orf", "raf"] {
            let path = PathBuf::from(format!("shot.{extension}"));
            assert!(is_supported_image(&path), "{extension}");
            assert!(is_worker_format(&path), "{extension}");
            assert!(is_deferred_camera_raw(&path), "{extension}");
            assert!(!is_core_format(&path), "{extension}");
            let upper = PathBuf::from(format!("shot.{}", extension.to_ascii_uppercase()));
            assert!(is_deferred_camera_raw(&upper), "{extension}");
            assert!(is_embedded_preview_candidate(&path), "{extension}");
            assert!(is_embedded_preview_candidate(&upper), "{extension}");
        }
        assert!(!is_deferred_camera_raw(Path::new("shot.avif")));
        assert!(!is_deferred_camera_raw(Path::new("shot.jpg")));
        assert!(!is_deferred_camera_raw(Path::new("album/._shot.ARW")));
        assert!(!is_embedded_preview_candidate(Path::new(
            "album/._shot.DNG"
        )));
        assert!(!is_embedded_preview_candidate(Path::new(
            "album/._shot.ARW"
        )));
        assert!(!is_embedded_preview_candidate(Path::new("shot.jpg")));
    }

    #[test]
    fn rejects_non_images() {
        assert!(!is_supported_image(Path::new("notes.txt")));
        assert!(!is_supported_image(Path::new("noext")));
        assert!(!is_supported_image(Path::new("archive.zip")));
        assert!(!is_supported_image(Path::new("._photo.jpg")));
        assert!(!is_supported_image(Path::new("album/._shot.ARW")));
        assert!(is_supported_image(Path::new("photo.jpg")));
        assert!(is_supported_image(Path::new(".photo.jpg")));
        assert!(is_supported_image(Path::new("photo._copy.jpg")));
    }

    #[test]
    fn natural_order_numbers() {
        assert_eq!(natural_cmp("img2.jpg", "img10.jpg"), Ordering::Less);
        assert_eq!(natural_cmp("img10.jpg", "img2.jpg"), Ordering::Greater);
        assert_eq!(natural_cmp("a.jpg", "a.jpg"), Ordering::Equal);
        assert_eq!(natural_cmp("img2.jpg", "img02.jpg"), Ordering::Less);
        assert_eq!(natural_cmp("img02.jpg", "img002.jpg"), Ordering::Less);
        assert_eq!(natural_cmp("img002.jpg", "img2.jpg"), Ordering::Greater);
    }

    #[test]
    fn natural_order_case_insensitive() {
        assert_eq!(natural_cmp("a.jpg", "B.jpg"), Ordering::Less);
        assert_eq!(natural_cmp("B.jpg", "a.jpg"), Ordering::Greater);
        assert_eq!(natural_cmp("Photo.jpg", "photo.jpg"), Ordering::Less);
        assert_eq!(natural_cmp("photo.jpg", "Photo.jpg"), Ordering::Greater);
    }

    #[test]
    fn natural_order_is_total_for_padding_and_case() {
        let names = [
            "img2.jpg",
            "img02.jpg",
            "img002.jpg",
            "img10.jpg",
            "Photo.jpg",
            "photo.jpg",
            "PHOTO.JPG",
            "a.jpg",
            "B.jpg",
            "img2",
            "img2a",
            "img10a",
            "",
        ];
        for left in names {
            assert_eq!(natural_cmp(left, left), Ordering::Equal);
            for right in names {
                let order = natural_cmp(left, right);
                assert_eq!(
                    natural_cmp(right, left),
                    order.reverse(),
                    "{left:?} vs {right:?}"
                );
                assert_eq!(order == Ordering::Equal, left == right);
                for third in names {
                    if order != Ordering::Greater && natural_cmp(right, third) != Ordering::Greater
                    {
                        assert_ne!(
                            natural_cmp(left, third),
                            Ordering::Greater,
                            "{left:?} <= {right:?} <= {third:?}"
                        );
                    }
                }
            }
        }
        assert_eq!(natural_cmp("img02.jpg", "img10.jpg"), Ordering::Less);
    }

    #[test]
    fn names_that_are_not_unicode_still_sort_by_their_bytes() {
        let (left, right) = non_unicode_name_pair();
        let forward = folder_entry_cmp(
            FolderSort::Name,
            Path::new(&left),
            None,
            Path::new(&right),
            None,
        );
        let backward = folder_entry_cmp(
            FolderSort::Name,
            Path::new(&right),
            None,
            Path::new(&left),
            None,
        );
        assert_ne!(forward, Ordering::Equal);
        assert_eq!(backward, forward.reverse());
        assert_eq!(
            folder_entry_cmp(FolderSort::Name, Path::new(""), None, Path::new(""), None),
            Ordering::Equal
        );
        assert_eq!(
            folder_entry_cmp(
                FolderSort::Name,
                Path::new(""),
                None,
                Path::new("a.jpg"),
                None
            ),
            Ordering::Less
        );
        assert_eq!(
            folder_entry_cmp(
                FolderSort::Name,
                Path::new("a.jpg"),
                None,
                Path::new(""),
                None
            ),
            Ordering::Greater
        );
    }

    fn non_unicode_name_pair() -> (std::ffi::OsString, std::ffi::OsString) {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            (
                std::ffi::OsString::from_vec(b"\xff.jpg".to_vec()),
                std::ffi::OsString::from_vec(b"\xfe.jpg".to_vec()),
            )
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            (
                std::ffi::OsString::from_wide(&[
                    0xDC00,
                    u16::from(b'.'),
                    u16::from(b'j'),
                    u16::from(b'p'),
                    u16::from(b'g'),
                ]),
                std::ffi::OsString::from_wide(&[
                    0xDC01,
                    u16::from(b'.'),
                    u16::from(b'j'),
                    u16::from(b'p'),
                    u16::from(b'g'),
                ]),
            )
        }
    }

    #[test]
    fn natural_sort_orders_a_list() {
        let mut v = vec!["img10", "img2", "img1", "img100"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["img1", "img2", "img10", "img100"]);
    }

    #[test]
    fn extension_iterator_is_complete_and_unique() {
        let extensions = supported_extensions().collect::<Vec<_>>();
        let unique = extensions
            .iter()
            .copied()
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(extensions.len(), unique.len());
        assert!(extensions.contains(&"png"));
        assert!(extensions.contains(&"avif"));
    }

    #[test]
    fn every_core_extension_has_exactly_one_mime_association() {
        let mapped_extensions = CORE_MIME_ASSOCIATIONS
            .iter()
            .map(|(extension, _)| *extension)
            .collect::<std::collections::HashSet<_>>();
        let core_extensions = CORE_EXTENSIONS
            .iter()
            .copied()
            .collect::<std::collections::HashSet<_>>();

        assert_eq!(CORE_MIME_ASSOCIATIONS.len(), mapped_extensions.len());
        assert_eq!(mapped_extensions, core_extensions);
        assert!(
            CORE_MIME_ASSOCIATIONS
                .iter()
                .all(|(_, mime_type)| mime_type.starts_with("image/"))
        );
    }

    #[test]
    fn canonical_file_path_resolves_relative_parent_without_following_final_item() {
        let canonical = canonical_file_path(Path::new("Cargo.toml")).unwrap();
        assert_eq!(
            canonical,
            std::env::current_dir()
                .unwrap()
                .canonicalize()
                .unwrap()
                .join("Cargo.toml")
        );
        assert!(canonical_file_path(Path::new("")).is_err());
    }

    #[test]
    fn only_not_found_is_classified_as_definitely_missing() {
        assert!(error_kind_is_definitely_missing(io::ErrorKind::NotFound));
        for kind in [
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::InvalidInput,
            io::ErrorKind::NotADirectory,
            io::ErrorKind::Unsupported,
        ] {
            assert!(!error_kind_is_definitely_missing(kind));
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn canonical_existing_file_path_captures_actual_windows_filename_case() {
        let workspace = TempWorkspace::new("canonical_file_case").unwrap();
        fs::write(workspace.path().join("MiXeDCase.JPG"), b"case probe").unwrap();
        let alias = workspace.path().join("mixedcase.jpg");
        let canonical = canonical_existing_file_path(&alias).unwrap();
        assert_eq!(
            canonical.file_name().unwrap(),
            std::ffi::OsStr::new("MiXeDCase.JPG")
        );
    }

    #[cfg(windows)]
    #[test]
    fn catalog_paths_match_ignores_windows_case_and_not_a_different_name() {
        assert!(catalog_paths_match(
            Path::new(r"C:\Photos\MiXeD.JPG"),
            Path::new(r"c:\photos\mixed.jpg")
        ));
        assert!(!catalog_paths_match(
            Path::new(r"C:\Photos\One.JPG"),
            Path::new(r"C:\Photos\Two.JPG")
        ));
    }

    #[cfg(not(windows))]
    #[test]
    fn catalog_paths_match_stays_case_sensitive_off_windows() {
        assert!(catalog_paths_match(
            Path::new("a/b.png"),
            Path::new("a/b.png")
        ));
        assert!(!catalog_paths_match(
            Path::new("a/B.png"),
            Path::new("a/b.png")
        ));
    }

    #[test]
    fn scans_only_supported_files_in_natural_order() {
        let workspace = TempWorkspace::new("folder_scan").unwrap();
        for name in [
            "img10.png",
            "img2.jpg",
            "img02.png",
            "._img2.jpg",
            ".hidden.png",
            "notes.txt",
            "img1.avif",
        ] {
            fs::write(workspace.path().join(name), b"fixture").unwrap();
        }
        fs::create_dir(workspace.path().join("nested.png")).unwrap();

        let names = scan_images(workspace.path())
            .unwrap()
            .into_iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            [
                ".hidden.png",
                "img1.avif",
                "img2.jpg",
                "img02.png",
                "img10.png"
            ]
        );

        let aliased_directory = workspace.path().join("nested.png").join("..");
        let paths = scan_images(&aliased_directory).unwrap();
        let canonical_directory = workspace.path().canonicalize().unwrap();
        assert!(
            paths
                .iter()
                .all(|path| path.parent() == Some(canonical_directory.as_path()))
        );
    }

    #[test]
    fn latest_folder_sort_uses_modified_time_then_natural_name() {
        let workspace = TempWorkspace::new("folder_scan_latest").unwrap();
        let older = workspace.path().join("image2.png");
        let newer = workspace.path().join("image10.png");
        fs::write(&older, b"older").unwrap();
        fs::write(&newer, b"newer").unwrap();
        let now = std::time::SystemTime::now();
        std::fs::File::options()
            .write(true)
            .open(&older)
            .unwrap()
            .set_times(
                std::fs::FileTimes::new().set_modified(now - std::time::Duration::from_mins(2)),
            )
            .unwrap();
        std::fs::File::options()
            .write(true)
            .open(&newer)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(now))
            .unwrap();

        let latest = scan_image_entries_sorted_while(workspace.path(), FolderSort::Latest, || true)
            .unwrap()
            .into_iter()
            .map(|entry| entry.path().file_name().unwrap().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(latest, ["image10.png", "image2.png"]);

        let same_time = now - std::time::Duration::from_mins(1);
        for path in [&older, &newer] {
            std::fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_times(std::fs::FileTimes::new().set_modified(same_time))
                .unwrap();
        }
        let tied = scan_image_entries_sorted_while(workspace.path(), FolderSort::Latest, || true)
            .unwrap()
            .into_iter()
            .map(|entry| entry.path().file_name().unwrap().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(tied, ["image2.png", "image10.png"]);
        assert_eq!(FolderSort::default(), FolderSort::Latest);
    }

    #[test]
    fn latest_folder_sort_tie_keeps_the_shorter_digit_run_first() {
        let workspace = TempWorkspace::new("folder_scan_padding").unwrap();
        let short = workspace.path().join("img2.png");
        let padded = workspace.path().join("img02.png");
        fs::write(&short, b"short").unwrap();
        fs::write(&padded, b"padded").unwrap();
        let same = std::time::SystemTime::now() - std::time::Duration::from_mins(1);
        for path in [&short, &padded] {
            std::fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_times(std::fs::FileTimes::new().set_modified(same))
                .unwrap();
        }
        let tied = scan_image_entries_sorted_while(workspace.path(), FolderSort::Latest, || true)
            .unwrap()
            .into_iter()
            .map(|entry| entry.path().file_name().unwrap().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(tied, ["img2.png", "img02.png"]);
    }

    #[test]
    fn scanned_unchanged_image_can_be_opened() {
        let workspace = TempWorkspace::new("folder_scan_open").unwrap();
        fs::write(workspace.path().join("image.png"), b"scanned object").unwrap();
        let entry = scan_image_entries_while(workspace.path(), || true)
            .unwrap()
            .pop()
            .unwrap();
        let (path, provenance) = entry.into_parts();
        assert!(super::ImageSource::open_scanned(&path, provenance).is_ok());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn scanned_image_can_open_after_legacy_directory_probe() {
        use std::sync::atomic::Ordering;

        let workspace = TempWorkspace::new("folder_scan_legacy_open").unwrap();
        let path = workspace.path().join("image.png");
        fs::write(&path, b"scanned object").unwrap();
        let directory = super::DirectorySource::open(workspace.path()).unwrap();
        directory
            .supports_file_id_info
            .store(false, Ordering::Relaxed);
        let provenance = directory
            .scan_entry_provenance(super::OsStr::new("image.png"))
            .unwrap();
        assert!(super::ImageSource::open_scanned(&path, provenance).is_ok());
    }

    #[test]
    fn scanned_entry_rejects_an_in_place_rewrite() {
        let workspace = TempWorkspace::new("folder_scan_version").unwrap();
        let path = workspace.path().join("image.png");
        fs::write(&path, b"scanned object").unwrap();
        let entry = scan_image_entries_while(workspace.path(), || true)
            .unwrap()
            .pop()
            .unwrap();
        let (scanned_path, provenance) = entry.into_parts();

        fs::write(&path, b"rewritten object with a different length").unwrap();

        assert!(super::ImageSource::open_scanned(&scanned_path, provenance).is_err());
    }

    #[test]
    fn restored_handle_can_capture_fresh_version_bound_provenance() {
        let workspace = TempWorkspace::new("restored_source_version").unwrap();
        let path = workspace.path().join("image.png");
        let trashed = workspace.path().join("trashed.png");
        fs::write(&path, b"restored object").unwrap();
        let source = super::ImageSource::open_regular(&path).unwrap();
        let original_provenance = source.scan_provenance().unwrap();
        fs::rename(&path, &trashed).unwrap();
        fs::rename(&trashed, &path).unwrap();
        let modified = fs::metadata(&path)
            .unwrap()
            .modified()
            .unwrap()
            .checked_add(std::time::Duration::from_hours(24))
            .unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(modified))
            .unwrap();

        assert!(super::ImageSource::open_scanned(&path, original_provenance).is_err());
        let restored_provenance = source.current_scan_provenance().unwrap();
        assert!(super::ImageSource::open_scanned(&path, restored_provenance).is_ok());
        let refreshed = source.reopen_current_regular(&path).unwrap();
        assert!(refreshed.version_is_current());
        assert!(source.same_object(&refreshed));
    }

    #[cfg(unix)]
    #[test]
    #[allow(unsafe_code)] // creates one local FIFO fixture through the POSIX API
    fn no_follow_regular_opens_reject_a_fifo_without_blocking() {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        use std::time::{Duration, Instant};

        let workspace = TempWorkspace::new("regular_open_fifo").unwrap();
        let path = workspace.path().join("image.png");
        let raw_path = CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: `raw_path` is a live NUL-terminated local test path and the
        // mode grants access only to the current user.
        assert_eq!(unsafe { libc::mkfifo(raw_path.as_ptr(), 0o600) }, 0);
        let directory = super::DirectorySource::open(workspace.path()).unwrap();

        let started = Instant::now();
        assert!(super::ImageSource::open_regular(&path).is_err());
        assert!(
            directory
                .open_image_identity(path.file_name().unwrap())
                .is_err()
        );

        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[cfg(unix)]
    #[test]
    fn scanned_entry_rejects_a_later_final_symlink_substitution() {
        use std::os::unix::fs::symlink;

        let workspace = TempWorkspace::new("folder_scan_child_swap").unwrap();
        let outside_workspace = TempWorkspace::new("folder_scan_child_swap_outside").unwrap();
        let path = workspace.path().join("image.png");
        let outside = outside_workspace.path().join("outside.png");
        fs::write(&path, b"scanned object").unwrap();
        fs::write(&outside, b"outside object").unwrap();
        let entry = scan_image_entries_while(workspace.path(), || true)
            .unwrap()
            .pop()
            .unwrap();
        let (scanned_path, provenance) = entry.into_parts();

        fs::remove_file(&path).unwrap();
        symlink(&outside, &path).unwrap();

        assert!(super::ImageSource::open_scanned(&scanned_path, provenance).is_err());
        let explicit_source = super::ImageSource::open(&scanned_path).unwrap();
        let mut explicit = explicit_source.clone_for_decode().unwrap();
        let mut bytes = Vec::new();
        explicit.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"outside object");
    }

    #[cfg(unix)]
    #[test]
    fn scan_identity_stays_bound_to_the_retained_directory_after_rebind() {
        let workspace = TempWorkspace::new("folder_scan_parent_rebind").unwrap();
        let selected = workspace.path().join("selected");
        let moved = workspace.path().join("moved");
        fs::create_dir(&selected).unwrap();
        fs::write(selected.join("image.png"), b"original object").unwrap();

        let error = scan_image_entries_sorted_with_hook(
            &selected,
            2,
            usize::MAX,
            FolderSort::Name,
            || true,
            || {
                fs::rename(&selected, &moved).unwrap();
                fs::create_dir(&selected).unwrap();
                fs::write(selected.join("image.png"), b"replacement object").unwrap();
            },
        )
        .err()
        .expect("the rebound directory must invalidate its retained scan");

        assert_eq!(
            error.to_string(),
            "folder changed while its entries were opened"
        );
    }

    #[test]
    fn scan_reports_an_unopenable_directory() {
        let workspace = TempWorkspace::new("folder_scan_file").unwrap();
        let file = workspace.path().join("image.png");
        fs::write(&file, b"fixture").unwrap();
        assert!(scan_images(&file).is_err());
    }

    #[test]
    fn bounded_scan_rejects_excess_images_instead_of_truncating() {
        let workspace = TempWorkspace::new("folder_scan_limit").unwrap();
        for name in ["one.png", "two.jpg", "three.webp"] {
            fs::write(workspace.path().join(name), b"fixture").unwrap();
        }

        let error = scan_images_with_limit(workspace.path(), 2, usize::MAX, || true).unwrap_err();
        assert!(matches!(error, super::ScanImagesError::LimitExceeded));
    }

    #[test]
    fn bounded_scan_rejects_cumulative_deep_parent_path_storage() {
        let workspace = TempWorkspace::new("folder_scan_path_budget").unwrap();
        let directory = workspace
            .path()
            .join("deep-parent-component")
            .join("another-deep-component")
            .join("third-deep-component");
        fs::create_dir_all(&directory).unwrap();
        let paths = ["one.png", "two.jpg", "three.webp"].map(|name| directory.join(name));
        for path in &paths {
            fs::write(path, b"fixture").unwrap();
        }
        let two_path_budget = paths[..2]
            .iter()
            .map(|path| path.as_os_str().as_encoded_bytes().len())
            .sum();

        let error = scan_images_with_limit(&directory, 3, two_path_budget, || true).unwrap_err();

        assert!(matches!(error, super::ScanImagesError::PathBudgetExceeded));
    }

    #[test]
    fn cancelled_scan_stops_before_opening_the_directory() {
        let error = scan_images_while(Path::new("must-not-be-opened"), || false).unwrap_err();
        assert!(matches!(error, super::ScanImagesError::Cancelled));
    }

    #[test]
    fn scan_observes_cancellation_during_and_after_enumeration() {
        let workspace = TempWorkspace::new("folder_scan_cancellation_points").unwrap();
        fs::write(workspace.path().join("one.png"), b"fixture").unwrap();

        let mut checks = 0;
        let during = scan_images_with_limit(workspace.path(), 2, usize::MAX, || {
            checks += 1;
            checks == 1
        });
        assert!(matches!(during, Err(super::ScanImagesError::Cancelled)));

        fs::remove_file(workspace.path().join("one.png")).unwrap();
        let mut checks = 0;
        let before_sort = scan_images_with_limit(workspace.path(), 2, usize::MAX, || {
            checks += 1;
            checks < 2
        });
        assert!(matches!(
            before_sort,
            Err(super::ScanImagesError::Cancelled)
        ));

        let mut checks = 0;
        let after_sort = scan_images_with_limit(workspace.path(), 2, usize::MAX, || {
            checks += 1;
            checks < 3
        });
        assert!(matches!(after_sort, Err(super::ScanImagesError::Cancelled)));
    }

    #[test]
    fn scan_observes_cancellation_during_natural_sort() {
        let workspace = TempWorkspace::new("folder_scan_sort_cancellation").unwrap();
        fs::write(workspace.path().join("two.png"), b"fixture").unwrap();
        fs::write(workspace.path().join("one.png"), b"fixture").unwrap();
        let mut checks = 0;

        let result = scan_images_with_limit(workspace.path(), 2, usize::MAX, || {
            checks += 1;
            checks != 5
        });

        assert!(matches!(result, Err(super::ScanImagesError::Cancelled)));
    }

    #[test]
    fn cancelled_sort_stops_all_remaining_comparisons() {
        let mut values = [6, 5, 4, 3, 2, 1];
        let mut cancellation_checks = 0_usize;
        let mut comparisons = 0_usize;

        let completed = sort_while(
            &mut values,
            &mut || {
                cancellation_checks += 1;
                cancellation_checks < 3
            },
            |left, right| {
                comparisons += 1;
                left.cmp(right)
            },
        );

        assert!(!completed);
        assert_eq!(cancellation_checks, 3);
        assert_eq!(comparisons, 2);
    }

    #[test]
    fn scan_errors_have_fixed_specific_messages() {
        let cases = [
            (
                super::ScanImagesError::Io(std::io::Error::other("read failed")),
                "read failed",
            ),
            (
                super::ScanImagesError::Cancelled,
                "folder scan was superseded",
            ),
            (
                super::ScanImagesError::LimitExceeded,
                "folder image limit exceeded",
            ),
            (
                super::ScanImagesError::PathBudgetExceeded,
                "folder path-data safety limit exceeded",
            ),
            (
                super::ScanImagesError::WorkerStopped,
                "folder scan worker stopped unexpectedly",
            ),
        ];

        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn concurrent_source_readers_each_observe_the_complete_accepted_bytes() {
        let workspace = TempWorkspace::new("source_reader_serialization").unwrap();
        let path = workspace.path().join("source.bin");
        let expected = Arc::new(
            (0..512 * 1024)
                .map(|index| u8::try_from(index % 251).unwrap())
                .collect::<Vec<_>>(),
        );
        fs::write(&path, expected.as_slice()).unwrap();
        let source = Arc::new(super::ImageSource::open(&path).unwrap());
        let barrier = Arc::new(Barrier::new(5));
        let mut workers = Vec::new();

        for _ in 0..4 {
            let source = Arc::clone(&source);
            let expected = Arc::clone(&expected);
            let barrier = Arc::clone(&barrier);
            workers.push(std::thread::spawn(move || {
                barrier.wait();
                let mut reader = source.clone_for_decode().unwrap();
                let mut actual = Vec::with_capacity(expected.len());
                let mut chunk = [0_u8; 4096];
                loop {
                    let read = reader.read(&mut chunk).unwrap();
                    if read == 0 {
                        break;
                    }
                    actual.extend_from_slice(&chunk[..read]);
                    std::thread::yield_now();
                }
                actual == *expected
            }));
        }

        barrier.wait();
        for worker in workers {
            assert!(worker.join().unwrap());
        }
    }

    #[test]
    fn source_version_rejects_path_replacement_with_unchanged_retained_metadata() {
        let workspace = TempWorkspace::new("source_path_replacement").unwrap();
        let path = workspace.path().join("source.bin");
        let displaced = workspace.path().join("displaced.bin");
        fs::write(&path, b"accepted-bytes").unwrap();
        let mut source = super::ImageSource::open(&path).unwrap();

        fs::rename(&path, &displaced).unwrap();
        fs::write(&path, b"replaced-bytes").unwrap();
        let retained_metadata = source.file.metadata().unwrap();
        source.version = Some(super::file_version(&source.file, &retained_metadata).unwrap());

        assert!(!source.version_is_current());
        assert_eq!(source.matches_path(&path), super::ImageSourceMatch::Changed);
    }

    #[test]
    fn source_version_rejects_same_length_rewrite_with_restored_modified_time() {
        let workspace = TempWorkspace::new("source_version_change_time").unwrap();
        let path = workspace.path().join("source.bin");
        fs::write(&path, b"accepted-bytes").unwrap();
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        let source = super::ImageSource::open(&path).unwrap();

        fs::write(&path, b"replaced-bytes").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(modified))
            .unwrap();

        assert!(!source.version_is_current());
        assert_eq!(source.matches_path(&path), super::ImageSourceMatch::Changed);
    }

    #[test]
    fn strong_match_rejects_rewritten_content_after_native_evidence_is_rebased() {
        let workspace = TempWorkspace::new("source_content_witness").unwrap();
        let path = workspace.path().join("source.bin");
        fs::write(&path, b"accepted-bytes").unwrap();
        let mut source = super::ImageSource::open(&path).unwrap();

        fs::write(&path, b"replaced-bytes").unwrap();
        let retained_metadata = source.file.metadata().unwrap();
        source.version = Some(super::file_version(&source.file, &retained_metadata).unwrap());

        assert_eq!(
            source.matches_path_native(&path),
            super::ImageSourceMatch::Same
        );
        assert_eq!(source.matches_path(&path), super::ImageSourceMatch::Changed);
    }

    #[test]
    fn destination_identity_does_not_capture_a_content_witness() {
        let workspace = TempWorkspace::new("destination_identity").unwrap();
        let path = workspace.path().join("destination.png");
        fs::write(&path, b"existing destination").unwrap();
        let directory = super::DirectorySource::open(workspace.path()).unwrap();

        let destination = directory
            .open_image_identity(path.file_name().unwrap())
            .unwrap();

        assert!(destination.0.content_digest.is_none());
        assert_eq!(
            destination.matches_path(&path),
            super::ImageSourceMatch::Same
        );
    }

    #[test]
    fn destination_identity_does_not_inherit_the_source_size_limit() {
        let workspace = TempWorkspace::new("destination_identity_size").unwrap();
        let path = workspace.path().join("destination.png");
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(super::MAX_ACCEPTED_SOURCE_BYTES + 1).unwrap();
        drop(file);
        let directory = super::DirectorySource::open(workspace.path()).unwrap();

        let destination = directory
            .open_image_identity(path.file_name().unwrap())
            .unwrap();

        assert_eq!(
            destination.matches_path(&path),
            super::ImageSourceMatch::Same
        );
    }

    #[test]
    fn source_open_rejects_a_sparse_file_above_the_encoded_input_limit() {
        let workspace = TempWorkspace::new("source_encoded_limit").unwrap();
        let path = workspace.path().join("source.bin");
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(super::MAX_ACCEPTED_SOURCE_BYTES + 1).unwrap();
        drop(file);

        let error = super::ImageSource::open(&path).err().unwrap();

        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    }

    #[test]
    fn content_sha256_matches_standard_vectors() {
        fn digest(bytes: &[u8]) -> [u8; 32] {
            let mut hasher = super::ContentSha256::new();
            hasher.update(bytes);
            hasher.finish()
        }

        assert_eq!(
            digest(b""),
            [
                0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14, 0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f,
                0xb9, 0x24, 0x27, 0xae, 0x41, 0xe4, 0x64, 0x9b, 0x93, 0x4c, 0xa4, 0x95, 0x99, 0x1b,
                0x78, 0x52, 0xb8, 0x55,
            ]
        );
        assert_eq!(
            digest(b"abc"),
            [
                0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
                0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
                0xf2, 0x00, 0x15, 0xad,
            ]
        );
        assert_eq!(
            digest(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            [
                0x24, 0x8d, 0x6a, 0x61, 0xd2, 0x06, 0x38, 0xb8, 0xe5, 0xc0, 0x26, 0x93, 0x0c, 0x3e,
                0x60, 0x39, 0xa3, 0x3c, 0xe4, 0x59, 0x64, 0xff, 0x21, 0x67, 0xf6, 0xec, 0xed, 0xd4,
                0x19, 0xdb, 0x06, 0xc1,
            ]
        );
        assert_eq!(
            digest(
                b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu"
            ),
            [
                0xcf, 0x5b, 0x16, 0xa7, 0x78, 0xaf, 0x83, 0x80, 0x03, 0x6c, 0xe5, 0x9e, 0x7b, 0x04,
                0x92, 0x37, 0x0b, 0x24, 0x9b, 0x11, 0xe8, 0xf0, 0x7a, 0x51, 0xaf, 0xac, 0x45, 0x03,
                0x7a, 0xfe, 0xe9, 0xd1,
            ]
        );
    }

    #[test]
    fn content_sha256_matches_scalar_oracle_across_lengths_and_chunks() {
        fn scalar_digest(bytes: &[u8]) -> [u8; 32] {
            let mut state = [
                0x6a09_e667_u32,
                0xbb67_ae85,
                0x3c6e_f372,
                0xa54f_f53a,
                0x510e_527f,
                0x9b05_688c,
                0x1f83_d9ab,
                0x5be0_cd19,
            ];
            let mut buffer = [0_u8; 64];
            let mut buffered = 0_usize;
            let mut total = 0_u64;
            for chunk in bytes.chunks(64) {
                if chunk.len() == 64 {
                    let block: &[u8; 64] = chunk.try_into().expect("64-byte chunk");
                    super::compress_block_scalar(&mut state, block);
                    total += 64;
                } else {
                    buffer[..chunk.len()].copy_from_slice(chunk);
                    buffered = chunk.len();
                    total += chunk.len() as u64;
                }
            }
            let bit_length = total.wrapping_mul(8);
            buffer[buffered] = 0x80;
            buffered += 1;
            if buffered > 56 {
                buffer[buffered..].fill(0);
                super::compress_block_scalar(&mut state, &buffer);
                buffered = 0;
            }
            buffer[buffered..56].fill(0);
            buffer[56..64].copy_from_slice(&bit_length.to_be_bytes());
            super::compress_block_scalar(&mut state, &buffer);
            let mut out = [0_u8; 32];
            for (index, word) in state.iter().enumerate() {
                out[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
            }
            out
        }

        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut payload = vec![0_u8; 128 * 1024];
        for byte in &mut payload {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            *byte = (seed >> 33) as u8;
        }

        for len in (0..=256).chain([511, 512, 513, 4096, 65_535, 65_536, 128 * 1024]) {
            let expected = scalar_digest(&payload[..len]);
            let mut whole = super::ContentSha256::new();
            whole.update(&payload[..len]);
            assert_eq!(whole.finish(), expected, "single-shot len={len}");
        }

        for chunk_size in [1, 3, 7, 13, 63, 64, 65, 127, 4096] {
            let sample = &payload[..4099];
            let expected = scalar_digest(sample);
            let mut streamed = super::ContentSha256::new();
            for piece in sample.chunks(chunk_size) {
                streamed.update(piece);
            }
            assert_eq!(streamed.finish(), expected, "chunk_size={chunk_size}");
        }

        // Explicitly exercise the hardware block compressor when supported on this host.
        #[cfg(all(target_arch = "x86_64", not(target_os = "windows")))]
        if std::arch::is_x86_feature_detected!("sha")
            && std::arch::is_x86_feature_detected!("sse4.1")
            && std::arch::is_x86_feature_detected!("ssse3")
        {
            let mut hw_state = super::ContentSha256::new().state;
            let mut sw_state = hw_state;
            let block: &[u8; 64] = payload[..64].try_into().expect("64-byte block");
            // SAFETY: Runtime feature detection above confirmed SHA, SSE4.1, and SSSE3.
            #[allow(unsafe_code)]
            // verifies SHA-NI block compression directly against scalar oracle
            unsafe {
                super::compress_block_x86_sha(&mut hw_state, block);
            }
            super::compress_block_scalar(&mut sw_state, block);
            assert_eq!(hw_state, sw_state);
        }
        #[cfg(all(target_arch = "aarch64", not(target_os = "windows")))]
        if std::arch::is_aarch64_feature_detected!("sha2") {
            let mut hw_state = super::ContentSha256::new().state;
            let mut sw_state = hw_state;
            let block: &[u8; 64] = payload[..64].try_into().expect("64-byte block");
            // SAFETY: Runtime feature detection above confirmed Armv8 SHA-2.
            #[allow(unsafe_code)] // verifies Armv8 SHA-2 compression directly against scalar oracle
            unsafe {
                super::compress_block_aarch64_sha2(&mut hw_state, block);
            }
            super::compress_block_scalar(&mut sw_state, block);
            assert_eq!(hw_state, sw_state);
        }
    }

    #[test]
    fn sha256_matches_the_standard_vector_and_rewinds() {
        let workspace = TempWorkspace::new("sha256_vector").unwrap();
        let path = workspace.path().join("source.bin");
        fs::write(&path, b"abc").unwrap();
        let mut file = std::fs::File::open(path).unwrap();
        file.seek(SeekFrom::End(0)).unwrap();

        assert_eq!(
            super::sha256_file(&file).unwrap(),
            [
                0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
                0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
                0xf2, 0x00, 0x15, 0xad,
            ]
        );
        assert_eq!(file.stream_position().unwrap(), 0);
    }

    #[test]
    fn sha256_stops_between_bounded_chunks_and_rewinds() {
        let workspace = TempWorkspace::new("sha256_cancel").unwrap();
        let path = workspace.path().join("source.bin");
        fs::write(&path, vec![0x5a; 3 * super::CONTENT_WITNESS_CHUNK_BYTES]).unwrap();
        let mut file = std::fs::File::open(path).unwrap();
        let mut checks = 0_u8;

        let error = super::sha256_file_while(&file, u64::MAX, || {
            checks = checks.saturating_add(1);
            checks < 4
        })
        .unwrap_err();

        assert_eq!(error.kind(), std::io::ErrorKind::Interrupted);
        assert_eq!(checks, 4);
        assert_eq!(file.stream_position().unwrap(), 0);
    }

    #[test]
    fn sha256_rejects_growth_past_the_declared_bound_and_rewinds() {
        let workspace = TempWorkspace::new("sha256_growth").unwrap();
        let path = workspace.path().join("source.bin");
        fs::write(&path, b"abc").unwrap();
        let mut file = std::fs::File::open(&path).unwrap();
        let mut writer = std::fs::OpenOptions::new().append(true).open(path).unwrap();
        file.seek(SeekFrom::End(0)).unwrap();
        let mut checks = 0_u8;

        let error = super::sha256_file_while(&file, 3, || {
            checks = checks.saturating_add(1);
            if checks == 4 {
                writer.write_all(b"d").unwrap();
                writer.flush().unwrap();
            }
            true
        })
        .unwrap_err();

        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(checks, 4);
        assert_eq!(file.stream_position().unwrap(), 0);
    }

    #[test]
    fn rating_scan_source_cannot_pass_a_full_content_witness_check() {
        let workspace = TempWorkspace::new("rating_scan_capability").unwrap();
        let path = workspace.path().join("source.jpg");
        fs::write(&path, b"rating header bytes").unwrap();
        let source = super::RatingScanSource::open_while(&path, None, || true).unwrap();

        assert!(source.native_version_is_current_while(|| true));
        assert!(!source.0.version_is_current());
        assert_eq!(
            source.0.matches_path(&path),
            super::ImageSourceMatch::Unavailable
        );

        let moved = workspace.path().join("moved.jpg");
        fs::rename(&path, &moved).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(!source.native_version_is_current_while(|| true));
    }

    #[cfg(unix)]
    #[test]
    fn automatic_scan_excludes_file_symlinks() {
        use std::os::unix::fs::symlink;

        let workspace = TempWorkspace::new("folder_scan_symlink").unwrap();
        let outside = TempWorkspace::new("folder_scan_symlink_target").unwrap();
        let target = outside.path().join("outside.png");
        fs::write(&target, b"fixture").unwrap();
        let link = workspace.path().join("linked.png");
        symlink(&target, &link).unwrap();

        assert!(canonical_file_path(&link).unwrap().ends_with("linked.png"));
        assert_eq!(
            scan_images(workspace.path()).unwrap(),
            [] as [std::path::PathBuf; 0]
        );
    }

    #[test]
    fn directory_stamp_changes_when_a_child_is_added() {
        let workspace = TempWorkspace::new("directory_stamp").unwrap();
        let first = super::directory_stamp(workspace.path()).expect("stamp empty folder");
        fs::write(workspace.path().join("added.png"), b"fixture").unwrap();
        let second = super::directory_stamp(workspace.path()).expect("stamp after add");
        assert!(first.identity == second.identity);
        assert!(first != second);
        fs::remove_file(workspace.path().join("added.png")).unwrap();
        let third = super::directory_stamp(workspace.path()).expect("stamp after remove");
        assert!(first.identity == third.identity);
        assert!(second != third);
    }

    #[test]
    fn windows_reserved_filename_detection_covers_devices_and_trailing_chars() {
        use std::ffi::OsStr;
        for reserved in [
            "CON",
            "con.jpg",
            "NUL.png",
            "PRN.tiff",
            "AUX.webp",
            "CONIN$",
            "conout$.png",
            "COM1.jpg",
            "com\u{00b9}.jpg",
            "lpt9.png",
            "LPT\u{00b3}.png",
            "CON:stream.jpg",
            "CON .jpg",
            "photo.jpg.",
            "photo.jpg ",
        ] {
            assert!(
                super::is_windows_reserved_filename(OsStr::new(reserved)),
                "expected reserved: {reserved}"
            );
        }
        for ordinary in ["console.jpg", "normal.png", "COM10.jpg", "LPT0.png"] {
            assert!(
                !super::is_windows_reserved_filename(OsStr::new(ordinary)),
                "expected ordinary: {ordinary}"
            );
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_shell_path_preserves_drive_relative_rooted_paths() {
        assert_eq!(
            super::windows_shell_path(Path::new(r"\dir\file.jpg")),
            PathBuf::from(r"\dir\file.jpg")
        );
        assert_eq!(
            super::windows_shell_path(Path::new(r"\\?\C:\dir\file.jpg")),
            PathBuf::from(r"C:\dir\file.jpg")
        );
        assert_eq!(
            super::windows_shell_path(Path::new(r"\\?\UNC\server\share\file.jpg")),
            PathBuf::from(r"\\server\share\file.jpg")
        );
        assert_eq!(
            super::windows_shell_path(Path::new(r"\\?\C:\dir\CON.jpg")),
            PathBuf::from(r"\\?\C:\dir\CON.jpg")
        );
        let long_path = format!(r"\\?\C:\{}\photo.jpg", "a".repeat(260));
        assert_eq!(
            super::windows_shell_path(Path::new(&long_path)),
            PathBuf::from(&long_path)
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_file_identity_by_handle_and_directory_source() {
        use std::sync::atomic::Ordering;

        let workspace = TempWorkspace::new("win_file_identity").unwrap();
        let file_path = workspace.path().join("test.png");
        fs::write(&file_path, b"test_image_bytes").unwrap();

        let dir_source = super::DirectorySource::open(workspace.path()).unwrap();
        let file = std::fs::File::open(&file_path).unwrap();
        let metadata = file.metadata().unwrap();

        // 1. file_identity_by_handle produces a valid FileIdentity
        let handle_identity = super::file_identity_by_handle(&file).unwrap();
        assert_ne!(handle_identity.volume, 0);

        // 2. DirectorySource::file_identity when supports_file_id_info is forced to false
        dir_source
            .supports_file_id_info
            .store(false, Ordering::Relaxed);
        let fallback_identity = dir_source.file_identity(&file, &metadata).unwrap();
        assert!(handle_identity == fallback_identity);

        // 3. file_version works on the file
        let version = super::file_version(&file, &metadata).unwrap();
        assert_eq!(version.length, 16);
    }

    #[test]
    fn reopen_renamed_same_content_follows_rename_and_rejects_modified_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original.png");
        let renamed = dir.path().join("renamed.png");
        fs::write(&original, b"stable-photo-bytes").unwrap();

        let source = super::ImageSource::open_regular(&original).unwrap();
        assert!(source.version_is_current());

        fs::rename(&original, &renamed).unwrap();
        // Old accepted_path is gone, so original source no longer matches its old path.
        assert!(!source.version_is_current());

        let refreshed = source.reopen_renamed_same_content(&renamed).unwrap();
        assert!(source.same_object(&refreshed));
        assert!(refreshed.version_is_current());

        // Modifying bytes in place while preserving object identity must fail content check.
        fs::write(&renamed, b"tampered-bytes-123").unwrap();
        assert!(source.reopen_renamed_same_content(&renamed).is_err());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_handle_bound_replace_rename_and_delete_enforce_identity() {
        let workspace = TempWorkspace::new("win_handle_ops").unwrap();
        let target = workspace.path().join("photo.jpg");
        let replacement = workspace.path().join("work.tmp");
        let backup = workspace.path().join("backup.tmp");
        let other = workspace.path().join("other.jpg");
        fs::write(&target, b"original-bytes").unwrap();
        fs::write(&replacement, b"updated-bytes").unwrap();
        fs::write(&other, b"unrelated-bytes").unwrap();

        let source = super::ImageSource::open_regular(&target).unwrap();
        let other_source = super::ImageSource::open_regular(&other).unwrap();

        // Identity mismatch must reject replacement before moving anything.
        assert!(matches!(
            super::replace_file_no_follow_with_backup(
                &target,
                &replacement,
                &backup,
                &other_source
            ),
            Err(super::ReplaceWithBackupError::SourceChanged)
        ));
        assert_eq!(fs::read(&target).unwrap(), b"original-bytes");
        assert!(!backup.exists());

        // Matching identity moves target -> backup and replacement -> target while `source` stays open.
        super::replace_file_no_follow_with_backup(&target, &replacement, &backup, &source).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"updated-bytes");
        assert_eq!(fs::read(&backup).unwrap(), b"original-bytes");
        assert!(source.same_object_at_path(&backup));

        // Handle-bound delete refuses mismatched identity and deletes matching identity.
        assert!(matches!(
            super::delete_regular_file_if_same_object(&backup, &other_source, false),
            Err(super::HandleDeleteError::Changed)
        ));
        assert!(backup.exists());
        super::delete_regular_file_if_same_object(&backup, &source, false).unwrap();
        assert!(!backup.exists());

        // Handle-bound rename rejects mismatched identity and moves matching identity.
        let moved = workspace.path().join("moved.jpg");
        assert!(matches!(
            super::rename_regular_file_if_same_object(&other, &moved, &source),
            Err(super::HandleRenameError::IdentityMismatch)
        ));
        super::rename_regular_file_if_same_object(&other, &moved, &other_source).unwrap();
        assert!(!other.exists());
        assert_eq!(fs::read(&moved).unwrap(), b"unrelated-bytes");

        // Strict delete with version check rejects in-place modification, then succeeds on matching version.
        let modified = super::ImageSource::open_regular(&moved).unwrap();
        fs::write(&moved, b"modified-after-open").unwrap();
        assert!(matches!(
            super::delete_regular_file_if_same_object(&moved, &modified, true),
            Err(super::HandleDeleteError::Changed)
        ));
        let fresh = super::ImageSource::open_regular(&moved).unwrap();
        super::delete_regular_file_if_same_object(&moved, &fresh, true).unwrap();
        assert!(!moved.exists());
    }

    #[test]
    fn validate_single_entry_name_rejects_separators_dots_empty_and_nul() {
        for bad in ["", ".", "..", "a/b", "sub/file.png", "file\0.png"] {
            let err = super::validate_single_entry_name(std::ffi::OsStr::new(bad))
                .expect_err("invalid single entry name must be rejected");
            assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
        }
        #[cfg(target_os = "windows")]
        for bad in [r"a\b", "file.png:stream"] {
            let err = super::validate_single_entry_name(std::ffi::OsStr::new(bad))
                .expect_err("invalid Windows entry name must be rejected");
            assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
        }
        assert!(super::validate_single_entry_name(std::ffi::OsStr::new("photo.jpg")).is_ok());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn open_verified_file_while_returns_matching_fd_and_rejects_changes_or_symlinks() {
        let dir = tempfile::TempDir::new().expect("temp dir");
        let path = dir.path().join("photo.png");
        fs::write(&path, b"original-bytes").unwrap();
        let source = super::ImageSource::open_regular(&path).unwrap();

        let verified = source
            .open_verified_file_while(&path, || true)
            .expect("matching file opens with verified fd");
        assert_eq!(
            verified.metadata().unwrap().len(),
            b"original-bytes".len() as u64
        );

        let missing = dir.path().join("missing.png");
        assert_eq!(
            source
                .open_verified_file_while(&missing, || true)
                .unwrap_err(),
            super::ImageSourceMatch::Missing
        );

        let link = dir.path().join("link.png");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert_eq!(
            source.open_verified_file_while(&link, || true).unwrap_err(),
            super::ImageSourceMatch::Unsupported
        );

        fs::write(&path, b"tampered-bytes").unwrap();
        assert_eq!(
            source.open_verified_file_while(&path, || true).unwrap_err(),
            super::ImageSourceMatch::Changed
        );
    }

    #[test]
    fn ranged_content_witness_verifies_ranges_reopens_renames_and_rejects_mutation() {
        let workspace = TempWorkspace::new("ranged_witness").unwrap();
        let path = workspace.path().join("sample.cr3");
        let mut payload = vec![0x11_u8; 4096];
        payload[2048..2064].copy_from_slice(b"preview-jpeg-dat");
        fs::write(&path, &payload).unwrap();

        let mut source = super::ImageSource::open_preview_while(&path, || true).unwrap();
        assert!(!source.version_is_current());

        let ranges = vec![(0_u64, 128_u64), (2048_u64, 16_u64)];
        let digest = super::sha256_slices(&[&payload[..128], &payload[2048..2064]]).unwrap();
        source
            .set_ranged_witness(ranges, payload.len() as u64, digest)
            .unwrap();
        assert!(source.version_is_current());
        assert_eq!(source.matches_path(&path), super::ImageSourceMatch::Same);

        let renamed = workspace.path().join("renamed.cr3");
        fs::rename(&path, &renamed).unwrap();
        let reopened = source.reopen_renamed_same_content(&renamed).unwrap();
        assert!(reopened.version_is_current());

        // Mutating bytes inside a witnessed range must fail verification.
        let mut mutated = payload.clone();
        mutated[2050] ^= 0xFF;
        fs::write(&renamed, &mut mutated).unwrap();
        assert!(!reopened.version_is_current());
        assert!(reopened.reopen_renamed_same_content(&renamed).is_err());
    }

    #[test]
    fn directory_stamp_for_watch_recounts_small_and_version_changed_folders() {
        let workspace = tempfile::tempdir().unwrap();
        fs::write(workspace.path().join("a.png"), b"a").unwrap();
        let initial = super::directory_stamp(workspace.path()).unwrap();
        assert_eq!(initial.child_count, 1);

        // Small directory always recounts immediately on tick 1.
        let unchanged =
            super::directory_stamp_for_watch(workspace.path(), Some(initial), 1).unwrap();
        assert!(unchanged == initial);

        fs::write(workspace.path().join("b.png"), b"b").unwrap();
        let updated = super::directory_stamp_for_watch(workspace.path(), Some(initial), 1).unwrap();
        assert_eq!(updated.child_count, 2);

        // Large-folder fast path skips read_dir when identity+version match on
        // non-periodic ticks, then recounts on every 8th tick.
        let simulated_large = super::DirectoryStamp {
            child_count: 512,
            ..updated
        };
        let fast =
            super::directory_stamp_for_watch(workspace.path(), Some(simulated_large), 3).unwrap();
        assert_eq!(fast.child_count, 512);
        let periodic =
            super::directory_stamp_for_watch(workspace.path(), Some(simulated_large), 8).unwrap();
        assert_eq!(periodic.child_count, 2);
    }

    #[test]
    fn ranged_witness_validates_bounds_and_rejects_append_truncate_or_mtime_change() {
        let workspace = TempWorkspace::new("ranged_witness_bounds").unwrap();
        let path = workspace.path().join("shot.cr3");
        let payload = vec![0x42_u8; 4096];
        fs::write(&path, &payload).unwrap();
        let digest = super::sha256_slices(&[&payload[..128], &payload[2048..2064]]).unwrap();
        let mut source = super::ImageSource::open_preview_while(&path, || true).unwrap();

        // Validation rejections.
        assert!(source.set_ranged_witness(vec![], 4096, digest).is_err());
        assert!(
            source
                .set_ranged_witness(vec![(0, 0)], 4096, digest)
                .is_err()
        );
        assert!(
            source
                .set_ranged_witness(vec![(4090, 16)], 4096, digest)
                .is_err()
        );
        assert!(
            source
                .set_ranged_witness(vec![(0, 128), (64, 128)], 4096, digest)
                .is_err()
        );
        assert!(
            source
                .set_ranged_witness(vec![(0, 128)], 0, digest)
                .is_err()
        );

        // Attach valid witness.
        source
            .set_ranged_witness(vec![(0, 128), (2048, 16)], 4096, digest)
            .unwrap();
        let mut hasher = super::WitnessHasher::new().unwrap();
        hasher.update(&payload[..128]).unwrap();
        hasher.update(&payload[2048..2064]).unwrap();
        assert_eq!(hasher.finish().unwrap(), digest);

        // Appending bytes to a renamed file must fail verification.
        let appended_path = workspace.path().join("appended.cr3");
        let mut appended = payload.clone();
        appended.extend_from_slice(&[0x99; 512]);
        fs::write(&path, &appended).unwrap();
        fs::rename(&path, &appended_path).unwrap();
        assert!(source.reopen_renamed_same_content(&appended_path).is_err());

        // Tail-truncating bytes must also fail verification.
        let trunc_path = workspace.path().join("truncated.cr3");
        fs::write(&appended_path, &payload[..3000]).unwrap();
        fs::rename(&appended_path, &trunc_path).unwrap();
        assert!(source.reopen_renamed_same_content(&trunc_path).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn directory_source_rename_and_link_noclobber_stay_handle_relative() {
        let workspace = TempWorkspace::new("fs_dir_at_ops").unwrap();
        let dir = super::DirectorySource::open(workspace.path()).unwrap();
        let src = workspace.path().join("tmp.bin");
        let dst = workspace.path().join("out.bin");
        fs::write(&src, b"first").unwrap();

        assert!(
            dir.rename_entry_at("a/b".as_ref(), "out.bin".as_ref())
                .is_err()
        );
        assert!(
            dir.install_noclobber_at("..".as_ref(), "out.bin".as_ref())
                .is_err()
        );

        dir.install_noclobber_at("tmp.bin".as_ref(), "out.bin".as_ref())
            .unwrap();
        assert!(!src.exists());
        assert_eq!(fs::read(&dst).unwrap(), b"first");

        fs::write(&src, b"second").unwrap();
        let err = dir
            .install_noclobber_at("tmp.bin".as_ref(), "out.bin".as_ref())
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&src).unwrap(), b"second");
        assert_eq!(fs::read(&dst).unwrap(), b"first");

        dir.rename_entry_at("tmp.bin".as_ref(), "out.bin".as_ref())
            .unwrap();
        assert!(!src.exists());
        assert_eq!(fs::read(&dst).unwrap(), b"second");
    }
}
