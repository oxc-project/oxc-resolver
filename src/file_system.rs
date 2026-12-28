#[cfg(feature = "yarn_pnp")]
use std::sync::Arc;
use std::{
    cfg_select, fs, io,
    path::{Path, PathBuf},
};

#[cfg(feature = "yarn_pnp")]
use pnp::fs::{LruZipCache, VPath, VPathInfo, ZipCache};

use crate::ResolveError;

/// File System abstraction used for `ResolverGeneric`
pub trait FileSystem: Send + Sync {
    #[cfg(feature = "yarn_pnp")]
    fn new(yarn_pnp: bool) -> Self
    where
        Self: Sized;

    #[cfg(not(feature = "yarn_pnp"))]
    fn new() -> Self
    where
        Self: Sized;

    /// An optional complete listing for ruling out missing children. Leave this
    /// disabled for virtual filesystems or filesystems with additional aliases.
    #[doc(hidden)]
    fn read_directory(&self, _path: &Path) -> Option<fs::ReadDir> {
        None
    }

    /// See [std::fs::read]
    ///
    /// # Errors
    ///
    /// * See [std::fs::read]
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;

    /// See [std::fs::read_to_string]
    ///
    /// # Errors
    ///
    /// * See [std::fs::read_to_string]
    fn read_to_string(&self, path: &Path) -> io::Result<String>;

    /// See [std::fs::metadata]
    ///
    /// # Errors
    /// See [std::fs::metadata]
    /// ## Warning
    /// Use `&Path` instead of a generic `P: AsRef<Path>` here,
    /// because object safety requirements, it is especially useful, when
    /// you want to store multiple `dyn FileSystem` in a `Vec` or use a `ResolverGeneric<Fs>` in
    /// napi env.
    fn metadata(&self, path: &Path) -> io::Result<FileMetadata>;

    /// See [std::fs::symlink_metadata]
    ///
    /// # Errors
    ///
    /// See [std::fs::symlink_metadata]
    /// ## Warning
    /// Use `&Path` instead of a generic `P: AsRef<Path>` here,
    /// because object safety requirements, it is especially useful, when
    /// you want to store multiple `dyn FileSystem` in a `Vec` or use a `ResolverGeneric<Fs>` in
    /// napi env.
    fn symlink_metadata(&self, path: &Path) -> io::Result<FileMetadata>;

    /// Returns the resolution of a symbolic link.
    ///
    /// # Errors
    /// * Returns an error of [`ResolveError::IOError`] kind if there is an IO error invoking [`std::fs::read_link`].
    /// * Returns an error of [`ResolveError::PathNotSupported`] kind if the symlink target cannot be represented
    ///   as a path that can be consumed by the `import`/`require` syntax of Node.js.
    ///   Caller should not try to follow the symlink in this case.
    ///
    /// See [std::fs::read_link]
    fn read_link(&self, path: &Path) -> Result<PathBuf, ResolveError>;

    /// Returns the canonical, absolute form of a path with all intermediate components normalized.
    ///
    /// # Errors
    ///
    /// See [std::fs::canonicalize]
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf>;
}

/// Metadata information about a file
#[derive(Debug, Clone, Copy)]
pub struct FileMetadata {
    pub(crate) is_file: bool,
    pub(crate) is_dir: bool,
    pub(crate) is_symlink: bool,
}

impl FileMetadata {
    #[must_use]
    pub const fn new(is_file: bool, is_dir: bool, is_symlink: bool) -> Self {
        Self { is_file, is_dir, is_symlink }
    }

    #[must_use]
    pub const fn is_file(self) -> bool {
        self.is_file
    }

    #[must_use]
    pub const fn is_dir(self) -> bool {
        self.is_dir
    }

    #[must_use]
    pub const fn is_symlink(self) -> bool {
        self.is_symlink
    }
}

#[cfg(target_os = "windows")]
impl From<crate::windows::SymlinkMetadata> for FileMetadata {
    fn from(value: crate::windows::SymlinkMetadata) -> Self {
        Self::new(value.is_file, value.is_dir, value.is_symlink)
    }
}

#[cfg(feature = "yarn_pnp")]
impl From<pnp::fs::FileType> for FileMetadata {
    fn from(value: pnp::fs::FileType) -> Self {
        Self::new(value == pnp::fs::FileType::File, value == pnp::fs::FileType::Directory, false)
    }
}

impl From<fs::Metadata> for FileMetadata {
    fn from(metadata: fs::Metadata) -> Self {
        Self::new(metadata.is_file(), metadata.is_dir(), metadata.is_symlink())
    }
}

#[cfg(not(feature = "yarn_pnp"))]
#[derive(Clone)]
pub struct FileSystemOs;

#[cfg(feature = "yarn_pnp")]
#[derive(Clone)]
pub struct FileSystemOs {
    // `Arc` so `FileSystemOs` is cheaply `Clone`: clones share the same pnp zip cache.
    pnp_lru: Arc<LruZipCache<Vec<u8>>>,
    yarn_pnp: bool,
}

impl std::fmt::Debug for FileSystemOs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileSystemOs").finish()
    }
}

impl FileSystemOs {
    /// # Errors
    ///
    /// See [std::io::ErrorKind::InvalidData]
    #[inline]
    pub fn validate_string(bytes: Vec<u8>) -> io::Result<String> {
        // `simdutf8` is faster than `std::str::from_utf8` which `fs::read_to_string` uses internally
        if simdutf8::basic::from_utf8(&bytes).is_err() {
            // Same error as `fs::read_to_string` produces (`io::Error::INVALID_UTF8`)
            #[cold]
            fn invalid_utf8_error() -> io::Error {
                io::Error::new(io::ErrorKind::InvalidData, "stream did not contain valid UTF-8")
            }
            return Err(invalid_utf8_error());
        }
        // SAFETY: `simdutf8` has ensured it's a valid UTF-8 string
        Ok(unsafe { String::from_utf8_unchecked(bytes) })
    }

    /// # Errors
    ///
    /// See [std::fs::read_to_string]
    pub fn read_to_string(path: &Path) -> io::Result<String> {
        let bytes = std::fs::read(path)?;
        Self::validate_string(bytes)
    }

    /// # Errors
    ///
    /// See [std::fs::metadata]
    #[inline]
    pub fn metadata(path: &Path) -> io::Result<FileMetadata> {
        cfg_select! {
            target_os = "windows" => {
                let result = crate::windows::symlink_metadata(path)?;
                if result.is_symlink {
                    return fs::metadata(path).map(FileMetadata::from);
                }
                Ok(result.into())
            }
            target_os = "linux" => {
                use rustix::fs::{AtFlags, CWD, FileType, StatxFlags};
                match rustix::fs::statx(CWD, path, AtFlags::STATX_DONT_SYNC, StatxFlags::TYPE) {
                    Ok(statx) => {
                        let file_type = FileType::from_raw_mode(statx.stx_mode.into());
                        Ok(FileMetadata::new(file_type.is_file(), file_type.is_dir(), file_type.is_symlink()))
                    }
                    Err(rustix::io::Errno::NOSYS) => {
                        // statx is not available (kernel < 4.11), fall back to fs::metadata
                        fs::metadata(path).map(FileMetadata::from)
                    }
                    Err(err) => Err(err.into()),
                }
            }
            _ => {
                fs::metadata(path).map(FileMetadata::from)
            }
        }
    }

    /// # Errors
    ///
    /// See [std::fs::symlink_metadata]
    #[inline]
    pub fn symlink_metadata(path: &Path) -> io::Result<FileMetadata> {
        cfg_select! {
            target_os = "windows" => {
                Ok(crate::windows::symlink_metadata(path)?.into())
            }
            target_os = "linux" => {
                use rustix::fs::{AtFlags, CWD, FileType, StatxFlags};
                match rustix::fs::statx(CWD, path, AtFlags::SYMLINK_NOFOLLOW, StatxFlags::TYPE) {
                    Ok(statx) => {
                        let file_type = FileType::from_raw_mode(statx.stx_mode.into());
                        Ok(FileMetadata::new(file_type.is_file(), file_type.is_dir(), file_type.is_symlink()))
                    }
                    Err(rustix::io::Errno::NOSYS) => {
                        // statx is not available (kernel < 4.11), fall back to fs::symlink_metadata
                        fs::symlink_metadata(path).map(FileMetadata::from)
                    }
                    Err(err) => Err(err.into()),
                }
            }
            _ => {
                fs::symlink_metadata(path).map(FileMetadata::from)
            }
        }
    }

    /// # Errors
    ///
    /// See [std::fs::read_link]
    #[inline]
    pub fn read_link(path: &Path) -> Result<PathBuf, ResolveError> {
        let target = fs::read_link(path)?;
        cfg_select! {
            target_os = "windows" => {
                let target = crate::windows::strip_windows_prefix(target)?;
                let target = crate::windows::match_drive_letter_case(path, target);
                Ok(crate::windows::expand_short_names(path, target))
            }
            _ => Ok(target),
        }
    }

    /// # Errors
    ///
    /// See [std::fs::canonicalize]
    #[inline]
    pub fn canonicalize(path: &Path) -> io::Result<PathBuf> {
        fs::canonicalize(path)
    }
}

impl FileSystem for FileSystemOs {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn read_directory(&self, path: &Path) -> Option<fs::ReadDir> {
        #[cfg(feature = "yarn_pnp")]
        if self.yarn_pnp {
            return None;
        }

        // Avoid even opening large directories. Size is only a hint: APFS
        // typically reports 32 bytes per entry, ext4 at least one block.
        let max_size = if cfg!(target_os = "macos") { 32 * 32 } else { 4096 };
        if fs::metadata(path).ok()?.len() > max_size {
            return None;
        }

        // Skip virtual mounts and filesystems with aliases absent from readdir
        // (e.g. FAT short names). Check the mount of this particular directory.
        let mount = rustix::fs::statfs(path).ok()?;
        #[cfg(target_os = "macos")]
        if !mount.f_fstypename.map(i8::cast_unsigned).starts_with(b"apfs\0") {
            return None;
        }
        #[cfg(target_os = "linux")]
        // ext2/3/4, XFS, tmpfs
        if !matches!(mount.f_type, 0xef53 | 0x5846_5342 | 0x0102_1994) {
            return None;
        }
        fs::read_dir(path).ok()
    }

    #[cfg(feature = "yarn_pnp")]
    fn new(yarn_pnp: bool) -> Self {
        Self { pnp_lru: Arc::new(LruZipCache::new(50, pnp::fs::open_zip_via_read_p)), yarn_pnp }
    }

    #[cfg(not(feature = "yarn_pnp"))]
    fn new() -> Self {
        Self
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        #[cfg(feature = "yarn_pnp")]
        if self.yarn_pnp {
            return match VPath::from(path)? {
                VPath::Zip(info) => self.pnp_lru.read(info.physical_base_path(), info.zip_path),
                VPath::Virtual(info) => fs::read(info.physical_base_path()),
                VPath::Native(path) => fs::read(path),
            };
        }
        fs::read(path)
    }

    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        let bytes = self.read(path)?;
        Self::validate_string(bytes)
    }

    fn metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        #[cfg(feature = "yarn_pnp")]
        if self.yarn_pnp {
            return match VPath::from(path)? {
                VPath::Zip(info) => self
                    .pnp_lru
                    .file_type(info.physical_base_path(), info.zip_path)
                    .map(FileMetadata::from),
                VPath::Virtual(info) => Self::metadata(&info.physical_base_path()),
                VPath::Native(path) => Self::metadata(&path),
            };
        }
        Self::metadata(path)
    }

    fn symlink_metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        // Mirror `metadata`'s virtual-path translation. Without it, `lstat`-ing a
        // virtual or zip path directly stats a path that may not physically exist, so
        // canonicalization cannot detect symlinks correctly under Yarn PnP. Zip entries
        // are never symlinks, so reuse the same file-type lookup as `metadata`.
        #[cfg(feature = "yarn_pnp")]
        if self.yarn_pnp {
            return match VPath::from(path)? {
                VPath::Zip(info) => self
                    .pnp_lru
                    .file_type(info.physical_base_path(), info.zip_path)
                    .map(FileMetadata::from),
                VPath::Virtual(info) => Self::symlink_metadata(&info.physical_base_path()),
                VPath::Native(path) => Self::symlink_metadata(&path),
            };
        }
        Self::symlink_metadata(path)
    }

    fn read_link(&self, path: &Path) -> Result<PathBuf, ResolveError> {
        #[cfg(feature = "yarn_pnp")]
        if self.yarn_pnp {
            return match VPath::from(path)? {
                VPath::Zip(info) => Self::read_link(&info.physical_base_path().join(info.zip_path)),
                VPath::Virtual(info) => Self::read_link(&info.physical_base_path()),
                VPath::Native(path) => Self::read_link(&path),
            };
        }
        Self::read_link(path)
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        #[cfg(feature = "yarn_pnp")]
        if self.yarn_pnp {
            return match VPath::from(path)? {
                VPath::Zip(info) => {
                    Self::canonicalize(&info.physical_base_path().join(info.zip_path))
                }
                VPath::Virtual(info) => Self::canonicalize(&info.physical_base_path()),
                VPath::Native(path) => Self::canonicalize(&path),
            };
        }
        Self::canonicalize(path)
    }
}

#[test]
fn metadata() {
    let meta = FileMetadata { is_file: true, is_dir: true, is_symlink: true };
    assert_eq!(
        format!("{meta:?}"),
        "FileMetadata { is_file: true, is_dir: true, is_symlink: true }"
    );
}

#[test]
fn file_metadata_getters() {
    let file_meta = FileMetadata::new(true, false, false);
    assert!(file_meta.is_file());
    assert!(!file_meta.is_dir());
    assert!(!file_meta.is_symlink());

    let dir_meta = FileMetadata::new(false, true, false);
    assert!(!dir_meta.is_file());
    assert!(dir_meta.is_dir());
    assert!(!dir_meta.is_symlink());

    let symlink_meta = FileMetadata::new(false, false, true);
    assert!(!symlink_meta.is_file());
    assert!(!symlink_meta.is_dir());
    assert!(symlink_meta.is_symlink());
}
