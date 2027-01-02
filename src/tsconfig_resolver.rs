use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use rustc_hash::{FxHashMap, FxHashSet};

use crate::{
    Cache, CachedPath, Ctx, ResolveError, ResolveOptions, ResolveResult, ResolverImpl, Specifier,
    SpecifierError, TsConfig, TsconfigDiscovery, TsconfigOptions, TsconfigReferences,
    path::{PathUtil, is_path_relative},
    tsconfig::{OwnerSearch, TsconfigCacheable},
};

/// Default maximum nesting depth shared by tsconfig `extends` and project `references`.
const DEFAULT_MAX_TSCONFIG_DEPTH: usize = 64;

/// Default maximum traversal entries shared by tsconfig `extends` and project `references`
/// in one configuration graph operation.
const DEFAULT_MAX_TSCONFIG_WORK: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TsconfigTraversalLimit {
    pub max_depth: usize,
    pub max_work: usize,
}

impl Default for TsconfigTraversalLimit {
    fn default() -> Self {
        Self { max_depth: DEFAULT_MAX_TSCONFIG_DEPTH, max_work: DEFAULT_MAX_TSCONFIG_WORK }
    }
}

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
    /// Bounds on nesting depth and total traversal work for this operation.
    limit: TsconfigTraversalLimit,
    /// Total entries charged in this operation so far.
    work: usize,
    /// Root tsconfig file currently being loaded (reported if the limit is exhausted).
    root_path: PathBuf,
    /// Staged raw tsconfigs for the current root load; committed to `Cache` only on success.
    pending_raw: FxHashMap<PathBuf, Arc<TsConfig>>,
    /// Staged built tsconfigs for the current root load; committed to `Cache` only on success.
    pending_built: FxHashMap<PathBuf, Arc<TsConfig>>,
    /// Cached `(root, path)` entries whose full subgraph work has already been accounted for
    /// in this operation, so repeat visits only charge 1.
    seen_cached: FxHashSet<(bool, PathBuf)>,
}

impl TsconfigResolveContext {
    fn new(limit: TsconfigTraversalLimit) -> Self {
        Self { limit, ..Self::default() }
    }

    fn depth(&self) -> usize {
        self.extending.paths.len() + self.referencing.paths.len()
    }

    fn work(&self) -> usize {
        self.work
    }

    fn limit_error(&self) -> ResolveError {
        ResolveError::TsconfigTraversalLimit(self.root_path.clone())
    }

    fn charge_entry(&mut self) -> Result<(), ResolveError> {
        if self.depth() > self.limit.max_depth {
            return Err(self.limit_error());
        }
        self.work = self.work.saturating_add(1);
        if self.work > self.limit.max_work {
            return Err(self.limit_error());
        }
        Ok(())
    }

    fn check_depth_with(&self, subtree_depth: usize) -> Result<(), ResolveError> {
        if self.depth().saturating_add(subtree_depth) > self.limit.max_depth {
            return Err(self.limit_error());
        }
        Ok(())
    }

    fn charge_cached_subgraph(
        &mut self,
        root: bool,
        cached: &TsConfig,
    ) -> Result<(), ResolveError> {
        self.check_depth_with(cached.traversal_depth())?;
        if self.seen_cached.insert((root, cached.path().to_path_buf())) {
            let extra = cached.traversal_work().saturating_sub(1);
            self.work = self.work.saturating_add(extra);
            if self.work > self.limit.max_work {
                return Err(self.limit_error());
            }
            self.mark_subgraph_seen(root, cached);
        }
        Ok(())
    }

    fn charge_cached_root(&mut self, cached: &TsConfig) -> Result<(), ResolveError> {
        let prev_root = std::mem::replace(&mut self.root_path, cached.path().to_path_buf());
        let result = self.charge_entry().and_then(|()| self.charge_cached_subgraph(true, cached));
        self.root_path = prev_root;
        result
    }

    fn mark_subgraph_seen(&mut self, root: bool, cached: &TsConfig) {
        for path in cached.extended_paths() {
            self.seen_cached.insert((false, path.clone()));
        }
        if root {
            let mut stack: Vec<&Arc<TsConfig>> = cached.references_resolved.iter().collect();
            while let Some(reference) = stack.pop() {
                if self.seen_cached.insert((true, reference.path().to_path_buf())) {
                    for path in reference.extended_paths() {
                        self.seen_cached.insert((false, path.clone()));
                    }
                    stack.extend(&reference.references_resolved);
                }
            }
        }
    }

    fn get_pending(&self, root: bool, path: &Path) -> Option<Arc<TsConfig>> {
        let map = if root { &self.pending_built } else { &self.pending_raw };
        map.get(path).cloned()
    }

    fn stage_raw(&mut self, path: PathBuf, tsconfig: Arc<TsConfig>) {
        self.pending_raw.insert(path, tsconfig);
    }

    fn stage_built(&mut self, path: PathBuf, tsconfig: Arc<TsConfig>) {
        self.pending_built.insert(path, tsconfig);
    }

    fn commit(&mut self, cache: &Cache) {
        for (path, tsconfig) in self.pending_raw.drain() {
            self.seen_cached.insert((false, path.clone()));
            cache.insert_tsconfig_raw(path, tsconfig);
        }
        for (path, tsconfig) in self.pending_built.drain() {
            self.seen_cached.insert((true, path.clone()));
            cache.insert_tsconfig_built(path, tsconfig);
        }
    }

    fn discard_pending(&mut self) {
        self.pending_raw.clear();
        self.pending_built.clear();
    }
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
        let path = path.as_ref().to_string_lossy();
        let specifier =
            Specifier::parse_file_path(path.as_ref()).map_err(ResolveError::Specifier)?;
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

    fn tsconfig_resolve_context(&self) -> TsconfigResolveContext {
        TsconfigResolveContext::new(self.tsconfig_traversal_limit)
    }

    /// Find tsconfig.json of a path by traversing parent directories.
    ///
    /// # Errors
    ///
    /// * [ResolveError::TsconfigLoadFailed]
    /// * [ResolveError::TsconfigTraversalLimit]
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
                let mut graph_ctx = self.tsconfig_resolve_context();
                let mut loaded_fresh = false;
                let Some(tsconfig) =
                    self.find_tsconfig_manual_with_ctx(o, &mut graph_ctx, &mut loaded_fresh)?
                else {
                    return Ok(None);
                };
                if !loaded_fresh {
                    graph_ctx.charge_cached_root(&tsconfig)?;
                }
                // The file may belong to a project that the configured tsconfig references.
                let mut search = OwnerSearch::new(cached_path.path(), /* relaxed */ false);
                let owner = search
                    .search(&tsconfig, &mut |path| {
                        self.load_tsconfig_for_owner_search(path, o.references, &mut graph_ctx)
                    })?
                    .or_else(|| search.into_fallback());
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
        let mut graph_ctx = self.tsconfig_resolve_context();
        let mut search = OwnerSearch::new(cached_path.path(), /* relaxed */ !strict);
        // The tsconfig nearest to the file.
        let mut nearest: Option<Arc<TsConfig>> = None;
        while let Some(cv) = cache_value {
            // Like TypeScript, look for `tsconfig.json` and then for `jsconfig.json`. The
            // directory remembers the first one it has.
            let mut loaded_fresh = false;
            let mut tsconfig = cv
                .tsconfig
                .get_or_try_init(|| {
                    loaded_fresh = true;
                    match self.load_tsconfig_in(&cv, "tsconfig.json", &mut ctx, &mut graph_ctx)? {
                        None => {
                            self.load_tsconfig_in(&cv, "jsconfig.json", &mut ctx, &mut graph_ctx)
                        }
                        tsconfig => Ok(tsconfig),
                    }
                })
                .cloned();
            let mut has_jsconfig_beside = true;
            loop {
                match tsconfig {
                    Ok(Some(tsconfig)) => {
                        if !loaded_fresh {
                            graph_ctx.charge_cached_root(&tsconfig)?;
                        }
                        // The nearest tsconfig that owns the file, itself or through its
                        // references, is the one. Otherwise keep walking up.
                        if let Some(owner) = search.search(&tsconfig, &mut |path| {
                            self.load_tsconfig_for_owner_search(
                                path,
                                TsconfigReferences::Auto,
                                &mut graph_ctx,
                            )
                        })? {
                            return Ok(Some(owner));
                        }
                        has_jsconfig_beside &= tsconfig.path().ends_with("tsconfig.json");
                        nearest.get_or_insert(tsconfig);
                    }
                    Ok(None) => break,
                    Err(error @ ResolveError::TsconfigTraversalLimit(_)) => return Err(error),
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
                loaded_fresh = false;
                tsconfig = jsconfig_path
                    .tsconfig
                    .get_or_try_init(|| {
                        loaded_fresh = true;
                        self.load_tsconfig_at(&jsconfig_path, &mut ctx, &mut graph_ctx)
                    })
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
        graph_ctx: &mut TsconfigResolveContext,
    ) -> Result<Option<Arc<TsConfig>>, ResolveError> {
        self.load_tsconfig_at(&self.cache.value(&directory.path().join(name)), ctx, graph_ctx)
    }

    /// The tsconfig at `path`, for discovery: `None` when there is no such file, and when it
    /// cannot be read.
    fn load_tsconfig_at(
        &self,
        path: &CachedPath,
        ctx: &mut Ctx,
        graph_ctx: &mut TsconfigResolveContext,
    ) -> Result<Option<Arc<TsConfig>>, ResolveError> {
        if !self.is_file(path, ctx) {
            return Ok(None);
        }
        match self.load_tsconfig_root(path.path(), TsconfigReferences::Auto, graph_ctx) {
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

    fn load_tsconfig_for_owner_search(
        &self,
        path: &Path,
        references: TsconfigReferences,
        graph_ctx: &mut TsconfigResolveContext,
    ) -> Result<Option<Arc<TsConfig>>, ResolveError> {
        match self.load_tsconfig_root(path, references, graph_ctx) {
            Ok(tsconfig) => Ok(Some(tsconfig)),
            Err(err @ ResolveError::TsconfigTraversalLimit(_)) => Err(err),
            Err(_) => Ok(None),
        }
    }

    /// The manually configured tsconfig ([`TsconfigDiscovery::Manual`]); `Auto` discovery is
    /// deliberately skipped.
    pub(crate) fn manual_tsconfig(&self) -> Result<Option<Arc<TsConfig>>, ResolveError> {
        match &self.options.tsconfig {
            Some(TsconfigDiscovery::Manual(o)) => {
                let mut graph_ctx = self.tsconfig_resolve_context();
                let mut loaded_fresh = false;
                let tsconfig =
                    self.find_tsconfig_manual_with_ctx(o, &mut graph_ctx, &mut loaded_fresh)?;
                if !loaded_fresh && let Some(ref tsconfig) = tsconfig {
                    graph_ctx.charge_cached_root(tsconfig)?;
                }
                Ok(tsconfig)
            }
            _ => Ok(None),
        }
    }

    fn find_tsconfig_manual_with_ctx(
        &self,
        tsconfig_options: &TsconfigOptions,
        graph_ctx: &mut TsconfigResolveContext,
        loaded_fresh: &mut bool,
    ) -> Result<Option<Arc<TsConfig>>, ResolveError> {
        // Cache the loaded tsconfig in /
        self.cache
            .value(Path::new("/"))
            .tsconfig
            .get_or_try_init(|| {
                *loaded_fresh = true;
                self.load_tsconfig_root(
                    &tsconfig_options.config_file,
                    tsconfig_options.references,
                    graph_ctx,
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
    /// * [ResolveError::TsconfigTraversalLimit] if `extends` and `references` traversal exceeds
    ///   the depth or work limit.
    pub fn resolve_tsconfig<P: AsRef<Path>>(&self, path: P) -> Result<Arc<TsConfig>, ResolveError> {
        let path = path.as_ref();
        let references = match &self.options.tsconfig {
            Some(TsconfigDiscovery::Manual(o)) => o.references,
            Some(TsconfigDiscovery::Auto | TsconfigDiscovery::AutoStrict) => {
                TsconfigReferences::Auto
            }
            None => TsconfigReferences::Disabled,
        };
        let mut ctx = self.tsconfig_resolve_context();
        self.load_tsconfig_root(path, references, &mut ctx)
    }

    fn load_tsconfig_root(
        &self,
        path: &Path,
        references: TsconfigReferences,
        ctx: &mut TsconfigResolveContext,
    ) -> Result<Arc<TsConfig>, ResolveError> {
        let tsconfig_path = self.cache.tsconfig_file_path(path);
        let prev_root = std::mem::replace(&mut ctx.root_path, tsconfig_path.to_path_buf());
        let result = ctx
            .charge_entry()
            .and_then(|()| self.load_tsconfig_entry(true, path, &tsconfig_path, references, ctx));
        ctx.root_path = prev_root;
        match result {
            Ok(tsconfig) => {
                ctx.commit(&self.cache);
                Ok(tsconfig)
            }
            Err(err) => {
                ctx.discard_pending();
                Err(err)
            }
        }
    }

    fn load_tsconfig_entry(
        &self,
        root: bool,
        requested_path: &Path,
        tsconfig_path: &Path,
        references: TsconfigReferences,
        ctx: &mut TsconfigResolveContext,
    ) -> Result<Arc<TsConfig>, ResolveError> {
        if let Some(tsconfig) = ctx.get_pending(root, tsconfig_path) {
            ctx.check_depth_with(tsconfig.traversal_depth())?;
            return Ok(tsconfig);
        }
        if let Some(tsconfig) = self.cache.cached_tsconfig(root, tsconfig_path) {
            ctx.charge_cached_subgraph(root, &tsconfig)?;
            return Ok(tsconfig);
        }
        if ctx.is_already_extended(tsconfig_path) {
            let cycle = ctx.get_extended_configs_with(tsconfig_path.to_path_buf());
            ctx.mark_cycle(tsconfig_path);
            return Err(ResolveError::TsconfigCircularExtend(cycle.into()));
        }

        let mut tsconfig = self.cache.read_tsconfig(root, requested_path, tsconfig_path)?;
        let directory = self.cache.value(tsconfig.directory());
        tracing::trace!(tsconfig = ?tsconfig, "load_tsconfig");

        let work_before_children = ctx.work();
        let (cacheable, extends_depth, extends_max_child_work) =
            self.extend_tsconfig(&directory, &mut tsconfig, ctx)?;
        let extends_work = (ctx.work() - work_before_children + 1)
            .max(1usize.saturating_add(extends_max_child_work));

        let (references_complete, refs_depth, refs_max_child_work) =
            if tsconfig.load_references(references) {
                self.load_tsconfig_references(&mut tsconfig, references, ctx)?
            } else {
                (true, 0, 0)
            };
        let total_depth = extends_depth.max(refs_depth);
        let total_work = (ctx.work() - work_before_children + 1)
            .max(1usize.saturating_add(extends_max_child_work.max(refs_max_child_work)));
        let cacheable = if references_complete { cacheable } else { TsconfigCacheable::No };

        tsconfig.set_should_build(false);
        let cache_raw = cacheable == TsconfigCacheable::Yes;
        if root {
            if cache_raw {
                tsconfig.set_traversal_stats(extends_depth, extends_work);
                ctx.stage_raw(tsconfig_path.to_path_buf(), Arc::new(tsconfig.clone()));
            }
            tsconfig.set_traversal_stats(total_depth, total_work);
            let built = self.cache.build_tsconfig(tsconfig);
            if cacheable != TsconfigCacheable::No {
                ctx.stage_built(tsconfig_path.to_path_buf(), Arc::clone(&built));
            }
            Ok(built)
        } else {
            tsconfig.set_traversal_stats(extends_depth, extends_work);
            let raw = Arc::new(tsconfig);
            if cache_raw {
                ctx.stage_raw(tsconfig_path.to_path_buf(), Arc::clone(&raw));
            }
            Ok(raw)
        }
    }

    /// Loads the tsconfigs that `tsconfig` references, each of them with its own references.
    ///
    /// Like TypeScript, a reference that cannot be loaded is reported (see
    /// [TsConfig::diagnostics]) and skipped.
    ///
    /// References may form a cycle. A reference to a tsconfig whose references are being
    /// loaded is not loaded again; the tsconfig only remembers which file it names.
    ///
    /// Returns whether the result may be cached, see [LoadStack::cycle_start], along with the
    /// maximum depth and child work observed across the references.
    fn load_tsconfig_references(
        &self,
        tsconfig: &mut TsConfig,
        references: TsconfigReferences,
        ctx: &mut TsconfigResolveContext,
    ) -> Result<(bool, usize, usize), ResolveError> {
        let path = tsconfig.path().to_path_buf();
        let reference_paths = tsconfig
            .references
            .iter()
            .map(|reference| tsconfig.directory().normalize_with(&reference.path))
            .collect::<Vec<_>>();
        let (result, complete) = ctx.with_referencing_file(path.clone(), |ctx| {
            let mut loaded = Vec::with_capacity(reference_paths.len());
            let mut cut = Vec::new();
            let mut max_depth = 0usize;
            let mut max_child_work = 0usize;
            for reference_path in reference_paths {
                ctx.charge_entry()?;
                max_depth = max_depth.max(1);
                // The file the reference stands for, which is what the tsconfigs being loaded
                // are known by.
                let reference_file = self.cache.tsconfig_file_path(&reference_path);
                if *reference_file == *path {
                    loaded.push(Err(ResolveError::TsconfigSelfReference(path.clone())));
                } else if ctx.is_referencing(&reference_file) {
                    ctx.mark_reference_cycle(&reference_file);
                    cut.push(reference_file.into_owned());
                } else {
                    match self.load_tsconfig_entry(
                        /* root */ true,
                        &reference_path,
                        &reference_file,
                        references,
                        ctx,
                    ) {
                        Ok(reference) => {
                            max_depth =
                                max_depth.max(1usize.saturating_add(reference.traversal_depth()));
                            max_child_work = max_child_work.max(reference.traversal_work());
                            loaded.push(Ok(reference));
                        }
                        Err(err @ ResolveError::TsconfigTraversalLimit(_)) => return Err(err),
                        Err(err) => loaded.push(Err(err)),
                    }
                }
            }
            Ok((loaded, cut, max_depth, max_child_work))
        });
        let (loaded, cut, max_depth, max_child_work) = result?;
        let mut resolved = Vec::with_capacity(loaded.len());
        for reference in loaded {
            match reference {
                Ok(reference) => resolved.push(reference),
                Err(error) => tsconfig.add_diagnostic(error),
            }
        }
        tsconfig.set_references(resolved, cut);
        Ok((complete, max_depth, max_child_work))
    }

    /// Loads the tsconfigs that `tsconfig` extends and merges them into it.
    ///
    /// Like TypeScript, a target that is missing, unreadable, unparsable or circular is
    /// reported (see [TsConfig::diagnostics]) and skipped, so the options that did load still
    /// apply.
    ///
    /// Returns where the result may be cached, see [TsconfigResolveContext::with_extended_file],
    /// along with the maximum depth and child work observed across the extended configs.
    fn extend_tsconfig(
        &self,
        directory: &CachedPath,
        tsconfig: &mut TsConfig,
        ctx: &mut TsconfigResolveContext,
    ) -> Result<(TsconfigCacheable, usize, usize), ResolveError> {
        let specifiers = tsconfig.extends().map(ToString::to_string).collect::<Vec<_>>();
        if specifiers.is_empty() {
            return Ok((TsconfigCacheable::Yes, 0, 0));
        }
        let (result, cacheable) = ctx.with_extended_file(tsconfig.path().to_owned(), |ctx| {
            let mut loaded = Vec::with_capacity(specifiers.len());
            let mut max_depth = 0usize;
            let mut max_child_work = 0usize;
            for specifier in &specifiers {
                ctx.charge_entry()?;
                max_depth = max_depth.max(1);
                let base = self
                    .get_extended_tsconfig_path(directory, tsconfig, specifier)
                    .and_then(|path| {
                        let tsconfig_path = self.cache.tsconfig_file_path(&path);
                        self.load_tsconfig_entry(
                            /* root */ false,
                            &path,
                            &tsconfig_path,
                            TsconfigReferences::Disabled,
                            ctx,
                        )
                    });
                match base {
                    Ok(base) => {
                        max_depth = max_depth.max(1usize.saturating_add(base.traversal_depth()));
                        max_child_work = max_child_work.max(base.traversal_work());
                        loaded.push(Ok(base));
                    }
                    Err(err @ ResolveError::TsconfigTraversalLimit(_)) => return Err(err),
                    Err(err) => loaded.push(Err(err)),
                }
            }
            Ok((loaded, max_depth, max_child_work))
        });
        let (loaded, max_depth, max_child_work) = result?;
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
        Ok((cacheable, max_depth, max_child_work))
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
        Self {
            options,
            cache: Arc::clone(&self.cache),
            alias,
            fallback,
            tsconfig_traversal_limit: self.tsconfig_traversal_limit,
        }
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
