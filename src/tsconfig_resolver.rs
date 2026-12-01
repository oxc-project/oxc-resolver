use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    CachedPath, Ctx, ResolveError, ResolveOptions, ResolveResult, ResolverImpl, Specifier,
    SpecifierError, TsConfig, TsconfigDiscovery, TsconfigOptions, TsconfigReferences,
    path::{PathUtil, is_path_relative},
    tsconfig::TsconfigCacheable,
};

/// The conditions an `extends` target is looked up with in a package's `exports` and `imports`.
const EXTENDS_CONDITION_NAMES: [&str; 2] = ["node", "import"];

/// The conditions TypeScript looks up an `extends` target with.
///
/// Used when [EXTENDS_CONDITION_NAMES] find nothing, so that what they find does not change.
const EXTENDS_CONDITION_NAMES_TYPESCRIPT: [&str; 3] = ["require", "types", "node"];

#[derive(Default)]
pub struct TsconfigResolveContext {
    /// The tsconfigs whose `extends` are being loaded, outermost first.
    extended_configs: Vec<PathBuf>,
    /// Index in `extended_configs` of the outermost tsconfig that a circular `extends` led
    /// back to.
    ///
    /// The tsconfigs after it were loaded with the cycle cut short. What they inherited
    /// depends on which tsconfig the load started from, so they must not be cached. The
    /// tsconfig itself must not be cached as one to extend, see [TsconfigCacheable::AsRoot].
    cycle_start: Option<usize>,
}

impl TsconfigResolveContext {
    /// Runs `cb` with `path` on the stack of tsconfigs being extended.
    ///
    /// Returns the result of `cb` and where the tsconfig at `path` may be cached, which
    /// depends on the circular `extends` that was met.
    pub fn with_extended_file<R, T: FnOnce(&mut Self) -> R>(
        &mut self,
        path: PathBuf,
        cb: T,
    ) -> (R, TsconfigCacheable) {
        let depth = self.extended_configs.len();
        self.extended_configs.push(path);
        let result = cb(self);
        self.extended_configs.pop();
        let cacheable = match self.cycle_start {
            None => TsconfigCacheable::Yes,
            Some(start) if start < depth => TsconfigCacheable::No,
            // The cycle led back to this tsconfig, which therefore saw all of it. A tsconfig
            // of the cycle that extends this one does not inherit what it has now, though.
            Some(_) => {
                self.cycle_start = None;
                TsconfigCacheable::AsRoot
            }
        };
        (result, cacheable)
    }

    pub fn is_already_extended(&self, path: &Path) -> bool {
        self.extended_configs.iter().any(|config| config == path)
    }

    /// Records that `path`, which is being extended, was reached again through `extends`.
    pub fn mark_cycle(&mut self, path: &Path) {
        if let Some(start) = self.extended_configs.iter().position(|config| config == path) {
            self.cycle_start = Some(self.cycle_start.map_or(start, |current| current.min(start)));
        }
    }

    pub fn get_extended_configs_with(&self, path: PathBuf) -> Vec<PathBuf> {
        let mut new_vec = Vec::with_capacity(self.extended_configs.len() + 1);
        new_vec.extend_from_slice(&self.extended_configs);
        new_vec.push(path);
        new_vec
    }
}

impl ResolverImpl {
    /// Finds the `tsconfig` to which this `path` belongs.
    ///
    /// If the `path` is inside `node_modules`, this function always returns `None`.
    ///
    /// Algorithm:
    ///
    /// 1. Search for `tsconfig.json` in ancestor directories.
    /// 2. If the path is not included in this `tsconfig.json` through the `files`, `include`, or `exclude` fields:
    ///    2.1. Search through project references until a referenced `tsconfig` includes this file.
    ///    2.2. If none of the references include this path, return the `tsconfig.json` found in step 1.
    ///
    /// A tsconfig that cannot be read is skipped. So is one that cannot be parsed when a
    /// tsconfig nearer to `path` was found. What a tsconfig `extends` or references and cannot
    /// be loaded is reported in [TsConfig::diagnostics].
    ///
    /// # Errors
    ///
    /// * [ResolveError::TsconfigLoadFailed] if the nearest tsconfig cannot be parsed.
    pub fn find_tsconfig<P: AsRef<Path>>(
        &self,
        path: P,
    ) -> Result<Option<Arc<TsConfig>>, ResolveError> {
        let path = path.as_ref().to_string_lossy();
        let specifier = Specifier::parse(path.as_ref()).map_err(ResolveError::Specifier)?;
        let path = Path::new(specifier.path());
        let cached_path = self.cache.value(path);
        self.find_tsconfig_tracing(&cached_path)
    }

    fn find_tsconfig_tracing(
        &self,
        cached_path: &CachedPath,
    ) -> Result<Option<Arc<TsConfig>>, ResolveError> {
        // Don't discover tsconfig for paths inside node_modules
        if cached_path.inside_node_modules() {
            return Ok(None);
        }
        // Skip non-absolute paths (e.g. virtual modules)
        if !cached_path.path.is_absolute() {
            return Ok(None);
        }
        let span = tracing::debug_span!("find_tsconfig", path = %cached_path);
        let _enter = span.enter();
        cached_path
            .resolved_tsconfig
            .get_or_try_init(|| {
                self.find_tsconfig_impl(cached_path).map(|option_tsconfig| {
                    option_tsconfig.map(|tsconfig| {
                        let r = TsConfig::resolve_tsconfig_solution(tsconfig, cached_path.path());
                        tracing::debug!(path = %cached_path, ret = ?r);
                        r
                    })
                })
            })
            .cloned()
    }

    /// Find tsconfig.json of a path by traversing parent directories.
    ///
    /// # Errors
    ///
    /// * [ResolveError::TsconfigLoadFailed]
    fn find_tsconfig_impl(
        &self,
        cached_path: &CachedPath,
    ) -> Result<Option<Arc<TsConfig>>, ResolveError> {
        match &self.options.tsconfig {
            None => Ok(None),
            Some(TsconfigDiscovery::Auto) => self.find_tsconfig_auto(cached_path),
            Some(TsconfigDiscovery::Manual(o)) => self.find_tsconfig_manual(o),
        }
    }

    fn find_tsconfig_auto(
        &self,
        cached_path: &CachedPath,
    ) -> Result<Option<Arc<TsConfig>>, ResolveError> {
        let mut ctx = Ctx::default();
        let mut cache_value = Some(cached_path.clone());
        // Whether a tsconfig nearer to the file than the current directory has been loaded.
        let mut found_nearer = false;
        while let Some(cv) = cache_value {
            let tsconfig = cv.tsconfig.get_or_try_init(|| {
                let tsconfig_path = cv.path.join("tsconfig.json");
                let tsconfig_path = self.cache.value(&tsconfig_path);
                if self.is_file(&tsconfig_path, &mut ctx) {
                    match self.resolve_tsconfig(tsconfig_path.path()) {
                        Ok(tsconfig) => Ok(Some(tsconfig)),
                        // Skip unreadable tsconfig files (e.g. permission denied)
                        // and continue walking parent directories
                        Err(ResolveError::TsconfigLoadFailed { ref source, .. })
                            if matches!(source.as_ref(), ResolveError::IOError(_)) =>
                        {
                            Ok(None)
                        }
                        Err(e) => Err(e),
                    }
                } else {
                    Ok(None)
                }
            });
            match tsconfig {
                Ok(Some(tsconfig)) => {
                    // Return the nearest tsconfig that owns the file (directly via
                    // `files`/`include`/`exclude`, or via a matching reference);
                    // otherwise keep walking up to an ancestor that does.
                    if tsconfig.claims_ownership_of(cached_path.path()) {
                        return Ok(Some(Arc::clone(tsconfig)));
                    }
                    found_nearer = true;
                }
                Ok(None) => {}
                // The file has a usable tsconfig nearer to it. One further up that cannot be
                // loaded (in a home directory, say) is not this file's problem.
                Err(_) if found_nearer => {}
                Err(error) => return Err(error),
            }
            cache_value = cv.parent(&self.cache);
        }
        // No tsconfig owns the file. Both `tsserver` and `typescript-go` leave
        // such a file in an inferred project (no `paths`/`baseUrl`), rather than
        // applying an unrelated ancestor's `compilerOptions`, so return `None`.
        Ok(None)
    }

    /// The manually configured tsconfig ([`TsconfigDiscovery::Manual`]); `Auto` discovery is
    /// deliberately skipped.
    pub(crate) fn manual_tsconfig(&self) -> Result<Option<Arc<TsConfig>>, ResolveError> {
        match &self.options.tsconfig {
            Some(TsconfigDiscovery::Manual(o)) => self.find_tsconfig_manual(o),
            _ => Ok(None),
        }
    }

    fn find_tsconfig_manual(
        &self,
        tsconfig_options: &TsconfigOptions,
    ) -> Result<Option<Arc<TsConfig>>, ResolveError> {
        // Cache the loaded tsconfig in /
        self.cache
            .value(Path::new("/"))
            .tsconfig
            .get_or_try_init(|| {
                let mut ctx = TsconfigResolveContext::default();
                self.load_tsconfig(
                    true,
                    &tsconfig_options.config_file,
                    tsconfig_options.references,
                    &mut ctx,
                )
                .map(Some)
            })
            .cloned()
    }

    /// Resolve `tsconfig`.
    ///
    /// The path can be:
    ///
    /// * Path to a file with `.json` extension.
    /// * Path to a file without `.json` extension, `.json` will be appended to filename.
    /// * Path to a directory, where the filename is defaulted to `tsconfig.json`
    ///
    /// Like TypeScript, a tsconfig still loads when something it `extends` or references is
    /// missing, unreadable, unparsable or circular. Such a target is skipped and reported in
    /// [TsConfig::diagnostics].
    ///
    /// # Errors
    ///
    /// * [ResolveError::TsconfigNotFound] if there is no tsconfig at `path`.
    /// * [ResolveError::TsconfigLoadFailed] if it cannot be read or parsed.
    pub fn resolve_tsconfig<P: AsRef<Path>>(&self, path: P) -> Result<Arc<TsConfig>, ResolveError> {
        let path = path.as_ref();
        let references = match &self.options.tsconfig {
            Some(TsconfigDiscovery::Manual(o)) => o.references,
            Some(TsconfigDiscovery::Auto) => TsconfigReferences::Auto,
            None => TsconfigReferences::Disabled,
        };
        self.load_tsconfig(true, path, references, &mut TsconfigResolveContext::default())
    }

    fn load_tsconfig(
        &self,
        root: bool,
        path: &Path,
        references: TsconfigReferences,
        ctx: &mut TsconfigResolveContext,
    ) -> Result<Arc<TsConfig>, ResolveError> {
        self.cache.get_tsconfig(root, path, |tsconfig| {
            let directory = self.cache.value(tsconfig.directory());
            tracing::trace!(tsconfig = ?tsconfig, "load_tsconfig");

            if ctx.is_already_extended(tsconfig.path()) {
                let cycle = ctx.get_extended_configs_with(tsconfig.path().to_path_buf());
                ctx.mark_cycle(tsconfig.path());
                return Err(ResolveError::TsconfigCircularExtend(cycle.into()));
            }

            let cacheable = self.extend_tsconfig(&directory, tsconfig, ctx);

            if tsconfig.load_references(references) {
                let path = tsconfig.path().to_path_buf();
                let reference_paths = tsconfig
                    .references
                    .iter()
                    .map(|reference| tsconfig.directory().normalize_with(&reference.path))
                    .collect::<Vec<_>>();
                for reference_path in reference_paths {
                    let loaded = self.cache.get_tsconfig(
                        /* root */ true,
                        &reference_path,
                        |reference| {
                            if reference.path() == path {
                                return Err(ResolveError::TsconfigSelfReference(
                                    reference.path().to_path_buf(),
                                ));
                            }
                            let directory = self.cache.value(reference.directory());
                            Ok(self.extend_tsconfig(&directory, reference, ctx))
                        },
                    );
                    // Like TypeScript, report a reference that cannot be loaded and carry on.
                    match loaded {
                        Ok(reference) => tsconfig.references_resolved.push(reference),
                        Err(error) => tsconfig.add_diagnostic(error),
                    }
                }
            }
            Ok(cacheable)
        })
    }

    /// Loads the tsconfigs that `tsconfig` extends and merges them into it.
    ///
    /// Like TypeScript, a target that is missing, unreadable, unparsable or circular is
    /// reported (see [TsConfig::diagnostics]) and skipped, so the options that did load still
    /// apply.
    ///
    /// Returns where the result may be cached, see [TsconfigResolveContext::cycle_start].
    fn extend_tsconfig(
        &self,
        directory: &CachedPath,
        tsconfig: &mut TsConfig,
        ctx: &mut TsconfigResolveContext,
    ) -> TsconfigCacheable {
        let specifiers = tsconfig.extends().map(ToString::to_string).collect::<Vec<_>>();
        if specifiers.is_empty() {
            return TsconfigCacheable::Yes;
        }
        let (loaded, cacheable) = ctx.with_extended_file(tsconfig.path().to_owned(), |ctx| {
            specifiers
                .iter()
                .map(|specifier| {
                    let path = self.get_extended_tsconfig_path(directory, tsconfig, specifier)?;
                    self.load_tsconfig(
                        /* root */ false,
                        &path,
                        TsconfigReferences::Disabled,
                        ctx,
                    )
                })
                .collect::<Vec<_>>()
        });
        let mut bases = Vec::with_capacity(loaded.len());
        for base in loaded {
            match base {
                Ok(base) => {
                    tsconfig.add_extended_tsconfig(&base);
                    bases.push(base);
                }
                Err(error) => {
                    // The file exists, so `tsconfig` changes when it does.
                    if let ResolveError::TsconfigLoadFailed { path, .. } = &error {
                        tsconfig.add_extended_path(path);
                    }
                    tsconfig.add_diagnostic(error);
                }
            }
        }
        // Per TypeScript spec, when the `extends` field is an array later configurations take
        // precedence over earlier ones. Since `TsConfig::extend_tsconfig` only fills `None`
        // fields, iterate in reverse so that the last base sets fields first and earlier bases
        // can no longer override them — net effect: later wins.
        for base in bases.iter().rev() {
            tsconfig.extend_tsconfig(base);
        }
        cacheable
    }

    /// Resolves
    /// * `compilerOptions.paths`
    /// * `compilerOptions.rootDirs` (if specifier is relative)
    /// * `compilerOptions.baseUrl` (if specifier is non-relative)
    // <https://github.com/microsoft/TypeScript/blob/v5.9.3/src/compiler/moduleNameResolver.ts#L1550>
    pub(crate) fn resolve_tsconfig_compiler_options(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        tsconfig: Option<&TsConfig>,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        if cached_path.inside_node_modules() {
            return Ok(None);
        }
        let Some(tsconfig) = tsconfig else { return Ok(None) };
        let paths = match &self.options.tsconfig {
            // Do not resolve against project references because its already resolved during
            // initialization phase.
            Some(TsconfigDiscovery::Auto) => tsconfig.resolve_path_alias(specifier),
            Some(TsconfigDiscovery::Manual(o))
                if matches!(o.references, TsconfigReferences::Disabled) =>
            {
                tsconfig.resolve_path_alias(specifier)
            }
            Some(TsconfigDiscovery::Manual(o))
                if matches!(o.references, TsconfigReferences::Auto) =>
            {
                if ctx.resolve_file {
                    // This is the solution tsconfig, resolve directly.
                    tsconfig.resolve_path_alias(specifier)
                } else {
                    // This is the manually provided tsconfig, resolve against project references..
                    tsconfig.resolve_references_then_self_paths(cached_path.path(), specifier)
                }
            }
            None | Some(TsconfigDiscovery::Manual(_)) => return Ok(None),
        };
        for path in paths {
            let resolved_path = self.cache.value(&path);
            if let Some(resolution) =
                self.load_as_file_or_directory(&resolved_path, ".", Some(tsconfig), ctx)?
            {
                return Ok(Some(resolution));
            }
        }
        if is_path_relative(specifier) {
            if let Some(path) =
                self.load_tsconfig_root_dirs(cached_path, specifier, tsconfig, ctx)?
            {
                return Ok(Some(path));
            }
        } else if let Some(path) = tsconfig.resolve_base_url(specifier) {
            let resolved_path = self.cache.value(&path);
            if let Some(resolution) =
                self.load_as_file_or_directory(&resolved_path, ".", Some(tsconfig), ctx)?
            {
                return Ok(Some(resolution));
            }
        }
        Ok(None)
    }

    pub(crate) fn load_tsconfig_root_dirs(
        &self,
        cached_path: &CachedPath,
        specifier: &str,
        tsconfig: &TsConfig,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        debug_assert!(is_path_relative(specifier));
        debug_assert!(!cached_path.inside_node_modules());
        let Some(root_dirs) = &tsconfig.compiler_options.root_dirs else { return Ok(None) };

        // Use the containing directory, not the file itself
        let containing_directory = if self.is_dir(cached_path, ctx) {
            cached_path.clone()
        } else {
            cached_path.parent(&self.cache).unwrap_or_else(|| cached_path.clone())
        };
        let candidate = containing_directory.normalize_with(specifier, &self.cache);
        let mut matched_root_dir: Option<PathBuf> = None;
        for root_dir in root_dirs {
            let is_longest_matching_prefix = candidate.path().starts_with(root_dir)
                && matched_root_dir
                    .as_ref()
                    .is_none_or(|prefix| prefix.as_os_str().len() < root_dir.as_os_str().len());
            if is_longest_matching_prefix {
                matched_root_dir.replace(root_dir.clone());
            }
        }
        let Some(matched_root_dir) = matched_root_dir else {
            return Ok(None);
        };
        if let Some(p) = self.load_as_file_or_directory(&candidate, ".", Some(tsconfig), ctx)? {
            return Ok(Some(p));
        }
        // Defensive: This should never fail because we already verified the prefix match,
        // but we handle it gracefully in case of unexpected path normalization edge cases.
        let Ok(suffix) = candidate.path().strip_prefix(&matched_root_dir) else {
            return Ok(None);
        };
        for root_dir in root_dirs {
            if *root_dir == matched_root_dir {
                continue;
            }
            let candidate = root_dir.normalize_with(suffix);
            let cached_candidate = self.cache.value(&candidate);
            if let Some(resolved) =
                self.load_as_file_or_directory(&cached_candidate, ".", Some(tsconfig), ctx)?
            {
                return Ok(Some(resolved));
            }
        }
        Ok(None)
    }

    /// Lookup configuration shared by tsconfig `extends` targets that resolve
    /// through `node_modules`: bare package specifiers (via the package
    /// `exports` field) and `#`-prefixed subpath imports (via the package
    /// `imports` field). Both use the same conditions so that, for example,
    /// `extends: "pkg"` and `extends: "#pkg"` agree on which condition wins.
    ///
    /// A package names its config in the `tsconfig` field of its `package.json`, which is the
    /// field TypeScript reads. `main` is read after it, which TypeScript does not do.
    fn tsconfig_extends_resolver(&self, condition_names: &[&str]) -> Self {
        let options = ResolveOptions {
            tsconfig: None,
            condition_names: condition_names.iter().map(ToString::to_string).collect(),
            extensions: vec![".json".into()],
            main_fields: vec!["tsconfig".into(), "main".into()],
            main_files: vec!["tsconfig".into()],
            #[cfg(feature = "yarn_pnp")]
            yarn_pnp: self.options.yarn_pnp,
            #[cfg(feature = "yarn_pnp")]
            cwd: self.options.cwd.clone(),
            ..ResolveOptions::default()
        }
        .sanitize();
        let alias = crate::alias::compile_alias(&options.alias);
        let fallback = crate::alias::compile_alias(&options.fallback);
        // Extends-resolution never toggles `yarn_pnp`, so reuse the same cache (and thus the
        // same underlying filesystem) rather than rebuilding it.
        Self { options, cache: Arc::clone(&self.cache), alias, fallback }
    }

    /// Resolves an `extends` target that is looked up in a package, with `resolve`.
    ///
    /// [EXTENDS_CONDITION_NAMES] are used first. When the package has nothing for them,
    /// [EXTENDS_CONDITION_NAMES_TYPESCRIPT] get a try, so a config that TypeScript finds is
    /// found here too.
    fn resolve_extends_in_package<T>(
        &self,
        resolve: impl Fn(&Self) -> Result<T, ResolveError>,
    ) -> Result<T, ResolveError> {
        let result = resolve(&self.tsconfig_extends_resolver(&EXTENDS_CONDITION_NAMES));
        if matches!(
            result,
            Err(ResolveError::PackagePathNotExported { .. }
                | ResolveError::PackageImportNotDefined(..))
        ) && let Ok(resolved) =
            resolve(&self.tsconfig_extends_resolver(&EXTENDS_CONDITION_NAMES_TYPESCRIPT))
        {
            return Ok(resolved);
        }
        result
    }

    fn get_extended_tsconfig_path(
        &self,
        directory: &CachedPath,
        tsconfig: &TsConfig,
        specifier: &str,
    ) -> Result<PathBuf, ResolveError> {
        match specifier.as_bytes().first() {
            None => Err(ResolveError::Specifier(SpecifierError::Empty(specifier.to_string()))),
            Some(b'/') => Ok(PathBuf::from(specifier)),
            Some(b'.') => Ok(tsconfig.directory().normalize_with(specifier)),
            // Node.js subpath imports, e.g. `extends: "#config"`, resolved
            // through the nearest `package.json` `imports` field — the same
            // path the resolver takes for `require("#config")`.
            Some(b'#') => {
                let resolved = self
                    .resolve_extends_in_package(|resolver| {
                        resolver.load_package_imports(
                            directory,
                            specifier,
                            Some(tsconfig),
                            &mut Ctx::default(),
                        )
                    })
                    .map_err(|err| match err {
                        ResolveError::PackageImportNotDefined(..) | ResolveError::NotFound(..) => {
                            ResolveError::TsconfigNotFound(PathBuf::from(specifier))
                        }
                        _ => err,
                    })?;
                resolved
                    .map(|p| self.extended_package_tsconfig_path(&p))
                    .ok_or_else(|| ResolveError::TsconfigNotFound(PathBuf::from(specifier)))
            }
            _ => self
                .resolve_extends_in_package(|resolver| {
                    resolver.load_bare_package(
                        directory,
                        specifier,
                        /* use_package_map */ true,
                        None,
                        &mut Ctx::default(),
                    )
                })
                .map(|p| self.extended_package_tsconfig_path(&p))
                .map_err(|err| match err {
                    ResolveError::NotFound(_) => {
                        ResolveError::TsconfigNotFound(PathBuf::from(specifier))
                    }
                    _ => err,
                }),
        }
    }

    /// The path to read a tsconfig from, when `extends` found it through package resolution.
    ///
    /// TypeScript reads a config found below `node_modules` from its real path, so its `files` /
    /// `include` / `exclude` and its own relative `extends` are relative to the real directory
    /// of the package, not to the symlink it was found through. Any other `extends` keeps the
    /// path it was found under.
    fn extended_package_tsconfig_path(&self, path: &CachedPath) -> PathBuf {
        if path.inside_node_modules()
            && let Ok(real_path) = self.cache.canonicalize(path)
        {
            return real_path;
        }
        path.to_path_buf()
    }
}
