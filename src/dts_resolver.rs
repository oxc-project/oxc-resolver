//! DTS resolution algorithm matching TypeScript's `ts.resolveModuleName`
//! with `moduleResolution: "bundler"`.
//!
//! This implements a separate resolution algorithm from the main enhanced-resolve
//! algorithm, following TypeScript's module resolution strategy for declaration files.
//!
//! Key differences from enhanced-resolve:
//! - Two-pass `node_modules` walk: all ancestors for TS/DTS+`@types` before JS
//! - `@types` scoped name mangling: `@babel/core` -> `@types/babel__core`
//! - TypeScript extension substitution: `.js` -> `.ts`, `.d.ts` (not extensionAlias)
//! - `typesVersions` package.json field support (see [`crate::TypesVersions`])
//! - When `exports` exists, `types`/`typings`/`main` are ignored
//! - `exports`/`imports` targets are looked up on disk: when a target does not resolve to a file
//!   of the current pass, the next condition or array element is tried

use std::{borrow::Cow, ops::ControlFlow, path::Path};

use crate::{
    CachedPath, ImportsExportsEntry, ImportsExportsKind, ImportsExportsMap, PackageJson,
    ResolveError, ResolverImpl, TsConfig, TsconfigDiscovery, TypesVersions,
    context::ResolveContext as Ctx,
    package_json::ExportsKeys,
    path::{PathUtil, is_path_relative},
    resolution::{ModuleType, Resolution},
    specifier::Specifier,
    ts_semver::{Version, VersionRange},
};

type ResolveResult = Result<Option<CachedPath>, ResolveError>;

/// Result of an `exports` / `imports` lookup, the tri-state `*resolved` in TypeScript:
///
/// * `Continue(())`: `continueSearching()`, try the next condition, array element or location.
/// * `Break(None)`: `unresolved()`, the target is `null`, stop searching.
/// * `Break(Some(path))`: resolved.
type TargetResult = Result<ControlFlow<Option<CachedPath>>, ResolveError>;

/// `Break` with the resolved path, `Continue` when not found.
fn found(path: Option<CachedPath>) -> ControlFlow<Option<CachedPath>> {
    path.map_or(ControlFlow::Continue(()), |path| ControlFlow::Break(Some(path)))
}

/// Extension categories for DTS resolution, using bitflag pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Extensions(u8);

impl Extensions {
    /// `.d.ts`, `.d.mts`, `.d.cts`
    const DECLARATION: Self = Self(0b0100);
    /// `.js`, `.jsx`, `.mjs`, `.cjs`
    const JAVASCRIPT: Self = Self(0b0010);
    /// `.ts`, `.tsx`, `.mts`, `.cts`
    const TYPESCRIPT: Self = Self(0b0001);

    const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    const fn is_empty(self) -> bool {
        self.0 == 0
    }

    const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    const fn difference(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

impl std::ops::BitAnd for Extensions {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl ResolverImpl {
    /// Resolve a module specifier for TypeScript declaration files.
    ///
    /// Matches `ts.resolveModuleName` with `moduleResolution: "bundler"`.
    ///
    /// `containing_file` is the absolute path of the file containing the import.
    /// `specifier` is the module specifier string.
    ///
    /// The resolver uses the existing `ResolveOptions` for:
    /// - `condition_names` (used for `exports` and `imports` resolution; `"types"` is always added)
    /// - `tsconfig` (for `paths` mapping, `customConditions` and `moduleSuffixes`). A tsconfig
    ///   that is configured applies to every file. With [TsconfigDiscovery::Auto] or
    ///   [TsconfigDiscovery::AutoStrict] it is the tsconfig of `containing_file`, and one
    ///   that does not load is left out.
    /// - `symlinks` (for realpath resolution)
    ///
    /// # Errors
    ///
    /// * See [`ResolveError`]
    pub fn resolve_dts<P: AsRef<Path>>(
        &self,
        containing_file: P,
        specifier: &str,
    ) -> Result<Resolution, ResolveError> {
        let containing_file = containing_file.as_ref();
        let span =
            tracing::debug_span!("resolve_dts", file = ?containing_file, specifier = specifier);
        let _enter = span.enter();
        let result = self.resolve_dts_impl(containing_file, specifier);
        match &result {
            Ok(r) => tracing::debug!(ret = ?r.path),
            Err(err) => tracing::debug!(?err),
        }
        result
    }

    fn resolve_dts_impl(
        &self,
        containing_file: &Path,
        specifier: &str,
    ) -> Result<Resolution, ResolveError> {
        // The tsconfig that is configured, for every file as it has always been here, or else
        // the one that is discovered for the containing file.
        let tsconfig = match &self.options.tsconfig {
            None => None,
            Some(TsconfigDiscovery::Manual(_)) => match self.manual_tsconfig() {
                Ok(tsconfig) => tsconfig,
                Err(err @ ResolveError::TsconfigTraversalLimit(_)) => return Err(err),
                Err(_) => None,
            },
            Some(_) => match self.find_tsconfig(containing_file) {
                Ok(tsconfig) => tsconfig,
                Err(err @ ResolveError::TsconfigTraversalLimit(_)) => return Err(err),
                Err(_) => None,
            },
        };
        let mut ctx = Ctx {
            tsconfig_module_options: tsconfig
                .as_deref()
                .and_then(TsConfig::module_options)
                .cloned(),
            dts_tsconfig: tsconfig,
            ..Ctx::default()
        };

        let containing_dir = containing_file.parent().unwrap_or(containing_file);
        let cached_dir = self.cache.value(containing_dir);

        // Parse query/fragment
        let parsed = Specifier::parse(specifier).map_err(ResolveError::Specifier)?;
        ctx.with_query_fragment(parsed.query, parsed.fragment);
        let specifier = parsed.path();

        self.dts_resolve_specifier(&cached_dir, specifier, &mut ctx)?.map_or_else(
            || Err(ResolveError::NotFound(specifier.to_string())),
            |path| self.dts_finalize(&path, &mut ctx),
        )
    }

    /// Resolve `specifier` from `directory`.
    ///
    /// TS: `resolveNodeLikeWorker`
    fn dts_resolve_specifier(
        &self,
        directory: &CachedPath,
        specifier: &str,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        let extensions =
            Extensions::TYPESCRIPT.union(Extensions::JAVASCRIPT).union(Extensions::DECLARATION);

        // 1. tsconfig paths (non-relative only)
        if !is_path_relative(specifier)
            && !specifier.starts_with('/')
            && let Some(path) = self.dts_resolve_tsconfig_paths(specifier, ctx)?
        {
            return Ok(Some(path));
        }

        // 2. Route by specifier type
        if is_path_relative(specifier) || specifier.starts_with('/') {
            // Relative or absolute
            let candidate = directory.normalize_with(specifier, &self.cache);
            self.dts_resolve_relative(extensions, &candidate, ctx)
        } else if specifier.starts_with('#') {
            // Package imports
            self.dts_resolve_package_imports(extensions, directory, specifier, ctx)
        } else if specifier.contains(':') {
            // URI scheme (node:fs, etc.)
            Ok(None)
        } else {
            // Bare specifier -> node_modules
            let (package_name, rest) = Self::parse_package_specifier(specifier);

            // Try self-referencing first
            if let ControlFlow::Break(path) =
                self.dts_resolve_package_self(extensions, directory, specifier, ctx)?
            {
                return Ok(path);
            }
            self.dts_resolve_node_modules(extensions, specifier, package_name, rest, directory, ctx)
        }
    }

    fn dts_finalize(
        &self,
        cached_path: &CachedPath,
        ctx: &mut Ctx,
    ) -> Result<Resolution, ResolveError> {
        let path = self.load_realpath(cached_path)?;
        let package_json = self.find_package_json_for_a_package(cached_path, ctx)?;
        let module_type = Self::dts_module_type(cached_path);
        Ok(Resolution {
            path,
            query: ctx.query.take(),
            fragment: ctx.fragment.take(),
            package_json,
            module_type,
        })
    }

    fn dts_module_type(cached_path: &CachedPath) -> Option<ModuleType> {
        // Suffixes are ASCII, so matching on the raw `OsStr` bytes is equivalent to matching the
        // UTF-8 string and avoids the validation scan.
        let bytes = cached_path.path().as_os_str().as_encoded_bytes();
        if bytes.ends_with(b".d.mts") || bytes.ends_with(b".mts") {
            Some(ModuleType::Module)
        } else if bytes.ends_with(b".d.cts") || bytes.ends_with(b".cts") {
            Some(ModuleType::CommonJs)
        } else if bytes.ends_with(b".json") {
            Some(ModuleType::Json)
        } else {
            None
        }
    }

    // -------- Core resolution methods --------

    fn dts_resolve_relative(
        &self,
        extensions: Extensions,
        candidate: &CachedPath,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        if let Some(path) = self.dts_resolve_as_file(extensions, candidate, ctx) {
            return Ok(Some(path));
        }
        self.dts_resolve_as_directory(extensions, candidate, ctx)
    }

    /// TS: `loadModuleFromFile`
    fn dts_resolve_as_file(
        &self,
        extensions: Extensions,
        candidate: &CachedPath,
        ctx: &mut Ctx,
    ) -> Option<CachedPath> {
        // Phase 1: Extension replacement (./foo.js -> ./foo.ts)
        if let Some(path) =
            self.dts_resolve_as_file_no_implicit_extensions(extensions, candidate, ctx)
        {
            return Some(path);
        }

        // Phase 2: Extension addition (./foo -> ./foo.ts)
        self.dts_try_extensions(candidate, extensions, "", ctx)
    }

    /// Extension replacement only (./foo.js -> ./foo.ts).
    ///
    /// TS: `loadModuleFromFileNoImplicitExtensions`
    fn dts_resolve_as_file_no_implicit_extensions(
        &self,
        extensions: Extensions,
        candidate: &CachedPath,
        ctx: &mut Ctx,
    ) -> Option<CachedPath> {
        let path_str = candidate.path().to_string_lossy();
        let original_ext = Self::dts_get_known_extension(&path_str)?;
        // Strip the extension to get the extensionless base
        let base_str = &path_str[..path_str.len() - original_ext.len()];
        let base = self.cache.value(Path::new(base_str));
        self.dts_try_extensions(&base, extensions, original_ext, ctx)
    }

    /// Get the known extension from a path, including compound extensions like `.d.ts`.
    fn dts_get_known_extension(path: &str) -> Option<&str> {
        // Check compound extensions first
        for ext in &[".d.ts", ".d.mts", ".d.cts"] {
            if path.ends_with(ext) {
                return Some(ext);
            }
        }
        // Check single extensions
        let dot_pos = path.rfind('.')?;
        let ext = &path[dot_pos..];
        match ext {
            ".ts" | ".tsx" | ".mts" | ".cts" | ".js" | ".jsx" | ".mjs" | ".cjs" | ".json" => {
                Some(ext)
            }
            _ => {
                // Unknown extensions like .vue, .svelte - return them for d.{ext}.ts handling
                if !ext.is_empty() && ext.len() < 10 { Some(ext) } else { None }
            }
        }
    }

    /// TS: `tryAddingExtensions`
    #[expect(
        clippy::too_many_lines,
        reason = "mirrors TypeScript's `tryAddingExtensions` branch by branch"
    )]
    fn dts_try_extensions(
        &self,
        base: &CachedPath,
        extensions: Extensions,
        original_ext: &str,
        ctx: &mut Ctx,
    ) -> Option<CachedPath> {
        match original_ext {
            ".mjs" | ".mts" | ".d.mts" => {
                if extensions.contains(Extensions::TYPESCRIPT)
                    && let Some(p) = self.dts_try_file(base, ".mts", ctx)
                {
                    return Some(p);
                }
                if extensions.contains(Extensions::DECLARATION)
                    && let Some(p) = self.dts_try_file(base, ".d.mts", ctx)
                {
                    return Some(p);
                }
                if extensions.contains(Extensions::JAVASCRIPT)
                    && let Some(p) = self.dts_try_file(base, ".mjs", ctx)
                {
                    return Some(p);
                }
            }
            ".cjs" | ".cts" | ".d.cts" => {
                if extensions.contains(Extensions::TYPESCRIPT)
                    && let Some(p) = self.dts_try_file(base, ".cts", ctx)
                {
                    return Some(p);
                }
                if extensions.contains(Extensions::DECLARATION)
                    && let Some(p) = self.dts_try_file(base, ".d.cts", ctx)
                {
                    return Some(p);
                }
                if extensions.contains(Extensions::JAVASCRIPT)
                    && let Some(p) = self.dts_try_file(base, ".cjs", ctx)
                {
                    return Some(p);
                }
            }
            ".json" => {
                // TS: `case Extension.Json`: `.d.json.ts` first, then the `.json` file itself.
                // https://github.com/microsoft/TypeScript/blob/v6.0.3/src/compiler/moduleNameResolver.ts#L2155-L2158
                if extensions.contains(Extensions::DECLARATION)
                    && let Some(p) = self.dts_try_file(base, ".d.json.ts", ctx)
                {
                    return Some(p);
                }
                // TS only tries `.json` with `Extensions.Json`, which is in the JavaScript pass.
                if extensions.contains(Extensions::JAVASCRIPT)
                    && let Some(p) = self.dts_try_file(base, ".json", ctx)
                {
                    return Some(p);
                }
            }
            ".tsx" | ".jsx" => {
                if extensions.contains(Extensions::TYPESCRIPT) {
                    if let Some(p) = self.dts_try_file(base, ".tsx", ctx) {
                        return Some(p);
                    }
                    if let Some(p) = self.dts_try_file(base, ".ts", ctx) {
                        return Some(p);
                    }
                }
                if extensions.contains(Extensions::DECLARATION)
                    && let Some(p) = self.dts_try_file(base, ".d.ts", ctx)
                {
                    return Some(p);
                }
                if extensions.contains(Extensions::JAVASCRIPT) {
                    if let Some(p) = self.dts_try_file(base, ".jsx", ctx) {
                        return Some(p);
                    }
                    if let Some(p) = self.dts_try_file(base, ".js", ctx) {
                        return Some(p);
                    }
                }
            }
            ".ts" | ".d.ts" | ".js" | "" => {
                if extensions.contains(Extensions::TYPESCRIPT) {
                    if let Some(p) = self.dts_try_file(base, ".ts", ctx) {
                        return Some(p);
                    }
                    if let Some(p) = self.dts_try_file(base, ".tsx", ctx) {
                        return Some(p);
                    }
                }
                if extensions.contains(Extensions::DECLARATION)
                    && let Some(p) = self.dts_try_file(base, ".d.ts", ctx)
                {
                    return Some(p);
                }
                if extensions.contains(Extensions::JAVASCRIPT) {
                    if let Some(p) = self.dts_try_file(base, ".js", ctx) {
                        return Some(p);
                    }
                    if let Some(p) = self.dts_try_file(base, ".jsx", ctx) {
                        return Some(p);
                    }
                }
            }
            // Unknown extensions like ".vue", ".svelte" -> try .d{ext}.ts
            other => {
                if extensions.contains(Extensions::DECLARATION) {
                    let d_ext = format!(".d{other}.ts");
                    if let Some(p) = self.dts_try_file(base, &d_ext, ctx) {
                        return Some(p);
                    }
                }
            }
        }
        None
    }

    fn dts_try_file(&self, base: &CachedPath, ext: &str, ctx: &mut Ctx) -> Option<CachedPath> {
        self.dts_load_file(&base.add_extension(ext, &self.cache), ctx)
    }

    /// The file `candidate`, or with the `moduleSuffixes` of the tsconfig the file that has
    /// one of them in its name.
    ///
    /// TS: `tryFile`
    fn dts_load_file(&self, candidate: &CachedPath, ctx: &mut Ctx) -> Option<CachedPath> {
        if let Some(options) = ctx.module_suffixes() {
            return self
                .module_suffix_candidates(candidate, &options.module_suffixes)
                .find(|candidate| self.is_file(candidate, ctx));
        }
        self.is_file(candidate, ctx).then(|| candidate.clone())
    }

    /// Package entry for directory resolution: `typings`/`types`, falling back to `main`.
    fn dts_package_entry<'a>(
        pkg: &'a PackageJson,
        extensions: Extensions,
        main_fields: &'a [String],
    ) -> Option<&'a str> {
        let mut entry = if extensions.contains(Extensions::DECLARATION) {
            pkg.typings().or_else(|| pkg.types())
        } else {
            None
        };
        if entry.is_none()
            && extensions.intersects(
                Extensions::TYPESCRIPT.union(Extensions::JAVASCRIPT).union(Extensions::DECLARATION),
            )
        {
            entry = pkg.main_fields(main_fields).next();
        }
        entry
    }

    /// TS: `loadNodeModuleFromDirectoryWorker`
    fn dts_resolve_as_directory(
        &self,
        extensions: Extensions,
        candidate: &CachedPath,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        if !self.is_dir(candidate, ctx) {
            return Ok(None);
        }

        let pkg = self.cache.get_package_json(candidate, &self.options, ctx)?;
        let main_fields = ["main".to_string()];

        // Try typesVersions paths
        if let Some(ref pkg) = pkg
            && let Some(version_paths) = self.dts_get_matching_version_paths(pkg)
        {
            let entry = Self::dts_package_entry(pkg, extensions, &main_fields);

            // TS uses getRelativePathFromDirectory to compute the specifier,
            // which strips the "./" prefix from package.json entry values.
            let vp_specifier = entry.map_or("index", |e| e.strip_prefix("./").unwrap_or(e));
            if let Some(path) = self.dts_resolve_via_version_paths(
                extensions,
                vp_specifier,
                candidate,
                &version_paths,
                ctx,
            )? {
                return Ok(Some(path));
            }
        }

        // Determine entry file (types/typings/main)
        if let Some(ref pkg) = pkg
            && let Some(entry_str) = Self::dts_package_entry(pkg, extensions, &main_fields)
        {
            // TS: "Even if extensions is DtsOnly, we can still look up a .ts file
            // as a result of package.json 'types'"
            let expanded = if extensions == Extensions::DECLARATION {
                Extensions::TYPESCRIPT.union(Extensions::DECLARATION)
            } else {
                extensions
            };
            let entry_path = candidate.normalize_with(entry_str, &self.cache);
            if let Some(path) = self.dts_resolve_as_file(expanded, &entry_path, ctx) {
                return Ok(Some(path));
            }
            if self.is_dir(&entry_path, ctx) {
                let index = entry_path.push("index", &self.cache);
                if let Some(path) = self.dts_resolve_as_file(expanded, &index, ctx) {
                    return Ok(Some(path));
                }
            }
        }

        // Fallback: index
        let index = candidate.push("index", &self.cache);
        Ok(self.dts_resolve_as_file(extensions, &index, ctx))
    }

    // -------- node_modules resolution (TWO-PASS) --------

    fn dts_resolve_node_modules(
        &self,
        extensions: Extensions,
        specifier: &str,
        package_name: &str,
        rest: &str,
        directory: &CachedPath,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        let priority_exts = extensions & Extensions::TYPESCRIPT.union(Extensions::DECLARATION);
        let secondary_exts =
            extensions.difference(Extensions::TYPESCRIPT.union(Extensions::DECLARATION));

        // PASS 1: Walk ALL ancestors for TS/DTS + @types
        if !priority_exts.is_empty() {
            for ancestor in
                std::iter::successors(Some(directory.clone()), |cp| cp.parent(&self.cache))
            {
                let nm = ancestor.push("node_modules", &self.cache);
                if !self.is_dir(&nm, ctx) {
                    continue;
                }

                // Try implementation package
                if let ControlFlow::Break(path) =
                    self.dts_resolve_in_node_modules_dir(priority_exts, specifier, &nm, ctx)?
                {
                    return Ok(path);
                }

                // Try @types
                if priority_exts.contains(Extensions::DECLARATION) {
                    let mangled = Self::dts_mangle_scoped_name(package_name);
                    let at_types_dir = nm.push("@types", &self.cache);
                    if self.is_dir(&at_types_dir, ctx) {
                        let at_types_specifier =
                            if rest.is_empty() { mangled } else { format!("{mangled}{rest}") };
                        if let ControlFlow::Break(path) = self.dts_resolve_in_node_modules_dir(
                            Extensions::DECLARATION,
                            &at_types_specifier,
                            &at_types_dir,
                            ctx,
                        )? {
                            return Ok(path);
                        }
                    }
                }
            }
        }

        // PASS 2: Walk ALL ancestors for JS only (no @types)
        if !secondary_exts.is_empty() {
            for ancestor in
                std::iter::successors(Some(directory.clone()), |cp| cp.parent(&self.cache))
            {
                let nm = ancestor.push("node_modules", &self.cache);
                if !self.is_dir(&nm, ctx) {
                    continue;
                }
                if let ControlFlow::Break(path) =
                    self.dts_resolve_in_node_modules_dir(secondary_exts, specifier, &nm, ctx)?
                {
                    return Ok(path);
                }
            }
        }

        Ok(None)
    }

    fn dts_resolve_in_node_modules_dir(
        &self,
        extensions: Extensions,
        specifier: &str,
        nm_dir: &CachedPath,
        ctx: &mut Ctx,
    ) -> TargetResult {
        let (package_name, rest) = Self::parse_package_specifier(specifier);
        let pkg_dir = nm_dir.normalize_with(package_name, &self.cache);

        if !self.is_dir(&pkg_dir, ctx) {
            return Ok(ControlFlow::Continue(()));
        }

        let pkg = self.cache.get_package_json(&pkg_dir, &self.options, ctx)?;

        // PRIORITY 1: exports (blocks everything else when present)
        if let Some(ref pkg) = pkg
            && pkg.exports().is_some()
        {
            let subpath = Self::dot_subpath(rest);
            // exports blocks types/typings/main
            return self.dts_load_module_from_exports(extensions, pkg, &pkg_dir, &subpath, ctx);
        }

        // PRIORITY 2: typesVersions (for subpath imports: rest != "")
        if !rest.is_empty()
            && let Some(ref pkg) = pkg
            && let Some(version_paths) = self.dts_get_matching_version_paths(pkg)
        {
            let rest_without_slash = rest.strip_prefix('/').unwrap_or(rest);
            if let Some(path) = self.dts_resolve_via_version_paths(
                extensions,
                rest_without_slash,
                &pkg_dir,
                &version_paths,
                ctx,
            )? {
                return Ok(ControlFlow::Break(Some(path)));
            }
        }

        // PRIORITY 3: standard file + directory
        if !rest.is_empty() {
            let candidate = nm_dir.normalize_with(specifier, &self.cache);
            if let Some(path) = self.dts_resolve_as_file(extensions, &candidate, ctx) {
                return Ok(ControlFlow::Break(Some(path)));
            }
            if self.is_dir(&candidate, ctx) {
                return self.dts_resolve_as_directory(extensions, &candidate, ctx).map(found);
            }
        }

        self.dts_resolve_as_directory(extensions, &pkg_dir, ctx).map(found)
    }

    // -------- exports / imports --------

    /// TS: `loadModuleFromExports`
    fn dts_load_module_from_exports(
        &self,
        extensions: Extensions,
        pkg: &PackageJson,
        pkg_dir: &CachedPath,
        subpath: &str,
        ctx: &mut Ctx,
    ) -> TargetResult {
        for exports in pkg.exports_fields(&self.options.exports_fields) {
            let result = if subpath == "." {
                let main_export = match exports.kind() {
                    ImportsExportsKind::String | ImportsExportsKind::Array => Some(exports),
                    ImportsExportsKind::Map if exports.keys() == ExportsKeys::Conditions => {
                        Some(exports)
                    }
                    ImportsExportsKind::Map => exports.as_map().and_then(|map| map.get(".")),
                    ImportsExportsKind::Invalid => None,
                };
                match main_export {
                    Some(target) => self.dts_load_module_from_target(
                        extensions, pkg_dir, /* is_imports */ false, &target, "",
                        /* is_pattern */ false, ctx,
                    )?,
                    None => ControlFlow::Continue(()),
                }
            } else if exports.keys() == ExportsKeys::Subpaths
                && let Some(map) = exports.as_map()
            {
                self.dts_load_module_from_exports_or_imports(
                    extensions, subpath, &map, pkg_dir, /* is_imports */ false, ctx,
                )?
            } else {
                ControlFlow::Continue(())
            };
            if result.is_break() {
                return Ok(result);
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    /// TS: `loadModuleFromExportsOrImports`
    fn dts_load_module_from_exports_or_imports(
        &self,
        extensions: Extensions,
        module_name: &str,
        lookup_table: &ImportsExportsMap<'_>,
        scope_dir: &CachedPath,
        is_imports: bool,
        ctx: &mut Ctx,
    ) -> TargetResult {
        let Some((key, target, pattern_match)) =
            Self::imports_exports_match(module_name, lookup_table)
        else {
            return Ok(ControlFlow::Continue(()));
        };
        self.dts_load_module_from_target(
            extensions,
            scope_dir,
            is_imports,
            &target,
            pattern_match.unwrap_or(""),
            key.contains('*'),
            ctx,
        )
    }

    /// Unlike `PACKAGE_TARGET_RESOLVE`, a target is looked up on disk with `extensions`,
    /// and the next condition or array element is tried when it does not resolve.
    ///
    /// TS: `loadModuleFromTargetExportOrImport`
    fn dts_load_module_from_target(
        &self,
        extensions: Extensions,
        scope_dir: &CachedPath,
        is_imports: bool,
        target: &ImportsExportsEntry<'_>,
        subpath: &str,
        is_pattern: bool,
        ctx: &mut Ctx,
    ) -> TargetResult {
        if let Some(target) = target.as_string() {
            if !is_pattern && !subpath.is_empty() && !target.ends_with('/') {
                return Ok(ControlFlow::Continue(()));
            }
            let target_path = if is_pattern {
                Cow::Owned(target.replace('*', subpath))
            } else if subpath.is_empty() {
                Cow::Borrowed(target)
            } else {
                Cow::Owned(format!("{target}{subpath}"))
            };
            if !target.starts_with("./") {
                if is_imports
                    && !target.starts_with("../")
                    && !Path::new(target).has_root()
                    // `#` would look up `imports` again and may never terminate.
                    && !target_path.starts_with('#')
                {
                    // Resolve as a module name from the package directory.
                    // Like TS, errors are not found, so the next condition or array element is tried.
                    let resolved = self.dts_resolve_specifier(scope_dir, &target_path, ctx);
                    return Ok(found(resolved.ok().flatten()));
                }
                return Ok(ControlFlow::Continue(()));
            }
            if Path::new(target_path.as_ref()).is_invalid_exports_target() {
                return Ok(ControlFlow::Continue(()));
            }
            let candidate = scope_dir.normalize_with(target_path.as_ref(), &self.cache);
            return Ok(found(
                self.dts_load_file_from_package_json_field(extensions, &candidate, ctx),
            ));
        }
        if let Some(map) = target.as_map() {
            for (condition, target) in map.iter() {
                if self.dts_condition_matches(condition, ctx) {
                    let result = self.dts_load_module_from_target(
                        extensions, scope_dir, is_imports, &target, subpath, is_pattern, ctx,
                    )?;
                    if result.is_break() {
                        return Ok(result);
                    }
                }
            }
            return Ok(ControlFlow::Continue(()));
        }
        if let Some(targets) = target.as_array() {
            for target in targets.iter() {
                let result = self.dts_load_module_from_target(
                    extensions, scope_dir, is_imports, &target, subpath, is_pattern, ctx,
                )?;
                if result.is_break() {
                    return Ok(result);
                }
            }
            return Ok(ControlFlow::Continue(()));
        }
        if target.is_null() {
            return Ok(ControlFlow::Break(None));
        }
        Ok(ControlFlow::Continue(()))
    }

    /// A TypeScript or declaration file is used as is, other files go through
    /// extension replacement (`./foo.js` -> `./foo.d.ts`), without adding extensions.
    ///
    /// TS: `loadFileNameFromPackageJSONField`
    fn dts_load_file_from_package_json_field(
        &self,
        extensions: Extensions,
        candidate: &CachedPath,
        ctx: &mut Ctx,
    ) -> Option<CachedPath> {
        let file_name = candidate.path().file_name()?.as_encoded_bytes();
        let is_declaration = Self::dts_is_declaration_file(file_name);
        let is_typescript = !is_declaration
            && [".ts", ".tsx", ".mts", ".cts"]
                .iter()
                .any(|ext| file_name.ends_with(ext.as_bytes()));
        if (extensions.contains(Extensions::TYPESCRIPT) && is_typescript)
            || (extensions.contains(Extensions::DECLARATION) && is_declaration)
        {
            return self.dts_load_file(candidate, ctx);
        }
        self.dts_resolve_as_file_no_implicit_extensions(extensions, candidate, ctx)
    }

    /// `.d.ts`, `.d.mts`, `.d.cts`, or `.d.{ext}.ts` such as `.d.json.ts`.
    ///
    /// TS: `IsDeclarationFileName`
    fn dts_is_declaration_file(file_name: &[u8]) -> bool {
        file_name.ends_with(b".d.mts")
            || file_name.ends_with(b".d.cts")
            || (file_name.ends_with(b".ts") && memchr::memmem::find(file_name, b".d.").is_some())
    }

    // -------- @types name mangling --------

    pub(crate) fn dts_mangle_scoped_name(name: &str) -> String {
        name.strip_prefix('@').map_or_else(|| name.to_string(), |rest| rest.replacen('/', "__", 1))
    }

    // -------- typesVersions --------

    /// The TypeScript version to match version ranges against.
    /// `None` for [`TypesVersions::Ignore`] or an invalid version, so no range matches.
    fn dts_typescript_version(&self) -> Option<Version> {
        match &self.options.types_versions {
            TypesVersions::Latest => Some(Version::LATEST),
            TypesVersions::Version(version) => Version::parse(version),
            TypesVersions::Ignore => None,
        }
    }

    /// Whether the condition `key` in `exports` / `imports` matches.
    /// Like TypeScript, `types` is always a condition, and the `customConditions` of the
    /// tsconfig are conditions too.
    ///
    /// TS: `conditionMatches`
    fn dts_condition_matches(&self, key: &str, ctx: &Ctx) -> bool {
        key == "default"
            || key == "types"
            || self.options.condition_names.iter().any(|condition| condition == key)
            || ctx.is_custom_condition(key)
            || self.is_versioned_types_key(key)
    }

    /// Whether `key` is a versioned types condition such as `types@>=5.2` in `exports` /
    /// `imports` that matches `conditions` and the TypeScript version from
    /// [`ResolveOptions::types_versions`](crate::ResolveOptions::types_versions).
    pub(crate) fn is_applicable_versioned_types_key(
        &self,
        conditions: &[String],
        key: &str,
    ) -> bool {
        conditions.iter().any(|condition| condition == "types") && self.is_versioned_types_key(key)
    }

    /// Whether `key` is a versioned types condition such as `types@>=5.2` that matches the
    /// TypeScript version from [`ResolveOptions::types_versions`](crate::ResolveOptions::types_versions).
    ///
    /// TS: `isApplicableVersionedTypesKey`
    fn is_versioned_types_key(&self, key: &str) -> bool {
        let Some(range) = key.strip_prefix("types@") else { return false };
        let Some(version) = self.dts_typescript_version() else { return false };
        VersionRange::parse(range).is_some_and(|range| range.test(&version))
    }

    /// Get the path mappings of the `typesVersions` entry selected by
    /// [`ResolveOptions::types_versions`](crate::ResolveOptions::types_versions).
    ///
    /// TS: `getPackageJsonTypesVersionsPaths`
    fn dts_get_matching_version_paths(
        &self,
        pkg: &PackageJson,
    ) -> Option<Vec<(String, Vec<String>)>> {
        let types_versions = pkg.types_versions()?;
        let version = self.dts_typescript_version()?;

        // TypeScript picks the first entry whose range matches, skipping invalid ranges.
        let (_, paths_value) = types_versions.iter().find(|(version_range, _)| {
            VersionRange::parse(version_range).is_some_and(|range| range.test(&version))
        })?;
        Self::dts_version_paths(&paths_value)
    }

    fn dts_version_paths(paths_value: &ImportsExportsEntry) -> Option<Vec<(String, Vec<String>)>> {
        let map = paths_value.as_map()?;
        let mut result = Vec::new();
        for (pattern, targets_entry) in map.iter() {
            let targets: Vec<String> = if let Some(arr) = targets_entry.as_array() {
                arr.iter().filter_map(|v| v.as_string().map(String::from)).collect()
            } else if let Some(s) = targets_entry.as_string() {
                vec![s.to_string()]
            } else {
                continue;
            };
            result.push((pattern.to_string(), targets));
        }
        (!result.is_empty()).then_some(result)
    }

    /// Resolve a specifier against typesVersions path mappings.
    fn dts_resolve_via_version_paths(
        &self,
        extensions: Extensions,
        specifier: &str,
        base_dir: &CachedPath,
        version_paths: &[(String, Vec<String>)],
        ctx: &mut Ctx,
    ) -> ResolveResult {
        for (pattern, targets) in version_paths {
            if let Some(matched) = Self::dts_match_pattern(pattern, specifier) {
                for target in targets {
                    let resolved_target = target.replace('*', &matched);
                    let candidate = base_dir.normalize_with(&resolved_target, &self.cache);
                    if let Some(path) = self.dts_resolve_as_file(extensions, &candidate, ctx) {
                        return Ok(Some(path));
                    }
                    if self.is_dir(&candidate, ctx)
                        && let Some(path) =
                            self.dts_resolve_as_directory(extensions, &candidate, ctx)?
                    {
                        return Ok(Some(path));
                    }
                }
            }
        }
        Ok(None)
    }

    /// Match a specifier against a pattern with optional `*` wildcard.
    fn dts_match_pattern<'a>(pattern: &str, specifier: &'a str) -> Option<Cow<'a, str>> {
        if let Some((prefix, suffix)) = pattern.split_once('*') {
            if specifier.starts_with(prefix)
                && (suffix.is_empty() || specifier.ends_with(suffix))
                && specifier.len() >= prefix.len() + suffix.len()
            {
                let matched = &specifier[prefix.len()..specifier.len() - suffix.len()];
                Some(Cow::Borrowed(matched))
            } else {
                None
            }
        } else if pattern == specifier {
            Some(Cow::Borrowed(""))
        } else {
            None
        }
    }

    // -------- tsconfig paths --------

    fn dts_resolve_tsconfig_paths(&self, specifier: &str, ctx: &mut Ctx) -> ResolveResult {
        let Some(tsconfig) = ctx.dts_tsconfig.clone() else {
            // A configured tsconfig that does not load is an error here, where it is needed.
            // One that is discovered is not: before tsconfigs were discovered for
            // `resolve_dts`, a tsconfig that does not load did not get in its way.
            self.manual_tsconfig()?;
            return Ok(None);
        };

        // Resolve path aliases
        let paths = tsconfig.resolve_path_alias(specifier);
        let extensions =
            Extensions::TYPESCRIPT.union(Extensions::DECLARATION).union(Extensions::JAVASCRIPT);
        for path in paths {
            let resolved_path = self.cache.value(&path);
            if let Some(result) = self.dts_resolve_relative(extensions, &resolved_path, ctx)? {
                return Ok(Some(result));
            }
        }

        // Try baseUrl
        if let Some(path) = tsconfig.resolve_base_url(specifier) {
            let resolved_path = self.cache.value(&path);
            if let Some(result) = self.dts_resolve_relative(extensions, &resolved_path, ctx)? {
                return Ok(Some(result));
            }
        }

        Ok(None)
    }

    // -------- Package imports (#) --------

    /// TS: `loadModuleFromImports`
    fn dts_resolve_package_imports(
        &self,
        extensions: Extensions,
        directory: &CachedPath,
        specifier: &str,
        ctx: &mut Ctx,
    ) -> ResolveResult {
        if specifier == "#" {
            return Ok(None);
        }
        let Some(pkg) = self.cache.find_package_json(directory, &self.options, ctx)? else {
            return Ok(None);
        };
        let pkg_dir = self.cache.value(pkg.directory());
        for imports in pkg.imports_fields(&self.options.imports_fields) {
            if let ControlFlow::Break(path) = self.dts_load_module_from_exports_or_imports(
                extensions, specifier, &imports, &pkg_dir, /* is_imports */ true, ctx,
            )? {
                return Ok(path);
            }
        }
        Ok(None)
    }

    // -------- Package self --------

    /// TS: `loadModuleFromSelfNameReference`
    fn dts_resolve_package_self(
        &self,
        extensions: Extensions,
        directory: &CachedPath,
        specifier: &str,
        ctx: &mut Ctx,
    ) -> TargetResult {
        let Some(pkg) = self.cache.find_package_json(directory, &self.options, ctx)? else {
            return Ok(ControlFlow::Continue(()));
        };
        let Some(subpath) = pkg.name().and_then(|name| Self::strip_package_name(specifier, name))
        else {
            return Ok(ControlFlow::Continue(()));
        };
        let subpath = Self::dot_subpath(subpath);
        let pkg_dir = self.cache.value(pkg.path().parent().unwrap());
        // Two passes like `dts_resolve_node_modules`: TS/DTS first, then JS.
        let priority_exts = extensions & Extensions::TYPESCRIPT.union(Extensions::DECLARATION);
        let secondary_exts =
            extensions.difference(Extensions::TYPESCRIPT.union(Extensions::DECLARATION));
        for extensions in [priority_exts, secondary_exts] {
            let result =
                self.dts_load_module_from_exports(extensions, &pkg, &pkg_dir, &subpath, ctx)?;
            if result.is_break() {
                return Ok(result);
            }
        }
        Ok(ControlFlow::Continue(()))
    }
}

#[cfg(test)]
impl<Fs> crate::ResolverGeneric<Fs> {
    /// Thin forwarder kept on the generic shell so existing
    /// `ResolverGeneric::<Fs>::dts_mangle_scoped_name(..)` associated-function call sites keep
    /// resolving (inherent associated functions are not reachable through `Deref`). The actual
    /// (non-generic) implementation lives in `impl ResolverImpl`.
    pub(crate) fn dts_mangle_scoped_name(name: &str) -> String {
        ResolverImpl::dts_mangle_scoped_name(name)
    }
}
