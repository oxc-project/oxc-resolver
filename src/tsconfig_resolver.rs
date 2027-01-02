use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    CachedPath, Ctx, ResolveError, ResolveOptions, ResolveResult, ResolverImpl, Specifier,
    SpecifierError, TsConfig, TsconfigDiscovery, TsconfigOptions, TsconfigReferences,
    path::{PathUtil, is_path_relative},
    tsconfig::{OwnerSearch, TsconfigCacheable},
};

/// The conditions an `extends` target is looked up with in a package's `exports` and `imports`.
const EXTENDS_CONDITION_NAMES: [&str; 2] = ["node", "import"];

/// The conditions TypeScript looks up an `extends` target with.
///
/// Used when [EXTENDS_CONDITION_NAMES] find nothing, so that what they find does not change.
const EXTENDS_CONDITION_NAMES_TYPESCRIPT: [&str; 3] = ["require", "types", "node"];

/// The tsconfigs that are being loaded along `extends` or along `references`.
#[derive(Default)]
struct LoadStack {
    /// Outermost first.
    paths: Vec<PathBuf>,
    /// Index in `paths` of the outermost tsconfig that a cycle led back to.
    ///
    /// The tsconfigs after it were loaded with the cycle cut short. What they ended up with
    /// depends on which tsconfig the load started from, so they must not be cached.
    cycle_start: Option<usize>,
}

impl LoadStack {
    fn contains(&self, path: &Path) -> bool {
        self.paths.iter().any(|loading| loading == path)
    }

    /// Records that `path`, which is on the stack, was reached again.
    fn mark_cycle(&mut self, path: &Path) {
        if let Some(start) = self.paths.iter().position(|loading| loading == path) {
            self.cycle_start = Some(self.cycle_start.map_or(start, |current| current.min(start)));
        }
    }

    /// Removes the innermost tsconfig. Returns how the cycles that were met left it:
    /// [TsconfigCacheable::No] when it was loaded inside a cycle that was cut short, and
    /// [TsconfigCacheable::AsRoot] when a cycle led back to it.
    fn pop(&mut self) -> TsconfigCacheable {
        self.paths.pop();
        match self.cycle_start {
            None => TsconfigCacheable::Yes,
            Some(start) if start < self.paths.len() => TsconfigCacheable::No,
            // The cycle led back to this tsconfig, which therefore saw all of it.
            Some(_) => {
                self.cycle_start = None;
                TsconfigCacheable::AsRoot
            }
        }
    }
}

#[derive(Default)]
pub struct TsconfigResolveContext {
    /// The tsconfigs whose `extends` are being loaded.
    extending: LoadStack,
    /// The tsconfigs whose `references` are being loaded.
    referencing: LoadStack,
}

impl TsconfigResolveContext {
    /// Runs `cb` while the `extends` of the tsconfig at `path` are loaded.
    ///
    /// Returns the result of `cb` and where the tsconfig may be cached, see
    /// [LoadStack::cycle_start]. A tsconfig that a circular `extends` led back to must not be
    /// cached as one to extend: a tsconfig of the cycle that extends it does not inherit what
    /// it has now.
    pub fn with_extended_file<R, T: FnOnce(&mut Self) -> R>(
        &mut self,
        path: PathBuf,
        cb: T,
    ) -> (R, TsconfigCacheable) {
        self.extending.paths.push(path);
        let result = cb(self);
        (result, self.extending.pop())
    }

    /// Runs `cb` while the `references` of the tsconfig at `path` are loaded.
    ///
    /// Returns the result of `cb` and whether the tsconfig may be cached, see
    /// [LoadStack::cycle_start]. A tsconfig that a reference cycle led back to may: the
    /// references that were cut short are looked up when they are searched.
    pub fn with_referencing_file<R, T: FnOnce(&mut Self) -> R>(
        &mut self,
        path: PathBuf,
        cb: T,
    ) -> (R, bool) {
        self.referencing.paths.push(path);
        let result = cb(self);
        (result, self.referencing.pop() != TsconfigCacheable::No)
    }

    pub fn is_already_extended(&self, path: &Path) -> bool {
        self.extending.contains(path)
    }

    /// Whether the references of the tsconfig at `path` are being loaded.
    pub fn is_referencing(&self, path: &Path) -> bool {
        self.referencing.contains(path)
    }

    /// Records that `path`, which is being extended, was reached again through `extends`.
    pub fn mark_cycle(&mut self, path: &Path) {
        self.extending.mark_cycle(path);
    }

    /// Records that `path`, whose references are being loaded, was reached again through
    /// `references`.
    pub fn mark_reference_cycle(&mut self, path: &Path) {
        self.referencing.mark_cycle(path);
    }

    pub fn get_extended_configs_with(&self, path: PathBuf) -> Vec<PathBuf> {
        let mut new_vec = Vec::with_capacity(self.extending.paths.len() + 1);
        new_vec.extend_from_slice(&self.extending.paths);
        new_vec.push(path);
        new_vec
    }
}

impl ResolverImpl {
    /// Finds the `tsconfig` to which this `path` belongs.
    ///
    /// If the `path` is inside `node_modules`, this function always returns `None`.
    ///
    /// With [TsconfigDiscovery::Auto] and [TsconfigDiscovery::AutoStrict], the tsconfig is
    /// found the way TypeScript finds the project of a file that is open in an editor:
    ///
    /// 1. Take the nearest `tsconfig.json` in the directory of `path` or above it. A
    ///    `jsconfig.json` counts as one. In a directory that has both, the `tsconfig.json`
    ///    comes first.
    /// 2. Search it and the tsconfigs it references, nearest first, for one that lists `path`
    ///    through its `files`, `include` and `exclude` fields and references no tsconfig that
    ///    lists it too. That tsconfig is the result.
    /// 3. Otherwise repeat step 2 with the next `tsconfig.json` further up.
    /// 4. When no directory is left, the result is a tsconfig that lists `path` together with
    ///    one it references, if the search met one.
    ///
    /// Otherwise no tsconfig lists `path`, and the result is `None` with
    /// [TsconfigDiscovery::AutoStrict]. With [TsconfigDiscovery::Auto] it is
    ///
    /// 5. what step 2 finds in the `tsconfig.json` of step 1 when it looks for a tsconfig
    ///    whose `include` covers `path` and leaves it out for the kind of file it is: one that
    ///    TypeScript does not compile (`src/App.vue` with `"include": ["src"]`, or a `.js` file
    ///    without `allowJs`), or one that wildcards skip (`src/.generated/a.ts`, a `.min.js`
    ///    file);
    /// 6. the `tsconfig.json` of step 1, and `None` only when there is none.
    ///
    /// `files`, `include` and `exclude` list the files that they list in TypeScript, with one
    /// difference: an `include` pattern that names an extension TypeScript does not compile,
    /// like `src/**/*.vue`, lists those files.
    ///
    /// With [TsconfigDiscovery::Manual], steps 2 and 4 are run on the configured tsconfig, which
    /// is the result when the search finds nothing.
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
        self.find_tsconfig_of_importer(path.as_ref()).map(|(_, tsconfig)| tsconfig)
    }

    /// [Self::find_tsconfig], and the cache entry of `path` when that was needed to find it.
    pub(crate) fn find_tsconfig_of_importer(
        &self,
        path: &Path,
    ) -> Result<(Option<CachedPath>, Option<Arc<TsConfig>>), ResolveError> {
        // `to_str` checks a valid path much faster than `to_string_lossy` does.
        let path = path.to_str().map_or_else(|| path.to_string_lossy(), Cow::Borrowed);
        let specifier =
            Specifier::parse_file_path(path.as_ref()).map_err(ResolveError::Specifier)?;
        if self.options.tsconfig.is_none() {
            return Ok((None, None));
        }
        let path = Path::new(specifier.path());
        let cached_path = self.cache.value(path);
        let tsconfig = self.find_tsconfig_tracing(&cached_path)?;
        Ok((Some(cached_path), tsconfig))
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
                // Like TypeScript, look for the project of the normalized path: `src/./a.ts`
                // is the file that `files` and `include` list as `src/a.ts`.
                let tsconfig = match normalized_path(cached_path.path()) {
                    Some(path) => {
                        let cached_path = self.cache.value(&path);
                        cached_path
                            .resolved_tsconfig
                            .get_or_try_init(|| self.find_tsconfig_impl(&cached_path))
                            .cloned()?
                    }
                    None => self.find_tsconfig_impl(cached_path)?,
                };
                tracing::debug!(path = %cached_path, ret = ?tsconfig);
                Ok(tsconfig)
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
            Some(TsconfigDiscovery::Auto) => {
                self.find_tsconfig_auto(cached_path, /* strict */ false)
            }
            Some(TsconfigDiscovery::AutoStrict) => {
                self.find_tsconfig_auto(cached_path, /* strict */ true)
            }
            Some(TsconfigDiscovery::Manual(o)) => {
                let Some(tsconfig) = self.find_tsconfig_manual(o)? else { return Ok(None) };
                // The file may belong to a project that the configured tsconfig references.
                let load = |path: &Path| self.resolve_tsconfig(path).ok();
                let mut search =
                    OwnerSearch::new(cached_path.path(), /* relaxed */ false, &load);
                let owner = search.search(&tsconfig).or_else(|| search.into_fallback());
                Ok(Some(owner.unwrap_or(tsconfig)))
            }
        }
    }

    /// See [Self::find_tsconfig]. `strict` is [TsconfigDiscovery::AutoStrict].
    fn find_tsconfig_auto(
        &self,
        cached_path: &CachedPath,
        strict: bool,
    ) -> Result<Option<Arc<TsConfig>>, ResolveError> {
        let mut ctx = Ctx::default();
        // The search starts in the directory of the file.
        let mut cache_value = if self.is_dir(cached_path, &mut ctx) {
            Some(cached_path.clone())
        } else {
            cached_path.parent(&self.cache)
        };
        let load = |path: &Path| self.resolve_tsconfig(path).ok();
        let mut search = OwnerSearch::new(cached_path.path(), /* relaxed */ !strict, &load);
        // The tsconfig nearest to the file.
        let mut nearest: Option<Arc<TsConfig>> = None;
        while let Some(cv) = cache_value {
            // Like TypeScript, look for `tsconfig.json` and then for `jsconfig.json`. The
            // directory remembers the first one it has.
            let mut tsconfig = cv
                .directory()
                .tsconfig
                .get_or_try_init(|| {
                    match self.load_tsconfig_in(&cv, "tsconfig.json", &mut ctx)? {
                        None => self.load_tsconfig_in(&cv, "jsconfig.json", &mut ctx),
                        tsconfig => Ok(tsconfig),
                    }
                })
                .cloned();
            let mut has_jsconfig_beside = true;
            loop {
                match tsconfig {
                    Ok(Some(tsconfig)) => {
                        // The nearest tsconfig that owns the file, itself or through its
                        // references, is the one. Otherwise keep walking up.
                        if let Some(owner) = search.search(&tsconfig) {
                            return Ok(Some(owner));
                        }
                        has_jsconfig_beside &= tsconfig.path().ends_with("tsconfig.json");
                        nearest.get_or_insert(tsconfig);
                    }
                    Ok(None) => break,
                    // The file has a usable tsconfig nearer to it. One further up that cannot
                    // be loaded (in a home directory, say) is not this file's problem.
                    Err(_) if nearest.is_some() => break,
                    Err(error) => return Err(error),
                }
                if !has_jsconfig_beside {
                    break;
                }
                // The `jsconfig.json` beside a `tsconfig.json` comes next. It is remembered
                // under its own path.
                has_jsconfig_beside = false;
                let jsconfig_path = self.cache.value(&cv.path().join("jsconfig.json"));
                tsconfig = jsconfig_path
                    .directory()
                    .tsconfig
                    .get_or_try_init(|| self.load_tsconfig_at(&jsconfig_path, &mut ctx))
                    .cloned();
            }
            cache_value = cv.parent(&self.cache);
        }
        // No tsconfig owns the file by itself. Without one that shares it with a tsconfig it
        // references, both `tsserver` and `typescript-go` leave such a file in an inferred
        // project (no `paths`/`baseUrl`), unless a file of some project imports it. Which is
        // not known here, so the file is taken to be imported from the project around it,
        // except in strict mode.
        let fallback = search.into_fallback();
        if strict { Ok(fallback) } else { Ok(fallback.or(nearest)) }
    }

    /// The tsconfig `name` in `directory`, for discovery.
    fn load_tsconfig_in(
        &self,
        directory: &CachedPath,
        name: &str,
        ctx: &mut Ctx,
    ) -> Result<Option<Arc<TsConfig>>, ResolveError> {
        self.load_tsconfig_at(&self.cache.value(&directory.path().join(name)), ctx)
    }

    /// The tsconfig at `path`, for discovery: `None` when there is no such file, and when it
    /// cannot be read.
    fn load_tsconfig_at(
        &self,
        path: &CachedPath,
        ctx: &mut Ctx,
    ) -> Result<Option<Arc<TsConfig>>, ResolveError> {
        if !self.is_file(path, ctx) {
            return Ok(None);
        }
        match self.resolve_tsconfig(path.path()) {
            Ok(tsconfig) => Ok(Some(tsconfig)),
            // Skip unreadable tsconfig files (e.g. permission denied)
            // and continue walking parent directories
            Err(ResolveError::TsconfigLoadFailed { ref source, .. })
                if matches!(source.as_ref(), ResolveError::IOError(_)) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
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
            .directory()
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
            Some(TsconfigDiscovery::Auto | TsconfigDiscovery::AutoStrict) => {
                TsconfigReferences::Auto
            }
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
            let references_complete = !tsconfig.load_references(references)
                || self.load_tsconfig_references(tsconfig, references, ctx);
            Ok(if references_complete { cacheable } else { TsconfigCacheable::No })
        })
    }

    /// Loads the tsconfigs that `tsconfig` references, each of them with its own references.
    ///
    /// Like TypeScript, a reference that cannot be loaded is reported (see
    /// [TsConfig::diagnostics]) and skipped.
    ///
    /// References may form a cycle. A reference to a tsconfig whose references are being
    /// loaded is not loaded again; the tsconfig only remembers which file it names.
    ///
    /// Returns whether the result may be cached, see [LoadStack::cycle_start].
    fn load_tsconfig_references(
        &self,
        tsconfig: &mut TsConfig,
        references: TsconfigReferences,
        ctx: &mut TsconfigResolveContext,
    ) -> bool {
        let path = tsconfig.path().to_path_buf();
        let reference_paths = tsconfig
            .references
            .iter()
            .map(|reference| tsconfig.directory().normalize_with(&reference.path))
            .collect::<Vec<_>>();
        let ((loaded, cut), complete) = ctx.with_referencing_file(path.clone(), |ctx| {
            let mut loaded = Vec::with_capacity(reference_paths.len());
            let mut cut = Vec::new();
            for reference_path in reference_paths {
                // The file the reference stands for, which is what the tsconfigs being loaded
                // are known by.
                let reference_file = self.cache.tsconfig_file_path(&reference_path);
                if *reference_file == *path {
                    loaded.push(Err(ResolveError::TsconfigSelfReference(path.clone())));
                } else if ctx.is_referencing(&reference_file) {
                    ctx.mark_reference_cycle(&reference_file);
                    cut.push(reference_file.into_owned());
                } else {
                    loaded.push(self.load_tsconfig(
                        /* root */ true,
                        &reference_path,
                        references,
                        ctx,
                    ));
                }
            }
            (loaded, cut)
        });
        let mut resolved = Vec::with_capacity(loaded.len());
        for reference in loaded {
            match reference {
                Ok(reference) => resolved.push(reference),
                Err(error) => tsconfig.add_diagnostic(error),
            }
        }
        tsconfig.set_references(resolved, cut);
        complete
    }

    /// Loads the tsconfigs that `tsconfig` extends and merges them into it.
    ///
    /// Like TypeScript, a target that is missing, unreadable, unparsable or circular is
    /// reported (see [TsConfig::diagnostics]) and skipped, so the options that did load still
    /// apply.
    ///
    /// Returns where the result may be cached, see [TsconfigResolveContext::with_extended_file].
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
        // precedence over earlier ones. Since `TsConfig::extend_tsconfig` only fills the fields
        // that are not settled yet, iterate in reverse so that the last base settles fields
        // first, with a value or with `null`, and earlier bases can no longer override them —
        // net effect: later wins.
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
            Some(TsconfigDiscovery::Auto | TsconfigDiscovery::AutoStrict) => {
                tsconfig.resolve_path_alias(specifier)
            }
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
        let (candidate, matched_root_dir) =
            if let Some(root_dir) = longest_matching_root_dir(root_dirs, &candidate) {
                (candidate, root_dir)
            } else {
                // `rootDirs` are anchored at the real directory of the tsconfig that declares
                // them, so an importer below a symlinked directory matches them under its real
                // directory.
                let Ok(real_directory) = self.cache.canonicalize(&containing_directory) else {
                    return Ok(None);
                };
                let candidate =
                    self.cache.value(&real_directory).normalize_with(specifier, &self.cache);
                let Some(root_dir) = longest_matching_root_dir(root_dirs, &candidate) else {
                    return Ok(None);
                };
                (candidate, root_dir)
            };
        if let Some(p) = self.load_as_file_or_directory(&candidate, ".", Some(tsconfig), ctx)? {
            return Ok(Some(p));
        }
        // Defensive: This should never fail because we already verified the prefix match,
        // but we handle it gracefully in case of unexpected path normalization edge cases.
        let Ok(suffix) = candidate.path().strip_prefix(matched_root_dir) else {
            return Ok(None);
        };
        for root_dir in root_dirs {
            if root_dir == matched_root_dir {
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
        // It is made for one target, so there is nothing for it to remember.
        Self { options, cache: Arc::clone(&self.cache), alias, fallback, id: None }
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

/// The longest of `root_dirs` that `candidate` is below.
fn longest_matching_root_dir<'a>(
    root_dirs: &'a [PathBuf],
    candidate: &CachedPath,
) -> Option<&'a Path> {
    root_dirs
        .iter()
        .filter(|root_dir| candidate.path().starts_with(root_dir))
        .max_by_key(|root_dir| root_dir.as_os_str().len())
        .map(PathBuf::as_path)
}

/// `path` without its `.` and `..` components and its repeated separators, when it has any.
fn normalized_path(path: &Path) -> Option<PathBuf> {
    let is_separator = |byte: &u8| *byte == b'/' || (cfg!(windows) && *byte == b'\\');
    let bytes = path.as_os_str().as_encoded_bytes();
    // A path may end with a separator.
    let bytes = match bytes.split_last() {
        Some((last, bytes)) if is_separator(last) => bytes,
        _ => bytes,
    };
    let is_redundant = bytes.split(is_separator).enumerate().any(|(index, component)| {
        match component {
            b"." | b".." => true,
            // A separator that follows one. A Windows path may begin with two (`\\?\C:\`,
            // `\\server\share`).
            b"" => index > 1,
            _ => false,
        }
    });
    // A path that is left the way it was is not looked up under another one.
    is_redundant
        .then(|| path.normalize())
        .filter(|normalized| normalized.as_os_str() != path.as_os_str())
}
