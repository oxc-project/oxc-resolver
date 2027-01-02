use std::{
    borrow::Cow,
    cfg_select,
    collections::HashSet as StdHashSet,
    hash::{BuildHasherDefault, Hash, Hasher},
    io,
    num::NonZeroU8,
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::{AtomicU8, Ordering},
    },
};

use dashmap::{DashMap, mapref::entry::Entry};
#[cfg(feature = "yarn_pnp")]
use once_cell::sync::OnceCell;
use rustc_hash::FxHasher;

use super::{
    cached_choice::ResolverId,
    cached_path::{CachedPath, CachedPathImpl},
    hasher::IdentityHasher,
    thread_local::SCRATCH_PATH,
};
use crate::{
    FileMetadata, FileSystem, PackageJson, ResolveError, ResolveOptions, TsConfig,
    context::ResolveContext as Ctx,
    package_map::PackageMapCache,
    path::{self, PathUtil},
    tsconfig::{BuiltPathsCache, TsconfigCacheable},
};

/// Cache implementation used for caching filesystem access.
pub struct Cache {
    pub(crate) fs: Arc<dyn FileSystem>,
    pub(crate) paths: DashMap<CachedPath, (), BuildHasherDefault<IdentityHasher>>,
    /// Cache for raw/unbuilt tsconfigs (used when extending).
    pub(crate) tsconfigs_raw: DashMap<PathBuf, Arc<TsConfig>, BuildHasherDefault<FxHasher>>,
    /// Cache for built/resolved tsconfigs (used for resolution).
    pub(crate) tsconfigs_built: DashMap<PathBuf, Arc<TsConfig>, BuildHasherDefault<FxHasher>>,
    /// Built `compilerOptions.paths`, shared between the tsconfigs inheriting the same `paths`.
    pub(crate) tsconfig_paths_built: BuiltPathsCache,
    #[cfg(feature = "yarn_pnp")]
    pub(crate) yarn_pnp_manifest: OnceCell<pnp::Manifest>,
    pub(crate) package_map: Box<PackageMapCache>,
    /// How many resolvers were given a [ResolverId].
    resolver_ids: AtomicU8,
}

impl Cache {
    pub fn clear(&self) {
        self.paths.clear();
        self.tsconfigs_raw.clear();
        self.tsconfigs_built.clear();
        self.tsconfig_paths_built.clear();
        self.package_map.clear();
    }

    /// The underlying filesystem as a trait object.
    #[inline]
    fn fs(&self) -> &dyn FileSystem {
        &*self.fs
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "shard selection needs only the low bits of the hash"
    )]
    pub(crate) fn value(&self, path: &Path) -> CachedPath {
        // `Path::hash` is slow: https://doc.rust-lang.org/std/path/struct.Path.html#impl-Hash-for-Path
        // `path.as_os_str()` hash is not stable because we may joined a path like `foo/bar` and `foo\\bar` on windows.
        let hash = {
            let mut hasher = FxHasher::default();
            path.as_os_str().hash(&mut hasher);
            hasher.finish()
        };
        // Look up by the memoized `hash`. `IdentityHasher` only accepts a single `write_u64`, so the
        // set can't be probed by a borrowed `&Path` through dashmap's `Borrow`-based `get`; instead
        // read the shard directly (raw-api) with the precomputed hash and an `OsStr` equality. This
        // mirrors the `Equivalent` lookup the original `papaya` set used, and keeps it zero-alloc.
        {
            let shard = self.paths.shards()[self.paths.determine_shard(hash as usize)].read();
            if let Some((cached, _)) =
                shard.get(hash, |(k, _)| k.path().as_os_str() == path.as_os_str())
            {
                return cached.clone();
            }
        }
        let parent = path::parent(path).map(|p| self.value(p));
        let is_node_modules = path::file_name(path).is_some_and(|name| name == "node_modules");
        let inside_node_modules =
            is_node_modules || parent.as_ref().is_some_and(|parent| parent.inside_node_modules);
        let parent_weak = parent.as_ref().map(|p| Arc::downgrade(&p.0));
        let cached_path = CachedPath(Arc::new(CachedPathImpl::new(
            hash,
            path.to_path_buf().into_boxed_path(),
            is_node_modules,
            inside_node_modules,
            parent_weak,
        )));
        // The shard guard above is dropped before the parent recursion, so a concurrent call may
        // have inserted this same path in the meantime. Dedup via the entry API so every path keeps
        // a single shared `Arc`, which the `canonicalized` / `node_modules` weak-pointer caches rely
        // on for identity.
        match self.paths.entry(cached_path.clone()) {
            Entry::Occupied(occupied) => occupied.key().clone(),
            Entry::Vacant(vacant) => {
                vacant.insert(());
                cached_path
            }
        }
    }

    pub(crate) fn canonicalize(&self, path: &CachedPath) -> Result<PathBuf, ResolveError> {
        let cached_path = self.canonicalize_impl(path)?;
        let path = cached_path.to_path_buf();
        cfg_select! {
            target_os = "windows" => crate::windows::strip_windows_prefix(path),
            _ => Ok(path),
        }
    }

    pub(crate) fn is_file(&self, path: &CachedPath, symlinks: bool, ctx: &mut Ctx) -> bool {
        if self.followed_metadata(path, symlinks).is_some_and(FileMetadata::is_file) {
            ctx.add_file_dependency(path.path());
            true
        } else {
            ctx.add_missing_dependency(path.path());
            false
        }
    }

    pub(crate) fn is_dir(&self, path: &CachedPath, symlinks: bool, ctx: &mut Ctx) -> bool {
        self.followed_metadata(path, symlinks).map_or_else(
            || {
                ctx.add_missing_dependency(path.path());
                false
            },
            FileMetadata::is_dir,
        )
    }

    /// `stat`-equivalent metadata (symlinks followed) for `path`, cached in the `followed` slot.
    ///
    /// For a non-symlink the cached `lstat` already answers this, so no extra syscall is issued.
    /// For a symlink with `symlinks` enabled, reuse canonicalization — which the resolver performs
    /// anyway for the final resolved path — and read the canonical target's already-cached `lstat`,
    /// avoiding a standalone `stat` of the symlink.
    ///
    /// Falls back to a direct `stat` when symlinks are disabled, when canonicalization fails, or
    /// when the canonical target has no metadata. The last case keeps the optimization purely
    /// additive: a custom [`FileSystem`] whose `canonicalize` and `metadata` disagree still gets
    /// the same answer `stat` gave before.
    fn followed_metadata(&self, path: &CachedPath, symlinks: bool) -> Option<FileMetadata> {
        path.meta.followed_or_init(|| match path.link_metadata(self.fs()) {
            Some(meta) if meta.is_symlink() => {
                let followed = if symlinks {
                    self.canonicalize_impl(path)
                        .ok()
                        .and_then(|c| c.link_metadata(self.fs()))
                        // Still a symlink: canonicalization kept a link it cannot follow
                        // (see `canonicalize_with_visited`), so let the OS follow it below.
                        .filter(|meta| !meta.is_symlink())
                } else {
                    None
                };
                followed.or_else(|| self.fs.metadata(path.path()).ok())
            }
            // A non-symlink's `lstat` already is its `stat`; `None` stays `None`.
            other => other,
        })
    }

    /// Get package.json of a path of `path`.
    ///
    /// # Errors
    ///
    /// * [ResolveError::Json]
    pub(crate) fn get_package_json(
        &self,
        path: &CachedPath,
        options: &ResolveOptions,
        ctx: &mut Ctx,
    ) -> Result<Option<Arc<PackageJson>>, ResolveError> {
        self.find_package_json(path, options, ctx).map(|option_package_json| {
            option_package_json.filter(|package_json| {
                package_json
                    .path()
                    .parent()
                    .is_some_and(|p| p.as_os_str() == path.path().as_os_str())
            })
        })
    }

    /// Find package.json of a path by traversing parent directories.
    ///
    /// # Errors
    ///
    /// * [ResolveError::Json]
    pub(crate) fn find_package_json(
        &self,
        path: &CachedPath,
        options: &ResolveOptions,
        ctx: &mut Ctx,
    ) -> Result<Option<Arc<PackageJson>>, ResolveError> {
        // Go up directories when the querying path is not a directory
        let mut directory: Option<CachedPath> = None;
        loop {
            let path = directory.as_ref().unwrap_or(path);
            if self.is_dir(path, options.symlinks, ctx) {
                return self.find_package_json_impl(path, options, ctx);
            }
            let Some(parent) = path.parent(self) else {
                return self.find_package_json_impl(path, options, ctx);
            };
            directory = Some(parent);
        }
    }

    /// Find package.json of a path by traversing parent directories.
    ///
    /// # Errors
    ///
    /// * [ResolveError::Json]
    fn find_package_json_impl(
        &self,
        path: &CachedPath,
        options: &ResolveOptions,
        ctx: &mut Ctx,
    ) -> Result<Option<Arc<PackageJson>>, ResolveError> {
        // Change to `std::sync::OnceLock::get_or_try_init` when it is stable.
        path.directory()
            .package_json
            .get_or_try_init(|| {
                // Most directories have no `package.json`, so the path to look at is not
                // allocated for each of them. The file system gets it out of its cell, as it may
                // be one that resolves something itself.
                let mut scratch_path = SCRATCH_PATH.take();
                scratch_path.clear();
                scratch_path.push(&path.path);
                scratch_path.push("package.json");
                let Ok(package_json_bytes) = self.fs.read(&scratch_path) else {
                    ctx.add_missing_dependency(&scratch_path);
                    SCRATCH_PATH.set(scratch_path);
                    return path.parent(self).map_or(Ok(None), |parent| {
                        self.find_package_json_impl(&parent, options, ctx)
                    });
                };
                let package_json_path = scratch_path.as_path().to_path_buf();
                SCRATCH_PATH.set(scratch_path);
                let real_path = if options.symlinks {
                    cfg_select! {
                        target_os = "windows" => self.canonicalize(path)?.join("package.json"),
                        _ => self.canonicalize_impl(path)?.path().join("package.json"),
                    }
                } else {
                    package_json_path.clone()
                };
                // Move `package_json_path` into `parse` instead of cloning it: the parsed
                // `PackageJson` stores the path verbatim (`package_json.path()`), and on error
                // `JSONError.path` carries the same path, so the file-dependency record reads it
                // back without a second allocation.
                // https://github.com/webpack/enhanced-resolve/blob/58464fc7cb56673c9aa849e68e6300239601e615/lib/DescriptionFileUtils.js#L68-L82
                match PackageJson::parse(
                    self.fs(),
                    package_json_path,
                    real_path,
                    package_json_bytes,
                ) {
                    Ok(package_json) => {
                        ctx.add_file_dependency(package_json.path());
                        Ok(Some(Arc::new(package_json)))
                    }
                    Err(error) => {
                        if let Some(deps) = &mut ctx.file_dependencies {
                            deps.push(error.path.clone());
                        }
                        Err(ResolveError::Json(error))
                    }
                }
            })
            .cloned()
    }

    /// Returns the tsconfig at `path`, loading it when it is not cached.
    ///
    /// `callback` completes a freshly parsed tsconfig with what it `extends` and references.
    /// It returns where the result may be cached: a tsconfig loaded with a circular `extends`
    /// cut short depends on where the load started, so it is handed back uncached.
    pub(crate) fn get_tsconfig<
        F: FnOnce(&mut TsConfig) -> Result<TsconfigCacheable, ResolveError>,
    >(
        &self,
        root: bool,
        path: &Path,
        callback: F,
    ) -> Result<Arc<TsConfig>, ResolveError> {
        if let Some(tsconfig) = self.cached_tsconfig(root, path) {
            return Ok(tsconfig);
        }
        // A tsconfig is cached under the path of its file, so it is loaded once whether it is
        // asked for as `./project`, `./project/tsconfig` or `./project/tsconfig.json`.
        let tsconfig_path = self.tsconfig_file_path(path);
        if *tsconfig_path != *path
            && let Some(tsconfig) = self.cached_tsconfig(root, &tsconfig_path)
        {
            return Ok(tsconfig);
        }

        // Not in any cache, parse from file.
        let tsconfig_string = self.fs.read_to_string(&tsconfig_path).map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                ResolveError::TsconfigNotFound(path.to_path_buf())
            } else {
                ResolveError::TsconfigLoadFailed {
                    path: tsconfig_path.to_path_buf(),
                    source: Box::new(ResolveError::from(err)),
                }
            }
        })?;
        let canonical_path = self
            .canonicalize(&self.value(&tsconfig_path))
            .unwrap_or_else(|_| tsconfig_path.to_path_buf());
        let mut tsconfig = TsConfig::parse(root, &tsconfig_path, &canonical_path, tsconfig_string)
            .map_err(|error| ResolveError::TsconfigLoadFailed {
                path: tsconfig_path.to_path_buf(),
                source: Box::new(ResolveError::from_serde_json_error(
                    tsconfig_path.to_path_buf(),
                    &error,
                )),
            })?;

        // Run callback (extends/references processing)
        let cacheable = callback(&mut tsconfig)?;

        // Cache raw version (callback applied, not built)
        tsconfig.set_should_build(false);
        // The raw version is what other tsconfigs extend.
        let cache_raw = cacheable == TsconfigCacheable::Yes;
        if root {
            if cache_raw {
                self.tsconfigs_raw.insert(tsconfig_path.to_path_buf(), Arc::new(tsconfig.clone()));
            }
            // Build and cache built version
            tsconfig.set_should_build(true);
            let tsconfig = Arc::new(tsconfig.build(&self.tsconfig_paths_built));
            // The built version is only handed to a load that starts from this tsconfig.
            if cacheable != TsconfigCacheable::No {
                self.tsconfigs_built.insert(tsconfig_path.into_owned(), Arc::clone(&tsconfig));
            }
            Ok(tsconfig)
        } else {
            // Return unbuilt version
            let tsconfig = Arc::new(tsconfig);
            if cache_raw {
                self.tsconfigs_raw.insert(tsconfig_path.into_owned(), Arc::clone(&tsconfig));
            }
            Ok(tsconfig)
        }
    }

    /// The tsconfig cached under `path`: built for `root`, with only its `extends` applied
    /// otherwise.
    fn cached_tsconfig(&self, root: bool, path: &Path) -> Option<Arc<TsConfig>> {
        let tsconfigs = if root { &self.tsconfigs_built } else { &self.tsconfigs_raw };
        tsconfigs.get(path).map(|tsconfig| Arc::clone(tsconfig.value()))
    }

    /// The tsconfig file that `path` names: `path` itself when it is a file, the
    /// `tsconfig.json` in it when it is a directory, and otherwise `path` with `.json` appended.
    ///
    /// The path is only extended, never resolved through symlinks: a tsconfig keeps the path
    /// it was reached by.
    pub(crate) fn tsconfig_file_path<'a>(&self, path: &'a Path) -> Cow<'a, Path> {
        // Classify file/dir via the cached `lstat` (which canonicalizing the tsconfig reuses)
        // instead of a standalone `stat`. For a regular file/dir the two agree; only follow the
        // link with a `stat` when `path` is actually a symlink, preserving the symlink-following
        // classification while saving one metadata syscall per tsconfig in the common case.
        let meta = match self.value(path).link_metadata(self.fs()) {
            Some(m) if m.is_symlink() => self.fs.metadata(path).ok(),
            other => other,
        };
        if meta.is_some_and(|m| m.is_file) {
            Cow::Borrowed(path)
        } else if meta.is_some_and(|m| m.is_dir) {
            Cow::Owned(path.join("tsconfig.json"))
        } else {
            let mut os_string = path.to_path_buf().into_os_string();
            os_string.push(".json");
            Cow::Owned(PathBuf::from(os_string))
        }
    }

    #[cfg(feature = "yarn_pnp")]
    pub(crate) fn get_yarn_pnp_manifest(
        &self,
        cwd: Option<&Path>,
    ) -> Result<&pnp::Manifest, ResolveError> {
        self.yarn_pnp_manifest.get_or_try_init(|| {
            let cwd = match cwd {
                Some(path) => Cow::Borrowed(path),
                None => match std::env::current_dir() {
                    Ok(path) => Cow::Owned(path),
                    Err(err) => return Err(ResolveError::from(err)),
                },
            };
            let manifest = match pnp::find_pnp_manifest(&cwd) {
                Ok(manifest) => match manifest {
                    Some(manifest) => manifest,
                    None => {
                        return Err(ResolveError::FailedToFindYarnPnpManifest(cwd.to_path_buf()));
                    }
                },
                Err(err) => return Err(ResolveError::YarnPnpError(err)),
            };
            Ok(manifest)
        })
    }
}

impl Cache {
    pub fn new(fs: Arc<dyn FileSystem>) -> Self {
        Self {
            fs,
            paths: DashMap::with_hasher(BuildHasherDefault::default()),
            tsconfigs_raw: DashMap::with_hasher(BuildHasherDefault::default()),
            tsconfigs_built: DashMap::with_hasher(BuildHasherDefault::default()),
            tsconfig_paths_built: BuiltPathsCache::default(),
            #[cfg(feature = "yarn_pnp")]
            yarn_pnp_manifest: OnceCell::new(),
            package_map: Box::default(),
            resolver_ids: AtomicU8::new(0),
        }
    }

    /// An id for a resolver that uses this cache. `None` when there are no more of them.
    pub(crate) fn resolver_id(&self) -> Option<ResolverId> {
        let next = |id: u8| id.checked_add(1);
        let last = self.resolver_ids.try_update(Ordering::Relaxed, Ordering::Relaxed, next).ok()?;
        next(last).and_then(NonZeroU8::new).map(ResolverId)
    }

    /// Returns the canonical path, resolving all symbolic links.
    ///
    /// <https://github.com/parcel-bundler/parcel/blob/4d27ec8b8bd1792f536811fef86e74a31fa0e704/crates/parcel-resolver/src/cache.rs#L232>
    pub(crate) fn canonicalize_impl(&self, path: &CachedPath) -> Result<CachedPath, ResolveError> {
        // Each canonicalization chain gets its own set of the links it is following, for
        // circular symlink detection. It stays empty, and unallocated, without links.
        let mut visited = StdHashSet::with_hasher(BuildHasherDefault::<IdentityHasher>::default());

        // canonicalize_with_visited now handles caching at every recursion level
        self.canonicalize_with_visited(path, &mut visited).or_else(|err| {
            // Fallback: if canonicalization fails and path's cache was cleared,
            // try direct FS canonicalize without caching the result
            self.fs
                .canonicalize(path.path())
                .map(|canonical| self.value(&canonical))
                .map_err(|_| err)
        })
    }

    /// Internal helper for canonicalization with circular symlink detection.
    fn canonicalize_with_visited(
        &self,
        path: &CachedPath,
        visited: &mut StdHashSet<u64, BuildHasherDefault<IdentityHasher>>,
    ) -> Result<CachedPath, ResolveError> {
        // Check cache first - if this path was already canonicalized, return the cached result.
        // The upgrade only fails when the cache was cleared after the result was stored, which
        // dropped the canonical entry: compute it again below.
        if let Some(canonical) = path.canonicalized.get().and_then(Weak::upgrade) {
            return Ok(CachedPath(canonical));
        }

        let res = path.parent(self).map_or_else(
            || Ok(path.normalize_root(self)),
            |parent| {
                let parent_canonical = self.canonicalize_with_visited(&parent, visited)?;
                // When no ancestor is a symlink — the common case — the parent
                // canonicalizes to itself, so `parent_canonical` is `parent`'s own interned
                // Arc and the rebuild below would just re-derive `path`'s existing key.
                // Skip it (the scratch-buffer copy, hash, and shard probe)
                // and return this entry directly. That is only sound when the key is
                // spelled exactly `<parent><MAIN_SEPARATOR><file_name>`: spellings the
                // rebuild would fold — `.`/`..` tails, trailing or doubled separators, a
                // `/` joint on Windows — fail the shape check and rebuild as before. The
                // byte before the joint must be a non-separator because a root parent
                // already ends with the separator (the rebuild appends none), so with
                // `//x` or `C:\\x` the `+ 1` would count the doubled separator itself.
                // Wasm always rebuilds: component normalization trims uvwasi's trailing
                // NULs, which reuse would keep.
                let path_bytes = path.path().as_os_str().as_encoded_bytes();
                let parent_len = parent.path().as_os_str().len();
                let normalized = if cfg!(not(target_family = "wasm"))
                    && Arc::ptr_eq(&parent_canonical.0, &parent.0)
                    && path::file_name(path.path()).is_some_and(|name| {
                        parent_len + 1 + name.len() == path_bytes.len()
                            && path_bytes[parent_len] == std::path::MAIN_SEPARATOR as u8
                            && path_bytes[parent_len - 1] != std::path::MAIN_SEPARATOR as u8
                    }) {
                    path.clone()
                } else {
                    // The tail of `path` below `parent` is its file name whenever it has one,
                    // which saves `strip_prefix` walking the components of both paths.
                    let tail = path::file_name(path.path()).map_or_else(
                        || path.path().strip_prefix(parent.path()).unwrap(),
                        Path::new,
                    );
                    parent_canonical.normalize_with(tail, self)
                };

                if path.link_metadata(self.fs()).is_some_and(|m| m.is_symlink) {
                    // A circular chain of links comes back to a link that is being followed.
                    // Only links are tracked: any other path leads to its parent alone, which
                    // ends at the root, so a chain without an end follows some link twice.
                    if !visited.insert(path.hash) {
                        return Err(
                            io::Error::new(io::ErrorKind::NotFound, "Circular symlink").into()
                        );
                    }
                    let followed = match self.fs.read_link(normalized.path()) {
                        Ok(link) => {
                            if link.is_absolute() {
                                Some(self.canonicalize_with_visited(
                                    &self.value(&link.normalize()),
                                    visited,
                                ))
                            } else if let Some(dir) = normalized.parent(self) {
                                // Symlink is relative `../../foo.js`, use the path directory
                                // to resolve this symlink.
                                Some(self.canonicalize_with_visited(
                                    &dir.normalize_with(&link, self),
                                    visited,
                                ))
                            } else {
                                debug_assert!(
                                    false,
                                    "Failed to get path parent for {}.",
                                    normalized.path().display()
                                );
                                None
                            }
                        }
                        // The target has no path Node.js can consume, e.g. a Windows volume
                        // mount point (`\\?\Volume{GUID}\`) such as a Dev Drive mounted into a
                        // folder. Keep the link as an ordinary path component instead of
                        // following it, as documented on `ResolveOptions::symlinks`.
                        Err(ResolveError::PathNotSupported(_)) => None,
                        Err(err) => Some(Err(err)),
                    };
                    visited.remove(&path.hash);
                    if let Some(followed) = followed {
                        return followed;
                    }
                }

                Ok(normalized)
            },
        )?;

        // Cache the result at every level of the recursion, so that the canonical path of a
        // directory is reused for everything else in it.
        let _ = path.canonicalized.set(Arc::downgrade(&res.0));
        Ok(res)
    }
}
