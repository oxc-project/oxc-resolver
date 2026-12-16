use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

mod metadata;
mod short_names;

pub use metadata::{SymlinkMetadata, symlink_metadata};
pub use short_names::expand_short_names;

use crate::ResolveError;

/// When applicable, converts a [DOS device path](https://learn.microsoft.com/en-us/dotnet/standard/io/file-path-formats#dos-device-paths)
/// to a normal path (usually, "Traditional DOS paths" or "UNC path") that can be consumed by the `import`/`require` syntax of Node.js.
///
/// # Errors
/// Returns error of [`ResolveError::PathNotSupported`] kind if the path cannot be represented as a normal path.
pub fn strip_windows_prefix(path: PathBuf) -> Result<PathBuf, ResolveError> {
    // See https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file
    let path_bytes = path.as_os_str().as_encoded_bytes();

    let path = if let Some(p) =
        path_bytes.strip_prefix(br"\\?\UNC\").or_else(|| path_bytes.strip_prefix(br"\\.\UNC\"))
    {
        // UNC paths
        // SAFETY: `as_encoded_bytes` ensures `p` is valid path bytes
        unsafe {
            PathBuf::from(std::ffi::OsStr::from_encoded_bytes_unchecked(&[br"\\", p].concat()))
        }
    } else if let Some(p) =
        path_bytes.strip_prefix(br"\\?\").or_else(|| path_bytes.strip_prefix(br"\\.\"))
    {
        // Assuming traditional DOS path "\\?\C:\"
        if p[1] != b':' {
            // E.g.,
            // \\?\Volume{b75e2c83-0000-0000-0000-602f00000000}
            // \\?\BootPartition\
            // It seems nodejs does not support DOS device paths with Volume GUIDs.
            // This can happen if the path points to a Mounted Volume without a drive letter.
            #[cold]
            fn unsupported_path_error(path: PathBuf) -> ResolveError {
                ResolveError::PathNotSupported(path)
            }
            return Err(unsupported_path_error(path));
        }
        // SAFETY: `as_encoded_bytes` ensures `p` is valid path bytes
        unsafe { PathBuf::from(std::ffi::OsStr::from_encoded_bytes_unchecked(p)) }
    } else {
        path
    };

    Ok(path)
}

/// Spells the drive letter of the symlink `target` of `link` like the drive letter of `link`.
///
/// A target keeps the drive-letter case it was written with, e.g. `C:\project\dep` for a link in
/// `c:\project\node_modules`. Without this, a file reached both directly and through the link
/// would have two paths that differ only in the drive-letter case.
pub fn match_drive_letter_case(link: &Path, target: PathBuf) -> PathBuf {
    let (Some(link_drive), Some(target_drive)) = (drive_letter(link), drive_letter(&target)) else {
        return target;
    };
    if link_drive == target_drive || !link_drive.eq_ignore_ascii_case(&target_drive) {
        return target;
    }
    let mut bytes = target.into_os_string().into_encoded_bytes();
    bytes[0] = link_drive;
    // SAFETY: `bytes` come from `into_encoded_bytes`, and replacing an ASCII byte with another
    // ASCII byte keeps them valid.
    PathBuf::from(unsafe { OsString::from_encoded_bytes_unchecked(bytes) })
}

fn drive_letter(path: &Path) -> Option<u8> {
    match path.as_os_str().as_encoded_bytes() {
        [drive, b':', ..] if drive.is_ascii_alphabetic() => Some(*drive),
        _ => None,
    }
}

#[test]
fn test_match_drive_letter_case() {
    let cases = [
        (r"c:\project\node_modules\dep", r"C:\project\dep", r"c:\project\dep"),
        (r"C:\project\node_modules\dep", r"c:\project\dep", r"C:\project\dep"),
        (r"c:\project\node_modules\dep", r"c:\project\dep", r"c:\project\dep"),
        // Another drive, a UNC path or a relative path is kept as is.
        (r"c:\project\node_modules\dep", r"D:\dep", r"D:\dep"),
        (r"c:\project\node_modules\dep", r"\\server\share\dep", r"\\server\share\dep"),
        (r"c:\project\node_modules\dep", r"..\dep", r"..\dep"),
        (r"\\server\share\node_modules\dep", r"C:\project\dep", r"C:\project\dep"),
    ];

    for (link, target, expected) in cases {
        let actual = match_drive_letter_case(Path::new(link), PathBuf::from(target));
        assert_eq!(actual.as_os_str(), expected, "{link} -> {target}");
    }
}

#[test]
fn test_strip_windows_prefix() {
    let pass = [
        (r"C:\Users\user\Documents\", r"C:\Users\user\Documents\"),
        (r"C:\Users\user\Documents\file1.txt", r"C:\Users\user\Documents\file1.txt"),
        (r"\\?\C:\Users\user\Documents\", r"C:\Users\user\Documents\"),
        (r"\\?\C:\Users\user\Documents\file1.txt", r"C:\Users\user\Documents\file1.txt"),
        (r"\\.\C:\Users\user\Documents\file2.txt", r"C:\Users\user\Documents\file2.txt"),
        (r"\\?\UNC\server\share\file3.txt", r"\\server\share\file3.txt"),
    ];

    for (path, expected) in pass {
        assert_eq!(strip_windows_prefix(PathBuf::from(path)), Ok(PathBuf::from(expected)));
    }

    let fail = [
        r"\\?\Volume{c8ec34d8-3ba6-45c3-9b9d-3e4148e12d00}\file4.txt",
        r"\\?\BootPartition\file4.txt",
    ];

    for path in fail {
        assert_eq!(
            strip_windows_prefix(PathBuf::from(path)),
            Err(crate::ResolveError::PathNotSupported(PathBuf::from(path)))
        );
    }
}
