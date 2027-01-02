use std::{
    borrow::Cow,
    cmp::Reverse,
    fmt::{self, Debug},
    hash::{BuildHasherDefault, Hash, Hasher},
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use compact_str::CompactString;
use dashmap::{DashMap, mapref::entry::Entry};
use indexmap::IndexMap;
use rustc_hash::{FxHashSet, FxHasher};
use serde::{Deserialize, Deserializer, de::IgnoredAny};

use crate::{
    ResolveError, TsconfigReferences,
    path::{PathUtil, is_path_relative},
    replace_bom_with_whitespace,
    tsconfig_matcher::{
        FileMatch, FileMatcher, FileMatcherIndex, invalid_dot_dot_after_recursive_wildcard,
        to_forward_slashes,
    },
};

/// Template variable `${configDir}` for substitution of config files
/// directory path.
///
/// NOTE: All tests cases are just a head replacement of `${configDir}`, so
///       we are constrained as such.
///
/// See <https://github.com/microsoft/TypeScript/pull/58042>.
/// Allow list: <https://github.com/microsoft/TypeScript/issues/57485#issuecomment-2027787456>
const TEMPLATE_VARIABLE: &str = "${configDir}";

/// Whether `path` starts with the `${configDir}` template variable.
///
/// [TsConfig::parse] leaves such paths as they are; [TsConfig::build] substitutes them.
fn is_template_path(path: &Path) -> bool {
    path.as_os_str().as_encoded_bytes().starts_with(TEMPLATE_VARIABLE.as_bytes())
}

/// Replaces a leading `${configDir}` in `path` with `config_dir`.
///
/// Returns `None` when `path` does not start with the template variable.
fn substitute_template(path: &Path, config_dir: &Path) -> Option<PathBuf> {
    // Few paths do, so the others are not converted to a string.
    if !is_template_path(path) {
        return None;
    }
    path.to_string_lossy()
        .strip_prefix(TEMPLATE_VARIABLE)
        .map(|stripped| config_dir.join(stripped.trim_start_matches('/')))
}

pub type CompilerOptionsPathsMap = IndexMap<String, Vec<PathBuf>, BuildHasherDefault<FxHasher>>;

/// Deserializes `compilerOptions.paths` into an `Arc`, without serde's `rc` feature.
fn deserialize_paths<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Arc<CompilerOptionsPathsMap>>, D::Error> {
    Ok(Option::<CompilerOptionsPathsMap>::deserialize(deserializer)?.map(Arc::new))
}

/// Where a tsconfig that was just loaded may be cached. A circular `extends` limits it,
/// because it is cut short at the tsconfig it leads back to, which is a different one for
/// every tsconfig a load starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TsconfigCacheable {
    /// Everywhere: no circular `extends` was cut short while it was loaded.
    Yes,
    /// Only as the tsconfig a load starts from. A circular `extends` led back to this
    /// tsconfig, so it has what it always gets when a load starts from it. That is not what a
    /// tsconfig of the cycle inherits from it: for that one, the cycle is cut short elsewhere.
    AsRoot,
    /// Nowhere: it was loaded inside a circular `extends` that was cut short, so what it
    /// inherited depends on where the load started.
    No,
}

/// Deserializes `null` the way a key that is not there is read.
fn deserialize_null_as_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// Whether a key is set to `null`.
#[derive(Clone, Copy, Debug, Default)]
struct IsNull(bool);

impl<'de> Deserialize<'de> for IsNull {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self(Option::<IgnoredAny>::deserialize(deserializer)?.is_none()))
    }
}

/// The keys a tsconfig sets to `null`.
///
/// To [TsConfig] and [CompilerOptions] such a key reads like one that is not there. To
/// `extends` it does not: a tsconfig does not inherit what it sets to `null`. See
/// [TsConfig::extend_tsconfig].
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Nulls {
    files: IsNull,
    include: IsNull,
    exclude: IsNull,
    #[serde(deserialize_with = "deserialize_null_as_default")]
    compiler_options: CompilerOptionsNulls,
}

/// The [CompilerOptions] a tsconfig sets to `null`, see [Nulls].
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct CompilerOptionsNulls {
    base_url: IsNull,
    paths: IsNull,
    experimental_decorators: IsNull,
    emit_decorator_metadata: IsNull,
    strict: IsNull,
    strict_null_checks: IsNull,
    use_define_for_class_fields: IsNull,
    rewrite_relative_import_extensions: IsNull,
    jsx: IsNull,
    jsx_factory: IsNull,
    jsx_fragment_factory: IsNull,
    jsx_import_source: IsNull,
    verbatim_module_syntax: IsNull,
    preserve_value_imports: IsNull,
    imports_not_used_as_values: IsNull,
    target: IsNull,
    module: IsNull,
    allow_js: IsNull,
    root_dirs: IsNull,
    out_dir: IsNull,
    declaration_dir: IsNull,
    resolve_json_module: IsNull,
    check_js: IsNull,
    custom_conditions: IsNull,
    module_suffixes: IsNull,
}

/// The built `compilerOptions.paths` of every tsconfig, shared between the tsconfigs that
/// inherit the same `paths` through `extends`.
///
/// A monorepo commonly declares one large `paths` map in a base tsconfig that every package
/// extends. Building that map for each package separately costs time and memory proportional
/// to `packages * paths`; sharing it costs `paths`.
///
/// A build is shared only between tsconfigs that anchor the `paths` the same way. A tsconfig
/// with its own `baseUrl` gets its own build, and so does every tsconfig inheriting `paths`
/// in which any target uses `${configDir}`.
#[derive(Default)]
pub struct BuiltPathsCache(DashMap<BuiltPathsKey, BuiltPaths, BuildHasherDefault<FxHasher>>);

/// Everything the built `paths` depend on.
struct BuiltPathsKey {
    /// The `paths` as declared, identified by address. Holding the `Arc` keeps the address
    /// from being reused.
    declared: Arc<CompilerOptionsPathsMap>,
    paths_base: PathBuf,
    /// Directory substituted for `${configDir}`; `None` when no path uses the template.
    config_dir: Option<PathBuf>,
}

type BuiltPaths = (Arc<CompilerOptionsPathsMap>, Arc<CompiledTsconfigPaths>);

impl PartialEq for BuiltPathsKey {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.declared, &other.declared)
            // Compared the way they are hashed.
            && self.paths_base.as_os_str() == other.paths_base.as_os_str()
            && self.config_dir.as_deref().map(Path::as_os_str)
                == other.config_dir.as_deref().map(Path::as_os_str)
    }
}

impl Eq for BuiltPathsKey {}

impl Hash for BuiltPathsKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.declared).hash(state);
        self.paths_base.as_os_str().hash(state);
        self.config_dir.as_deref().map(Path::as_os_str).hash(state);
    }
}

impl BuiltPathsCache {
    pub fn clear(&self) {
        self.0.clear();
    }

    fn get_or_build(&self, key: BuiltPathsKey) -> BuiltPaths {
        match self.0.entry(key) {
            Entry::Occupied(entry) => entry.get().clone(),
            Entry::Vacant(entry) => {
                // Substitute the template variable and anchor the other paths at `paths_base`.
                let key = entry.key();
                let mut paths_map = CompilerOptionsPathsMap::clone(&key.declared);
                for path in paths_map.values_mut().flatten() {
                    *path = key
                        .config_dir
                        .as_deref()
                        .and_then(|config_dir| substitute_template(path, config_dir))
                        .unwrap_or_else(|| key.paths_base.normalize_with(&path));
                }
                let compiled = Arc::new(CompiledTsconfigPaths::new(&paths_map));
                entry.insert((Arc::new(paths_map), compiled)).clone()
            }
        }
    }
}

/// What a tsconfig changes in module resolution apart from `paths` and `baseUrl`. A resolve
/// carries it along, to where a package is looked up and a file is checked.
#[derive(Debug, Default)]
pub struct TsconfigModuleOptions {
    /// [CompilerOptions::custom_conditions]
    pub custom_conditions: Vec<String>,
    /// [CompilerOptions::module_suffixes]
    pub module_suffixes: Vec<String>,
}

/// Project Reference
///
/// <https://www.typescriptlang.org/docs/handbook/project-references.html>
#[derive(Clone, Debug, Deserialize)]
pub struct ProjectReference {
    pub path: PathBuf,
}

/// A problem found while loading a tsconfig that did not stop the tsconfig from being used.
///
/// TypeScript reports an `extends` or `references` target it cannot load as an error and
/// carries on with the options that did load. So does [TsConfig]; the errors end up in
/// [TsConfig::diagnostics].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TsconfigDiagnostic {
    /// The tsconfig the problem was found in.
    pub path: PathBuf,
    /// What went wrong.
    pub error: ResolveError,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TsConfig {
    /// Whether this is the caller tsconfig.
    /// `false` for configs loaded through `extends`.
    #[serde(skip)]
    pub root: bool,

    /// Whether `build()` should normalize paths.
    /// Set to true when caching to ensure paths are always normalized regardless of `root`.
    #[serde(skip)]
    should_build: bool,

    /// Path to `tsconfig.json`. Contains the `tsconfig.json` filename.
    #[serde(skip)]
    pub path: PathBuf,

    #[serde(default)]
    pub files: Option<Vec<PathBuf>>,

    #[serde(default)]
    pub include: Option<Vec<PathBuf>>,

    #[serde(default)]
    pub exclude: Option<Vec<PathBuf>>,

    #[serde(default)]
    pub extends: Option<ExtendsField>,

    #[serde(default, deserialize_with = "deserialize_null_as_default")]
    pub compiler_options: CompilerOptions,

    #[serde(default, deserialize_with = "deserialize_null_as_default")]
    pub references: Vec<ProjectReference>,

    /// Resolved project references, in the order of [TsConfig::references].
    ///
    /// Each of them has its own references resolved, so this is the root of the whole graph of
    /// projects.
    ///
    /// A reference that could not be loaded is left out and reported in
    /// [TsConfig::diagnostics]. So is, without a report, a reference that closes a cycle: one
    /// to a tsconfig that this tsconfig was reached from.
    #[serde(skip)]
    pub references_resolved: Vec<Arc<Self>>,

    /// The tsconfig files of the references left out of `references_resolved` because they
    /// close a cycle.
    #[serde(skip)]
    references_cut: Vec<PathBuf>,

    /// Whether a reference was left out of `references_resolved` here or in a tsconfig that
    /// can be reached through it.
    #[serde(skip)]
    in_reference_cycle: bool,

    /// See [TsConfig::referenced_tsconfigs].
    #[serde(skip)]
    referenced_tsconfigs: ReferencedTsconfigs,

    /// See [TsConfig::extended_paths].
    #[serde(skip)]
    extended_paths: Vec<PathBuf>,

    /// See [TsConfig::diagnostics].
    #[serde(skip)]
    diagnostics: Vec<TsconfigDiagnostic>,

    /// `compilerOptions.outDir`, which `exclude` defaults to. Unlike
    /// [CompilerOptions::out_dir], it is anchored the way `exclude` is: at the directory the
    /// declaring tsconfig was reached through, not at its real directory.
    #[serde(skip)]
    out_dir_exclude: Option<PathBuf>,

    /// `compilerOptions.declarationDir`, like `out_dir_exclude`.
    #[serde(skip)]
    declaration_dir_exclude: Option<PathBuf>,

    /// See [TsConfig::file_matcher]. Empty until the tsconfig is built and shared, when
    /// `files`, `include` and `exclude` no longer change.
    #[serde(skip)]
    file_matcher: OnceLock<FileMatcher>,

    /// `customConditions` and `moduleSuffixes`, when the built tsconfig has either.
    #[serde(skip)]
    module_options: Option<Arc<TsconfigModuleOptions>>,

    /// The keys this tsconfig sets to `null` itself.
    #[serde(skip)]
    nulls: Nulls,

    /// The compiler options this tsconfig does not inherit: the ones it sets to `null`, and
    /// while its `extends` are merged the ones they set to `null`. See
    /// [TsConfig::extend_tsconfig].
    #[serde(skip)]
    cleared: CompilerOptionsNulls,
}

impl TsConfig {
    /// Parses the tsconfig from a JSON string.
    ///
    /// `path` is the requested path (used as identity for cache lookup and error
    /// reporting). It also anchors `files` / `include` / `exclude`, which are
    /// matched against importers under the paths they were given.
    /// `canonical_path` anchors `baseUrl` / `paths` at the real
    /// tsconfig directory when `extends` traverses a symlink. Callers that don't
    /// care about symlinks may pass the same value for both.
    ///
    /// # Errors
    ///
    /// * Any error that can be returned by `serde_json::from_str()`.
    ///
    /// # Panics
    ///
    /// * When `path` or `canonical_path` has no parent directory.
    pub fn parse(
        root: bool,
        path: &Path,
        canonical_path: &Path,
        json: String,
    ) -> Result<Self, serde_json::Error> {
        let mut json = json.into_bytes();
        replace_bom_with_whitespace(&mut json);
        _ = json_strip_comments::strip_slice(&mut json);
        let mut tsconfig: Self = if json.iter().all(u8::is_ascii_whitespace) {
            Self::default()
        } else {
            serde_json::from_slice(&json)?
        };
        // Few tsconfigs set anything to `null`, so the keys that are get a second pass.
        if json.windows(4).any(|window| window == b"null") {
            tsconfig.nulls = serde_json::from_slice(&json)?;
            tsconfig.cleared = tsconfig.nulls.compiler_options.clone();
        }
        tsconfig.root = root;
        tsconfig.path = path.to_path_buf();
        // A `jsconfig.json` is a tsconfig for JavaScript: `allowJs` is on unless it says
        // otherwise. That includes when it inherits `allowJs: false` through `extends`.
        // `allowJs: null` says otherwise only beside `extends`: TypeScript looks at `null`
        // when it merges what a tsconfig extends, and nowhere else.
        if tsconfig.compiler_options.allow_js.is_none()
            && path.ends_with("jsconfig.json")
            && !(tsconfig.cleared.allow_js.0 && tsconfig.extends().next().is_some())
        {
            tsconfig.compiler_options.allow_js = Some(true);
        }
        let canonical_directory = canonical_path.parent().unwrap();
        tsconfig.compiler_options.paths_dir = canonical_directory.to_path_buf();
        tsconfig.compiler_options.paths_have_template = tsconfig
            .compiler_options
            .paths
            .as_ref()
            .is_some_and(|paths| paths.values().flatten().any(|path| is_template_path(path)));
        tsconfig.compiler_options.paths_base =
            tsconfig.compiler_options.base_url.as_ref().map_or_else(
                || canonical_directory.to_path_buf(),
                |base_url| {
                    if is_template_path(base_url) {
                        base_url.clone()
                    } else {
                        canonical_directory.normalize_with(base_url)
                    }
                },
            );
        // Anchor these where they are declared, so that a config inheriting them through
        // `extends` keeps the anchor. The directory is the requested one, not the canonical
        // one: an importer below a symlinked directory is matched under the path it was given.
        let directory = path.parent().unwrap();
        for paths in [&mut tsconfig.files, &mut tsconfig.include, &mut tsconfig.exclude]
            .into_iter()
            .flatten()
        {
            for path in paths {
                // A spec TypeScript rejects is left as written, for the matcher to reject.
                // Anchoring would resolve the `..` that makes it one.
                if !is_template_path(path)
                    && !invalid_dot_dot_after_recursive_wildcard(&to_forward_slashes(
                        path.to_string_lossy(),
                    ))
                {
                    *path = directory.normalize_with(&path);
                }
            }
        }
        let anchor_exclude = |path: &Option<PathBuf>| {
            path.as_ref().map(|path| {
                if is_template_path(path) { path.clone() } else { directory.normalize_with(path) }
            })
        };
        tsconfig.out_dir_exclude = anchor_exclude(&tsconfig.compiler_options.out_dir);
        tsconfig.declaration_dir_exclude =
            anchor_exclude(&tsconfig.compiler_options.declaration_dir);
        if let Some(root_dirs) = &mut tsconfig.compiler_options.root_dirs {
            for root_dir in root_dirs.iter_mut() {
                if !is_template_path(root_dir) {
                    *root_dir = canonical_directory.normalize_with(&root_dir);
                }
            }
        }
        if let Some(out_dir) = &mut tsconfig.compiler_options.out_dir
            && !is_template_path(out_dir)
        {
            *out_dir = canonical_directory.normalize_with(&out_dir);
        }
        if let Some(declaration_dir) = &mut tsconfig.compiler_options.declaration_dir
            && !is_template_path(declaration_dir)
        {
            *declaration_dir = canonical_directory.normalize_with(&declaration_dir);
        }
        Ok(tsconfig)
    }

    /// Whether this is the caller tsconfig.
    /// `false` for configs loaded through `extends`.
    #[must_use]
    pub fn root(&self) -> bool {
        self.root
    }

    /// Whether `build()` should normalize paths.
    #[must_use]
    pub fn should_build(&self) -> bool {
        self.should_build
    }

    /// Set whether `build()` should normalize paths.
    pub fn set_should_build(&mut self, should_build: bool) {
        self.should_build = should_build;
    }

    /// Returns the path where the `tsconfig.json` was found.
    ///
    /// Contains the `tsconfig.json` filename.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Directory to `tsconfig.json`.
    ///
    /// # Panics
    ///
    /// * When the `tsconfig.json` path is misconfigured.
    #[must_use]
    pub fn directory(&self) -> &Path {
        debug_assert!(self.path.file_name().is_some());
        self.path.parent().unwrap()
    }

    /// The tsconfig files this tsconfig inherits from through `extends`, transitively and
    /// without duplicates.
    ///
    /// Every file that was found is listed, including one that could not be read or parsed;
    /// [TsConfig::diagnostics] says which. A watcher needs all of them to know when this
    /// tsconfig changes.
    #[must_use]
    pub fn extended_paths(&self) -> &[PathBuf] {
        &self.extended_paths
    }

    /// The problems found while loading this tsconfig that did not stop it from being used,
    /// including those of the tsconfigs it extends.
    ///
    /// An `extends` or `references` target that is missing, unreadable, unparsable or circular
    /// is skipped and reported here, the way TypeScript reports it and still uses the rest.
    #[must_use]
    pub fn diagnostics(&self) -> &[TsconfigDiagnostic] {
        &self.diagnostics
    }

    /// `customConditions` and `moduleSuffixes`, when this tsconfig has either.
    pub(crate) fn module_options(&self) -> Option<&Arc<TsconfigModuleOptions>> {
        self.module_options.as_ref()
    }

    /// Sets the tsconfigs this tsconfig references: those that were loaded, and the files of
    /// those left out because they lead back to a tsconfig this one was reached from.
    pub(crate) fn set_references(&mut self, resolved: Vec<Arc<Self>>, cut: Vec<PathBuf>) {
        self.in_reference_cycle =
            !cut.is_empty() || resolved.iter().any(|tsconfig| tsconfig.in_reference_cycle);
        self.references_resolved = resolved;
        self.references_cut = cut;
    }

    /// Records a problem with this tsconfig that does not stop it from being used.
    pub(crate) fn add_diagnostic(&mut self, error: ResolveError) {
        let diagnostic = TsconfigDiagnostic { path: self.path.clone(), error };
        if !self.diagnostics.contains(&diagnostic) {
            self.diagnostics.push(diagnostic);
        }
    }

    /// Records that this tsconfig extends the tsconfig file at `path`.
    pub(crate) fn add_extended_path(&mut self, path: &Path) {
        if !self.extended_paths.iter().any(|extended| extended == path) {
            self.extended_paths.push(path.to_path_buf());
        }
    }

    /// Records the tsconfig `base` that this tsconfig extends: the files it stands for and the
    /// problems found in them.
    pub(crate) fn add_extended_tsconfig(&mut self, base: &Self) {
        self.add_extended_path(base.path());
        for path in &base.extended_paths {
            self.add_extended_path(path);
        }
        for diagnostic in &base.diagnostics {
            if !self.diagnostics.contains(diagnostic) {
                self.diagnostics.push(diagnostic.clone());
            }
        }
    }

    /// Returns any paths to tsconfigs that should be extended by this tsconfig.
    pub(crate) fn extends(&self) -> impl Iterator<Item = &str> {
        let specifiers = match &self.extends {
            Some(ExtendsField::Single(specifier)) => {
                vec![specifier.as_str()]
            }
            Some(ExtendsField::Multiple(specifiers)) => {
                specifiers.iter().map(String::as_str).collect()
            }
            None => Vec::new(),
        };
        specifiers.into_iter()
    }

    /// Loads the given references into this tsconfig.
    ///
    /// Returns whether any references are defined in the tsconfig.
    pub(crate) fn load_references(&mut self, references: TsconfigReferences) -> bool {
        match references {
            TsconfigReferences::Disabled => {
                self.references.clear();
            }
            TsconfigReferences::Auto => {}
        }
        !self.references.is_empty()
    }

    /// Inherits settings from the given tsconfig into `self`.
    ///
    /// Only what `self` has not settled is inherited, so the caller passes the tsconfigs of an
    /// `extends` array from the last one, which takes precedence, to the first.
    ///
    /// A key set to `null` settles it, the way TypeScript does:
    ///
    /// * `files`, `include` and `exclude` are not inherited by a tsconfig that has the key,
    ///   whatever its value. With `null` the key is back at its default.
    /// * A compiler option that `self` sets to `null` is not inherited. One that `tsconfig`
    ///   sets to `null` is not inherited from the tsconfigs before it in the `extends` array
    ///   either. A `null` further down, in what `tsconfig` extends, only goes as far as
    ///   `tsconfig`.
    pub(crate) fn extend_tsconfig(&mut self, tsconfig: &Self) {
        macro_rules! inherit_specs {
            ($field:ident) => {
                if self.$field.is_none() && !self.nulls.$field.0 {
                    self.$field.clone_from(&tsconfig.$field);
                }
            };
        }

        inherit_specs!(files);
        inherit_specs!(include);
        inherit_specs!(exclude);

        let compiler_options = &mut self.compiler_options;
        let cleared = &mut self.cleared;
        let base = &tsconfig.compiler_options;
        let base_nulls = &tsconfig.nulls.compiler_options;

        /// Inherits the option, and returns whether it did.
        macro_rules! inherit {
            ($field:ident) => {{
                let settled = compiler_options.$field.is_some() || cleared.$field.0;
                cleared.$field.0 |= base_nulls.$field.0;
                let inherit = !settled && base.$field.is_some();
                if inherit {
                    compiler_options.$field.clone_from(&base.$field);
                }
                inherit
            }};
        }

        // `paths` are relative to `baseUrl`, and without one to the directory of the tsconfig
        // that declares them.
        if inherit!(base_url) {
            compiler_options.paths_base.clone_from(&base.paths_base);
        }
        if compiler_options.paths.is_none()
            && !cleared.paths.0
            && !base_nulls.paths.0
            && compiler_options.base_url.is_none()
        {
            if base.base_url.is_none() {
                compiler_options.paths_base.clone_from(&base.paths_base);
            } else if base.paths.is_some() {
                // `tsconfig` has a `baseUrl` that `self` does not inherit.
                compiler_options.paths_base.clone_from(&base.paths_dir);
            }
        }
        if inherit!(paths) {
            compiler_options.paths_dir.clone_from(&base.paths_dir);
            compiler_options.paths_have_template = base.paths_have_template;
        }

        inherit!(experimental_decorators);
        inherit!(emit_decorator_metadata);
        inherit!(strict);
        inherit!(strict_null_checks);
        inherit!(use_define_for_class_fields);
        inherit!(rewrite_relative_import_extensions);
        inherit!(jsx);
        inherit!(jsx_factory);
        inherit!(jsx_fragment_factory);
        inherit!(jsx_import_source);
        inherit!(verbatim_module_syntax);
        inherit!(preserve_value_imports);
        inherit!(imports_not_used_as_values);
        inherit!(target);
        inherit!(module);
        inherit!(allow_js);
        inherit!(root_dirs);
        if inherit!(out_dir) {
            self.out_dir_exclude.clone_from(&tsconfig.out_dir_exclude);
        }
        if inherit!(declaration_dir) {
            self.declaration_dir_exclude.clone_from(&tsconfig.declaration_dir_exclude);
        }
        inherit!(resolve_json_module);
        inherit!(check_js);
        inherit!(custom_conditions);
        inherit!(module_suffixes);
    }

    /// "Build" the root tsconfig, resolve:
    ///
    /// * `{configDir}` template variable
    /// * `paths_base` for resolving paths alias
    /// * `baseUrl` to absolute path
    #[must_use]
    pub(crate) fn build(mut self, built_paths: &BuiltPathsCache) -> Self {
        // Only build if should_build is true.
        // This is controlled separately from `root` to avoid cache pollution.
        if !self.should_build {
            return self;
        }

        let config_dir = self.directory().to_path_buf();

        // Substitute template variable in `tsconfig.files`, `include` and `exclude`. `parse`
        // has anchored the other entries, and anchoring them again would repeat the directory
        // of a tsconfig that was given as a relative path.
        for paths in [&mut self.files, &mut self.include, &mut self.exclude].into_iter().flatten() {
            for path in paths {
                if let Some(substituted) = substitute_template(path, &config_dir) {
                    *path = substituted;
                }
            }
        }

        if let Some(base_url) = &self.compiler_options.base_url {
            self.compiler_options.base_url = Some(self.adjust_path(base_url.clone()));
        }

        if let Some(path) = substitute_template(&self.compiler_options.paths_base, &config_dir) {
            self.compiler_options.paths_base = path;
        }

        if let Some(root_dirs) = &mut self.compiler_options.root_dirs {
            for root_dir in root_dirs.iter_mut() {
                if let Some(path) = substitute_template(root_dir, &config_dir) {
                    *root_dir = path;
                }
            }
        }

        if let Some(out_dir) = &mut self.compiler_options.out_dir
            && let Some(path) = substitute_template(out_dir, &config_dir)
        {
            *out_dir = path;
        }
        if let Some(declaration_dir) = &mut self.compiler_options.declaration_dir
            && let Some(path) = substitute_template(declaration_dir, &config_dir)
        {
            *declaration_dir = path;
        }

        let custom_conditions = self.compiler_options.custom_conditions.as_deref();
        let module_suffixes = self.compiler_options.module_suffixes.as_deref();
        let has_module_options = custom_conditions.is_some_and(|conditions| !conditions.is_empty())
            || module_suffixes.is_some_and(|suffixes| !suffixes.is_empty());
        self.module_options = has_module_options.then(|| {
            Arc::new(TsconfigModuleOptions {
                custom_conditions: custom_conditions.unwrap_or_default().to_vec(),
                module_suffixes: module_suffixes.unwrap_or_default().to_vec(),
            })
        });

        // Build `tsconfig.compilerOptions.paths`, or reuse the build of another tsconfig that
        // inherits the same `paths`.
        if let Some(declared) = self.compiler_options.paths.take() {
            let (paths, compiled_paths) = built_paths.get_or_build(BuiltPathsKey {
                declared,
                paths_base: self.compiler_options.paths_base.clone(),
                config_dir: self.compiler_options.paths_have_template.then_some(config_dir),
            });
            self.compiler_options.paths = Some(paths);
            self.compiler_options.compiled_paths = Some(compiled_paths);
        } else {
            self.compiler_options.compiled_paths = None;
        }

        self
    }

    fn adjust_path(&self, path: PathBuf) -> PathBuf {
        substitute_template(&path, self.directory())
            .unwrap_or_else(|| self.directory().normalize_with(path))
    }

    /// Resolves the given `specifier` within project references and then [CompilerOptions::paths].
    ///
    /// `specifier` can be either a real path or an alias.
    #[must_use]
    pub(crate) fn resolve_references_then_self_paths(
        &self,
        path: &Path,
        specifier: &str,
    ) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        self.any_referenced_tsconfig(|tsconfig| {
            if path.starts_with(&tsconfig.compiler_options.paths_base) {
                // A referenced project that has no mapping for this specifier must not
                // shadow its parent's `paths`. A reference commonly lives in the same
                // directory as the parent (e.g. `tsconfig.json` + `tsconfig.node.json`),
                // so `paths_base` alone does not establish ownership.
                paths = tsconfig.resolve_path_alias(specifier);
            }
            !paths.is_empty()
        });
        if paths.is_empty() { self.resolve_path_alias(specifier) } else { paths }
    }

    /// Whether `predicate` holds for a tsconfig that can be reached through `references`.
    ///
    /// The tsconfigs are tried nearest first, see [TsConfig::referenced_tsconfigs].
    fn any_referenced_tsconfig(&self, mut predicate: impl FnMut(&Self) -> bool) -> bool {
        // One of the direct references, which come first, is often enough.
        let direct = self.references_resolved.len();
        self.references_resolved.iter().any(|tsconfig| predicate(tsconfig))
            || self.referenced_tsconfigs().iter().skip(direct).any(|tsconfig| predicate(tsconfig))
    }

    /// The tsconfigs that can be reached through `references`, nearest first: breadth first, in
    /// the order they are listed. This tsconfig is not one of them, and only direct references
    /// can be there twice.
    ///
    /// Every file is looked up in them, so they are collected once.
    fn referenced_tsconfigs(&self) -> &[Arc<Self>] {
        self.referenced_tsconfigs
            .all
            .get_or_init(|| {
                // Most projects reference no project that has references of its own.
                let direct = &self.references_resolved;
                if direct.iter().all(|tsconfig| tsconfig.references_resolved.is_empty()) {
                    return None;
                }
                let mut seen = FxHashSet::from_iter([self.path()]);
                seen.extend(direct.iter().map(|tsconfig| tsconfig.path()));
                let mut all = direct.iter().collect::<Vec<_>>();
                let mut next = 0;
                while let Some(tsconfig) = all.get(next) {
                    next += 1;
                    let references = tsconfig.references_resolved.iter();
                    all.extend(references.filter(|reference| seen.insert(reference.path())));
                }
                Some(all.into_iter().cloned().collect())
            })
            .as_deref()
            .unwrap_or(&self.references_resolved)
    }

    /// Those of [TsConfig::referenced_tsconfigs] that can list the file at `path`.
    fn referenced_tsconfigs_for<'a>(
        &'a self,
        path: &str,
    ) -> impl Iterator<Item = &'a Arc<Self>> + use<'a> {
        let all = self.referenced_tsconfigs();
        let candidates = (all.len() >= MIN_INDEXED_REFERENCES)
            .then(|| {
                let index = self.referenced_tsconfigs.index.get_or_init(|| {
                    FileMatcherIndex::new(
                        &all.iter().map(|tsconfig| tsconfig.file_matcher()).collect::<Vec<_>>(),
                    )
                });
                index.candidates(path)
            })
            .flatten();
        let len = candidates.as_ref().map_or(all.len(), Vec::len);
        (0..len).map(move |number| {
            &all[candidates.as_ref().map_or(number, |candidates| candidates[number] as usize)]
        })
    }

    /// Resolves the given `specifier` within the project configured by this
    /// tsconfig.
    ///
    /// `specifier` is expected to be a path alias.
    // Copied from parcel
    // <https://github.com/parcel-bundler/parcel/blob/b6224fd519f95e68d8b93ba90376fd94c8b76e69/packages/utils/node-resolver-rs/src/tsconfig.rs#L93>
    #[must_use]
    pub(crate) fn resolve_path_alias(&self, specifier: &str) -> Vec<PathBuf> {
        if is_path_relative(specifier) {
            return Vec::new();
        }

        let compiler_options = &self.compiler_options;

        let Some(paths_map) = &compiler_options.paths else {
            return vec![];
        };

        if let Some(paths) = paths_map.get(specifier) {
            return paths.clone();
        }

        if let Some(compiled_paths) = &compiler_options.compiled_paths
            && let Some(paths) = compiled_paths.resolve(specifier)
        {
            return paths;
        }

        Vec::new()
    }

    pub(crate) fn resolve_base_url(&self, specifier: &str) -> Option<PathBuf> {
        self.compiler_options
            .base_url
            .is_some()
            .then(|| self.compiler_options.paths_base.normalize_with(specifier))
    }

    /// Maps a non-relative module `specifier` through this tsconfig's `compilerOptions.paths`
    /// and `baseUrl` configuration, returning the mapped absolute path candidates without
    /// checking whether they exist on disk.
    ///
    /// Unlike normal resolution (e.g. [`crate::ResolverImpl::resolve_file`]), which discards
    /// a `paths`/`baseUrl` mapping when the mapped path does not point at a real file, this
    /// keeps the mapping. It is intended for callers that need the alias mapping for a specifier
    /// that is not expected to resolve to a real file, such as glob patterns used by
    /// `import.meta.glob` (e.g. `@/foo/**/*`).
    ///
    /// Discover the tsconfig for an importing file with [`crate::ResolverImpl::find_tsconfig`],
    /// which resolves project references so the returned config is the one that owns the file.
    #[must_use]
    pub fn resolve_path_alias_or_base_url(&self, specifier: &str) -> Vec<PathBuf> {
        let mut paths = self.resolve_path_alias(specifier);
        if paths.is_empty()
            && let Some(base_url_path) = self.resolve_base_url(specifier)
        {
            paths.push(base_url_path);
        }
        paths
    }
}

/// Compiler Options
///
/// <https://www.typescriptlang.org/tsconfig#compilerOptions>
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompilerOptions {
    pub base_url: Option<PathBuf>,

    /// Path aliases.
    ///
    /// Shared between the tsconfigs that inherit the same `paths` through `extends`.
    #[serde(default, deserialize_with = "deserialize_paths")]
    pub paths: Option<Arc<CompilerOptionsPathsMap>>,

    /// Whether any target in `paths` uses `${configDir}`.
    ///
    /// Inherited together with `paths`, so that a large map is searched once and not again for
    /// every tsconfig that extends the one declaring it.
    #[serde(skip)]
    paths_have_template: bool,

    /// Pre-compiled wildcard path aliases for faster runtime matching.
    #[serde(skip)]
    compiled_paths: Option<Arc<CompiledTsconfigPaths>>,

    /// The "base_url" at which this tsconfig is defined.
    #[serde(skip)]
    pub(crate) paths_base: PathBuf,

    /// The directory of the tsconfig that declares `paths`, which is what they are relative
    /// to without a `baseUrl`.
    #[serde(skip)]
    paths_dir: PathBuf,

    /// <https://www.typescriptlang.org/tsconfig/#experimentalDecorators>
    pub experimental_decorators: Option<bool>,

    /// <https://www.typescriptlang.org/tsconfig/#emitDecoratorMetadata>
    pub emit_decorator_metadata: Option<bool>,

    /// <https://www.typescriptlang.org/tsconfig/#strict>
    pub strict: Option<bool>,

    /// <https://www.typescriptlang.org/tsconfig/#strictNullChecks>
    pub strict_null_checks: Option<bool>,

    /// <https://www.typescriptlang.org/tsconfig/#useDefineForClassFields>
    pub use_define_for_class_fields: Option<bool>,

    /// <https://www.typescriptlang.org/tsconfig/#rewriteRelativeImportExtensions>
    pub rewrite_relative_import_extensions: Option<bool>,

    /// <https://www.typescriptlang.org/tsconfig/#jsx>
    pub jsx: Option<String>,

    /// <https://www.typescriptlang.org/tsconfig/#jsxFactory>
    pub jsx_factory: Option<String>,

    /// <https://www.typescriptlang.org/tsconfig/#jsxFragmentFactory>
    pub jsx_fragment_factory: Option<String>,

    /// <https://www.typescriptlang.org/tsconfig/#jsxImportSource>
    pub jsx_import_source: Option<String>,

    /// <https://www.typescriptlang.org/tsconfig/#verbatimModuleSyntax>
    pub verbatim_module_syntax: Option<bool>,

    /// <https://www.typescriptlang.org/tsconfig/#preserveValueImports>
    pub preserve_value_imports: Option<bool>,

    /// <https://www.typescriptlang.org/tsconfig/#importsNotUsedAsValues>
    pub imports_not_used_as_values: Option<String>,

    /// <https://www.typescriptlang.org/tsconfig/#target>
    pub target: Option<String>,

    /// <https://www.typescriptlang.org/tsconfig/#module>
    pub module: Option<String>,

    /// <https://www.typescriptlang.org/tsconfig/#allowJs>
    pub allow_js: Option<bool>,

    /// <https://www.typescriptlang.org/tsconfig/#rootDirs>
    pub root_dirs: Option<Vec<PathBuf>>,

    /// <https://www.typescriptlang.org/tsconfig/#outDir>
    pub out_dir: Option<PathBuf>,

    /// <https://www.typescriptlang.org/tsconfig/#declarationDir>
    pub declaration_dir: Option<PathBuf>,

    /// <https://www.typescriptlang.org/tsconfig/#resolveJsonModule>
    pub resolve_json_module: Option<bool>,

    /// <https://www.typescriptlang.org/tsconfig/#checkJs>
    pub check_js: Option<bool>,

    /// Conditions that match in the `exports` and `imports` of a `package.json`, on top of
    /// [ResolveOptions::condition_names](crate::ResolveOptions::condition_names).
    ///
    /// <https://www.typescriptlang.org/tsconfig/#customConditions>
    pub custom_conditions: Option<Vec<String>>,

    /// Suffixes to look for at the end of a file name, before its extension: with
    /// `[".ios", ""]`, `./util` is `./util.ios.ts` when that file exists and `./util.ts`
    /// otherwise. Without `""` in the list, `./util.ts` is not looked for.
    ///
    /// This goes for the files TypeScript resolves: the ones with a `.ts`, `.tsx`, `.d.ts`,
    /// `.js`, `.jsx`, `.json`, `.mts`, `.cts`, `.mjs` or `.cjs` extension. Any other file is
    /// looked for by its own name only.
    ///
    /// <https://www.typescriptlang.org/tsconfig/#moduleSuffixes>
    pub module_suffixes: Option<Vec<String>>,
}

/// Value for the "extends" field.
///
/// <https://www.typescriptlang.org/tsconfig/#extends>
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(untagged)]
pub enum ExtendsField {
    Single(String),
    Multiple(Vec<String>),
}

/// Whether a tsconfig that lists a file is the only one to do so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ownership {
    /// A tsconfig it references, directly or not, lists the file too. To TypeScript such a
    /// file is a source file of the referenced project.
    Shared,
    /// Nothing it references lists the file.
    Direct,
}

/// With fewer references than this, a file is looked up in all of them.
const MIN_INDEXED_REFERENCES: usize = 16;

/// See [TsConfig::referenced_tsconfigs].
#[derive(Default)]
struct ReferencedTsconfigs {
    /// `None` when `references_resolved` is all.
    all: OnceLock<Option<Box<[Arc<TsConfig>]>>>,
    /// Finds those that can list a file.
    index: OnceLock<FileMatcherIndex>,
}

/// A clone collects them again, as its `references_resolved` can be changed.
impl Clone for ReferencedTsconfigs {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// `references_resolved` shows the same tsconfigs.
impl fmt::Debug for ReferencedTsconfigs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReferencedTsconfigs").finish_non_exhaustive()
    }
}

/// The search for the tsconfig that owns a file, the way TypeScript's project service finds the
/// default project of a file that is open in an editor (`findOrCreateDefaultConfiguredProject`
/// in `internal/project/projectcollectionbuilder.go`).
///
/// A tsconfig and what it references are searched breadth first: the tsconfig, then its
/// references in the order they are listed, then theirs. The first tsconfig that owns the file
/// by itself is the answer ([Ownership::Direct]). One that shares the file with a tsconfig it
/// references ([Ownership::Shared]) is kept as a fallback while the search goes on.
///
/// The same search continues with each tsconfig further up the directory tree. It does not
/// look twice at a tsconfig, and a fallback found further up replaces one found nearer.
///
/// What TypeScript goes by is the program of a project, which also has the files it reaches
/// through imports. A resolver does not know those, so a tsconfig owns the files it lists.
///
/// For a file that no tsconfig lists, a `relaxed` search also keeps a tsconfig whose `include`
/// covers the file and leaves it out for the kind of file it is ([FileMatch::Relaxed]). It
/// looks for one the same way, but only in the first tsconfig searched, the nearest one, and
/// what that references: such a file belongs with the project around it, not with a tsconfig
/// further up that happens to cover the whole directory tree.
pub struct OwnerSearch<'a> {
    /// The file to find the owner of, with `/` separators.
    path: Cow<'a, str>,
    /// Loads the tsconfig at a path, with its references.
    load: &'a dyn Fn(&Path) -> Option<Arc<TsConfig>>,
    /// Whether the tsconfigs searched next are also asked if they would list the file.
    relaxed: bool,
    /// The tsconfigs that were searched, each with what it references.
    searched: Vec<Arc<TsConfig>>,
    /// A tsconfig that lists the file and shares it.
    fallback: Option<Arc<TsConfig>>,
    /// The first tsconfig that would list the file and owns it by itself.
    relaxed_owner: Option<Arc<TsConfig>>,
    /// The first tsconfig that would list the file and shares it.
    relaxed_fallback: Option<Arc<TsConfig>>,
}

impl<'a> OwnerSearch<'a> {
    pub fn new(
        path: &'a Path,
        relaxed: bool,
        load: &'a dyn Fn(&Path) -> Option<Arc<TsConfig>>,
    ) -> Self {
        Self {
            path: to_forward_slashes(
                path.to_str().map_or_else(|| path.to_string_lossy(), Cow::Borrowed),
            ),
            load,
            relaxed,
            searched: Vec::new(),
            fallback: None,
            relaxed_owner: None,
            relaxed_fallback: None,
        }
    }

    /// Searches `tsconfig` and what it references for the tsconfig that owns the file directly.
    pub fn search(&mut self, tsconfig: &Arc<TsConfig>) -> Option<Arc<TsConfig>> {
        let mut fallback = None;
        if self.is_owner(tsconfig, &mut fallback) {
            return Some(Arc::clone(tsconfig));
        }
        // A reference that was left out leads back to a tsconfig this search came through, so
        // the tsconfigs in `references_resolved` are all there is to see.
        for reference in tsconfig.referenced_tsconfigs_for(&self.path) {
            if self.is_owner(reference, &mut fallback) {
                return Some(Arc::clone(reference));
            }
        }
        if let Some(fallback) = fallback {
            self.fallback = Some(Arc::clone(fallback));
        }
        self.searched.push(Arc::clone(tsconfig));
        self.relaxed = false;
        None
    }

    /// Whether `tsconfig` owns the file directly. Otherwise it is kept, in `fallback` when it
    /// lists the file, if it is the first one to use instead.
    fn is_owner<'t>(
        &mut self,
        tsconfig: &'t Arc<TsConfig>,
        fallback: &mut Option<&'t Arc<TsConfig>>,
    ) -> bool {
        let file_match = tsconfig.file_match(&self.path, self.relaxed);
        if file_match == FileMatch::None || self.is_searched(tsconfig) {
            return false;
        }
        if file_match == FileMatch::Exact {
            match self.ownership(tsconfig, FileMatch::Exact) {
                Ownership::Direct => return true,
                Ownership::Shared => {
                    fallback.get_or_insert(tsconfig);
                }
            }
        } else if self.relaxed_owner.is_none() {
            match self.ownership(tsconfig, FileMatch::Relaxed) {
                Ownership::Direct => self.relaxed_owner = Some(Arc::clone(tsconfig)),
                Ownership::Shared => {
                    self.relaxed_fallback.get_or_insert_with(|| Arc::clone(tsconfig));
                }
            }
        }
        false
    }

    /// Whether an earlier search came through `tsconfig`, and so through all it references.
    fn is_searched(&self, tsconfig: &TsConfig) -> bool {
        self.searched.iter().any(|searched| {
            searched.path() == tsconfig.path()
                || searched
                    .referenced_tsconfigs()
                    .iter()
                    .any(|reference| reference.path() == tsconfig.path())
        })
    }

    /// The tsconfig to use when no tsconfig owns the file directly: one that shares it with a
    /// tsconfig it references, and failing that one found by the relaxed search.
    pub fn into_fallback(self) -> Option<Arc<TsConfig>> {
        self.fallback.or(self.relaxed_owner).or(self.relaxed_fallback)
    }

    /// Whether `tsconfig`, which matches the file as `file_match`, is the only tsconfig to do
    /// so among those it can reach through `references`.
    fn ownership(&self, tsconfig: &Arc<TsConfig>, file_match: FileMatch) -> Ownership {
        let relaxed = file_match == FileMatch::Relaxed;
        let matches_file =
            |tsconfig: &TsConfig| tsconfig.file_match(&self.path, relaxed) >= file_match;
        let shared = if tsconfig.in_reference_cycle {
            self.any_referenced_tsconfig_in_cycle(tsconfig, matches_file)
        } else {
            tsconfig.any_referenced_tsconfig(matches_file)
        };
        if shared { Ownership::Shared } else { Ownership::Direct }
    }

    /// [TsConfig::any_referenced_tsconfig] for a `tsconfig` with references that form a cycle.
    ///
    /// Then some tsconfig has a reference left out of its `references_resolved`. That
    /// reference still counts for what can be reached, so the tsconfig it names is loaded.
    fn any_referenced_tsconfig_in_cycle(
        &self,
        tsconfig: &Arc<TsConfig>,
        predicate: impl Fn(&TsConfig) -> bool,
    ) -> bool {
        let mut seen = FxHashSet::from_iter([tsconfig.path().to_path_buf()]);
        let mut queue = vec![Arc::clone(tsconfig)];
        let mut next = 0;
        while let Some(current) = queue.get(next).cloned() {
            next += 1;
            let cut = current.references_cut.iter().filter_map(|path| (self.load)(path));
            for reference in current.references_resolved.iter().cloned().chain(cut) {
                if seen.insert(reference.path().to_path_buf()) {
                    if predicate(&reference) {
                        return true;
                    }
                    queue.push(reference);
                }
            }
        }
        false
    }
}

/// Tsconfig resolver
impl TsConfig {
    /// How `path`, an absolute path with `/` separators, matches the `files`, `include` and
    /// `exclude` of this tsconfig.
    ///
    /// [FileMatch::Relaxed] is only looked for when `relaxed` is set.
    fn file_match(&self, path: &str, relaxed: bool) -> FileMatch {
        self.file_matcher().file_match(path, relaxed)
    }

    /// `files`, `include` and `exclude`, compiled when a file is first matched.
    fn file_matcher(&self) -> &FileMatcher {
        self.file_matcher.get_or_init(|| {
            let directory = self.directory();
            // Without `files` and `include`, a tsconfig includes everything in its directory.
            let default_include;
            let include = match (&self.include, &self.files) {
                (Some(include), _) => include.as_slice(),
                (None, Some(_)) => &[],
                (None, None) => {
                    default_include = [directory.join("**/*")];
                    default_include.as_slice()
                }
            };
            // Without `exclude`, a tsconfig excludes what it emits.
            let exclude = self.exclude.as_deref().map_or_else(
                || {
                    [&self.out_dir_exclude, &self.declaration_dir_exclude]
                        .into_iter()
                        .flatten()
                        .map(|path| {
                            substitute_template(path, directory).unwrap_or_else(|| path.clone())
                        })
                        .collect()
                },
                Cow::Borrowed,
            );
            FileMatcher::new(
                self.files.as_deref().unwrap_or_default(),
                include,
                &exclude,
                self.compiler_options.allow_js == Some(true),
            )
        })
    }
}

/// Minimum average number of patterns per prefix length for the binary-searched index to beat
/// scanning prefix heads. Measured crossover is around 15 on real and synthetic `paths` maps.
const MIN_PATTERNS_PER_INDEXED_LENGTH: usize = 16;

#[derive(Clone, Debug)]
struct CompiledTsconfigPaths {
    /// Ordered by [`CompiledTsconfigPathPattern::order_key`]; patterns sharing a prefix keep
    /// their declaration order.
    wildcard_patterns: Vec<CompiledTsconfigPathPattern>,
    lookup: PatternLookup,
}

/// How [`CompiledTsconfigPaths::resolve`] finds candidate patterns.
#[derive(Clone, Debug)]
enum PatternLookup {
    /// Scan all patterns, rejecting most by their leading bytes without touching their strings.
    Scan(Box<[PrefixHead]>),
    /// Binary-search the patterns of each prefix length, longest first. Used when many
    /// patterns share each length, as in large monorepo `paths` maps.
    Index(Box<[PrefixLengthGroup]>),
}

/// The first (up to) 8 bytes of a pattern prefix, so a specifier can be checked against them
/// with one integer comparison.
#[derive(Clone, Copy, Debug)]
struct PrefixHead {
    bytes: u64,
    /// Selects the bytes of `bytes` that belong to the prefix.
    mask: u64,
}

/// The run of `wildcard_patterns` whose prefixes are `prefix_len` bytes long.
#[derive(Clone, Debug)]
struct PrefixLengthGroup {
    prefix_len: usize,
    /// Whether all the prefixes end with `/`, as `@scope/package/` does. The group is then only
    /// searched for a specifier that has a `/` there.
    ends_with_slash: bool,
    patterns: Range<usize>,
}

#[derive(Clone, Debug)]
struct CompiledTsconfigPathPattern {
    prefix: CompactString,
    suffix: CompactString,
    targets: Vec<CompiledTsconfigPathTarget>,
}

#[derive(Clone, Debug)]
enum CompiledTsconfigPathTarget {
    Static(PathBuf),
    Wildcard { prefix: CompactString, suffix: CompactString },
}

impl CompiledTsconfigPaths {
    fn new(paths_map: &CompilerOptionsPathsMap) -> Self {
        let mut wildcard_patterns: Vec<CompiledTsconfigPathPattern> =
            Vec::with_capacity(paths_map.len());
        for pattern in
            paths_map.iter().filter_map(|(key, paths)| CompiledTsconfigPathPattern::new(key, paths))
        {
            // Binary insertion keeps declaration order among equal keys without instantiating
            // a stable sort, which costs binary size.
            let index = wildcard_patterns
                .partition_point(|existing| existing.order_key() <= pattern.order_key());
            wildcard_patterns.insert(index, pattern);
        }

        let same_prefix_len = |a: &CompiledTsconfigPathPattern, b: &CompiledTsconfigPathPattern| {
            a.prefix.len() == b.prefix.len()
        };
        let length_count = wildcard_patterns.chunk_by(same_prefix_len).count();
        let lookup = if length_count > 0
            && wildcard_patterns.len() >= length_count * MIN_PATTERNS_PER_INDEXED_LENGTH
        {
            PatternLookup::Index(
                wildcard_patterns
                    .chunk_by(same_prefix_len)
                    .scan(0, |start, group| {
                        let patterns = *start..*start + group.len();
                        *start = patterns.end;
                        Some(PrefixLengthGroup {
                            prefix_len: group[0].prefix.len(),
                            ends_with_slash: group
                                .iter()
                                .all(|pattern| pattern.prefix.ends_with('/')),
                            patterns,
                        })
                    })
                    .collect(),
            )
        } else {
            PatternLookup::Scan(
                wildcard_patterns.iter().map(|pattern| PrefixHead::new(&pattern.prefix)).collect(),
            )
        };

        Self { wildcard_patterns, lookup }
    }

    /// Returns the targets of the pattern with the longest matching prefix, preferring the
    /// earliest declared pattern on ties, as TypeScript does.
    fn resolve(&self, specifier: &str) -> Option<Vec<PathBuf>> {
        match &self.lookup {
            PatternLookup::Scan(heads) => {
                // A lone pattern (the common `@/*`) gains nothing from the prefilter.
                if let [pattern] = self.wildcard_patterns.as_slice() {
                    return pattern.resolve(specifier);
                }
                let specifier_head = leading_bytes(specifier);
                heads
                    .iter()
                    .zip(&self.wildcard_patterns)
                    .filter(|(head, _)| head.may_start(specifier_head))
                    .find_map(|(_, pattern)| pattern.resolve(specifier))
            }
            PatternLookup::Index(groups) => {
                // Groups are ordered by descending prefix length; skip those longer than the
                // specifier.
                let fitting = groups.partition_point(|group| group.prefix_len > specifier.len());
                groups[fitting..].iter().find_map(|group| {
                    if group.ends_with_slash
                        && specifier.as_bytes().get(group.prefix_len.wrapping_sub(1)) != Some(&b'/')
                    {
                        return None;
                    }
                    let (prefix, rest) = specifier.split_at_checked(group.prefix_len)?;
                    let patterns = &self.wildcard_patterns[group.patterns.clone()];
                    // Distinct prefixes of equal length cannot both match, so the only
                    // candidates are the patterns whose prefix equals the specifier's leading
                    // bytes. Identical prefixes are rare; step back to the first of them to keep
                    // declaration order.
                    let mut index = patterns
                        .binary_search_by(|pattern| pattern.prefix.as_str().cmp(prefix))
                        .ok()?;
                    while index > 0 && patterns[index - 1].prefix == prefix {
                        index -= 1;
                    }
                    patterns[index..]
                        .iter()
                        .take_while(|pattern| pattern.prefix == prefix)
                        .find_map(|pattern| pattern.resolve_rest(rest))
                })
            }
        }
    }
}

impl PrefixHead {
    fn new(prefix: &str) -> Self {
        let len = prefix.len().min(8);
        let mask = if len == 0 { 0 } else { u64::MAX << (64 - 8 * len) };
        Self { bytes: leading_bytes(prefix), mask }
    }

    /// Whether a specifier whose [`leading_bytes`] are `specifier_head` may start with this
    /// prefix. `false` is definitive; `true` must be confirmed by comparing the strings.
    fn may_start(self, specifier_head: u64) -> bool {
        specifier_head & self.mask == self.bytes
    }
}

/// The first (up to) 8 bytes of `s` as a big-endian integer, zero-padded.
fn leading_bytes(s: &str) -> u64 {
    let mut bytes = [0; 8];
    let len = s.len().min(8);
    bytes[..len].copy_from_slice(&s.as_bytes()[..len]);
    u64::from_be_bytes(bytes)
}

impl CompiledTsconfigPathPattern {
    fn new(key: &str, paths: &[PathBuf]) -> Option<Self> {
        let (prefix, suffix) = key.split_once('*')?;
        Some(Self {
            prefix: prefix.into(),
            suffix: suffix.into(),
            targets: paths.iter().map(|path| CompiledTsconfigPathTarget::new(path)).collect(),
        })
    }

    /// Longest prefix first, then lexicographic so that identical prefixes are adjacent.
    fn order_key(&self) -> (Reverse<usize>, &str) {
        (Reverse(self.prefix.len()), self.prefix.as_str())
    }

    fn resolve(&self, specifier: &str) -> Option<Vec<PathBuf>> {
        self.resolve_rest(specifier.strip_prefix(self.prefix.as_str())?)
    }

    /// Resolves `rest`, the specifier with this pattern's prefix already removed.
    fn resolve_rest(&self, rest: &str) -> Option<Vec<PathBuf>> {
        let wildcard = rest.strip_suffix(self.suffix.as_str())?;
        Some(self.targets.iter().map(|target| target.resolve(wildcard)).collect())
    }
}

impl CompiledTsconfigPathTarget {
    fn new(path: &Path) -> Self {
        match path.to_string_lossy().split_once('*') {
            Some((prefix, suffix)) => {
                Self::Wildcard { prefix: prefix.into(), suffix: suffix.into() }
            }
            None => Self::Static(path.to_path_buf()),
        }
    }

    fn resolve(&self, wildcard: &str) -> PathBuf {
        match self {
            Self::Static(path) => path.clone(),
            Self::Wildcard { prefix, suffix } => {
                let mut resolved =
                    String::with_capacity(prefix.len() + wildcard.len() + suffix.len());
                resolved.push_str(prefix.as_str());
                resolved.push_str(wildcard);
                resolved.push_str(suffix.as_str());
                PathBuf::from(resolved)
            }
        }
    }
}

/// Whichever way the patterns of `paths` are looked up, the same one is found.
#[test]
fn paths_lookup() {
    let mut paths_map = CompilerOptionsPathsMap::default();
    let mut add = |key: String| {
        let target = PathBuf::from(format!("/{}/*", paths_map.len()));
        paths_map.insert(key, vec![target]);
    };
    for index in 10..60 {
        // Prefixes of one length that all end with `/`, and of one where some do not.
        add(format!("@scope/{index}/*"));
        add(format!("@scope/{index}/deep/*"));
        add(format!("lib{index}{}*", if index % 2 == 0 { '/' } else { '-' }));
        add(format!("lib{index}/*.js"));
    }
    add("*".to_string());
    let index = CompiledTsconfigPaths::new(&paths_map);
    assert!(matches!(index.lookup, PatternLookup::Index(_)));
    let heads = index.wildcard_patterns.iter().map(|pattern| PrefixHead::new(&pattern.prefix));
    let scan = CompiledTsconfigPaths {
        wildcard_patterns: index.wildcard_patterns.clone(),
        lookup: PatternLookup::Scan(heads.collect()),
    };
    for number in 9..61 {
        for specifier in [
            format!("@scope/{number}"),
            format!("@scope/{number}/"),
            format!("@scope/{number}/a"),
            format!("@scope/{number}/deep/a/b"),
            format!("@scope/{number}-a/b"),
            format!("lib{number}"),
            format!("lib{number}/a"),
            format!("lib{number}/a.js"),
            format!("lib{number}-a"),
            format!("é{number}/"),
            String::new(),
        ] {
            let found = index.resolve(&specifier);
            assert!(found.is_some());
            assert_eq!(found, scan.resolve(&specifier), "{specifier}");
        }
    }
}
