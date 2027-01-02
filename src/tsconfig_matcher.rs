//! Which files a tsconfig lists through `files`, `include` and `exclude`.
//!
//! This follows TypeScript: the matching of file specs is `MATCHING_ALGORITHM.md` in
//! `internal/vfs/vfsmatch` of TypeScript 7, and what a tsconfig does with the specs is
//! `getFileNamesFromConfigSpecs` in `internal/tsoptions/tsconfigparsing.go`. The names of the
//! spec are kept in the comments below.
//!
//! TypeScript lists the files of a project by walking directories. Here the same rules decide
//! about one path, without looking at the file system. The two agree, because a directory is
//! walked into exactly when a pattern could match a file below it.

use std::{
    borrow::Cow,
    path::{Path, PathBuf},
};

use crate::path::extension;

/// Whether two file names that differ by case are different files.
///
/// TypeScript asks the file system it runs on. This goes by what the platform does by default.
const CASE_SENSITIVE: bool = !cfg!(any(windows, target_os = "macos"));

/// How a file matches the `files`, `include` and `exclude` of a tsconfig.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FileMatch {
    /// The tsconfig does not list the file.
    None,
    /// The tsconfig would list the file if it were one that TypeScript looks for. `include`
    /// covers it and `exclude` does not, and it is left out for what kind of file it is:
    ///
    /// * it is not a TypeScript file, or it is a JavaScript file and `allowJs` is off;
    /// * it is in a directory that wildcards skip (one starting with a dot, `node_modules`);
    /// * it is a `.min.js` file.
    Relaxed,
    /// The tsconfig lists the file.
    Exact,
}

/// The `files`, `include` and `exclude` of a tsconfig, compiled to match file paths.
#[derive(Clone, Debug, Default)]
pub struct FileMatcher {
    /// The directory that everything in `files` and `include` is in, as far as it has no
    /// wildcards. Empty when there is none.
    directory: Box<str>,
    /// `files`, with `/` separators.
    files: Box<[String]>,
    include: Box<[Pattern]>,
    exclude: Box<[Pattern]>,
    allow_js: bool,
}

impl FileMatcher {
    /// `files`, `include` and `exclude` are anchored at the directory of the tsconfig that
    /// declares them. `include` and `exclude` are what applies when the tsconfig does not have
    /// them: `**/*` in its directory, and its output directories.
    pub fn new(
        files: &[PathBuf],
        include: &[PathBuf],
        exclude: &[PathBuf],
        allow_js: bool,
    ) -> Self {
        // The files to match are absolute. A tsconfig that was given as a relative path has
        // its entries relative to the working directory, which is where it was found from.
        let mut working_directory = None;
        let mut absolute = |path: &Path| {
            let path = if path.is_absolute() {
                Cow::Borrowed(path)
            } else {
                working_directory
                    .get_or_insert_with(|| std::env::current_dir().ok())
                    .as_ref()
                    .map_or(Cow::Borrowed(path), |directory| Cow::Owned(directory.join(path)))
            };
            to_forward_slashes(path.to_string_lossy()).into_owned()
        };
        let files = files.iter().map(|file| absolute(file)).collect::<Box<[_]>>();
        let include = include
            .iter()
            .filter_map(|spec| Pattern::compile(&absolute(spec), Usage::Files))
            .collect::<Box<[_]>>();
        Self {
            directory: common_directory(&files, &include).into(),
            files,
            include,
            exclude: exclude
                .iter()
                .filter_map(|spec| Pattern::compile(&absolute(spec), Usage::Exclude))
                .collect(),
            allow_js,
        }
    }

    /// How `path`, an absolute path with `/` separators, matches.
    ///
    /// [FileMatch::Relaxed] is only looked for when `relaxed` is set.
    pub fn file_match(&self, path: &str, relaxed: bool) -> FileMatch {
        // Most tsconfigs that a file is looked up in are those of other projects.
        if place_of(&self.directory, path) == Place::Outside
            || (self.files.is_empty() && self.include.is_empty())
        {
            return FileMatch::None;
        }
        // A file in `files` is listed whatever `include` and `exclude` say.
        if self.files.iter().any(|file| strings_equal(file, path)) {
            return FileMatch::Exact;
        }
        let kind = self.file_kind(path);
        if kind == FileKind::NotCompiled && !relaxed {
            return FileMatch::None;
        }
        let mut included = FileMatch::None;
        for pattern in &self.include {
            let listed = match kind {
                FileKind::Compiled => true,
                FileKind::NotCompiled => false,
                FileKind::Other => pattern.names_extension,
            };
            if listed && pattern.matches(path, Usage::Files) {
                included = FileMatch::Exact;
                break;
            }
            if relaxed && included == FileMatch::None && pattern.matches(path, Usage::Relaxed) {
                included = FileMatch::Relaxed;
            }
        }
        if included != FileMatch::None
            && self.exclude.iter().any(|pattern| pattern.matches(path, Usage::Exclude))
        {
            return FileMatch::None;
        }
        included
    }

    fn file_kind(&self, path: &str) -> FileKind {
        match extension(Path::new(path)).and_then(|extension| extension.to_str()) {
            Some("ts" | "tsx" | "mts" | "cts") => FileKind::Compiled,
            Some("js" | "jsx" | "mjs" | "cjs") if self.allow_js => FileKind::Compiled,
            Some("js" | "jsx" | "mjs" | "cjs") | None => FileKind::NotCompiled,
            Some(_) => FileKind::Other,
        }
    }
}

/// Finds the matchers that can list a file among many, most of which are for other directories.
///
/// It has an entry for each of `files` and for the directory of each pattern of `include`: its
/// [hash](hash_step) and the number of the matcher, in order. A file can only be listed by a
/// matcher with an entry for its path or for a directory it is in.
#[derive(Debug)]
pub struct FileMatcherIndex(Box<[(u32, u32)]>);

impl FileMatcherIndex {
    pub fn new(matchers: &[&FileMatcher]) -> Self {
        let hash = |path: &str| path.bytes().fold(0, hash_step);
        let mut entries = vec![];
        for (number, matcher) in (0..).zip(matchers) {
            entries.extend(matcher.files.iter().map(|file| (hash(file), number)));
            let directories = matcher.include.iter().map(|pattern| &*pattern.directory);
            entries.extend(directories.map(|directory| (hash(directory), number)));
        }
        entries.sort_unstable();
        entries.dedup();
        Self(entries.into())
    }

    /// The numbers of the matchers that can match `path`, in order. `None` when that is not
    /// known, because names that are spelled differently can be the same.
    pub fn candidates(&self, path: &str) -> Option<Vec<u32>> {
        if !CASE_SENSITIVE || memchr::memmem::find(path.as_bytes(), b"//").is_some() {
            return None;
        }
        let mut numbers = vec![];
        let mut add = |hash| {
            let start = self.0.partition_point(|entry| entry.0 < hash);
            let entries = self.0[start..].iter().take_while(|entry| entry.0 == hash);
            numbers.extend(entries.map(|entry| entry.1));
        };
        let mut hash = 0;
        for byte in path.bytes() {
            // Before the first `/`, this is a pattern without a directory.
            if byte == b'/' {
                add(hash);
            }
            hash = hash_step(hash, byte);
        }
        add(hash);
        numbers.sort_unstable();
        numbers.dedup();
        Some(numbers)
    }
}

/// Adds a byte to the hash of a path, which goes through those of the directories it is in.
fn hash_step(hash: u32, byte: u8) -> u32 {
    (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
}

/// What a file is to a tsconfig, going by its extension.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FileKind {
    /// TypeScript looks for the file: a TypeScript file, or a JavaScript file with `allowJs`.
    Compiled,
    /// A JavaScript file without `allowJs`, or a path without an extension, which is a
    /// directory more often than a file. `include` never lists it.
    NotCompiled,
    /// Any other file, a `.vue` file for example. TypeScript does not look for it. As a
    /// deliberate difference, `include` lists it when a pattern names its extension, which
    /// `src/**/*.vue` does and `src/**/*` does not (#1213).
    Other,
}

/// What a pattern is matched for. The spec calls it the usage mode.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Usage {
    /// An `include` pattern, matched the way TypeScript looks for the files of a project.
    Files,
    /// An `include` pattern without the rules of [Usage::Files] that leave out hidden
    /// directories, package directories and `.min.js` files. The spec has this as
    /// `ContentMapperInclude`.
    Relaxed,
    /// An `exclude` pattern. It also matches everything below what it matches.
    Exclude,
}

/// A compiled `include` or `exclude` entry: COMPILE_PATTERN.
#[derive(Clone, Debug)]
struct Pattern {
    components: Box<[Component]>,
    /// The names before the first wildcard as one path, nearly always the directory of the
    /// tsconfig and something in it. Empty when there is none, or when it is a network path.
    directory: Box<str>,
    /// How many of `components` are in `directory`.
    directory_components: usize,
    /// Whether the pattern spells out how the names of the files it matches end, as `*.vue`
    /// and `App.vue` do and `*` does not.
    names_extension: bool,
}

#[derive(Clone, Debug)]
enum Component {
    /// A name without wildcards.
    Literal(Box<str>),
    /// A name with `*` or `?`.
    Wildcard {
        segments: Box<[Segment]>,
        /// PATTERN_MENTIONS_MIN_SUFFIX
        mentions_min: bool,
    },
    /// `**`: any number of directories.
    DoubleAsterisk,
}

#[derive(Clone, Debug)]
enum Segment {
    Literal(Box<str>),
    /// `*`: any number of characters.
    Star,
    /// `?`: one character.
    Question,
}

impl Pattern {
    /// Compiles `spec`, an absolute path with `/` separators.
    ///
    /// `None` for a spec that TypeScript rejects or that cannot match anything.
    fn compile(spec: &str, usage: Usage) -> Option<Self> {
        if invalid_dot_dot_after_recursive_wildcard(spec) {
            return None;
        }
        // NORMALIZE_SPEC. A leading `/` gives the root, an empty first component. A leading
        // `//` gives the root of a network path.
        let mut names: Vec<&str> = Vec::new();
        let network_root = network_root(spec);
        names.extend(network_root);
        let spec = &spec[network_root.map_or(0, str::len)..];
        for (index, name) in spec.split('/').enumerate() {
            match name {
                "" if index > 0 || network_root.is_some() => {}
                "." => {}
                ".." => {
                    if names.len() > 1 {
                        names.pop();
                    }
                }
                _ => names.push(name),
            }
        }
        let last = names.last().copied()?;
        // "src/**" does not name any file.
        if last == "**" && usage != Usage::Exclude {
            return None;
        }
        // IS_IMPLICIT_GLOB: a directory stands for all the files in it, "src" for "src/**/*".
        if !last.contains(['.', '*', '?']) {
            names.extend(["**", "*"]);
        }
        let mut components = Vec::with_capacity(names.len());
        for (index, name) in names.into_iter().enumerate() {
            if index == 0 && network_root.is_some() {
                // The `?` of `//?/C:/` is not a wildcard.
                components.push(Component::Literal(name.into()));
            } else if name == "**" {
                // "**/**" matches what "**" does.
                if !matches!(components.last(), Some(Component::DoubleAsterisk)) {
                    components.push(Component::DoubleAsterisk);
                }
            } else if name.contains(['*', '?']) {
                components.push(Component::wildcard(name));
            } else {
                components.push(Component::Literal(name.into()));
            }
        }
        let names_extension = match components.last() {
            Some(Component::Literal(_)) => true,
            Some(Component::Wildcard { segments, .. }) => {
                matches!(segments.last(), Some(Segment::Literal(_)))
            }
            Some(Component::DoubleAsterisk) | None => false,
        };
        let mut directory = String::new();
        let mut directory_components = 0;
        // After a leading `/`, whose component is empty.
        if let [Component::Literal(root), names @ ..] = components.as_slice()
            && root.is_empty()
        {
            for name in names {
                let Component::Literal(name) = name else { break };
                directory.push('/');
                directory.push_str(name);
                directory_components += 1;
            }
            if directory_components > 0 {
                directory_components += 1;
            }
        }
        Some(Self {
            components: components.into(),
            directory: directory.into(),
            directory_components,
            names_extension,
        })
    }

    /// MATCH_PATH
    fn matches(&self, path: &str, usage: Usage) -> bool {
        // The names of `directory` match all at once, or one of them does not.
        match place_of(&self.directory, path) {
            Place::Inside => {
                self.matches_from(path, self.directory.len(), self.directory_components, usage)
            }
            Place::Outside => false,
            Place::Unknown => self.matches_from(path, 0, 0, usage),
        }
    }

    /// MATCH_PATH_INNER: whether the components from `index` on match `path` from `offset` on.
    fn matches_from(&self, path: &str, mut offset: usize, mut index: usize, usage: Usage) -> bool {
        loop {
            let Some((name, next_offset)) = next_path_component(path, offset) else {
                // PATTERN_SATISFIED
                return self.components[index..]
                    .iter()
                    .all(|component| matches!(component, Component::DoubleAsterisk));
            };
            let Some(component) = self.components.get(index) else {
                // What is left of the path is below what the pattern matches.
                return usage == Usage::Exclude;
            };
            match component {
                Component::DoubleAsterisk => {
                    if self.matches_from(path, offset, index + 1, usage) {
                        return true;
                    }
                    if usage == Usage::Files && (is_hidden(name) || is_package_folder(name)) {
                        return false;
                    }
                    offset = next_offset;
                    continue;
                }
                Component::Literal(literal) => {
                    if !strings_equal(literal, name) {
                        return false;
                    }
                }
                Component::Wildcard { segments, mentions_min } => {
                    if usage == Usage::Files {
                        // IS_PACKAGE_FOLDER, and the first two steps of MATCH_WILDCARD.
                        let leading_wildcard =
                            !matches!(segments.first(), Some(Segment::Literal(_)));
                        if is_package_folder(name) || (leading_wildcard && is_hidden(name)) {
                            return false;
                        }
                    }
                    if !match_segments(segments, name) {
                        return false;
                    }
                    // SHOULD_ACCEPT_MIN_JS
                    if usage == Usage::Files && !mentions_min && has_min_js_suffix(name) {
                        return false;
                    }
                }
            }
            offset = next_offset;
            index += 1;
        }
    }
}

impl Component {
    /// PARSE_SEGMENTS
    fn wildcard(name: &str) -> Self {
        let mut segments = Vec::new();
        let mut mentions_min = false;
        let mut literal = |segments: &mut Vec<Segment>, literal: &str| {
            if !literal.is_empty() {
                mentions_min |= if CASE_SENSITIVE {
                    literal.contains(".min.")
                } else {
                    literal.to_lowercase().contains(".min.")
                };
                segments.push(Segment::Literal(literal.into()));
            }
        };
        let mut start = 0;
        for (index, wildcard) in name.match_indices(['*', '?']) {
            literal(&mut segments, &name[start..index]);
            segments.push(if wildcard == "*" { Segment::Star } else { Segment::Question });
            start = index + 1;
        }
        literal(&mut segments, &name[start..]);
        Self::Wildcard { segments: segments.into(), mentions_min }
    }
}

/// Normalize Windows `\` to `/`, without allocating when there is nothing to replace.
pub fn to_forward_slashes(s: Cow<'_, str>) -> Cow<'_, str> {
    if s.contains('\\') { Cow::Owned(s.replace('\\', "/")) } else { s }
}

/// A spec with a `..` after a `**` is one that TypeScript rejects
/// (`invalidDotDotAfterRecursiveWildcard`).
pub fn invalid_dot_dot_after_recursive_wildcard(spec: &str) -> bool {
    let Some(wildcard_index) = (if spec.starts_with("**/") { Some(0) } else { spec.find("/**/") })
    else {
        return false;
    };
    let last_dot_index = if spec.ends_with("/..") { Some(spec.len()) } else { spec.rfind("/../") };
    last_dot_index.is_some_and(|last_dot_index| last_dot_index > wildcard_index)
}

/// The root of a network path: `//server` of `//server/share`.
///
/// This is what TypeScript takes for the root of a path that begins with `//`. With `/`
/// separators, a Windows path on a share (`\\server\share`) begins that way, and so does one
/// in the form that canonicalizing a path gives (`\\?\C:\project`), whose root is `//?`.
fn network_root(path: &str) -> Option<&str> {
    let server = path.strip_prefix("//")?;
    Some(&path[..2 + server.find('/').unwrap_or(server.len())])
}

/// Where a path is, going by a directory without wildcards.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// The path is the directory or in it.
    Inside,
    Outside,
    /// The names have to be compared one by one.
    Unknown,
}

fn place_of(directory: &str, path: &str) -> Place {
    let directory = directory.as_bytes();
    if directory.is_empty() {
        return Place::Unknown;
    }
    let common = common_prefix_len(directory, path.as_bytes());
    let next = path.as_bytes().get(common);
    if common == directory.len() && matches!(next, None | Some(b'/')) {
        return Place::Inside;
    }
    // The names before differ in nothing, and this one does, unless it is a second `/` in
    // `path`, which the other names may follow.
    let is_second_slash = next == Some(&b'/') && common > 0 && directory[common - 1] == b'/';
    if CASE_SENSITIVE && !is_second_slash { Place::Outside } else { Place::Unknown }
}

/// The innermost directory that has all of `files` and everything `include` can match in it.
/// Empty when that is the root, or not known.
fn common_directory<'a>(files: &'a [String], include: &'a [Pattern]) -> &'a str {
    let parent = |file: &'a String| file.rfind('/').map_or("", |separator| &file[..separator]);
    files
        .iter()
        .map(parent)
        .chain(include.iter().map(|pattern| &*pattern.directory))
        .reduce(|a, b| {
            let common = common_prefix_len(a.as_bytes(), b.as_bytes());
            let ends = |path: &str| matches!(path.as_bytes().get(common), None | Some(b'/'));
            if ends(a) && ends(b) {
                return &a[..common];
            }
            let separator = memchr::memrchr(b'/', &a.as_bytes()[..common]);
            &a[..separator.unwrap_or(0)]
        })
        .unwrap_or_default()
}

/// How many bytes `a` and `b` begin with that are the same.
fn common_prefix_len(a: &[u8], b: &[u8]) -> usize {
    let chunks = a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0);
    let start = chunks.take_while(|(a, b)| a == b).count() * 8;
    start + a[start..].iter().zip(&b[start..]).take_while(|(a, b)| a == b).count()
}

/// NEXT_PATH_COMPONENT: the component of `path` at `offset`, and the offset after it.
fn next_path_component(path: &str, mut offset: usize) -> Option<(&str, usize)> {
    let bytes = path.as_bytes();
    if offset == 0 && bytes.first() == Some(&b'/') {
        return Some(network_root(path).map_or(("", 1), |root| (root, root.len())));
    }
    while bytes.get(offset) == Some(&b'/') {
        offset += 1;
    }
    if offset >= bytes.len() {
        return None;
    }
    let end =
        bytes[offset..].iter().position(|&byte| byte == b'/').map_or(bytes.len(), |i| offset + i);
    Some((&path[offset..end], end))
}

/// MATCH_SEGMENTS: whether the segments of a wildcard component match the whole of `name`.
fn match_segments(segments: &[Segment], name: &str) -> bool {
    // "*.ts", the usual wildcard, needs no backtracking.
    if let [Segment::Star, Segment::Literal(suffix)] = segments {
        return name
            .len()
            .checked_sub(suffix.len())
            .and_then(|start| name.get(start..))
            .is_some_and(|end| strings_equal(suffix, end));
    }
    let mut index = 0;
    let mut rest = name;
    // The segment after the last `*`, and what is left of `name` after what that `*` matches.
    let mut star: Option<(usize, &str)> = None;
    while !rest.is_empty() {
        match segments.get(index) {
            Some(Segment::Literal(literal)) => {
                if let Some(after) = strip_prefix(rest, literal) {
                    rest = after;
                    index += 1;
                    continue;
                }
            }
            Some(Segment::Question) => {
                rest = skip_char(rest);
                index += 1;
                continue;
            }
            Some(Segment::Star) => {
                star = Some((index + 1, rest));
                index += 1;
                continue;
            }
            None => {}
        }
        // Let the last `*` match one more character and try again from there.
        let Some((after_star, matched)) = star.filter(|(_, matched)| !matched.is_empty()) else {
            return false;
        };
        rest = skip_char(matched);
        star = Some((after_star, rest));
        index = after_star;
    }
    segments[index..].iter().all(|segment| matches!(segment, Segment::Star))
}

/// `s` without its first character.
fn skip_char(s: &str) -> &str {
    let mut chars = s.chars();
    chars.next();
    chars.as_str()
}

/// What follows `prefix` in `s`.
fn strip_prefix<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if CASE_SENSITIVE {
        return s.strip_prefix(prefix);
    }
    let mut chars = s.chars();
    for expected in prefix.chars() {
        if !chars_equal(chars.next()?, expected) {
            return None;
        }
    }
    Some(chars.as_str())
}

/// STRINGS_EQUAL
fn strings_equal(a: &str, b: &str) -> bool {
    if CASE_SENSITIVE || a == b {
        return a == b;
    }
    if a.is_ascii() && b.is_ascii() {
        return a.eq_ignore_ascii_case(b);
    }
    let mut b = b.chars();
    a.chars().all(|a| b.next().is_some_and(|b| chars_equal(a, b))) && b.next().is_none()
}

/// Whether two characters are the same when case does not count.
fn chars_equal(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// IS_HIDDEN_PATH
fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

/// IS_PACKAGE_FOLDER
fn is_package_folder(name: &str) -> bool {
    ["node_modules", "bower_components", "jspm_packages"]
        .iter()
        .any(|folder| name.eq_ignore_ascii_case(folder))
}

/// HAS_MIN_JS_SUFFIX
fn has_min_js_suffix(name: &str) -> bool {
    const SUFFIX: &str = ".min.js";
    name.len()
        .checked_sub(SUFFIX.len())
        .and_then(|start| name.get(start..))
        .is_some_and(|end| strings_equal(end, SUFFIX))
}

/// Comparing the directory of a pattern at once has to give what going name by name gives.
#[test]
fn directory_of_pattern() {
    let specs = [
        "/",
        "/a",
        "/a/b",
        "/a/b/",
        "/a/b.ts",
        "/a/b/*",
        "/a/b/**/*",
        "/a/**/b/*",
        "/a/bc/c/**/*",
        "/longer/names/than/eight/bytes/**/*",
        "/**/*",
        "/*/b",
        "//a/b/*",
        "a/b/*",
    ];
    let names = ["a", "b", "bc", "B", "b.ts", "", "longer", "names", "than", "eight", "bytes"];
    let mut paths = vec![String::new(), "/longer/names/than/eight/bytes/a.ts".to_string()];
    for first in names {
        for second in names {
            for third in names {
                let path = format!("/{first}/{second}/{third}");
                paths.extend([path[1..].to_string(), path.clone() + "/", path + "/c/d.ts"]);
                paths.push(format!("/{first}/{second}"));
                paths.push(format!("/longer/names/{first}/{second}/{third}"));
            }
        }
    }
    let mut matched = 0;
    for spec in specs {
        for usage in [Usage::Files, Usage::Relaxed, Usage::Exclude] {
            let Some(pattern) = Pattern::compile(spec, usage) else { continue };
            for path in &paths {
                let expected = pattern.matches_from(path, 0, 0, usage);
                assert_eq!(pattern.matches(path, usage), expected, "{spec} {path}");
                matched += usize::from(expected);
            }
        }
    }
    assert!(matched > 1000, "{matched}");
}

/// Going by the directory that all of `files` and `include` are in does not change what matches.
#[test]
fn directory_of_matcher() {
    // A path without a drive is not absolute on Windows.
    const ROOT: &str = if cfg!(windows) { "C:" } else { "" };
    let entries = ["/a/b/**/*", "/a/bc/*.ts", "/a/b", "/a/b/c/x.ts", "/**/c", "/d/*", "//a/b/*"];
    let names = ["a", "b", "bc", "c", "d", "", "x.ts", "x.vue"];
    let mut paths = vec![];
    for first in names {
        for second in names {
            for third in names {
                paths.push(format!("{ROOT}/{first}/{second}/{third}"));
                paths.push(format!("{ROOT}/{first}/{second}/{third}/x.ts"));
            }
        }
    }
    let rooted = |path: &str| PathBuf::from(format!("{ROOT}{path}"));
    let directory = |files: &[&str], include: &[&str]| {
        let rooted = |paths: &[&str]| paths.iter().map(|path| rooted(path)).collect::<Vec<_>>();
        FileMatcher::new(&rooted(files), &rooted(include), &[], false).directory.to_string()
    };
    // The patterns have no directory to compare when they begin with a drive.
    let expected = |directory| if cfg!(windows) { "" } else { directory };
    assert_eq!(directory(&[], &["/a/b/**/*", "/a/b/*"]), expected("/a/b"));
    assert_eq!(directory(&["/a/b/c/x.ts"], &["/a/b/**/*"]), expected("/a/b"));
    assert_eq!(directory(&[], &["/a/b/*", "/a/bc/*"]), expected("/a"));
    assert_eq!(directory(&["/x.ts"], &["/a/b/*"]), "");
    assert_eq!(directory(&[], &["/a/b/*", "/**/c"]), "");

    let mut matched = 0;
    for first in entries {
        for second in entries {
            let (first, second) = (rooted(first), rooted(second));
            for (files, include) in [
                (vec![], vec![]),
                (vec![first.clone(), second.clone()], vec![]),
                (vec![first.clone()], vec![second.clone()]),
                (vec![], vec![first, second]),
            ] {
                let with = FileMatcher::new(&files, &include, &[], false);
                let without = FileMatcher { directory: "".into(), ..with.clone() };
                for path in &paths {
                    for relaxed in [false, true] {
                        let expected = without.file_match(path, relaxed);
                        let found = with.file_match(path, relaxed);
                        assert_eq!(found, expected, "{files:?} {include:?} {path}");
                        matched += usize::from(expected != FileMatch::None);
                    }
                }
            }
        }
    }
    assert!(matched > 1000, "{matched}");
}

/// The index finds every matcher that matches a file.
#[test]
fn matcher_index() {
    let entries = ["/a/b/**/*", "/a/bc/*.ts", "/a/b", "/a/b/c/x.ts", "/**/c", "/d/*", "//a/b/*"];
    let names = ["a", "b", "bc", "c", "d", "", "x.ts", "x.vue"];
    let mut paths = vec![];
    for first in names {
        for second in names {
            for third in names {
                paths.push(format!("/{first}/{second}/{third}"));
                paths.push(format!("/{first}/{second}/{third}/x.ts"));
            }
        }
    }
    let mut matchers = vec![FileMatcher::new(&[], &[], &[], false)];
    for first in entries {
        for second in entries {
            let (first, second) = (PathBuf::from(first), PathBuf::from(second));
            for (files, include) in [
                (vec![first.clone(), second.clone()], vec![]),
                (vec![first.clone()], vec![second.clone()]),
                (vec![], vec![first, second]),
            ] {
                matchers.push(FileMatcher::new(&files, &include, &[], false));
            }
        }
    }
    let index = FileMatcherIndex::new(&matchers.iter().collect::<Vec<_>>());
    let mut matched = 0;
    for path in &paths {
        let Some(candidates) = index.candidates(path) else {
            assert!(!CASE_SENSITIVE || path.contains("//"), "{path}");
            continue;
        };
        assert!(candidates.is_sorted());
        assert!(candidates.len() < matchers.len(), "{path}");
        for (number, matcher) in (0..).zip(&matchers) {
            if matcher.file_match(path, true) != FileMatch::None {
                assert!(candidates.contains(&number), "{matcher:?} {path}");
                matched += 1;
            }
        }
    }
    assert!(!CASE_SENSITIVE || matched > 1000, "{matched}");
}
