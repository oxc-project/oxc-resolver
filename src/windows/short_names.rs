use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Component, Path, PathBuf},
};

/// Replaces 8.3 short names (`VITE-8~1`) in the symlink `target` of `link` with their long names,
/// so that a file reached through the link has a single path.
pub fn expand_short_names(link: &Path, target: PathBuf) -> PathBuf {
    // Every short name Windows generates contains a `~`.
    if !target.as_os_str().as_encoded_bytes().contains(&b'~') {
        return target;
    }
    let Some(path) = link.parent().map(|dir| dir.join(&target)) else { return target };
    let Some(long_path) = long_path_name(&path) else { return target };
    // `GetLongPathNameW` only renames components, so `target` matches the last ones.
    let count = long_path.components().count();
    if count != path.components().count() {
        return target;
    }
    let long_components = long_path.components().skip(count - target.components().count());
    target
        .components()
        .zip(long_components)
        .map(|(component, long_component)| match (component, long_component) {
            // A name that differs only in case is not a short name, so it keeps its spelling.
            (Component::Normal(name), Component::Normal(long_name))
                if !name.eq_ignore_ascii_case(long_name) =>
            {
                long_name
            }
            _ => component.as_os_str(),
        })
        .collect()
}

fn long_path_name(path: &Path) -> Option<PathBuf> {
    use windows::{Win32::Storage::FileSystem::GetLongPathNameW, core::HSTRING};

    let path = HSTRING::from_wide(&super::metadata::maybe_verbatim(path).ok()?);
    let mut buffer = vec![0; 512];
    loop {
        // SAFETY: Win32 API call
        let length = unsafe { GetLongPathNameW(&path, Some(&mut buffer)) } as usize;
        if length == 0 {
            return None;
        }
        if length < buffer.len() {
            buffer.truncate(length);
            return super::strip_windows_prefix(PathBuf::from(OsString::from_wide(&buffer))).ok();
        }
        // The buffer is too small, and `length` is the size it needs.
        buffer.resize(length, 0);
    }
}
