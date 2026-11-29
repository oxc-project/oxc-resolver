use std::{
    ffi::{OsStr, OsString},
    fs::{self, canonicalize},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};

use thiserror::Error;

use crate::{ResolveOptions, Resolver};

/// Converts a Win32 drive letter or mounted folder into DOS device path, e.g.:
/// `\\?\Volume{GUID}\`
pub fn volume_name_from_mount_point<S: AsRef<OsStr>>(
    mount_point: S,
) -> Result<OsString, Win32Error> {
    use windows_sys::Win32::{
        Foundation::GetLastError, Storage::FileSystem::GetVolumeNameForVolumeMountPointW,
    };

    const BUFFER_SIZE: u32 = 64;
    let mount_point: Vec<u16> = mount_point.as_ref().encode_wide().chain(Some(0)).collect();
    // A reasonable size for the buffer to accommodate the largest possible volume GUID path is 50 characters.
    let mut buffer = vec![0; BUFFER_SIZE as usize];
    // SAFETY: Win32 API call
    unsafe {
        // https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getvolumenameforvolumemountpointw
        if GetVolumeNameForVolumeMountPointW(mount_point.as_ptr(), buffer.as_mut_ptr(), BUFFER_SIZE)
            == 0
        {
            Err(Win32Error { error_code: GetLastError() })
        } else {
            let length = buffer.iter().position(|&c| c == 0).unwrap();
            Ok(OsString::from_wide(&buffer[..length]))
        }
    }
}

pub fn get_dos_device_path<P: AsRef<Path>>(path: P) -> Result<PathBuf, Win32Error> {
    let path = path.as_ref();
    assert!(path.has_root(), "Expected a path with a root");

    let root = {
        // lpszVolumeMountPoint: The string must end with a trailing backslash ('\').
        let mut root = OsString::from(path.components().next().unwrap().as_os_str());
        root.push(r"\");
        root
    };
    let mut volume_name_root: Vec<u16> =
        volume_name_from_mount_point(root)?.encode_wide().collect();
    if volume_name_root.starts_with(&[92, 92, 63, 92] /* \\?\ */) {
        // Replace \\?\ with \\.\
        // While both is a valid DOS device path, "\\?\" won't be accepted by most of the IO operations.
        volume_name_root[2] = u16::from(b'.');
    }

    let mut dos_device_path = PathBuf::from(OsString::from_wide(&volume_name_root));
    dos_device_path.extend(path.components().skip(1));

    Ok(dos_device_path)
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("Win32 Error (GetLastError: {error_code:#X})")]
pub struct Win32Error {
    /// https://learn.microsoft.com/en-us/windows/win32/debug/system-error-codes
    pub error_code: u32,
}

#[test]
fn test_get_dos_device_path() {
    let root = super::fixture_root();
    println!("Fixture root: {root:?}");
    let dos_device_path = get_dos_device_path(&root).unwrap();
    println!("Dos device path: {dos_device_path:?}");

    // On Windows, canonicalize will resolve any path (traditional or DOS device path)
    // into a DOS device path with drive letter (e.g., r"\\?\D:\foo\bar.js").
    // https://doc.rust-lang.org/std/fs/fn.canonicalize.html
    let canonical_dos_device_path = canonicalize(&dos_device_path).unwrap();
    println!("-> Canonicalized: {canonical_dos_device_path:?}");

    // So eventually, the canonicalized path should be exactly the same.
    assert_eq!(canonical_dos_device_path, canonicalize(root).unwrap());
}

#[test]
fn forward_slash_path_resolved_to_backslash() {
    let expected = super::fixture_root().join("enhanced-resolve").join("lib").join("index.js");
    // Convert to forward-slash absolute path string for use as specifier
    let specifier = expected.to_string_lossy().replace('\\', "/");

    let resolver_with_symlinks = Resolver::default(); // symlinks: true
    let resolver_without_symlinks =
        Resolver::new(ResolveOptions { symlinks: false, ..ResolveOptions::default() });

    // Directory doesn't matter for absolute specifiers; use fixture root
    let dir = super::fixture_root();

    let expected = expected.to_string_lossy().to_string();

    let resolved = resolver_with_symlinks
        .resolve(&dir, &specifier)
        .map(|r| r.into_path_buf().to_string_lossy().to_string());
    assert_eq!(resolved, Ok(expected.clone()), "symlinks: true");

    let resolved = resolver_without_symlinks
        .resolve(&dir, &specifier)
        .map(|r| r.into_path_buf().to_string_lossy().to_string());
    assert_eq!(resolved, Ok(expected), "symlinks: false");
}

fn short_path(path: &Path) -> Option<PathBuf> {
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;

    const BUFFER_SIZE: u32 = 1024;
    let path_wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut buffer = vec![0; BUFFER_SIZE as usize];
    // SAFETY: Win32 API call
    let length = unsafe { GetShortPathNameW(path_wide.as_ptr(), buffer.as_mut_ptr(), BUFFER_SIZE) };
    if length == 0 || length >= BUFFER_SIZE {
        return None;
    }
    let short_path = PathBuf::from(OsString::from_wide(&buffer[..length as usize]));
    (short_path != path).then_some(short_path)
}

fn junction(original: &Path, link: &Path) {
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([link, original])
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn symlink_targets_with_short_names() {
    let dir = std::env::temp_dir().join(format!("oxc-resolver-short-names-{}", std::process::id()));
    _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("lib")).unwrap();
    fs::write(dir.join("lib").join("index.js"), "").unwrap();
    let long_dir = crate::windows::strip_windows_prefix(canonicalize(&dir).unwrap()).unwrap();
    // Skip test if the volume doesn't create short names
    let Some(short_dir) = short_path(&long_dir) else {
        _ = fs::remove_dir_all(&dir);
        return;
    };
    let (long_name, short_name) = (long_dir.file_name().unwrap(), short_dir.file_name().unwrap());
    let lowercase_parent =
        PathBuf::from(long_dir.parent().unwrap().as_os_str().to_ascii_lowercase());

    junction(&short_dir.join("lib"), &long_dir.join("short-link"));
    junction(&lowercase_parent.join(short_name).join("lib"), &long_dir.join("lowercase-link"));
    let relative_link = std::os::windows::fs::symlink_dir(
        Path::new("..").join(short_name).join("lib"),
        long_dir.join("relative-link"),
    );

    let resolver = Resolver::default();
    let resolve = |specifier: &str| resolver.resolve(&long_dir, specifier).unwrap().into_path_buf();
    let expected = long_dir.join("lib").join("index.js");
    assert_eq!(resolve("./short-link/index.js"), expected);
    // Only the short names change.
    assert_eq!(
        resolve("./lowercase-link/index.js"),
        lowercase_parent.join(long_name).join("lib").join("index.js")
    );
    // Skip if the process can't create symlinks
    if relative_link.is_ok() {
        assert_eq!(resolve("./relative-link/index.js"), expected);
    }

    _ = fs::remove_dir_all(&dir);
}
