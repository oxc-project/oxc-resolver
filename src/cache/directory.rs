use std::{
    ffi::OsStr,
    fs, io,
    sync::atomic::{AtomicU32, Ordering::Relaxed},
};

// A count until the threshold. Then one thread reads the directory while
// other probes continue to use lstat. Publish the entire filter in one store.
const THRESHOLD: u32 = 16;
const LISTED: u32 = 1 << 31;

/// A one-hash Bloom filter in the padding of CachedPathImpl. Only negative
/// answers are authoritative. A collision just costs the usual lstat.
#[derive(Default)]
pub(super) struct Directory(AtomicU32);

impl Directory {
    pub(super) fn excludes(&self, name: &OsStr) -> bool {
        let state = self.0.load(Relaxed);
        state & LISTED != 0 && bit(name).is_some_and(|mask| state & mask == 0)
    }

    pub(super) fn miss(&self, read: impl FnOnce() -> Option<fs::ReadDir>) {
        if self.0.try_update(Relaxed, Relaxed, |n| (n < THRESHOLD).then(|| n + 1))
            == Ok(THRESHOLD - 1)
        {
            let filter = read()
                .and_then(|entries| collect(entries.map(|entry| entry.map(|e| e.file_name()))));
            if let Some(mask) = filter {
                self.0.store(mask, Relaxed);
            }
        }
    }
}

fn collect(entries: impl Iterator<Item = io::Result<std::ffi::OsString>>) -> Option<u32> {
    let mut filter = LISTED;
    for (i, entry) in entries.enumerate() {
        // Bound work on large directories, where the filter would saturate.
        if i == 64 {
            return None;
        }
        filter |= bit(&entry.ok()?)?;
    }
    Some(filter)
}

// Case-fold both sides. If either side isn't ASCII, normalization and case
// equivalence belong to the filesystem, so keep asking it directly.
fn bit(name: &OsStr) -> Option<u32> {
    let bytes = name.as_encoded_bytes();
    if !bytes.is_ascii() {
        return None;
    }
    let hash = bytes
        .iter()
        .fold(0_u32, |h, b| h.wrapping_mul(16_777_619) ^ u32::from(b.to_ascii_lowercase()));
    Some(1 << (hash % 31))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_or_ambiguous_listings_are_discarded() {
        let partial = [Ok("pkg".into()), Err(io::ErrorKind::PermissionDenied.into())];
        assert!(collect(partial.into_iter()).is_none());
        assert!(collect((0..100).map(|i| Ok(i.to_string().into()))).is_none());
        assert!(collect([Ok("\u{212a}".into())].into_iter()).is_none());
    }

    #[test]
    #[cfg(unix)]
    fn listed_symlink_and_missing_dependencies() {
        use crate::{ResolveContext, Resolver};
        let root =
            crate::tests::fixture_root().join("node-modules-canonicalize/symlinked-workspace");
        let modules = root.join("node_modules");
        let resolver = Resolver::default();
        let dir = resolver.cache.value(&modules);
        for i in 0..THRESHOLD {
            resolver.resolve(&root, &format!("missing-{i}")).unwrap_err();
        }
        if resolver.cache.fs.read_directory(&modules).is_none() {
            // On unsupported mounts all lookups fall back to the filesystem.
            assert!(!dir.directory.excludes(OsStr::new("absent")));
            return;
        }
        assert!(!dir.directory.excludes(OsStr::new("PKG")));
        assert!(!dir.directory.excludes(OsStr::new("\u{212a}")));
        assert!(dir.directory.excludes(OsStr::new("absent")));
        let mut ctx = ResolveContext::default();
        resolver.resolve_with_context(&root, "absent", None, &mut ctx).unwrap_err();
        assert!(ctx.missing_dependencies.contains(&modules.join("absent")));
        let result = resolver.resolve(&root, "pkg/real/file").unwrap();
        assert_eq!(result.path(), root.join("packages/pkg/real/file.js").canonicalize().unwrap());
    }

    #[test]
    #[cfg(unix)]
    fn clear_cache_forgets_unprobed_children() {
        let root =
            crate::tests::fixture_root().join("node-modules-canonicalize/symlinked-workspace");
        let resolver = crate::Resolver::default();
        let dir = resolver.cache.value(&root.join("node_modules"));
        // Model a watcher observing the addition of pkg to a previously empty directory.
        dir.directory.0.store(LISTED, Relaxed);
        assert!(dir.directory.excludes(OsStr::new("pkg")));
        resolver.clear_cache();
        resolver.resolve(&root, "pkg/real/file").unwrap();
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn concurrent_misses_only_attempt_one_read_even_on_failure() {
        let attempts = AtomicU32::new(0);
        let directory = Directory::default();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..THRESHOLD {
                        directory.miss(|| {
                            attempts.fetch_add(1, Relaxed);
                            None
                        });
                    }
                });
            }
        });
        assert_eq!(attempts.load(Relaxed), 1);
        assert!(!directory.excludes(OsStr::new("pkg")));
    }
}
