//! # Oxc Resolver
//!
//! Node.js [CommonJS][cjs] and [ECMAScript][esm] Module Resolution.
//!
//! Released on [crates.io](https://crates.io/crates/oxc_resolver) and [npm](https://www.npmjs.com/package/oxc-resolver).
//!
//! A module resolution is the process of finding the file referenced by a module specifier in
//! `import "specifier"` or `require("specifier")`.
//!
//! All [configuration options](ResolveOptions) are aligned with webpack's [enhanced-resolve].
//!
//! ## Terminology
//!
//! ### Specifier
//!
//! For [CommonJS modules][cjs],
//! the specifier is the string passed to the `require` function. e.g. `"id"` in `require("id")`.
//!
//! For [ECMAScript modules][esm],
//! the specifier of an `import` statement is the string after the `from` keyword,
//! e.g. `'specifier'` in `import 'specifier'` or `import { sep } from 'specifier'`.
//! Specifiers are also used in export from statements, and as the argument to an `import()` expression.
//!
//! This is also named "request" in some places.
//!
//! ## References:
//!
//! * Algorithm adapted from Node.js [CommonJS Module Resolution Algorithm] and [ECMAScript Module Resolution Algorithm].
//! * Tests are ported from [enhanced-resolve].
//! * Some code is adapted from [parcel-resolver].
//! * The documentation is copied from [webpack's resolve configuration](https://webpack.js.org/configuration/resolve).
//!
//! [enhanced-resolve]: https://github.com/webpack/enhanced-resolve
//! [CommonJS Module Resolution Algorithm]: https://nodejs.org/api/modules.html#all-together
//! [ECMAScript Module Resolution Algorithm]: https://nodejs.org/api/esm.html#resolution-algorithm-specification
//! [parcel-resolver]: https://github.com/parcel-bundler/parcel/blob/v2/packages/utils/node-resolver-rs
//! [cjs]: https://nodejs.org/api/modules.html
//! [esm]: https://nodejs.org/api/esm.html
//!
//! ## Feature flags
#![cfg_attr(feature = "document-features", doc = document_features::document_features!())]
//!
//! ## Example
//!
//! See [examples/dir.rs](https://github.com/oxc-project/oxc-resolver/blob/main/examples/dir.rs).

mod alias;
mod cache;
mod context;
mod dts_resolver;
mod error;
mod file_system;
mod file_url;
mod node_path;
mod options;
mod package_json;
mod package_map;
mod path;
mod resolution;
mod specifier;
mod ts_semver;
mod tsconfig;
mod tsconfig_matcher;
mod tsconfig_resolver;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(test)]
mod tests;

use std::{
    borrow::Cow,
    cfg_select,
    cmp::Ordering,
    ffi::OsStr,
    fmt,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use rustc_hash::FxHashSet;

use crate::{
    alias::{CompiledAlias, compile_alias},
    context::ResolveContext as Ctx,
    package_json::ExportsKeys,
    path::SLASH_START,
    specifier::Specifier,
};
pub use crate::{
    cache::{Cache, CachedPath},
    error::{JSONError, ResolveError, SpecifierError},
    file_system::{FileMetadata, FileSystem, FileSystemOs},
    options::{
        Alias, AliasValue, EnforceExtension, ResolveOptions, Restriction, TsconfigDiscovery,
        TsconfigOptions, TsconfigReferences, TypesVersions,
    },
    package_json::{
        ImportsExportsArray, ImportsExportsEntry, ImportsExportsKind, ImportsExportsMap,
        PackageJson, PackageType, SideEffects,
    },
    path::PathUtil,
    resolution::{ModuleType, Resolution},
    tsconfig::{
        CompilerOptions, CompilerOptionsPathsMap, ExtendsField, ProjectReference, TsConfig,
        TsconfigDiagnostic,
    },
};

type ResolveResult = Result<Option<CachedPath>, ResolveError>;

/// Context returned from the [ResolverImpl::resolve_with_context] API
#[derive(Debug, Default, Clone)]
pub struct ResolveContext {
    /// Files that was found on file system
    pub file_dependencies: FxHashSet<PathBuf>,

    /// Dependencies that was not found on file system
    pub missing_dependencies: FxHashSet<PathBuf>,
}

/// Resolver with the current operating system as the file system
pub type Resolver = ResolverGeneric<FileSystemOs>;

/// Non-generic core of the resolver holding the heavy resolution algorithm.
///
/// The filesystem is type-erased to `Arc<dyn FileSystem>` here so that the resolver
/// algorithm compiles exactly once, regardless of the concrete `Fs` type used by
/// [`ResolverGeneric`]. All public resolution methods live on this struct and are reachable
/// through [`ResolverGeneric`]'s [`Deref`](std::ops::Deref) implementation.
pub struct ResolverImpl {
    options: ResolveOptions,
    cache: Arc<Cache>,
    alias: CompiledAlias,
    fallback: CompiledAlias,
}

/// Generic implementation of the resolver, parameterized by its [FileSystem] implementation.
pub struct ResolverGeneric<Fs> {
    inner: ResolverImpl,
    _marker: std::marker::PhantomData<Fs>,
}

impl<Fs> std::ops::Deref for ResolverGeneric<Fs> {
    type Target = ResolverImpl;

    fn deref(&self) -> &ResolverImpl {
        &self.inner
    }
}

impl<Fs> fmt::Debug for ResolverGeneric<Fs> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.inner.options.fmt(f)
    }
}

impl<Fs: FileSystem + 'static> Default for ResolverGeneric<Fs> {
    fn default() -> Self {
        Self::new(ResolveOptions::default())
    }
}

impl<Fs: FileSystem + 'static> ResolverGeneric<Fs> {
    #[must_use]
    pub fn new(options: ResolveOptions) -> Self {
        let options = options.sanitize();
        let alias = compile_alias(&options.alias);
        let fallback = compile_alias(&options.fallback);
        let fs = cfg_select! {
            feature = "yarn_pnp" => Fs::new(options.yarn_pnp),
            _ => Fs::new(),
        };
        let cache = Arc::new(Cache::new(Arc::new(fs) as Arc<dyn FileSystem>));
        let inner = ResolverImpl { options, cache, alias, fallback };
        Self { inner, _marker: std::marker::PhantomData }
    }

    pub fn new_with_file_system(file_system: Fs, options: ResolveOptions) -> Self {
        let options = options.sanitize();
        let alias = compile_alias(&options.alias);
        let fallback = compile_alias(&options.fallback);
        let cache = Arc::new(Cache::new(Arc::new(file_system) as Arc<dyn FileSystem>));
        let inner = ResolverImpl { options, cache, alias, fallback };
        Self { inner, _marker: std::marker::PhantomData }
    }

    /// Clone the resolver, reusing the underlying cache when tsconfig, package map, and Yarn PnP
    /// options are unchanged.
    #[must_use]
    pub fn clone_with_options(&self, options: ResolveOptions) -> Self {
        let options = options.sanitize();
        let alias = compile_alias(&options.alias);
        let fallback = compile_alias(&options.fallback);
        let can_share_cache = options.tsconfig == self.inner.options.tsconfig
            && options.package_map == self.inner.options.package_map;
        let cache = cfg_select! {
            feature = "yarn_pnp" => {
                if options.yarn_pnp != self.inner.options.yarn_pnp {
                    Arc::new(Cache::new(Arc::new(Fs::new(options.yarn_pnp)) as Arc<dyn FileSystem>))
                } else if can_share_cache {
                    Arc::clone(&self.inner.cache)
                } else {
                    Arc::new(Cache::new(Arc::clone(&self.inner.cache.fs)))
                }
            }
            _ => {
                if can_share_cache {
                    Arc::clone(&self.inner.cache)
                } else {
                    Arc::new(Cache::new(Arc::clone(&self.inner.cache.fs)))
                }
            },
        };
        let inner = ResolverImpl { options, cache, alias, fallback };
        Self { inner, _marker: std::marker::PhantomData }
    }
}

impl ResolverImpl {
    /// Returns the options.
    #[must_use]
    pub const fn options(&self) -> &ResolveOptions {
        &self.options
    }

    /// Clear the underlying cache.
    ///
    /// Warning: The caller must ensure that there are no ongoing resolution operations when calling this method. Otherwise, it may cause those operations to return an incorrect result.
    pub fn clear_cache(&self) {
        self.cache.clear();
    }

    /// Check if two resolvers share the same cache (for testing).
    #[cfg(all(test, feature = "yarn_pnp"))]
    pub(crate) fn shares_cache_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.cache, &other.cache)
    }

    /// Resolve `specifier` at an absolute path to a `directory`.
    ///
    /// A specifier is the string passed to require or import, i.e. `require("specifier")` or `import "specifier"`.
    ///
    /// `directory` must be an **absolute** path to a directory where the specifier is resolved against.
    /// For CommonJS modules, it is the `__dirname` variable that contains the absolute path to the folder containing current module.
    /// For ECMAScript modules, it is the value of `import.meta.url`.
    ///
    /// NOTE: [TsconfigDiscovery::Auto] and [TsconfigDiscovery::AutoStrict] do not work for this
    /// API, use [ResolverImpl::resolve_file] instead.
    ///
    /// # Errors
    ///
    /// * See [ResolveError]
    pub fn resolve<P: AsRef<Path>>(
        &self,
        directory: P,
        specifier: &str,
    ) -> Result<Resolution, ResolveError> {
        let mut ctx = Ctx::default();
        let path = directory.as_ref();
        let tsconfig = self.manual_tsconfig()?;
        self.resolve_tracing(path, specifier, tsconfig.as_deref(), &mut ctx)
    }

    /// Resolve `specifier` for an absolute path to a file.
    ///
    /// NOTE: [TsconfigDiscovery::Auto] and [TsconfigDiscovery::AutoStrict] only work for this API.
    ///
    /// # Errors
    ///
    /// * See [ResolveError]
    /// * Returns an invalid input error if the provided path has no parent.
    pub fn resolve_file<P: AsRef<Path>>(
        &self,
        file: P,
        specifier: &str,
    ) -> Result<Resolution, ResolveError> {
        self.resolve_file_impl(file.as_ref(), specifier)
    }

    fn resolve_file_impl(&self, path: &Path, specifier: &str) -> Result<Resolution, ResolveError> {
        let mut ctx = Ctx {
            resolve_file: true,
            package_map_parent: Some(path.to_path_buf()),
            ..Ctx::default()
        };
        let Some(dir) = path.parent() else {
            return Err(Self::invalid_resolve_file_path_error(path));
        };
        let tsconfig = self.find_tsconfig(path)?;
        self.resolve_tracing(dir, specifier, tsconfig.as_deref(), &mut ctx)
    }

    #[cold]
    fn invalid_resolve_file_path_error(path: &Path) -> ResolveError {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "resolve_file expects a file path, got path without parent: {}",
                path.display()
            ),
        )
        .into()
    }

    /// Resolve `specifier` at absolute `path` with [ResolveContext]
    ///
    /// # Errors
    ///
    /// * See [ResolveError]
    pub fn resolve_with_context<P: AsRef<Path>>(
        &self,
        directory: P,
        specifier: &str,
        tsconfig: Option<&TsConfig>,
        resolve_context: &mut ResolveContext,
    ) -> Result<Resolution, ResolveError> {
        let mut ctx = Ctx::default();
        ctx.init_file_dependencies();
        let result = self.resolve_tracing(directory.as_ref(), specifier, tsconfig, &mut ctx);
        if let Some(deps) = &mut ctx.file_dependencies {
            resolve_context.file_dependencies.extend(deps.drain(..));
        }
        if let Some(deps) = &mut ctx.missing_dependencies {
            resolve_context.missing_dependencies.extend(deps.drain(..));
        }
        result
    }

    /// Wrap `resolve_impl` with `tracing` information
    fn resolve_tracing(
        &self,
        directory: &Path,
        specifier: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> Result<Resolution, ResolveError> {
        let span = tracing::debug_span!("resolve", path = ?directory, specifier = specifier);
        let _enter = span.enter();
        let r = self.resolve_impl(directory, specifier, tsconfig, ctx);
        match &r {
            Ok(r) => {
                tracing::debug!(options = ?self.options, path = ?directory, specifier = specifier, ret = ?r.path);
            }
            Err(err) => {
                tracing::debug!(options = ?self.options, path = ?directory, specifier = specifier, err = ?err);
            }
        }
        r
    }

    fn resolve_impl(
        &self,
        path: &Path,
        specifier: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> Result<Resolution, ResolveError> {
        ctx.with_fully_specified(self.options.fully_specified);
        ctx.tsconfig_module_options = tsconfig.and_then(TsConfig::module_options).cloned();

        let cached_path = self.cache.value(path);
        let cached_path = self.require(&cached_path, specifier, tsconfig, ctx)?;
        let path = self.load_realpath(&cached_path)?;

        let package_json = self.find_package_json_for_a_package(&cached_path, ctx)?;
        let module_type = self.esm_file_format(&cached_path, ctx)?;

        Ok(Resolution {
            path,
            query: ctx.query.take(),
            fragment: ctx.fragment.take(),
            package_json,
            module_type,
        })
    }

    fn find_package_json_for_a_package(
        &self,
        cached_path: &CachedPath,
        ctx: &mut Ctx,
    ) -> Result<Option<Arc<PackageJson>>, ResolveError> {
        // Algorithm:
        // Find `node_modules/package/package.json`
        // or the first package.json if the path is not inside node_modules.
        if !cached_path.inside_node_modules() {
            return self.cache.find_package_json(cached_path, &self.options, ctx);
        }
        // Go up directories when the querying path is not a directory
        let mut dir = cached_path.clone();
        if !self.is_dir(&dir, ctx)
            && let Some(parent) = dir.parent(&self.cache)
        {
            dir = parent;
        }
        self.package_json_closest_to_node_modules(&dir, ctx)
    }

    /// The `package.json` closest to `node_modules`, looking in `dir` and in the directories
    /// between it and `node_modules`.
    ///
    /// The directories are read from `node_modules` downwards and the first `package.json`
    /// found is returned. That is nearly always the one of the package directory
    /// `node_modules/package`, so the directories below it are not read.
    fn package_json_closest_to_node_modules(
        &self,
        dir: &CachedPath,
        ctx: &mut Ctx,
    ) -> Result<Option<Arc<PackageJson>>, ResolveError> {
        if dir.is_node_modules() {
            return Ok(None);
        }
        if let Some(parent) = dir.parent(&self.cache) {
            // Skip /node_modules/@scope/package.json
            if parent.is_node_modules()
                && dir
                    .path()
                    .file_name()
                    .is_some_and(|name| name.as_encoded_bytes().starts_with(b"@"))
            {
                return Ok(None);
            }
            if let Some(package_json) = self.package_json_closest_to_node_modules(&parent, ctx)? {
                return Ok(Some(package_json));
            }
        }
        self.cache.get_package_json(dir, &self.options, ctx)
    }

    /// [`Cache::is_file`] using this resolver's [`ResolveOptions::symlinks`] policy.
    fn is_file(&self, path: &CachedPath, ctx: &mut Ctx) -> bool {
        self.cache.is_file(path, self.options.symlinks, ctx)
    }

    /// [`Cache::is_dir`] using this resolver's [`ResolveOptions::symlinks`] policy.
    fn is_dir(&self, path: &CachedPath, ctx: &mut Ctx) -> bool {
        self.cache.is_dir(path, self.options.symlinks, ctx)
    }

    /// require(X) from module at path Y
    ///
    /// X: specifier
    /// Y: path
    ///
    /// <https://nodejs.org/api/modules.html#all-together>
    fn require(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> Result<CachedPath, ResolveError> {
        ctx.test_for_infinite_recursion()?;

        // enhanced-resolve: parse
        let (parsed, try_fragment_as_path) =
            self.load_parse(cached_path, specifier, tsconfig, ctx)?;
        if let Some(path) = try_fragment_as_path {
            return Ok(path);
        }

        self.require_without_parse(cached_path, parsed.path(), specifier, tsconfig, ctx)
    }

    /// `specifier` has its query and fragment removed, `request` is the original specifier,
    /// which is matched against the "imports" field for `#` specifiers.
    fn require_without_parse(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        request: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> Result<CachedPath, ResolveError> {
        // tsconfig-paths
        if let Some(path) =
            self.resolve_tsconfig_compiler_options(cached_path, specifier, tsconfig, ctx)?
        {
            return Ok(path);
        }

        // enhanced-resolve: try alias
        if let Some(path) = self.load_alias(cached_path, specifier, &self.alias, tsconfig, ctx)? {
            return Ok(path);
        }

        #[cfg(not(target_arch = "wasm32"))]
        let specifier = file_url::resolve_file_protocol(specifier)?;
        #[cfg(not(target_arch = "wasm32"))]
        let specifier = specifier.as_ref();

        let result = match Path::new(&specifier).components().next() {
            // 2. If X begins with '/'
            Some(Component::RootDir | Component::Prefix(_)) => {
                self.require_absolute(cached_path, specifier, tsconfig, ctx)
            }
            // 3. If X is '.' or begins with './' or '/' or '../'
            Some(Component::CurDir | Component::ParentDir) => {
                self.require_relative(cached_path, specifier, tsconfig, ctx)
            }
            // 4. If X begins with '#'
            Some(Component::Normal(_)) if specifier.as_bytes()[0] == b'#' => {
                self.require_hash(cached_path, specifier, request, tsconfig, ctx)
            }
            _ => {
                // 1. If X is a core module,
                //   a. return the core module
                //   b. STOP
                self.require_core(specifier)?;

                // (ESM) 5. Otherwise,
                // Note: specifier is now a bare specifier.
                // Set resolved the result of PACKAGE_RESOLVE(specifier, parentURL).
                self.require_bare(cached_path, specifier, tsconfig, ctx)
            }
        };

        result.or_else(|err| {
            if err.is_ignore() {
                return Err(err);
            }
            // enhanced-resolve: try fallback
            self.load_alias(cached_path, specifier, &self.fallback, tsconfig, ctx)?.ok_or(err)
        })
    }

    // PACKAGE_RESOLVE(packageSpecifier, parentURL)
    // 3. If packageSpecifier is a Node.js builtin module name, then
    //   1. Return the string "node:" concatenated with packageSpecifier.
    fn require_core(&self, specifier: &str) -> Result<(), ResolveError> {
        if self.options.builtin_modules {
            let is_runtime_module = specifier.starts_with("node:");
            if is_runtime_module
                || nodejs_built_in_modules::BUILTINS.binary_search(&specifier).is_ok()
            {
                let resolved = if is_runtime_module {
                    specifier.to_string()
                } else {
                    format!("node:{specifier}")
                };
                return Err(ResolveError::Builtin { resolved, is_runtime_module });
            }
        }
        Ok(())
    }

    fn require_absolute(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> Result<CachedPath, ResolveError> {
        // Make sure only path prefixes gets called
        debug_assert!(
            Path::new(specifier)
                .components()
                .next()
                .is_some_and(|c| matches!(c, Component::RootDir | Component::Prefix(_)))
        );
        if !self.options.prefer_relative
            && self.options.prefer_absolute
            && let Ok(path) = self.load_bare_package(
                cached_path,
                specifier,
                /* use_package_map */ false,
                tsconfig,
                ctx,
            )
        {
            return Ok(path);
        }
        if let Some(path) = self.load_roots(cached_path, specifier, tsconfig, ctx) {
            return Ok(path);
        }
        // 2. If X begins with '/'
        //   a. set Y to be the file system root
        let path = self.cache.value(Path::new(specifier.trim_end_matches('/')));
        if let Some(path) = self.load_as_file_or_directory(&path, specifier, tsconfig, ctx)? {
            return Ok(path);
        }
        Err(ResolveError::NotFound(specifier.to_string()))
    }

    // 3. If X is '.' or begins with './' or '/' or '../'
    fn require_relative(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> Result<CachedPath, ResolveError> {
        // Make sure only relative or normal paths gets called
        debug_assert!(Path::new(specifier).components().next().is_some_and(|c| matches!(
            c,
            Component::CurDir | Component::ParentDir | Component::Normal(_)
        )));
        // a. LOAD_AS_FILE(Y + X)
        // b. LOAD_AS_DIRECTORY(Y + X)
        if let Some(path) = self.load_as_file_or_directory(
            &cached_path.normalize_with(specifier, &self.cache),
            // ensure resolve directory only when specifier is `.`
            if specifier == "." { "./" } else { specifier },
            tsconfig,
            ctx,
        )? {
            return Ok(path);
        }
        // c. THROW "not found"
        Err(ResolveError::NotFound(specifier.to_string()))
    }

    fn require_hash(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        request: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> Result<CachedPath, ResolveError> {
        debug_assert_eq!(specifier.chars().next(), Some('#'));
        // a. LOAD_PACKAGE_IMPORTS(X, dirname(Y))
        // `request` keeps its query and fragment, which can be part of an "imports" key.
        // Requests with `\0` escapes use the unescaped `specifier` as before.
        let result = if request.starts_with('#')
            && memchr::memchr2(b'?', b'#', &request.as_bytes()[1..]).is_some()
            && !request.contains('\0')
        {
            self.load_package_imports_with_postfix(cached_path, request, tsconfig, ctx)
        } else {
            self.load_package_imports(cached_path, specifier, tsconfig, ctx)
        };
        result?.ok_or_else(|| ResolveError::NotFound(specifier.to_string()))
    }

    fn require_bare(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> Result<CachedPath, ResolveError> {
        // Make sure no other path prefixes gets called
        debug_assert!(
            Path::new(specifier)
                .components()
                .next()
                .is_some_and(|c| matches!(c, Component::Normal(_)))
        );
        if self.options.prefer_relative
            && let Ok(path) = self.require_relative(cached_path, specifier, tsconfig, ctx)
        {
            return Ok(path);
        }
        self.load_bare_package(
            cached_path,
            specifier,
            /* use_package_map */ true,
            tsconfig,
            ctx,
        )
    }

    /// Resolves `specifier` as a package: the enclosing package's own exports, then the package
    /// map, then `node_modules`.
    ///
    /// `use_package_map` is `false` for the `prefer_absolute` lookup of an absolute specifier,
    /// which does not consult the package map.
    fn load_bare_package(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        use_package_map: bool,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> Result<CachedPath, ResolveError> {
        let (package_name, subpath) = Self::parse_package_specifier(specifier);
        if subpath.is_empty() {
            ctx.with_fully_specified(false);
        }
        // 5. LOAD_PACKAGE_SELF(X, dirname(Y))
        if let Some(path) = self.load_package_self(cached_path, specifier, tsconfig, ctx)? {
            return Ok(path);
        }
        if use_package_map
            && let Some(result) = self.package_map_resolve(
                cached_path,
                specifier,
                package_name,
                subpath,
                tsconfig,
                ctx,
            )
        {
            return result;
        }
        self.load_node_modules_or_not_found(
            cached_path,
            specifier,
            package_name,
            subpath,
            tsconfig,
            ctx,
        )
    }

    /// enhanced-resolve: ParsePlugin.
    ///
    /// It's allowed to escape # as \0# to avoid parsing it as fragment.
    /// enhanced-resolve will try to resolve requests containing `#` as path and as fragment,
    /// so it will automatically figure out if `./some#thing` means `.../some.js#thing` or `.../some#thing.js`.
    /// When a # is resolved as path it will be escaped in the result. Here: `.../some\0#thing.js`.
    ///
    /// <https://github.com/webpack/enhanced-resolve#escaping>
    fn load_parse<'s>(
        &self,
        cached_path: &CachedPath,
        specifier: &'s str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> Result<(Specifier<'s>, Option<CachedPath>), ResolveError> {
        let parsed = Specifier::parse(specifier).map_err(ResolveError::Specifier)?;
        ctx.with_query_fragment(parsed.query, parsed.fragment);

        // There is an edge-case where a request with # can be a path or a fragment -> try both
        if ctx.fragment.is_some() && ctx.query.is_none() {
            let specifier = parsed.path();
            let state = ctx.request_state();
            let fragment = ctx.fragment.take().unwrap();
            let path = format!("{specifier}{fragment}");
            if let Ok(path) = self.require_without_parse(cached_path, &path, &path, tsconfig, ctx) {
                return Ok((parsed, Some(path)));
            }
            ctx.restore_request_state(state);
        }
        Ok((parsed, None))
    }

    fn load_node_modules_or_not_found(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        package_name: &str,
        subpath: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> Result<CachedPath, ResolveError> {
        // 6. LOAD_NODE_MODULES(X, dirname(Y))
        if let Some(path) =
            self.load_node_modules(cached_path, specifier, package_name, subpath, tsconfig, ctx)?
        {
            return Ok(path);
        }

        // TODO: add a new option for this legacy behavior?
        // abnormal relative specifier like `jest-runner-../../..`
        // which only works with `require` not ESM
        // see also https://github.com/jestjs/jest/issues/15712
        // it's kind of bug feature
        if specifier.contains("/../..") || specifier.contains("../../") {
            let path = Path::new(specifier).normalize_relative();
            let mut normalized_specifier = path.to_string_lossy().into_owned();

            if specifier.ends_with('/') {
                normalized_specifier += "/";
            }

            let (package_name, subpath) = Self::parse_package_specifier(&normalized_specifier);

            if package_name == ".."
                && let Some(path) = self.load_node_modules(
                    cached_path,
                    &normalized_specifier,
                    package_name,
                    subpath,
                    tsconfig,
                    ctx,
                )?
            {
                return Ok(path);
            }
        }

        // 7. THROW "not found"
        Err(ResolveError::NotFound(specifier.to_string()))
    }

    /// LOAD_PACKAGE_IMPORTS(X, DIR)
    fn load_package_imports(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        // 1. Find the closest package scope SCOPE to DIR.
        // 2. If no scope was found, return.
        let Some(package_json) = self.cache.find_package_json(cached_path, &self.options, ctx)?
        else {
            return Ok(None);
        };
        // 3. If the SCOPE/package.json "imports" is null or undefined, return.
        // 4. let MATCH = PACKAGE_IMPORTS_RESOLVE(X, pathToFileURL(SCOPE), ["node", "require"]) defined in the ESM resolver.
        if let Some(path) = self.package_imports_resolve(specifier, &package_json, tsconfig, ctx)? {
            // 5. RESOLVE_ESM_MATCH(MATCH).
            return self.resolve_esm_match(specifier, &path, tsconfig, ctx);
        }
        Ok(None)
    }

    /// LOAD_PACKAGE_IMPORTS(X, DIR) for X containing `?` or `#`.
    ///
    /// Vite: try X, then X up to each `?` or `#` from right to left with the rest as query and
    /// fragment, e.g. `#a?b#c`, `#a?b` + `#c`, `#a` + `?b#c`.
    /// Do not fall back from a key defined in "imports", e.g. `"#a?b": null`.
    ///
    /// <https://github.com/vitejs/vite/pull/23631>
    fn load_package_imports_with_postfix(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        // 1. Find the closest package scope SCOPE to DIR.
        // 2. If no scope was found, return.
        let Some(package_json) = self.cache.find_package_json(cached_path, &self.options, ctx)?
        else {
            return Ok(None);
        };

        // Replace the query and fragment applied by `load_parse`, restore them if nothing resolves.
        let (query, fragment) = (ctx.query.clone(), ctx.fragment.clone());
        let parsed = Specifier::parse(specifier).map_err(ResolveError::Specifier)?;
        let base_query = if parsed.query.is_some() { None } else { query.clone() };
        let base_fragment = if parsed.fragment.is_some() { None } else { fragment.clone() };

        let bytes = specifier.as_bytes();
        let mut end = specifier.len();
        let result = loop {
            let (key, postfix) = specifier.split_at(end);
            let (postfix_query, postfix_fragment) = match postfix.find('#') {
                Some(0) => (None, Some(postfix)),
                Some(i) => (Some(&postfix[..i]), Some(&postfix[i..])),
                None => ((!postfix.is_empty()).then_some(postfix), None),
            };
            ctx.query = postfix_query.map(str::to_string).or_else(|| base_query.clone());
            ctx.fragment = postfix_fragment.map(str::to_string).or_else(|| base_fragment.clone());

            // 3. If the SCOPE/package.json "imports" is null or undefined, return.
            // 4. let MATCH = PACKAGE_IMPORTS_RESOLVE(X, pathToFileURL(SCOPE), ["node", "require"]) defined in the ESM resolver.
            let imports_postfix = std::mem::replace(&mut ctx.imports_postfix, true);
            let resolved = self.package_imports_resolve(key, &package_json, tsconfig, ctx);
            ctx.imports_postfix = imports_postfix;
            match resolved {
                // 5. RESOLVE_ESM_MATCH(MATCH).
                Ok(Some(path)) => break self.resolve_esm_match(key, &path, tsconfig, ctx),
                Ok(None) => break Ok(None),
                Err(ResolveError::PackageImportNotDefined(..))
                    if !package_json
                        .imports_fields(&self.options.imports_fields)
                        .any(|imports| imports.get(key).is_some()) => {}
                Err(err) => break Err(err),
            }

            // Next key: up to the last `?` or `#`, but not `#` alone.
            match memchr::memrchr2(b'?', b'#', &bytes[2..end]) {
                Some(i) => end = i + 2,
                None => {
                    break Err(ResolveError::PackageImportNotDefined(
                        specifier.to_string(),
                        package_json.path().to_path_buf(),
                    ));
                }
            }
        };
        if !matches!(result, Ok(Some(_))) {
            ctx.query = query;
            ctx.fragment = fragment;
        }
        result
    }

    fn load_as_file(
        &self,
        cached_path: &CachedPath,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        // enhanced-resolve feature: extension_alias
        if let Some(path) = self.load_extension_alias(cached_path, tsconfig, ctx)? {
            return Ok(Some(path));
        }
        if self.options.enforce_extension.is_disabled() {
            // 1. If X is a file, load X as its file extension format. STOP
            if let Some(path) = self.load_alias_or_file(cached_path, tsconfig, ctx)? {
                return Ok(Some(path));
            }
        }
        // 2. If X.js is a file, load X.js as JavaScript text. STOP
        // 3. If X.json is a file, parse X.json to a JavaScript Object. STOP
        // 4. If X.node is a file, load X.node as binary addon. STOP
        if !ctx.fully_specified {
            for extension in &self.options.extensions {
                let cached_path = cached_path.add_extension(extension, &self.cache);
                if let Some(path) = self.load_alias_or_file(&cached_path, tsconfig, ctx)? {
                    return Ok(Some(path));
                }
            }
        }
        Ok(None)
    }

    fn load_as_directory(
        &self,
        cached_path: &CachedPath,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        // 1. If X/package.json is a file,
        // a. Parse X/package.json, and look for "main" field.
        if let Some(package_json) = self.cache.get_package_json(cached_path, &self.options, ctx)? {
            // b. If "main" is a falsy value, GOTO 2.
            for main_field in package_json.main_fields(&self.options.main_fields) {
                // ref https://github.com/webpack/enhanced-resolve/blob/main/lib/MainFieldPlugin.js#L66-L67
                // `normalize_with` treats a leading `./` (`Component::CurDir`) as a no-op, so a
                // non-empty relative main field can be borrowed directly, skipping the `format!`
                // allocation for the common `"main": "index.js"` / `"dist/index.js"` shapes. Only
                // an empty field (which must become "./" to resolve the directory itself) or an
                // absolute path (whose `RootDir`/`Prefix` head must stay behind a "./" so it is
                // joined rather than replacing the package directory) needs the owned form.
                let main_field = if main_field.is_empty()
                    || matches!(
                        Path::new(main_field).components().next(),
                        Some(Component::RootDir | Component::Prefix(_))
                    ) {
                    Cow::Owned(format!("./{main_field}"))
                } else {
                    Cow::Borrowed(main_field)
                };

                // c. let M = X + (json main field)
                let cached_path = cached_path.normalize_with(main_field.as_ref(), &self.cache);
                // d. LOAD_AS_FILE(M)
                if let Some(path) = self.load_as_file(&cached_path, tsconfig, ctx)? {
                    return Ok(Some(path));
                }
                // e. LOAD_INDEX(M)
                if let Some(path) = self.load_index(&cached_path, tsconfig, ctx)? {
                    return Ok(Some(path));
                }
            }
            // f. LOAD_INDEX(X) DEPRECATED
            // g. THROW "not found"

            // Allow `exports` field in `require('../directory')`.
            // This is not part of the spec but some vite projects rely on this behavior.
            // See
            // * <https://github.com/vitejs/vite/pull/20252>
            // * <https://github.com/nodejs/node/issues/58827>
            if self.options.allow_package_exports_in_directory_resolve
                && let Some(path) = self.package_exports_resolve_fields(
                    cached_path,
                    ".",
                    &package_json,
                    tsconfig,
                    ctx,
                )?
            {
                return Ok(Some(path));
            }
        }

        // 2. LOAD_INDEX(X)
        self.load_index(cached_path, tsconfig, ctx)
    }

    fn load_as_file_or_directory(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        if self.options.resolve_to_context {
            return Ok(self.is_dir(cached_path, ctx).then(|| cached_path.clone()));
        }
        if !specifier.ends_with('/')
            && let Some(path) = self.load_as_file(cached_path, tsconfig, ctx)?
        {
            return Ok(Some(path));
        }
        if self.is_dir(cached_path, ctx)
            && let Some(path) = self.load_as_directory(cached_path, tsconfig, ctx)?
        {
            return Ok(Some(path));
        }
        Ok(None)
    }

    fn load_realpath(&self, cached_path: &CachedPath) -> Result<PathBuf, ResolveError> {
        if self.options.symlinks {
            self.cache.canonicalize(cached_path)
        } else {
            // On Windows, collect from components to normalize forward slashes to backslashes.
            #[cfg(target_os = "windows")]
            if cached_path.path().as_os_str().as_encoded_bytes().contains(&b'/') {
                return Ok(cached_path.path().components().collect());
            }
            Ok(cached_path.to_path_buf())
        }
    }

    fn check_restrictions(&self, path: &Path) -> bool {
        for restriction in &self.options.restrictions {
            match restriction {
                Restriction::Path(restricted_path) => {
                    // `isInside` of https://github.com/webpack/enhanced-resolve/blob/a998c7d218b7a9ec2461fc4fddd1ad5dd7687485/lib/RestrictionsPlugin.js#L19-L24:
                    // the path is the restricted directory or below it.
                    // `Path::starts_with` compares whole components, so `/a/bc` is not inside `/a/b`.
                    if !path.starts_with(restricted_path) {
                        return false;
                    }
                }
                Restriction::Fn(f) => {
                    if !f(path) {
                        return false;
                    }
                }
            }
        }
        true
    }

    fn load_index(
        &self,
        cached_path: &CachedPath,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        if !ctx.fully_specified {
            for main_file in &self.options.main_files {
                // 1. If X/index.js is a file, load X/index.js as JavaScript text. STOP
                // 2. If X/index.json is a file, parse X/index.json to a JavaScript object. STOP
                // 3. If X/index.node is a file, load X/index.node as binary addon. STOP
                for extension in &self.options.extensions {
                    let cached_path =
                        cached_path.add_name_and_extension(main_file, extension, &self.cache);
                    if let Some(path) = self.load_alias_or_file(&cached_path, tsconfig, ctx)? {
                        return Ok(Some(path));
                    }
                }
            }
        }
        Ok(None)
    }

    fn load_browser_field_or_alias(
        &self,
        cached_path: &CachedPath,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        if !self.options.alias_fields.is_empty()
            && let Some(package_json) =
                self.cache.find_package_json(cached_path, &self.options, ctx)?
            && let Some(path) = self.load_browser_field(cached_path, None, &package_json, ctx)?
        {
            return Ok(Some(path));
        }
        // enhanced-resolve: try file as alias.
        // Gate on the raw `OsStr` bytes first so `to_str`'s UTF-8 validation is skipped on this
        // hot path when no alias key matches; a non-UTF-8 path can't match a string alias anyway.
        if !self.options.alias.is_empty() {
            let path_bytes = cached_path.path().as_os_str().as_encoded_bytes();
            if self.alias.any_key_matches(path_bytes)
                && let Some(alias_specifier) = cached_path.path().to_str()
                && let Some(path) =
                    self.load_alias(cached_path, alias_specifier, &self.alias, tsconfig, ctx)?
            {
                return Ok(Some(path));
            }
        }
        Ok(None)
    }

    fn load_alias_or_file(
        &self,
        cached_path: &CachedPath,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        if ctx.tsconfig_module_options.is_some() {
            return self.load_alias_or_file_with_tsconfig(cached_path, tsconfig, ctx);
        }
        if let Some(path) = self.load_browser_field_or_alias(cached_path, tsconfig, ctx)? {
            return Ok(Some(path));
        }
        Ok(self.load_existing_file(cached_path, ctx))
    }

    /// [Self::load_alias_or_file] for a resolve whose tsconfig has `customConditions` or
    /// `moduleSuffixes`. Few do, so this is kept out of the way of the others.
    ///
    /// With `moduleSuffixes`, each file that stands for X is looked up in the browser field
    /// and in `alias` before it is looked for, the way X is without them.
    #[cold]
    #[inline(never)]
    fn load_alias_or_file_with_tsconfig(
        &self,
        cached_path: &CachedPath,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        let Some(options) = ctx.module_suffixes() else {
            if let Some(path) = self.load_browser_field_or_alias(cached_path, tsconfig, ctx)? {
                return Ok(Some(path));
            }
            return Ok(self.load_existing_file(cached_path, ctx));
        };
        for candidate in self.module_suffix_candidates(cached_path, &options.module_suffixes) {
            if let Some(path) = self.load_browser_field_or_alias(&candidate, tsconfig, ctx)? {
                return Ok(Some(path));
            }
            if let Some(path) = self.load_existing_file(&candidate, ctx) {
                return Ok(Some(path));
            }
        }
        Ok(None)
    }

    /// X is a file. With the `moduleSuffixes` of a tsconfig, the file is X with one of the
    /// suffixes in its name.
    fn load_file(&self, cached_path: &CachedPath, ctx: &mut Ctx) -> Option<CachedPath> {
        if ctx.tsconfig_module_options.is_some() {
            return self.load_file_with_tsconfig(cached_path, ctx);
        }
        self.load_existing_file(cached_path, ctx)
    }

    /// [Self::load_file] for a resolve whose tsconfig has `customConditions` or
    /// `moduleSuffixes`. Few do, so this is kept out of the way of the others.
    #[cold]
    #[inline(never)]
    fn load_file_with_tsconfig(
        &self,
        cached_path: &CachedPath,
        ctx: &mut Ctx,
    ) -> Option<CachedPath> {
        let Some(options) = ctx.module_suffixes() else {
            return self.load_existing_file(cached_path, ctx);
        };
        self.module_suffix_candidates(cached_path, &options.module_suffixes)
            .find_map(|candidate| self.load_existing_file(&candidate, ctx))
    }

    /// X, when it is a file that the restrictions allow.
    #[inline]
    fn load_existing_file(&self, cached_path: &CachedPath, ctx: &mut Ctx) -> Option<CachedPath> {
        (self.is_file(cached_path, ctx) && self.check_restrictions(cached_path.path()))
            .then(|| cached_path.clone())
    }

    /// The files to look for in place of `cached_path`, in this order: one for each of the
    /// `suffixes`, with the suffix before the extension. `""` is the file as it is, which is
    /// not looked for when `""` is not listed.
    ///
    /// This is TypeScript's `tryFile`, for the files TypeScript resolves. A file with any
    /// other extension, or with none, is looked for as it is.
    pub(crate) fn module_suffix_candidates<'a>(
        &'a self,
        cached_path: &'a CachedPath,
        suffixes: &'a [String],
    ) -> impl Iterator<Item = CachedPath> + 'a {
        // The order TypeScript removes an extension in, so that `.d.ts` is found before `.ts`.
        const EXTENSIONS: [&str; 12] = [
            ".d.ts", ".d.mts", ".d.cts", ".mjs", ".mts", ".cjs", ".cts", ".ts", ".js", ".tsx",
            ".jsx", ".json",
        ];
        let path = cached_path.path().as_os_str().as_encoded_bytes();
        let extension =
            EXTENSIONS.into_iter().find(|extension| path.ends_with(extension.as_bytes()));
        let stem = extension.map(|extension| {
            // SAFETY: the bytes that are left end right before an ASCII `.`, so they are split
            // next to a valid non-empty UTF-8 substring, as `from_encoded_bytes_unchecked`
            // asks for.
            let stem = unsafe {
                OsStr::from_encoded_bytes_unchecked(&path[..path.len() - extension.len()])
            };
            (self.cache.value(Path::new(stem)), extension)
        });
        // Without an extension to put a suffix before, the file is the only candidate.
        let suffixes = if stem.is_some() { suffixes } else { &[] };
        let as_it_is = stem.is_none().then(|| cached_path.clone());
        as_it_is.into_iter().chain(suffixes.iter().filter_map(move |suffix| {
            let (stem, extension) = stem.as_ref()?;
            Some(if suffix.is_empty() {
                cached_path.clone()
            } else {
                stem.add_extension(suffix, &self.cache).add_extension(extension, &self.cache)
            })
        }))
    }

    fn load_node_modules(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        package_name: &str,
        subpath: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        #[cfg(feature = "yarn_pnp")]
        if self.options.yarn_pnp
            && let Some(resolved_path) = self.load_pnp(cached_path, specifier, tsconfig, ctx)?
        {
            return Ok(Some(resolved_path));
        }

        // 1. let DIRS = NODE_MODULES_PATHS(START)
        // 2. for each DIR in DIRS:
        for module_name in &self.options.modules {
            for cached_path in
                std::iter::successors(Some(cached_path.clone()), |cp| cp.parent(&self.cache))
            {
                // Skip if /path/to/node_modules does not exist
                if !self.is_dir(&cached_path, ctx) {
                    continue;
                }

                let Some(cached_path) = self.get_module_directory(&cached_path, module_name, ctx)
                else {
                    continue;
                };
                // Optimize node_modules lookup by inspecting whether the package exists
                // From LOAD_PACKAGE_EXPORTS(X, DIR)
                // 1. Try to interpret X as a combination of NAME and SUBPATH where the name
                //    may have a @scope/ prefix and the subpath begins with a slash (`/`).
                if !package_name.is_empty() {
                    let cached_path = cached_path.normalize_with(package_name, &self.cache);
                    // Try foo/node_modules/package_name
                    if self.is_dir(&cached_path, ctx) {
                        // a. LOAD_PACKAGE_EXPORTS(X, DIR)
                        if let Some(path) = self.load_package_exports(
                            specifier,
                            subpath,
                            &cached_path,
                            tsconfig,
                            ctx,
                        )? {
                            return Ok(Some(path));
                        }
                    } else {
                        // foo/node_modules/package_name is not a directory, so useless to check inside it
                        if !subpath.is_empty() {
                            continue;
                        }
                        // Skip if the directory lead to the scope package does not exist
                        // i.e. `foo/node_modules/@scope` is not a directory for `foo/node_modules/@scope/package`
                        if package_name.starts_with('@')
                            && let Some(path) = cached_path.parent(&self.cache).as_ref()
                            && !self.is_dir(path, ctx)
                        {
                            continue;
                        }
                    }
                }

                // Try as file or directory for all other cases
                // b. LOAD_AS_FILE(DIR/X)
                // c. LOAD_AS_DIRECTORY(DIR/X)

                let cached_path = cached_path.normalize_with(specifier, &self.cache);

                if self.options.resolve_to_context {
                    return Ok(self.is_dir(&cached_path, ctx).then(|| cached_path.clone()));
                }

                // Only load the file if it is targeting a `X/sub/dir`.
                if specifier != package_name
                    && !specifier.ends_with('/')
                    && let Some(path) = self.load_as_file(&cached_path, tsconfig, ctx)?
                {
                    return Ok(Some(path));
                }
                // Otherwise just load the directory.
                // No modern package manager creates `node_modules/X.js`.
                if self.is_dir(&cached_path, ctx) {
                    if let Some(path) =
                        self.load_browser_field_or_alias(&cached_path, tsconfig, ctx)?
                    {
                        return Ok(Some(path));
                    }
                    if let Some(path) = self.load_as_directory(&cached_path, tsconfig, ctx)? {
                        return Ok(Some(path));
                    }
                // Still need to try to load the file in case there are path aliases.
                } else if let Some(path) = self.load_as_file(&cached_path, tsconfig, ctx)? {
                    return Ok(Some(path));
                }
            }
        }
        Ok(None)
    }

    #[cfg(feature = "yarn_pnp")]
    fn load_pnp(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> Result<Option<CachedPath>, ResolveError> {
        let pnp_manifest = self.cache.get_yarn_pnp_manifest(self.options.cwd.as_deref())?;

        // "pnpapi" in a P'n'P builtin module
        if specifier == "pnpapi" {
            return Ok(Some(self.cache.value(pnp_manifest.manifest_path.as_path())));
        }

        // `resolve_to_unqualified` requires a trailing slash
        let path = cached_path.path().join("");

        let resolution = pnp::resolve_to_unqualified_via_manifest(pnp_manifest, specifier, &path);

        match resolution {
            Ok(pnp::Resolution::Resolved(path, subpath)) => {
                let cached_path = self.cache.value(&path);
                let cached_path_string = cached_path.path().to_string_lossy();

                let (_, package_subpath) = Self::parse_package_specifier(specifier);

                if let Some(path) = self.load_pnp_package_exports(
                    pnp_manifest,
                    &path,
                    specifier,
                    package_subpath,
                    tsconfig,
                    ctx,
                )? {
                    return Ok(Some(path));
                }

                if let Some(package_json) =
                    self.cache.find_package_json(&cached_path, &self.options, ctx)?
                    && let Some(path) =
                        self.load_browser_field(&cached_path, Some(specifier), &package_json, ctx)?
                {
                    return Ok(Some(path));
                }

                // symbol linked package doesn't have node_modules structure
                let pkg_name = cached_path_string.rsplit_once("node_modules/").map_or(
                    "",
                    // remove trailing slash
                    |(_, last)| last.strip_suffix('/').unwrap_or(last),
                );

                let inner_request = if pkg_name.is_empty() {
                    subpath.map_or_else(
                        || ".".to_string(),
                        |mut p| {
                            p.insert_str(0, "./");
                            p
                        },
                    )
                } else {
                    // the original `pkg_name` in cached path could be different with specifier
                    // due to alias like `"custom-minimist": "npm:minimist@^1.2.8"`
                    // in this case, `specifier` is `pkg_name`'s source of truth
                    String::from("./")
                        + package_subpath.strip_prefix("/").unwrap_or(package_subpath)
                };

                // it could be a directory with `package.json` that redirects to another file,
                // take `@atlaskit/pragmatic-drag-and-drop` for example, as described at import-js/eslint-import-resolver-typescript#409
                if let Ok(Some(result)) = self.load_as_directory(
                    &self.cache.value(&path.join(&*inner_request).normalize()),
                    tsconfig,
                    ctx,
                ) {
                    return Ok(Some(result));
                }

                // try as file or directory `path` in the pnp folder
                // The request is parsed already. Parsing it again would take a `#` that is tried as
                // part of the path for a fragment, and find a file before `exports` is asked for
                // the request without the fragment.
                let cached_path = self.cache.value(&path);
                ctx.test_for_infinite_recursion()?;
                let Ok(inner_resolution) = self.require_without_parse(
                    &cached_path,
                    &inner_request,
                    &inner_request,
                    None,
                    ctx,
                ) else {
                    return Err(ResolveError::NotFound(specifier.to_string()));
                };

                Ok(Some(self.cache.value(inner_resolution.path())))
            }

            Ok(pnp::Resolution::Skipped) => Ok(None),
            Err(err) => Err(ResolveError::YarnPnpError(err)),
        }
    }

    /// LOAD_PACKAGE_EXPORTS for the package directory PnP resolved to.
    ///
    /// An export that matches is final: its target being invalid or missing is an error, as it is
    /// in Yarn. A subpath that is not exported is an error only for a package installed under its
    /// own `name`. For an alias or git dependency it is `None`, so that files outside `exports`
    /// keep resolving.
    #[cfg(feature = "yarn_pnp")]
    fn load_pnp_package_exports(
        &self,
        manifest: &pnp::Manifest,
        package_path: &Path,
        specifier: &str,
        subpath: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        // `as_path` trims PnP's trailing slash so the `package.json` is found.
        let package_url = self.cache.value(package_path.components().as_path());
        let is_same_name = self
            .cache
            .get_package_json(&package_url, &self.options, ctx)?
            .as_ref()
            .and_then(|package_json| package_json.name())
            .is_some_and(|name| Self::strip_package_name(specifier, name).is_some());
        let Some((package_url, subpath, owner_name)) =
            self.find_pnp_package(manifest, package_url, subpath)
        else {
            return Ok(None);
        };
        let Some(package_json) = self.cache.get_package_json(&package_url, &self.options, ctx)?
        else {
            return Ok(None);
        };
        // Another package than the requested one enforces its `exports` like it does when it is
        // requested itself. The top-level package has no name in the manifest.
        let is_same_name = is_same_name
            || owner_name.is_some_and(|name| name.is_empty() || package_json.name() == Some(name));
        let dot_subpath = Self::dot_subpath(&subpath);
        let state = ctx.request_state();
        // Only matching can report that the subpath is not exported. The same error from loading
        // the target is about another package, e.g. one the `browser` field redirects to.
        let result = match self.package_exports_resolve_fields(
            &package_url,
            dot_subpath.as_ref(),
            &package_json,
            tsconfig,
            ctx,
        ) {
            Ok(Some(path)) => match self.resolve_esm_match(specifier, &path, tsconfig, ctx) {
                // The export is a file and a directory is looked for, which Yarn has no notion of.
                Err(ResolveError::NotFound(_))
                    if self.options.resolve_to_context && !is_same_name =>
                {
                    Ok(None)
                }
                result => result,
            },
            Err(ResolveError::PackagePathNotExported { .. }) if !is_same_name => Ok(None),
            result => result,
        };
        // The file lookup, or `fallback` after an error, goes on with the request as it was.
        if !matches!(result, Ok(Some(_))) {
            ctx.restore_request_state(state);
        }
        result
    }

    /// The package that owns `package_url` joined with `subpath`, and the subpath in it.
    ///
    /// That is another package when `..` leaves the one at `package_url`, or when one is nested
    /// in it. Its name in the manifest is returned then.
    #[cfg(feature = "yarn_pnp")]
    fn find_pnp_package<'s, 'm>(
        &self,
        manifest: &'m pnp::Manifest,
        package_url: CachedPath,
        subpath: &'s str,
    ) -> Option<(CachedPath, Cow<'s, str>, Option<&'m str>)> {
        let package_path = package_url.path();
        let inside = Self::normalize_pnp_subpath(package_path, subpath);
        // Only workspaces and linked packages can have another package nested in them.
        if let Some(subpath) = &inside
            && (subpath.is_empty() || package_url.inside_node_modules())
        {
            return inside.map(|subpath| (package_url, subpath, None));
        }
        let path = package_path.normalize_with(subpath.trim_start_matches('/'));
        if let Some((name, owner)) = Self::find_pnp_owner(manifest, &path)
            && owner != package_path
            && (inside.is_none() || owner.starts_with(package_path))
        {
            let subpath = Self::pnp_subpath(owner, &path, subpath.ends_with('/'))?;
            return Some((self.cache.value(owner), Cow::Owned(subpath), Some(name)));
        }
        inside.map(|subpath| (package_url, subpath, None))
    }

    /// The name and directory of the innermost package that `path` is in.
    ///
    /// Unlike [pnp::find_locator], this includes linked packages and ignored paths, as Yarn does
    /// to find the `exports` that apply.
    #[cfg(feature = "yarn_pnp")]
    fn find_pnp_owner<'m>(manifest: &'m pnp::Manifest, path: &Path) -> Option<(&'m str, &'m Path)> {
        let in_trie = manifest.location_trie.get_ancestor_value(&path).and_then(|locator| {
            let references = manifest.package_registry_data.get(&locator.name)?;
            Some((&locator.name, references.get(&locator.reference)?))
        });
        let linked = manifest.package_registry_data.iter().flat_map(|(name, references)| {
            references
                .values()
                .filter(|package| package.discard_from_lookup)
                .map(move |package| (name, package))
        });
        in_trie
            .into_iter()
            .chain(linked)
            .map(|(name, package)| (name.as_str(), package.package_location.components().as_path()))
            .filter(|(_, location)| path.starts_with(location))
            .max_by_key(|(_, location)| location.components().count())
    }

    /// Yarn joins the subpath to the package directory before it reads `exports`, which resolves
    /// empty, `.` and `..` segments.
    ///
    /// Returns `None` for a path outside the package.
    #[cfg(feature = "yarn_pnp")]
    fn normalize_pnp_subpath<'s>(package_path: &Path, subpath: &'s str) -> Option<Cow<'s, str>> {
        if !subpath.split('/').skip(1).any(|segment| matches!(segment, "" | "." | "..")) {
            return Some(Cow::Borrowed(subpath));
        }
        let inner = subpath.trim_start_matches('/');
        if inner.is_empty() {
            return Some(Cow::Borrowed(""));
        }
        let path = package_path.normalize_with(inner);
        Self::pnp_subpath(package_path, &path, subpath.ends_with('/')).map(Cow::Owned)
    }

    /// The subpath of the normalized `path` in a package. A trailing slash is kept, except for
    /// the package itself.
    #[cfg(feature = "yarn_pnp")]
    fn pnp_subpath(package_path: &Path, path: &Path, trailing_slash: bool) -> Option<String> {
        let mut subpath = String::new();
        for component in path.strip_prefix(package_path).ok()?.components() {
            subpath.push('/');
            subpath.push_str(component.as_os_str().to_str()?);
        }
        if trailing_slash && !subpath.is_empty() {
            subpath.push('/');
        }
        Some(subpath)
    }

    fn get_module_directory(
        &self,
        cached_path: &CachedPath,
        module_name: &str,
        ctx: &mut Ctx,
    ) -> Option<CachedPath> {
        if module_name == "node_modules" {
            cached_path.cached_node_modules(self.options.symlinks, &self.cache, ctx)
        } else if cached_path.path().components().next_back()
            == Some(Component::Normal(OsStr::new(module_name)))
        {
            Some(cached_path.clone())
        } else {
            cached_path.module_directory(module_name, self.options.symlinks, &self.cache, ctx)
        }
    }

    fn load_package_exports(
        &self,
        specifier: &str,
        subpath: &str,
        cached_path: &CachedPath,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        // 2. If X does not match this pattern or DIR/NAME/package.json is not a file,
        //    return.
        let Some(package_json) = self.cache.get_package_json(cached_path, &self.options, ctx)?
        else {
            return Ok(None);
        };
        // 3. Parse DIR/NAME/package.json, and look for "exports" field.
        // 4. If "exports" is null or undefined, return.
        // 5. let MATCH = PACKAGE_EXPORTS_RESOLVE(pathToFileURL(DIR/NAME), "." + SUBPATH,
        //    `package.json` "exports", ["node", "require"]) defined in the ESM resolver.
        // Note: The subpath is not prepended with a dot on purpose
        let dot_subpath = Self::dot_subpath(subpath);
        if let Some(path) = self.package_exports_resolve_fields(
            cached_path,
            dot_subpath.as_ref(),
            &package_json,
            tsconfig,
            ctx,
        )? {
            // 6. RESOLVE_ESM_MATCH(MATCH)
            return self.resolve_esm_match(specifier, &path, tsconfig, ctx);
        }
        Ok(None)
    }

    fn load_package_self(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        // 1. Find the closest package scope SCOPE to DIR.
        // 2. If no scope was found, return.
        let Some(package_json) = self.cache.find_package_json(cached_path, &self.options, ctx)?
        else {
            return Ok(None);
        };
        // 3. If the SCOPE/package.json "exports" is null or undefined, return.
        // 4. If the SCOPE/package.json "name" is not the first segment of X, return.
        if let Some(subpath) = package_json
            .name()
            .and_then(|package_name| Self::strip_package_name(specifier, package_name))
        {
            // 5. let MATCH = PACKAGE_EXPORTS_RESOLVE(pathToFileURL(SCOPE),
            // "." + X.slice("name".length), `package.json` "exports", ["node", "require"])
            // defined in the ESM resolver.
            // Note: The subpath is not prepended with a dot on purpose
            // because `package_exports_resolve` matches subpath without the leading dot.
            let package_url = self.cache.value(package_json.path.parent().unwrap());
            #[cfg(feature = "yarn_pnp")]
            let normalized;
            #[cfg(feature = "yarn_pnp")]
            let subpath = if self.options.yarn_pnp
                && let Ok(manifest) =
                    self.cache.get_yarn_pnp_manifest(self.options.cwd.as_deref())
                // Yarn leaves the paths of `pnpIgnorePatterns` to Node.
                && pnp::find_locator(manifest, &cached_path.path().join("")).is_some()
            {
                normalized = self.find_pnp_package(manifest, package_url.clone(), subpath);
                let Some((_, subpath, None)) = &normalized else {
                    // In another package, whose `exports` are left to `load_pnp`.
                    return Ok(None);
                };
                subpath.as_ref()
            } else {
                subpath
            };
            let dot_subpath = Self::dot_subpath(subpath);
            if let Some(cached_path) = self.package_exports_resolve_fields(
                &package_url,
                dot_subpath.as_ref(),
                &package_json,
                tsconfig,
                ctx,
            )? {
                // 6. RESOLVE_ESM_MATCH(MATCH)
                return self.resolve_esm_match(specifier, &cached_path, tsconfig, ctx);
            }
        }
        self.load_browser_field(cached_path, Some(specifier), &package_json, ctx)
    }

    /// RESOLVE_ESM_MATCH(MATCH)
    fn resolve_esm_match(
        &self,
        specifier: &str,
        cached_path: &CachedPath,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        // 1. let RESOLVED_PATH = fileURLToPath(MATCH)
        // 2. If the file at RESOLVED_PATH exists, load RESOLVED_PATH as its extension format. STOP
        //
        // Non-compliant ESM can result in a directory, so directory is tried as well.
        if let Some(path) = self.load_as_file_or_directory(cached_path, "", tsconfig, ctx)? {
            return Ok(Some(path));
        }

        // 3. THROW "not found"
        Err(ResolveError::NotFound(specifier.to_string()))
    }

    /// enhanced-resolve: AliasFieldPlugin for [crate::ResolveOptions::alias_fields]
    fn load_browser_field(
        &self,
        cached_path: &CachedPath,
        module_specifier: Option<&str>,
        package_json: &PackageJson,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        let path = cached_path.path();
        let Some(new_specifier) = package_json.resolve_browser_field(
            path,
            module_specifier,
            &self.options.alias_fields,
        )?
        else {
            return Ok(None);
        };
        // Abort when resolving recursive module
        if module_specifier.is_some_and(|s| s == new_specifier) {
            return Ok(None);
        }
        if ctx.resolving_alias.as_ref().is_some_and(|s| s == new_specifier) {
            // Complete when resolving to self `{"./a.js": "./a.js"}`
            if new_specifier
                .strip_prefix("./")
                .as_ref()
                .is_some_and(|s| path.ends_with(Path::new(s)))
            {
                return if self.is_file(cached_path, ctx) {
                    if self.check_restrictions(cached_path.path()) {
                        Ok(Some(cached_path.clone()))
                    } else {
                        Ok(None)
                    }
                } else {
                    Err(ResolveError::NotFound(new_specifier.to_string()))
                };
            }
            return Err(ResolveError::Recursion);
        }
        ctx.with_resolving_alias(new_specifier.to_string());
        ctx.with_fully_specified(false);
        let package_url = self.cache.value(package_json.path().parent().unwrap());
        self.require(&package_url, new_specifier, None, ctx).map(Some)
    }

    /// Given an extension alias map `{".js": [".ts", ".js"]}`,
    /// load the mapping instead of the provided extension
    ///
    /// This is an enhanced-resolve feature
    ///
    /// # Errors
    ///
    /// * [ResolveError::ExtensionAlias]: When all of the aliased extensions are not found
    fn load_extension_alias(
        &self,
        cached_path: &CachedPath,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        if self.options.extension_alias.is_empty() {
            return Ok(None);
        }
        let Some(path_extension) = cached_path.path().extension() else {
            return Ok(None);
        };
        let Some((_, extensions)) = self
            .options
            .extension_alias
            .iter()
            .find(|(ext, _)| OsStr::new(ext.trim_start_matches('.')) == path_extension)
        else {
            return Ok(None);
        };
        let path = cached_path.path();
        let Some(filename) = path.file_name() else { return Ok(None) };
        ctx.with_fully_specified(true);
        for extension in extensions {
            let cached_path = cached_path.replace_extension(extension, &self.cache);
            if let Some(path) = self.load_alias_or_file(&cached_path, tsconfig, ctx)? {
                ctx.with_fully_specified(false);
                return Ok(Some(path));
            }
        }
        // Bail if path is module directory such as `ipaddr.js`
        if !self.is_file(cached_path, ctx) {
            ctx.with_fully_specified(false);
            return Ok(None);
        } else if !self.check_restrictions(cached_path.path()) {
            return Ok(None);
        }
        // Create a meaningful error message.
        let dir = path.parent().unwrap().to_path_buf();
        let filename_without_extension = Path::new(filename).with_extension("");
        let filename_without_extension = filename_without_extension.to_string_lossy();
        let files = extensions
            .iter()
            .map(|ext| format!("{filename_without_extension}{ext}"))
            .collect::<Vec<_>>()
            .join(",");
        Err(ResolveError::ExtensionAlias(filename.to_string_lossy().to_string(), files, dir))
    }

    /// enhanced-resolve: RootsPlugin
    ///
    /// A list of directories where requests of server-relative URLs (starting with '/') are resolved,
    /// defaults to context configuration option.
    ///
    /// On non-Windows systems these requests are resolved as an absolute path first.
    fn load_roots(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> Option<CachedPath> {
        if self.options.roots.is_empty() {
            return None;
        }
        if let Some(specifier) = specifier.strip_prefix(SLASH_START) {
            if specifier.is_empty() {
                if self.options.roots.iter().any(|root| root.as_path() == cached_path.path())
                    && let Ok(path) = self.require_relative(cached_path, "./", tsconfig, ctx)
                {
                    return Some(path);
                }
            } else {
                for root in &self.options.roots {
                    let cached_path = self.cache.value(root);
                    if let Ok(path) = self.require_relative(&cached_path, specifier, tsconfig, ctx)
                    {
                        return Some(path);
                    }
                }
            }
        }
        None
    }

    /// PACKAGE_RESOLVE(packageSpecifier, parentURL)
    fn package_resolve(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        let (package_name, subpath) = Self::parse_package_specifier(specifier);
        let dot_subpath = Self::dot_subpath(subpath);

        // 3. If packageSpecifier is a Node.js builtin module name, then
        //   1. Return the string "node:" concatenated with packageSpecifier.
        self.require_core(package_name)?;

        if let Some(result) =
            self.package_map_resolve(cached_path, specifier, package_name, subpath, tsconfig, ctx)
        {
            return result.map(Some);
        }

        // 11. While parentURL is not the file system root,
        for module_name in &self.options.modules {
            for cached_path in
                std::iter::successors(Some(cached_path.clone()), |cp| cp.parent(&self.cache))
            {
                // 1. Let packageURL be the URL resolution of "node_modules/" concatenated with packageSpecifier, relative to parentURL.
                let Some(cached_path) = self.get_module_directory(&cached_path, module_name, ctx)
                else {
                    continue;
                };
                // 2. Set parentURL to the parent folder URL of parentURL.
                let cached_path = cached_path.normalize_with(package_name, &self.cache);
                // 3. If the folder at packageURL does not exist, then
                //   1. Continue the next loop iteration.
                if self.is_dir(&cached_path, ctx) {
                    // 4. Let pjson be the result of READ_PACKAGE_JSON(packageURL).
                    if let Some(package_json) =
                        self.cache.get_package_json(&cached_path, &self.options, ctx)?
                    {
                        // 5. If pjson is not null and pjson.exports is not null or undefined, then
                        // 1. Return the result of PACKAGE_EXPORTS_RESOLVE(packageURL, packageSubpath, pjson.exports, defaultConditions).
                        if let Some(path) = self.package_exports_resolve_fields(
                            &cached_path,
                            dot_subpath.as_ref(),
                            &package_json,
                            tsconfig,
                            ctx,
                        )? {
                            return Ok(Some(path));
                        }
                        // 6. Otherwise, if packageSubpath is equal to ".", then
                        if subpath == "." {
                            // 1. If pjson.main is a string, then
                            for main_field in package_json.main_fields(&self.options.main_fields) {
                                // 1. Return the URL resolution of main in packageURL.
                                let cached_path =
                                    cached_path.normalize_with(main_field, &self.cache);
                                if let Some(path) = self.load_file(&cached_path, ctx) {
                                    return Ok(Some(path));
                                }
                            }
                        }
                    }
                    ctx.with_fully_specified(false);
                    return self
                        .require(&cached_path, dot_subpath.as_ref(), tsconfig, ctx)
                        .map(Some);
                }
            }
        }

        Err(ResolveError::NotFound(specifier.to_string()))
    }

    /// Runs [Self::package_exports_resolve] on each of the package's
    /// [ResolveOptions::exports_fields] in order and returns the first match.
    fn package_exports_resolve_fields(
        &self,
        package_url: &CachedPath,
        subpath: &str,
        package_json: &PackageJson,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        for exports in package_json.exports_fields(&self.options.exports_fields) {
            if let Some(path) =
                self.package_exports_resolve(package_url, subpath, &exports, tsconfig, ctx)?
            {
                return Ok(Some(path));
            }
        }
        Ok(None)
    }

    /// PACKAGE_EXPORTS_RESOLVE(packageURL, subpath, exports, conditions)
    fn package_exports_resolve(
        &self,
        package_url: &CachedPath,
        subpath: &str,
        exports: &ImportsExportsEntry<'_>,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        let conditions = &self.options.condition_names;
        let keys = exports.keys();
        // 1. If exports is an Object with both a key starting with "." and a key not starting with ".", throw an Invalid Package Configuration error.
        if keys == ExportsKeys::Mixed {
            return Err(ResolveError::InvalidPackageConfig(
                package_url.path().join("package.json"),
            ));
        }
        // 2. If subpath is equal to ".", then
        // Note: subpath is not prepended with a dot when passed in.
        if subpath == "." {
            // 1. Let mainExport be undefined.
            let main_export = match exports.kind() {
                // 2. If exports is a String or Array, or an Object containing no keys starting with ".", then
                ImportsExportsKind::String | ImportsExportsKind::Array => {
                    // 1. Set mainExport to exports.
                    Some(Cow::Borrowed(exports))
                }
                ImportsExportsKind::Map if keys == ExportsKeys::Conditions => {
                    Some(Cow::Borrowed(exports))
                }
                // 3. Otherwise if exports is an Object containing a "." property, then
                // 1. Set mainExport to exports["."].
                ImportsExportsKind::Map => {
                    exports.as_map().and_then(|map| map.get(".")).map(Cow::Owned)
                }
                ImportsExportsKind::Invalid => None,
            };
            // 4. If mainExport is not undefined, then
            if let Some(main_export) = main_export {
                // 1. Let resolved be the result of PACKAGE_TARGET_RESOLVE( packageURL, mainExport, null, false, conditions).
                let resolved = self.package_target_resolve(
                    package_url,
                    ".",
                    main_export.as_ref(),
                    None,
                    /* is_imports */ false,
                    conditions,
                    tsconfig,
                    ctx,
                )?;
                // 2. If resolved is not null or undefined, return resolved.
                if let Some(path) = resolved {
                    return Ok(Some(path));
                }
            }
        }
        // 3. Otherwise, if exports is an Object and all keys of exports start with ".", then
        if keys == ExportsKeys::Subpaths
            && let Some(exports) = exports.as_map()
        {
            // 1. Let matchKey be the string "./" concatenated with subpath.
            // Note: `package_imports_exports_resolve` does not require the leading dot.
            let match_key = &subpath;
            // 2. Let resolved be the result of PACKAGE_IMPORTS_EXPORTS_RESOLVE( matchKey, exports, packageURL, false, conditions).
            if let Some(path) = self.package_imports_exports_resolve(
                match_key,
                &exports,
                package_url,
                /* is_imports */ false,
                conditions,
                tsconfig,
                ctx,
            )? {
                // 3. If resolved is not null or undefined, return resolved.
                return Ok(Some(path));
            }
        }
        // 4. Throw a Package Path Not Exported error.
        Err(ResolveError::PackagePathNotExported {
            subpath: subpath.to_string(),
            package_path: package_url.path().to_path_buf(),
            package_json_path: package_url.path().join("package.json"),
            conditions: self.condition_names(ctx),
        })
    }

    /// PACKAGE_IMPORTS_RESOLVE(specifier, parentURL, conditions)
    fn package_imports_resolve(
        &self,
        specifier: &str,
        package_json: &PackageJson,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> Result<Option<CachedPath>, ResolveError> {
        // 1. Assert: specifier begins with "#".
        debug_assert!(specifier.starts_with('#'), "{specifier}");
        //   2. If _specifier_ is exactly equal to _"#"_, then
        //   1. Throw an Invalid Module Specifier error.
        // 3. Let packageURL be the result of LOOKUP_PACKAGE_SCOPE(parentURL).
        // 4. If packageURL is not null, then

        // 1. Let pjson be the result of READ_PACKAGE_JSON(packageURL).
        // 2. If pjson.imports is a non-null Object, then

        // 1. Let resolved be the result of PACKAGE_IMPORTS_EXPORTS_RESOLVE( specifier, pjson.imports, packageURL, true, conditions).
        let mut has_imports = false;
        for imports in package_json.imports_fields(&self.options.imports_fields) {
            if !has_imports {
                has_imports = true;
                if specifier == "#" {
                    return Err(ResolveError::InvalidModuleSpecifier(
                        specifier.to_string(),
                        package_json.path().to_path_buf(),
                    ));
                }
            }
            if let Some(path) = self.package_imports_exports_resolve(
                specifier,
                &imports,
                &self.cache.value(package_json.directory()),
                /* is_imports */ true,
                &self.options.condition_names,
                tsconfig,
                ctx,
            )? {
                // 2. If resolved is not null or undefined, return resolved.
                return Ok(Some(path));
            }
        }

        // 5. Throw a Package Import Not Defined error.
        if has_imports {
            Err(ResolveError::PackageImportNotDefined(
                specifier.to_string(),
                package_json.path().to_path_buf(),
            ))
        } else {
            Ok(None)
        }
    }

    /// PACKAGE_IMPORTS_EXPORTS_RESOLVE(matchKey, matchObj, packageURL, isImports, conditions)
    fn package_imports_exports_resolve(
        &self,
        match_key: &str,
        match_obj: &ImportsExportsMap<'_>,
        package_url: &CachedPath,
        is_imports: bool,
        conditions: &[String],
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        let Some((key, target, pattern_match)) = Self::imports_exports_match(match_key, match_obj)
        else {
            // 4. Return null.
            return Ok(None);
        };
        // 1.2. Return the result of PACKAGE_TARGET_RESOLVE(packageURL, target, null, isImports, conditions).
        // 3.2.3. Return the result of PACKAGE_TARGET_RESOLVE(packageURL, target, patternMatch, isImports, conditions).
        self.package_target_resolve(
            package_url,
            key,
            &target,
            pattern_match,
            is_imports,
            conditions,
            tsconfig,
            ctx,
        )
    }

    /// Steps 1 to 3 of PACKAGE_IMPORTS_EXPORTS_RESOLVE: find the key of `match_obj` matching
    /// `match_key`.
    ///
    /// Returns the key, its target, and the pattern match (`None` for an exact match).
    fn imports_exports_match<'a>(
        match_key: &'a str,
        match_obj: &ImportsExportsMap<'a>,
    ) -> Option<(&'a str, ImportsExportsEntry<'a>, Option<&'a str>)> {
        // enhanced-resolve behaves differently, it throws
        // Error: CachedPath to directories is not possible with the exports field (specifier was ./dist/)
        if match_key.ends_with('/') {
            return None;
        }
        // 1. If matchKey is a key of matchObj and does not contain "*", then
        if !match_key.contains('*') {
            // 1. Let target be the value of matchObj[matchKey].
            if let Some(target) = match_obj.get(match_key) {
                return Some((match_key, target, None));
            }
        }

        let mut best_target = None;
        let mut best_match = "";
        let mut best_key = "";
        // 2. Let expansionKeys be the list of keys of matchObj containing only a single "*", sorted by the sorting function PATTERN_KEY_COMPARE which orders in descending order of specificity.
        // 3. For each key expansionKey in expansionKeys, do
        for (expansion_key, target) in match_obj.iter() {
            if expansion_key.starts_with("./") || expansion_key.starts_with('#') {
                // 1. Let patternBase be the substring of expansionKey up to but excluding the first "*" character.
                if let Some((pattern_base, pattern_trailer)) = expansion_key.split_once('*') {
                    // 2. If matchKey starts with but is not equal to patternBase, then
                    if match_key.starts_with(pattern_base)
                        // 1. Let patternTrailer be the substring of expansionKey from the index after the first "*" character.
                        && !pattern_trailer.contains('*')
                        // 2. If patternTrailer has zero length, or if matchKey ends with patternTrailer and the length of matchKey is greater than or equal to the length of expansionKey, then
                        && (pattern_trailer.is_empty()
                        || (match_key.len() >= expansion_key.len()
                        && match_key.ends_with(pattern_trailer)))
                        && Self::pattern_key_compare(best_key, expansion_key).is_gt()
                    {
                        // 1. Let target be the value of matchObj[expansionKey].
                        best_target = Some(target);
                        // 2. Let patternMatch be the substring of matchKey starting at the index of the length of patternBase up to the length of matchKey minus the length of patternTrailer.
                        best_match =
                            &match_key[pattern_base.len()..match_key.len() - pattern_trailer.len()];
                        best_key = expansion_key;
                    }
                } else if expansion_key.ends_with('/')
                    && match_key.starts_with(expansion_key)
                    && Self::pattern_key_compare(best_key, expansion_key).is_gt()
                {
                    // TODO: [DEP0148] DeprecationWarning: Use of deprecated folder mapping "./dist/" in the "exports" field module resolution of the package at xxx/package.json.
                    best_target = Some(target);
                    best_match = &match_key[expansion_key.len()..];
                    best_key = expansion_key;
                }
            }
        }
        best_target.map(|target| (best_key, target, Some(best_match)))
    }

    /// PACKAGE_TARGET_RESOLVE(packageURL, target, patternMatch, isImports, conditions)
    #[expect(clippy::too_many_lines, reason = "direct port of the spec algorithm")]
    fn package_target_resolve(
        &self,
        package_url: &CachedPath,
        target_key: &str,
        target: &ImportsExportsEntry<'_>,
        pattern_match: Option<&str>,
        is_imports: bool,
        conditions: &[String],
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        fn normalize_string_target<'a>(
            target_key: &'a str,
            target: &'a str,
            pattern_match: Option<&'a str>,
            package_url: &CachedPath,
            is_imports: bool,
            ctx: &mut Ctx,
        ) -> Result<Cow<'a, str>, ResolveError> {
            let target = if let Some(pattern_match) = pattern_match {
                let target = if !target_key.contains('*') && !target.contains('*') {
                    // enhanced-resolve behaviour
                    // TODO: [DEP0148] DeprecationWarning: Use of deprecated folder mapping "./dist/" in the "exports" field module resolution of the package at xxx/package.json.
                    if target_key.ends_with('/') && target.ends_with('/') {
                        format!("{target}{pattern_match}")
                    } else {
                        return Err(ResolveError::InvalidPackageConfigDirectory(
                            package_url.path().join("package.json"),
                        ));
                    }
                } else {
                    target.replace('*', pattern_match)
                };
                // Vite: `patternMatch` of "imports" can carry a query or fragment of the request,
                // e.g. `#dir/a.js?raw` for `"#dir/*"`, split them off after "*" is replaced.
                if is_imports
                    && ctx.imports_postfix
                    && memchr::memchr2(b'?', b'#', pattern_match.as_bytes()).is_some()
                {
                    let parsed = Specifier::parse(&target).map_err(ResolveError::Specifier)?;
                    ctx.with_query_fragment(parsed.query, parsed.fragment);
                    Cow::Owned(parsed.path().to_string())
                } else {
                    Cow::Owned(target)
                }
            } else {
                Cow::Borrowed(target)
            };
            Ok(target)
        }

        // 1. If target is a String, then
        if let Some(target) = target.as_string() {
            // Target string con contain queries or fragments:
            // `"exports": { ".": { "default": "./foo.js?query#fragment" }`
            let parsed = Specifier::parse(target).map_err(ResolveError::Specifier)?;
            ctx.with_query_fragment(parsed.query, parsed.fragment);
            let target = parsed.path();

            // 1. If target does not start with "./", then
            if !target.starts_with("./") {
                // 1. If isImports is false, or if target starts with "../" or "/", or if target is a valid URL, then
                if !is_imports || target.starts_with("../") || target.starts_with('/') {
                    // 1. Throw an Invalid Package Target error.
                    return Err(ResolveError::InvalidPackageTarget(
                        (*target).to_string(),
                        target_key.to_string(),
                        package_url.path().join("package.json"),
                    ));
                }
                // 2. If patternMatch is a String, then
                //   1. Return PACKAGE_RESOLVE(target with every instance of "*" replaced by patternMatch, packageURL + "/").
                let target = normalize_string_target(
                    target_key,
                    target,
                    pattern_match,
                    package_url,
                    is_imports,
                    ctx,
                )?;
                // 3. Return PACKAGE_RESOLVE(target, packageURL + "/").
                return self.package_resolve(package_url, &target, tsconfig, ctx);
            }

            // 2. If target split on "/" or "\" contains any "", ".", "..", or "node_modules" segments after the first "." segment, case insensitive and including percent encoded variants, throw an Invalid Package Target error.
            // 3. Let resolvedTarget be the URL resolution of the concatenation of packageURL and target.
            // 4. Assert: resolvedTarget is contained in packageURL.
            // 5. If patternMatch is null, then
            let target = normalize_string_target(
                target_key,
                target,
                pattern_match,
                package_url,
                is_imports,
                ctx,
            )?;
            if Path::new(target.as_ref()).is_invalid_exports_target() {
                return Err(ResolveError::InvalidPackageTarget(
                    target.to_string(),
                    target_key.to_string(),
                    package_url.path().join("package.json"),
                ));
            }
            // 6. If patternMatch split on "/" or "\" contains any "", ".", "..", or "node_modules" segments, case insensitive and including percent encoded variants, throw an Invalid Module Specifier error.
            // 7. Return the URL resolution of resolvedTarget with every instance of "*" replaced with patternMatch.
            return Ok(Some(package_url.normalize_with(target.as_ref(), &self.cache)));
        }
        // 2. Otherwise, if target is a non-null Object, then
        else if let Some(target) = target.as_map() {
            // 1. If exports contains any index property keys, as defined in ECMA-262 6.1.7 Array Index, throw an Invalid Package Configuration error.
            // 2. For each property p of target, in object insertion order as,
            for (key, target_value) in target.iter() {
                // 1. If p equals "default" or conditions contains an entry for p, then
                // TypeScript also matches versioned types conditions like `types@>=5.2`.
                // So do the `customConditions` of the tsconfig.
                if key == "default"
                    || conditions.iter().any(|condition| condition == key)
                    || ctx.is_custom_condition(key)
                    || self.is_applicable_versioned_types_key(conditions, key)
                {
                    // 1. Let targetValue be the value of the p property in target.
                    // 2. Let resolved be the result of PACKAGE_TARGET_RESOLVE( packageURL, targetValue, patternMatch, isImports, conditions).
                    let resolved = self.package_target_resolve(
                        package_url,
                        target_key,
                        &target_value,
                        pattern_match,
                        is_imports,
                        conditions,
                        tsconfig,
                        ctx,
                    );
                    // 3. If resolved is equal to undefined, continue the loop.
                    if let Some(path) = resolved? {
                        // 4. Return resolved.
                        return Ok(Some(path));
                    }
                }
            }
            // 3. Return undefined.
            return Ok(None);
        }
        // 3. Otherwise, if target is an Array, then
        else if let Some(targets) = target.as_array() {
            // 1. If _target.length is zero, return null.
            if targets.is_empty() {
                // Note: return PackagePathNotExported has the same effect as return because there are no matches.
                return Err(ResolveError::PackagePathNotExported {
                    subpath: pattern_match.unwrap_or(".").to_string(),
                    package_path: package_url.path().to_path_buf(),
                    package_json_path: package_url.path().join("package.json"),
                    conditions: self.condition_names(ctx),
                });
            }
            // 2. For each item targetValue in target, do
            let query = ctx.query.clone();
            let fragment = ctx.fragment.clone();
            for (i, target_value) in targets.iter().enumerate() {
                // 1. Let resolved be the result of PACKAGE_TARGET_RESOLVE( packageURL, targetValue, patternMatch, isImports, conditions), continuing the loop on any Invalid Package Target error.
                let resolved = self.package_target_resolve(
                    package_url,
                    target_key,
                    &target_value,
                    pattern_match,
                    is_imports,
                    conditions,
                    tsconfig,
                    ctx,
                );

                // A target that is skipped must not leave its query and fragment behind.
                if !matches!(resolved, Ok(Some(_))) {
                    ctx.query.clone_from(&query);
                    ctx.fragment.clone_from(&fragment);
                }

                // `NotFound` is exempt: it comes from re-resolving a bare `imports` target
                // through the module system, which enhanced-resolve lets fall through to the
                // next array entry / a soft failure rather than a hard error.
                if i + 1 == targets.len()
                    && let Err(err) = &resolved
                    && !matches!(err, ResolveError::NotFound(_))
                {
                    return resolved;
                }

                // 2. If resolved is undefined, continue the loop.
                if let Ok(Some(path)) = resolved {
                    // 3. Return resolved.
                    return Ok(Some(path));
                }
            }
            // 3. Return or throw the last fallback resolution null return or error.
            // Note: see `i + 1 == targets.len()`
        }
        // 4. Otherwise, if target is null, return null.
        Ok(None)
        // 5. Otherwise throw an Invalid Package Target error.
    }

    /// The conditions that match in `exports` and `imports`, for an error message.
    fn condition_names(&self, ctx: &Ctx) -> error::ConditionNames {
        let mut conditions = self.options.condition_names.clone();
        if let Some(options) = &ctx.tsconfig_module_options {
            for condition in &options.custom_conditions {
                if !conditions.contains(condition) {
                    conditions.push(condition.clone());
                }
            }
        }
        conditions.into()
    }

    // Returns (module, subpath)
    // https://github.com/nodejs/node/blob/8f0f17e1e3b6c4e58ce748e06343c5304062c491/lib/internal/modules/esm/resolve.js#L688
    // NOTE: Package name validation (leading `.`, percent-encoding, `\\` separators) is not implemented.
    // https://github.com/nodejs/node/blob/8f0f17e1e3b6c4e58ce748e06343c5304062c491/lib/internal/modules/esm/resolve.js#L705C1-L714C1
    fn parse_package_specifier(specifier: &str) -> (&str, &str) {
        let mut separator_index = specifier.as_bytes().iter().position(|b| *b == b'/');
        if specifier.starts_with('@')
            && let Some(index) = &separator_index
        {
            separator_index = specifier.as_bytes()[*index + 1..]
                .iter()
                .position(|b| *b == b'/')
                .map(|i| i + *index + 1);
        }
        let package_name =
            separator_index.map_or(specifier, |separator_index| &specifier[..separator_index]);
        let package_subpath =
            separator_index.map_or("", |separator_index| &specifier[separator_index..]);
        (package_name, package_subpath)
    }

    fn dot_subpath(subpath: &str) -> Cow<'_, str> {
        if subpath.is_empty() {
            return Cow::Borrowed(".");
        }
        if subpath.starts_with('.') {
            return Cow::Borrowed(subpath);
        }
        let mut dot_subpath = String::with_capacity(subpath.len() + 1);
        dot_subpath.push('.');
        dot_subpath.push_str(subpath);
        Cow::Owned(dot_subpath)
    }

    /// PATTERN_KEY_COMPARE(keyA, keyB)
    fn pattern_key_compare(key_a: &str, key_b: &str) -> Ordering {
        if key_a.is_empty() {
            return Ordering::Greater;
        }
        // 1. Assert: keyA ends with "/" or contains only a single "*".
        debug_assert!(key_a.ends_with('/') || key_a.match_indices('*').count() == 1, "{key_a}");
        // 2. Assert: keyB ends with "/" or contains only a single "*".
        debug_assert!(key_b.ends_with('/') || key_b.match_indices('*').count() == 1, "{key_b}");
        // 3. Let baseLengthA be the index of "*" in keyA plus one, if keyA contains "*", or the length of keyA otherwise.
        let a_pos = key_a.bytes().position(|c| c == b'*');
        let base_length_a = a_pos.map_or(key_a.len(), |p| p + 1);
        // 4. Let baseLengthB be the index of "*" in keyB plus one, if keyB contains "*", or the length of keyB otherwise.
        let b_pos = key_b.bytes().position(|c| c == b'*');
        let base_length_b = b_pos.map_or(key_b.len(), |p| p + 1);
        // 5. If baseLengthA is greater than baseLengthB, return -1.
        if base_length_a > base_length_b {
            return Ordering::Less;
        }
        // 6. If baseLengthB is greater than baseLengthA, return 1.
        if base_length_b > base_length_a {
            return Ordering::Greater;
        }
        // 7. If keyA does not contain "*", return 1.
        if a_pos.is_none() {
            return Ordering::Greater;
        }
        // 8. If keyB does not contain "*", return -1.
        if b_pos.is_none() {
            return Ordering::Less;
        }
        // 9. If the length of keyA is greater than the length of keyB, return -1.
        if key_a.len() > key_b.len() {
            return Ordering::Less;
        }
        // 10. If the length of keyB is greater than the length of keyA, return 1.
        if key_b.len() > key_a.len() {
            return Ordering::Greater;
        }
        // 11. Return 0.
        Ordering::Equal
    }

    fn strip_package_name<'a>(specifier: &'a str, package_name: &'a str) -> Option<&'a str> {
        specifier
            .strip_prefix(package_name)
            .filter(|tail| tail.is_empty() || tail.starts_with(SLASH_START))
    }

    /// ESM_FILE_FORMAT(url)
    ///
    /// <https://nodejs.org/docs/latest/api/esm.html#resolution-algorithm-specification>
    fn esm_file_format(
        &self,
        cached_path: &CachedPath,
        ctx: &mut Ctx,
    ) -> Result<Option<ModuleType>, ResolveError> {
        if !self.options.module_type {
            return Ok(None);
        }
        // 1. Assert: url corresponds to an existing file.
        let ext = cached_path.path().extension().and_then(|ext| ext.to_str());
        match ext {
            // 2. If url ends in ".mjs", then
            //   1. Return "module".
            Some("mjs" | "mts") => Ok(Some(ModuleType::Module)),
            // 3. If url ends in ".cjs", then
            //   1. Return "commonjs".
            Some("cjs" | "cts") => Ok(Some(ModuleType::CommonJs)),
            // 4. If url ends in ".json", then
            //   1. Return "json".
            Some("json") => Ok(Some(ModuleType::Json)),
            // 5. If --experimental-wasm-modules is enabled and url ends in ".wasm", then
            //   1. Return "wasm".
            Some("wasm") => Ok(Some(ModuleType::Wasm)),
            // 6. If --experimental-addon-modules is enabled and url ends in ".node", then
            //   1. Return "addon".
            Some("node") => Ok(Some(ModuleType::Addon)),
            // 11. If url ends in ".js", then
            //   1. If packageType is not null, then
            //     1. Return packageType.
            Some("js" | "ts") => {
                // 7. Let packageURL be the result of LOOKUP_PACKAGE_SCOPE(url).
                // 8. Let pjson be the result of READ_PACKAGE_JSON(packageURL).
                let package_json = self.cache.find_package_json(cached_path, &self.options, ctx)?;
                // 9. Let packageType be null.
                if let Some(package_json) = package_json {
                    // 10. If pjson?.type is "module" or "commonjs", then
                    //   1. Set packageType to pjson.type.
                    if let Some(ty) = package_json.r#type() {
                        return Ok(Some(match ty {
                            PackageType::Module => ModuleType::Module,
                            PackageType::CommonJs => ModuleType::CommonJs,
                        }));
                    }
                }
                Ok(None)
            }
            // Step 11.2 .. 12 omitted, which involves detecting file content.
            _ => Ok(None),
        }
    }
}

/// Strip BOM in place by replacing with spaces (no reallocation)
/// UTF-8 BOM is 3 bytes: 0xEF, 0xBB, 0xBF
pub(crate) fn replace_bom_with_whitespace(s: &mut [u8]) {
    if s.starts_with(b"\xEF\xBB\xBF") {
        s[..3].fill(b' ');
    }
}
