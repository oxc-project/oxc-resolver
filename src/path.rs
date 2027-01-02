//! Path Utilities
//!
//! Code adapted from the following libraries
//! * [path-absolutize](https://docs.rs/path-absolutize)
//! * [normalize_path](https://docs.rs/normalize-path)
use std::{
    cfg_select,
    ffi::OsStr,
    path::{Component, Path, PathBuf},
};

pub const SLASH_START: &[char; 2] = &['/', '\\'];

/// Whether a path starts with a relative path component (`.` or `..`).
///
/// Matches TypeScript's `pathIsRelative` helper (`/^\.\.?(?:$|[\\/])/`).
#[inline]
pub fn is_path_relative(path: &str) -> bool {
    let bytes = path.as_bytes();
    if bytes.first() != Some(&b'.') {
        return false;
    }
    match bytes.get(1) {
        None | Some(b'/' | b'\\') => true,
        Some(b'.') => matches!(bytes.get(2), None | Some(b'/' | b'\\')),
        _ => false,
    }
}

/// Extension trait to add path normalization to std's [`Path`].
pub trait PathUtil {
    /// Normalize this path without performing I/O.
    ///
    /// All redundant separator and up-level references are collapsed.
    ///
    /// However, this does not resolve links.
    fn normalize(&self) -> PathBuf;

    /// Like `normalize`, but don't require the path to be absolute.
    fn normalize_relative(&self) -> PathBuf;

    /// Normalize with subpath assuming this path is normalized without performing I/O.
    ///
    /// All redundant separator and up-level references are collapsed.
    ///
    /// However, this does not resolve links.
    fn normalize_with<P: AsRef<Path>>(&self, subpath: P) -> PathBuf;

    /// Defined in ESM PACKAGE_TARGET_RESOLVE
    /// If target split on "/" or "\" contains any "", ".", "..", or "node_modules" segments after the first "." segment, case insensitive and including percent encoded variants
    fn is_invalid_exports_target(&self) -> bool;
}

impl PathUtil for Path {
    // https://github.com/parcel-bundler/parcel/blob/e0b99c2a42e9109a9ecbd6f537844a1b33e7faf5/packages/utils/node-resolver-rs/src/path.rs#L7
    fn normalize(&self) -> PathBuf {
        let mut components = self.components().peekable();
        let mut ret = if let Some(c @ Component::Prefix(..)) = components.peek() {
            let buf = PathBuf::from(c.as_os_str());
            components.next();
            buf
        } else {
            PathBuf::new()
        };

        for component in components {
            match component {
                Component::Prefix(..) => unreachable!("Path {:?}", self),
                Component::RootDir => {
                    ret.push(component.as_os_str());
                }
                Component::CurDir => {}
                Component::ParentDir => {
                    ret.pop();
                }
                Component::Normal(c) => {
                    ret.push(c);
                }
            }
        }

        ret
    }

    fn normalize_relative(&self) -> PathBuf {
        let mut normalized = PathBuf::new();
        for comp in self.components() {
            match comp {
                Component::ParentDir => {
                    if !normalized.pop() {
                        normalized.push(Component::ParentDir);
                    }
                }
                Component::CurDir => {}
                comp => normalized.push(comp),
            }
        }
        normalized
    }

    // https://github.com/parcel-bundler/parcel/blob/e0b99c2a42e9109a9ecbd6f537844a1b33e7faf5/packages/utils/node-resolver-rs/src/path.rs#L37
    #[inline]
    fn normalize_with<B: AsRef<Self>>(&self, subpath: B) -> PathBuf {
        // Forward to a single non-generic instantiation so the many `AsRef<Path>`
        // call sites don't each monomorphize the full body (binary-size win).
        normalize_with_impl(self, subpath.as_ref())
    }

    fn is_invalid_exports_target(&self) -> bool {
        self.components().enumerate().any(|(index, c)| match c {
            Component::ParentDir => true,
            Component::CurDir => index > 0,
            Component::Normal(c) => c.eq_ignore_ascii_case("node_modules"),
            _ => false,
        })
    }
}

// Non-generic body of [`PathUtil::normalize_with`]. Kept out of the generic method so it is
// compiled once instead of once per `AsRef<Path>` argument type at the call sites.
fn normalize_with_impl(base: &Path, subpath: &Path) -> PathBuf {
    let mut ret = PathBuf::with_capacity(base.as_os_str().len() + 1 + subpath.as_os_str().len());
    if join_plain(&mut ret, base, subpath) {
        return ret;
    }

    let mut components = subpath.components();

    let Some(head) = components.next() else { return subpath.to_path_buf() };

    if matches!(head, Component::Prefix(..) | Component::RootDir) {
        return subpath.to_path_buf();
    }

    ret.push(base);
    // Fold `head` in by hand rather than `std::iter::once(head).chain(components)`, whose
    // `Chain<Once<_>, Components>` adapter bloats the stack frame.
    push_normalized_component(&mut ret, head);
    for component in components {
        push_normalized_component(&mut ret, component);
    }

    ret
}

/// Writes `base` joined with `subpath` to `ret`, for the shape that nearly every relative
/// specifier and `package.json` target has: any number of `./` and `../`, and then names only.
///
/// The result is the one of [`push_normalized_component`] for each component of `subpath`. That
/// walks over `ret` again for every `..` it pops and every name it pushes; here `base` is cut to
/// the directory the names go in, and both parts are copied once.
///
/// Returns `false` and leaves `ret` as it is for any other shape: an absolute or empty `subpath`,
/// a `.`, `..` or empty component after the first name, or one at the end of `base` where `..`
/// has to look at it.
#[cfg(unix)]
pub fn join_plain(ret: &mut PathBuf, base: &Path, subpath: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;

    let mut base = base.as_os_str().as_bytes();
    let mut names = subpath.as_os_str().as_bytes();
    if matches!(names, [] | [b'/', ..]) {
        return false;
    }
    loop {
        names = match names {
            [b'.', b'.', b'/', tail @ ..] => {
                let Some(parent) = plain_parent(base) else { return false };
                base = parent;
                tail
            }
            b".." => {
                let Some(parent) = plain_parent(base) else { return false };
                base = parent;
                &[]
            }
            [b'.', b'/', tail @ ..] => tail,
            b"." => &[],
            _ => break,
        };
    }
    // `dir/` is `dir`.
    if let [tail @ .., b'/'] = names {
        names = tail;
    }
    if !names.is_empty() {
        let mut start = 0;
        for end in memchr::memchr_iter(b'/', names).chain([names.len()]) {
            if matches!(&names[start..end], b"" | b"." | b"..") {
                return false;
            }
            start = end + 1;
        }
    }

    ret.clear();
    let ret = ret.as_mut_os_string();
    ret.push(OsStr::from_bytes(base));
    if !names.is_empty() {
        if base.last().is_some_and(|last| *last != b'/') {
            ret.push("/");
        }
        ret.push(OsStr::from_bytes(names));
    }
    true
}

#[cfg(not(unix))]
pub fn join_plain(_ret: &mut PathBuf, _base: &Path, _subpath: &Path) -> bool {
    false
}

/// The path that is left after [`PathBuf::pop`], for a `path` that ends with `/name`.
#[cfg(unix)]
fn plain_parent(path: &[u8]) -> Option<&[u8]> {
    // There is nothing above the root.
    if path == b"/" {
        return Some(path);
    }
    let separator = memchr::memrchr(b'/', path)?;
    if matches!(&path[separator + 1..], b"" | b"." | b"..") {
        return None;
    }
    match &path[..separator] {
        b"" => Some(b"/"),
        // `pop` also removes the redundant components before the name.
        b"." | [.., b'/'] | [.., b'/', b'.'] => None,
        parent => Some(parent),
    }
}

/// [`Path::parent`], found from the end of the path instead of from its components.
#[inline]
pub fn parent(path: &Path) -> Option<&Path> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;

        let bytes = path.as_os_str().as_bytes();
        if bytes != b"/"
            && let Some(parent) = plain_parent(bytes)
        {
            return Some(Path::new(OsStr::from_bytes(parent)));
        }
    }
    path.parent()
}

/// [`Path::file_name`], found from the end of the path instead of from its components.
#[inline]
pub fn file_name(path: &Path) -> Option<&OsStr> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;

        let bytes = path.as_os_str().as_bytes();
        let name = &bytes[memchr::memrchr(b'/', bytes).map_or(0, |separator| separator + 1)..];
        // The name is further up when the path ends with one of these.
        if !matches!(name, b"" | b"." | b"..") {
            return Some(OsStr::from_bytes(name));
        }
    }
    path.file_name()
}

/// [`Path::extension`], found the way [`file_name`] is.
#[inline]
pub fn extension(path: &Path) -> Option<&OsStr> {
    cfg_select! {
        unix => {
            use std::os::unix::ffi::OsStrExt;

            let name = file_name(path)?.as_bytes();
            // A name that begins with its only `.` has no extension.
            let dot = memchr::memrchr(b'.', name).filter(|dot| *dot > 0)?;
            Some(OsStr::from_bytes(&name[dot + 1..]))
        }
        _ => path.extension(),
    }
}

/// `Prefix`/`RootDir` can only be a `Components` iterator's first item, which callers consume
/// before reaching here, so those arms are unreachable.
#[inline]
pub fn push_normalized_component(ret: &mut PathBuf, component: Component<'_>) {
    match component {
        Component::CurDir => {}
        Component::ParentDir => {
            ret.pop();
        }
        Component::Normal(c) => {
            cfg_select! {
                target_family = "wasm" => {
                    // Need to trim the extra \0 introduces by https://github.com/nodejs/uvwasi/issues/262
                    ret.push(c.to_string_lossy().trim_end_matches('\0'));
                }
                _ => {
                    ret.push(c);
                }
            }
        }
        Component::Prefix(..) | Component::RootDir => unreachable!(),
    }
}

/// The shortcuts have to do what std does, for every path they take.
#[cfg(unix)]
#[test]
fn same_as_std() {
    fn by_component(base: &Path, subpath: &Path) -> PathBuf {
        let mut ret = base.to_path_buf();
        for component in subpath.components() {
            push_normalized_component(&mut ret, component);
        }
        ret
    }

    /// Every path of up to `len` of these parts.
    fn paths(len: usize) -> Vec<String> {
        const PARTS: [&str; 8] = ["/", ".", "..", "a", "b.js", ".c", "d.", "...x"];
        let mut all = vec![String::new()];
        let mut start = 0;
        for _ in 0..len {
            let end = all.len();
            for index in start..end {
                for part in PARTS {
                    all.push(format!("{}{part}", all[index]));
                }
            }
            start = end;
        }
        all
    }

    let (bases, subpaths) = (paths(2), paths(4));
    let mut ret = PathBuf::from("unrelated");
    let mut joined = 0;
    for base in bases.iter().map(Path::new).chain([Path::new("/a/b/c"), Path::new("/a/./b//c")]) {
        for subpath in subpaths.iter().map(Path::new) {
            if join_plain(&mut ret, base, subpath) {
                joined += 1;
                let expected = by_component(base, subpath);
                assert_eq!(ret.as_os_str(), expected.as_os_str(), "{base:?} {subpath:?}");
            }
        }
    }
    assert!(joined > 50_000, "{joined}");

    for path in subpaths.iter().map(Path::new) {
        assert_eq!(extension(path), path.extension(), "{path:?}");
        assert_eq!(file_name(path), path.file_name(), "{path:?}");
        // `Path` takes `a/./b` and `a/b` for the same.
        let os_str = |path: Option<&Path>| path.map(|path| path.as_os_str().to_owned());
        assert_eq!(os_str(parent(path)), os_str(path.parent()), "{path:?}");
    }
}

// https://github.com/webpack/enhanced-resolve/blob/main/test/path.test.js
#[test]
fn is_invalid_exports_target() {
    let test_cases = [
        "../a.js",
        "../",
        "./a/b/../../../c.js",
        "./a/b/../../../",
        "./../../c.js",
        "./../../",
        "./a/../b/../../c.js",
        "./a/../b/../../",
        "./././../",
    ];

    for case in test_cases {
        assert!(Path::new(case).is_invalid_exports_target(), "{case}");
    }

    assert!(!Path::new("C:").is_invalid_exports_target());
    assert!(!Path::new("/").is_invalid_exports_target());
}

#[test]
fn path_relative() {
    for path in [".", "..", "./foo", ".\\foo", "../foo", "..\\foo"] {
        assert!(is_path_relative(path), "{path}");
    }
    for path in ["", "foo", ".storybook", "..alias", ".../foo", ".é/foo", "..é/foo"] {
        assert!(!is_path_relative(path), "{path}");
    }
}

#[test]
fn normalize() {
    assert_eq!(Path::new("/foo/.././foo/").normalize(), Path::new("/foo"));
    assert_eq!(Path::new("C://").normalize(), Path::new("C://"));
    assert_eq!(Path::new("C:").normalize(), Path::new("C:"));
    assert_eq!(Path::new(r"\\server\share").normalize(), Path::new(r"\\server\share"));
}

#[test]
fn normalize_relative() {
    assert_eq!(Path::new("foo/../../foo/").normalize_relative(), Path::new("../foo"));
    assert_eq!(Path::new("foo/.././foo/").normalize_relative(), Path::new("foo"));
    assert_eq!(Path::new("foo../../..").normalize_relative(), Path::new(".."));
    assert_eq!(Path::new("jest-runner-../../").normalize_relative(), Path::new(""));
}
