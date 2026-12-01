use std::{
    borrow::Cow,
    cmp::Reverse,
    fmt::Debug,
    hash::{BuildHasherDefault, Hash, Hasher},
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use compact_str::CompactString;
use dashmap::{DashMap, mapref::entry::Entry};
use indexmap::IndexMap;
use rustc_hash::{FxHashSet, FxHasher};
use serde::{Deserialize, Deserializer};

use crate::{
    ResolveError, TsconfigReferences,
    path::{PathUtil, is_path_relative},
    replace_bom_with_whitespace,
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
    path.to_string_lossy().starts_with(TEMPLATE_VARIABLE)
}

/// Replaces a leading `${configDir}` in `path` with `config_dir`.
///
/// Returns `None` when `path` does not start with the template variable.
fn substitute_template(path: &Path, config_dir: &Path) -> Option<PathBuf> {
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

    #[serde(default)]
    pub compiler_options: CompilerOptions,

    #[serde(default)]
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

    /// See [TsConfig::extended_paths].
    #[serde(skip)]
    extended_paths: Vec<PathBuf>,

    /// See [TsConfig::diagnostics].
    #[serde(skip)]
    diagnostics: Vec<TsconfigDiagnostic>,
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
        tsconfig.root = root;
        tsconfig.path = path.to_path_buf();
        let canonical_directory = canonical_path.parent().unwrap();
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
                if !is_template_path(path) {
                    *path = directory.normalize_with(&path);
                }
            }
        }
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
    #[expect(clippy::too_many_lines, reason = "field-by-field merge of every inherited setting")]
    pub(crate) fn extend_tsconfig(&mut self, tsconfig: &Self) {
        if self.files.is_none()
            && let Some(files) = &tsconfig.files
        {
            self.files = Some(files.clone());
        }

        if self.include.is_none()
            && let Some(include) = &tsconfig.include
        {
            self.include = Some(include.clone());
        }

        if self.exclude.is_none()
            && let Some(exclude) = &tsconfig.exclude
        {
            self.exclude = Some(exclude.clone());
        }

        let compiler_options = &mut self.compiler_options;

        if compiler_options.base_url.is_none() {
            compiler_options.base_url.clone_from(&tsconfig.compiler_options.base_url);
            if tsconfig.compiler_options.base_url.is_some() {
                compiler_options.paths_base.clone_from(&tsconfig.compiler_options.paths_base);
            }
        }
        if compiler_options.paths.is_none() {
            if compiler_options.base_url.is_none() && tsconfig.compiler_options.base_url.is_none() {
                compiler_options.paths_base.clone_from(&tsconfig.compiler_options.paths_base);
            }
            compiler_options.paths.clone_from(&tsconfig.compiler_options.paths);
        }

        if compiler_options.experimental_decorators.is_none()
            && let Some(experimental_decorators) =
                &tsconfig.compiler_options.experimental_decorators
        {
            compiler_options.experimental_decorators = Some(*experimental_decorators);
        }

        if compiler_options.emit_decorator_metadata.is_none()
            && let Some(emit_decorator_metadata) =
                &tsconfig.compiler_options.emit_decorator_metadata
        {
            compiler_options.emit_decorator_metadata = Some(*emit_decorator_metadata);
        }

        if compiler_options.strict.is_none()
            && let Some(strict) = &tsconfig.compiler_options.strict
        {
            compiler_options.strict = Some(*strict);
        }

        if compiler_options.strict_null_checks.is_none()
            && let Some(strict_null_checks) = &tsconfig.compiler_options.strict_null_checks
        {
            compiler_options.strict_null_checks = Some(*strict_null_checks);
        }

        if compiler_options.use_define_for_class_fields.is_none()
            && let Some(use_define_for_class_fields) =
                &tsconfig.compiler_options.use_define_for_class_fields
        {
            compiler_options.use_define_for_class_fields = Some(*use_define_for_class_fields);
        }

        if compiler_options.rewrite_relative_import_extensions.is_none()
            && let Some(rewrite_relative_import_extensions) =
                &tsconfig.compiler_options.rewrite_relative_import_extensions
        {
            compiler_options.rewrite_relative_import_extensions =
                Some(*rewrite_relative_import_extensions);
        }

        if compiler_options.jsx.is_none()
            && let Some(jsx) = &tsconfig.compiler_options.jsx
        {
            compiler_options.jsx = Some(jsx.clone());
        }

        if compiler_options.jsx_factory.is_none()
            && let Some(jsx_factory) = &tsconfig.compiler_options.jsx_factory
        {
            compiler_options.jsx_factory = Some(jsx_factory.clone());
        }

        if compiler_options.jsx_fragment_factory.is_none()
            && let Some(jsx_fragment_factory) = &tsconfig.compiler_options.jsx_fragment_factory
        {
            compiler_options.jsx_fragment_factory = Some(jsx_fragment_factory.clone());
        }

        if compiler_options.jsx_import_source.is_none()
            && let Some(jsx_import_source) = &tsconfig.compiler_options.jsx_import_source
        {
            compiler_options.jsx_import_source = Some(jsx_import_source.clone());
        }

        if compiler_options.verbatim_module_syntax.is_none()
            && let Some(verbatim_module_syntax) = &tsconfig.compiler_options.verbatim_module_syntax
        {
            compiler_options.verbatim_module_syntax = Some(*verbatim_module_syntax);
        }

        if compiler_options.preserve_value_imports.is_none()
            && let Some(preserve_value_imports) = &tsconfig.compiler_options.preserve_value_imports
        {
            compiler_options.preserve_value_imports = Some(*preserve_value_imports);
        }

        if compiler_options.imports_not_used_as_values.is_none()
            && let Some(imports_not_used_as_values) =
                &tsconfig.compiler_options.imports_not_used_as_values
        {
            compiler_options.imports_not_used_as_values = Some(imports_not_used_as_values.clone());
        }

        if compiler_options.target.is_none()
            && let Some(target) = &tsconfig.compiler_options.target
        {
            compiler_options.target = Some(target.clone());
        }

        if compiler_options.module.is_none()
            && let Some(module) = &tsconfig.compiler_options.module
        {
            compiler_options.module = Some(module.clone());
        }

        if compiler_options.allow_js.is_none()
            && let Some(allow_js) = &tsconfig.compiler_options.allow_js
        {
            compiler_options.allow_js = Some(*allow_js);
        }

        if compiler_options.root_dirs.is_none()
            && let Some(root_dirs) = &tsconfig.compiler_options.root_dirs
        {
            compiler_options.root_dirs = Some(root_dirs.clone());
        }

        if compiler_options.out_dir.is_none()
            && let Some(out_dir) = &tsconfig.compiler_options.out_dir
        {
            compiler_options.out_dir = Some(out_dir.clone());
        }

        if compiler_options.declaration_dir.is_none()
            && let Some(declaration_dir) = &tsconfig.compiler_options.declaration_dir
        {
            compiler_options.declaration_dir = Some(declaration_dir.clone());
        }

        if compiler_options.resolve_json_module.is_none()
            && let Some(resolve_json_module) = &tsconfig.compiler_options.resolve_json_module
        {
            compiler_options.resolve_json_module = Some(*resolve_json_module);
        }

        if compiler_options.check_js.is_none()
            && let Some(check_js) = &tsconfig.compiler_options.check_js
        {
            compiler_options.check_js = Some(*check_js);
        }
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

        // Build `tsconfig.compilerOptions.paths`, or reuse the build of another tsconfig that
        // inherits the same `paths`.
        if let Some(declared) = self.compiler_options.paths.take() {
            let has_template = declared.values().flatten().any(|path| is_template_path(path));
            let (paths, compiled_paths) = built_paths.get_or_build(BuiltPathsKey {
                declared,
                paths_base: self.compiler_options.paths_base.clone(),
                config_dir: has_template.then_some(config_dir),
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
    /// The tsconfigs are tried nearest first (breadth first, in the order they are listed),
    /// each of them once, and this tsconfig is not one of them.
    fn any_referenced_tsconfig(&self, mut predicate: impl FnMut(&Self) -> bool) -> bool {
        // Most projects reference no project that has references of its own.
        if self.references_resolved.iter().any(|tsconfig| predicate(tsconfig)) {
            return true;
        }
        if self.references_resolved.iter().all(|tsconfig| tsconfig.references_resolved.is_empty()) {
            return false;
        }
        let mut seen = FxHashSet::from_iter([self.path()]);
        seen.extend(self.references_resolved.iter().map(|tsconfig| tsconfig.path()));
        let mut queue = self.references_resolved.iter().collect::<Vec<_>>();
        let mut next = 0;
        while let Some(tsconfig) = queue.get(next) {
            next += 1;
            for reference in &tsconfig.references_resolved {
                if seen.insert(reference.path()) {
                    if predicate(reference) {
                        return true;
                    }
                    queue.push(reference);
                }
            }
        }
        false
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

    /// Pre-compiled wildcard path aliases for faster runtime matching.
    #[serde(skip)]
    compiled_paths: Option<Arc<CompiledTsconfigPaths>>,

    /// The "base_url" at which this tsconfig is defined.
    #[serde(skip)]
    pub(crate) paths_base: PathBuf,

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

/// How a file matches the `files`, `include` and `exclude` of a tsconfig.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum FileMatch {
    /// The tsconfig does not list the file.
    None,
    /// The tsconfig would list the file if it were one TypeScript compiles. It is turned down
    /// only for its extension: it is not a TypeScript file, or it is a JavaScript file and
    /// `allowJs` is off.
    Relaxed,
    /// The tsconfig lists the file.
    Exact,
}

/// Normalize Windows `\` to `/` for glob matching, without allocating when there's nothing to replace.
fn to_forward_slashes(s: Cow<'_, str>) -> Cow<'_, str> {
    if s.contains('\\') { Cow::Owned(s.replace('\\', "/")) } else { s }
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
/// For a file that no tsconfig lists, a `relaxed` search also keeps a tsconfig that would list
/// it if it were a file TypeScript compiles ([FileMatch::Relaxed]). It looks for one the same
/// way, but only in the first tsconfig searched, the nearest one, and what that references: a
/// file TypeScript does not compile belongs with the project around it, not with a tsconfig
/// further up that happens to cover the whole directory tree.
pub struct OwnerSearch<'a> {
    /// The file to find the owner of.
    path: &'a Path,
    /// Loads the tsconfig at a path, with its references.
    load: &'a dyn Fn(&Path) -> Option<Arc<TsConfig>>,
    /// Whether the tsconfigs searched next are also asked if they would list the file.
    relaxed: bool,
    /// The tsconfig files that do not own the file directly.
    searched: FxHashSet<PathBuf>,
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
            path,
            load,
            relaxed,
            searched: FxHashSet::default(),
            fallback: None,
            relaxed_owner: None,
            relaxed_fallback: None,
        }
    }

    /// Searches `tsconfig` and what it references for the tsconfig that owns the file directly.
    pub fn search(&mut self, tsconfig: &Arc<TsConfig>) -> Option<Arc<TsConfig>> {
        let mut fallback = None;
        let mut queue: Vec<&Arc<TsConfig>> = Vec::new();
        let mut next = 0;
        let mut current = tsconfig;
        loop {
            if !self.searched.contains(current.path()) {
                match current.file_match(self.path, self.relaxed) {
                    FileMatch::Exact => match self.ownership(current, FileMatch::Exact) {
                        Ownership::Direct => return Some(Arc::clone(current)),
                        Ownership::Shared if fallback.is_none() => fallback = Some(current),
                        Ownership::Shared => {}
                    },
                    FileMatch::Relaxed if self.relaxed_owner.is_none() => {
                        match self.ownership(current, FileMatch::Relaxed) {
                            Ownership::Direct => self.relaxed_owner = Some(Arc::clone(current)),
                            Ownership::Shared if self.relaxed_fallback.is_none() => {
                                self.relaxed_fallback = Some(Arc::clone(current));
                            }
                            Ownership::Shared => {}
                        }
                    }
                    FileMatch::Relaxed | FileMatch::None => {}
                }
                self.searched.insert(current.path().to_path_buf());
                // A reference that was left out leads back to a tsconfig this search came
                // through, so the tsconfigs in `references_resolved` are all there is to see.
                queue.extend(&current.references_resolved);
            }
            let Some(reference) = queue.get(next) else { break };
            current = reference;
            next += 1;
        }
        if let Some(fallback) = fallback {
            self.fallback = Some(Arc::clone(fallback));
        }
        self.relaxed = false;
        None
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
            |tsconfig: &TsConfig| tsconfig.file_match(self.path, relaxed) >= file_match;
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
    /// How `path` matches the `files`, `include` and `exclude` of this tsconfig.
    ///
    /// [FileMatch::Relaxed] is only looked for when `relaxed` is set.
    fn file_match(&self, path: &Path, relaxed: bool) -> FileMatch {
        // 1. Check files array (highest priority - overrides exclude)
        if self.files.as_ref().is_some_and(|files| files.iter().any(|file| Path::new(file) == path))
        {
            return FileMatch::Exact;
        }
        // 2. A `.js`-family file with `allowJs` off (even if a glob names `.js`) and an
        //    extensionless path are not program inputs.
        let best = if self.is_extensionless_or_uncompiled_js(path) {
            FileMatch::Relaxed
        } else {
            FileMatch::Exact
        };
        if best == FileMatch::Relaxed && !relaxed {
            return FileMatch::None;
        }
        // 3. Check include patterns
        let included = match &self.include {
            Some(include_patterns) => self.glob_matches(path, include_patterns, relaxed),
            None if self.files.is_some() => FileMatch::None,
            // The default `**/*` is scoped to the tsconfig directory; as a wildcard pattern it
            // is restricted to the configured TS/JS extensions, same as the gate in
            // `glob_match`.
            None if !path.starts_with(self.directory()) => FileMatch::None,
            None if self.is_file_extension_allowed_in_tsconfig(path) => FileMatch::Exact,
            None if relaxed => FileMatch::Relaxed,
            None => FileMatch::None,
        }
        .min(best);
        // 4. Check exclude patterns. Like `include`, a wildcard `exclude` is about the files
        //    TypeScript compiles, so for any other file it is matched without that rule.
        let excluded = |relaxed| {
            self.exclude.as_ref().is_some_and(|exclude_patterns| {
                self.glob_matches(path, exclude_patterns, relaxed) != FileMatch::None
            })
        };
        match included {
            FileMatch::Exact if !excluded(false) => FileMatch::Exact,
            FileMatch::Relaxed if !excluded(true) => FileMatch::Relaxed,
            _ => FileMatch::None,
        }
    }

    /// The best match of `path` against `patterns`.
    fn glob_matches(&self, path: &Path, patterns: &[PathBuf], relaxed: bool) -> FileMatch {
        let path_str = to_forward_slashes(path.to_string_lossy());
        let mut best = FileMatch::None;
        for pattern in patterns {
            let pattern = to_forward_slashes(pattern.to_string_lossy());
            best = best.max(self.glob_match(pattern.as_ref(), path, path_str.as_ref(), relaxed));
            if best == FileMatch::Exact {
                break;
            }
        }
        best
    }

    fn glob_match(&self, pattern: &str, path: &Path, path_str: &str, relaxed: bool) -> FileMatch {
        if pattern == path_str {
            return FileMatch::Exact;
        }
        // Normalize pattern: add implicit /**/* for directory patterns
        // Find the part after the last '/' to check if it looks like a directory
        let after_last_slash = pattern.rsplit('/').next().unwrap_or(pattern);
        let needs_implicit_glob = !after_last_slash.contains(['.', '*', '?']);
        let pattern = if needs_implicit_glob {
            Cow::Owned(format!(
                "{pattern}{}",
                if pattern.ends_with('/') { "**/*" } else { "/**/*" }
            ))
        } else {
            Cow::Borrowed(pattern)
        };
        // Extension gate, applied only to wildcard-terminated patterns: a pattern
        // ending in `*` (e.g. the default `**/*`, or a bare directory like `src`
        // that expands to `src/**/*`) matches "any file", so — mirroring
        // TypeScript — it is restricted to the configured TS/JS extensions.
        // A pattern naming an explicit extension (e.g. `src/**/*.vue`) does not
        // end in `*` and is matched verbatim below; this is what lets
        // solution-style tsconfigs claim explicitly-included non-TS files such
        // as `.vue` / `.svelte` (e.g. the Vite Vue scaffold).
        let gated = pattern.ends_with('*') && !self.is_file_extension_allowed_in_tsconfig(path);
        if gated && !relaxed {
            return FileMatch::None;
        }
        if !fast_glob::glob_match(pattern.as_ref(), path_str) {
            FileMatch::None
        } else if gated {
            FileMatch::Relaxed
        } else {
            FileMatch::Exact
        }
    }

    fn is_file_extension_allowed_in_tsconfig(&self, path: &Path) -> bool {
        const TS_EXTENSIONS: [&str; 4] = ["ts", "tsx", "mts", "cts"];
        const JS_EXTENSIONS: [&str; 4] = ["js", "jsx", "mjs", "cjs"];
        let allow_js = self.compiler_options.allow_js.is_some_and(|b| b);
        path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| {
            TS_EXTENSIONS.contains(&ext)
                || if allow_js { JS_EXTENSIONS.contains(&ext) } else { false }
        })
    }

    /// Whether `path` has no extension (typically a directory) or a `.js`-family
    /// extension this tsconfig does not compile (`allowJs` off). Unlike
    /// `is_file_extension_allowed_in_tsconfig`, it excludes genuine non-TS files
    /// (e.g. `.vue`), which must instead be claimed through `include`.
    fn is_extensionless_or_uncompiled_js(&self, path: &Path) -> bool {
        let allow_js = self.compiler_options.allow_js.is_some_and(|b| b);
        path.extension()
            .and_then(|ext| ext.to_str())
            .is_none_or(|ext| !allow_js && matches!(ext, "js" | "jsx" | "mjs" | "cjs"))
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
                        Some(PrefixLengthGroup { prefix_len: group[0].prefix.len(), patterns })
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
