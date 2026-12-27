//! Tests for bounded tsconfig graph traversal (`extends` and project `references`).

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use super::manual_tsconfig;
use crate::{
    FileMetadata, FileSystem, FileSystemOs, ResolveError, ResolveOptions, Resolver,
    ResolverGeneric, TsconfigDiscovery, TsconfigReferences,
};

#[derive(Clone, Default)]
struct CountingFs {
    reads: Arc<Mutex<Vec<PathBuf>>>,
}

impl CountingFs {
    fn take_reads(&self) -> Vec<PathBuf> {
        std::mem::take(&mut *self.reads.lock().unwrap())
    }
}

impl FileSystem for CountingFs {
    #[cfg(not(feature = "yarn_pnp"))]
    fn new() -> Self {
        Self::default()
    }

    #[cfg(feature = "yarn_pnp")]
    fn new(_yarn_pnp: bool) -> Self {
        Self::default()
    }

    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn read_to_string(&self, path: &Path) -> std::io::Result<String> {
        self.reads.lock().unwrap().push(path.to_path_buf());
        FileSystemOs::read_to_string(path)
    }

    fn metadata(&self, path: &Path) -> std::io::Result<FileMetadata> {
        FileSystemOs::metadata(path)
    }

    fn symlink_metadata(&self, path: &Path) -> std::io::Result<FileMetadata> {
        FileSystemOs::symlink_metadata(path)
    }

    fn read_link(&self, path: &Path) -> Result<PathBuf, ResolveError> {
        FileSystemOs::read_link(path)
    }

    fn canonicalize(&self, path: &Path) -> std::io::Result<PathBuf> {
        FileSystemOs::canonicalize(path)
    }
}

fn fixture_dir(case: &str) -> PathBuf {
    super::fixture_root().join("unit/tsconfig-traversal-limit").join(case)
}

#[test]
fn valid_project_reference_and_shared_base() {
    let dir = fixture_dir("shared-base");
    let options = ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    };

    // Default allowance and exact boundary (depth 2, work 5) both retain the expected owners
    // and inherited `@shared/*` alias through the solution `tsconfig.json` references.
    for resolver in
        [Resolver::new(options.clone()), Resolver::new(options).with_tsconfig_traversal_limit(2, 5)]
    {
        for (subdir, config) in [("app", "tsconfig.app.json"), ("node", "tsconfig.node.json")] {
            let importer = dir.join(subdir).join("index.ts");
            let owner = resolver.find_tsconfig(&importer).unwrap().unwrap();
            assert_eq!(owner.path(), dir.join(config));

            let resolved = resolver.resolve_file(&importer, "@shared/util").map(|r| r.full_path());
            assert_eq!(resolved, Ok(dir.join("shared/util.ts")));
        }
    }
}

#[test]
fn deterministic_work_and_depth_stop_at_limit() {
    let dir = fixture_dir("chain");
    let root_config = dir.join("tsconfig.json");
    let expected_err = ResolveError::TsconfigTraversalLimit(root_config.clone());

    assert_eq!(expected_err.clone(), expected_err);
    assert!(
        expected_err.to_string().contains(&root_config.display().to_string()),
        "error display should include config path: {expected_err}"
    );

    // Work limit = 2: stops after `tsconfig.json` and `c1.json`; never reads `c2.json`/`c3.json`.
    let fs = CountingFs::default();
    let resolver = ResolverGeneric::new_with_file_system(fs.clone(), ResolveOptions::default())
        .with_tsconfig_traversal_limit(10, 2);
    assert_eq!(resolver.resolve_tsconfig(&root_config).unwrap_err(), expected_err);
    assert_eq!(fs.take_reads(), vec![root_config.clone(), dir.join("c1.json")]);

    // Depth limit = 2: stops after `tsconfig.json` (0) -> `c1.json` (1) -> `c2.json` (2);
    // never reads `c3.json` (depth 3).
    let fs = CountingFs::default();
    let resolver = ResolverGeneric::new_with_file_system(fs.clone(), ResolveOptions::default())
        .with_tsconfig_traversal_limit(2, 10);
    assert_eq!(resolver.resolve_tsconfig(&root_config).unwrap_err(), expected_err);
    assert_eq!(fs.take_reads(), vec![root_config, dir.join("c1.json"), dir.join("c2.json")]);

    // Under-limit allowance (depth 3, work 4) resolves the full chain and inherited alias.
    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    })
    .with_tsconfig_traversal_limit(3, 4);
    let resolved_path =
        resolver.resolve_file(dir.join("src/index.ts"), "@chain/target").map(|r| r.full_path());
    assert_eq!(resolved_path, Ok(dir.join("src/target.ts")));
}

#[test]
fn shared_allowance_across_extends_and_references_including_repeat_visits() {
    let dir = fixture_dir("shared-base");
    let root_config = dir.join("tsconfig.json");
    let expected_err = ResolveError::TsconfigTraversalLimit(root_config.clone());

    // Combined depth across reference (depth 1) + extends (depth 2) stops before `tsconfig.base.json`.
    let fs = CountingFs::default();
    let resolver = ResolverGeneric::new_with_file_system(
        fs.clone(),
        ResolveOptions {
            extensions: vec![".ts".into()],
            tsconfig: Some(manual_tsconfig(root_config.clone(), TsconfigReferences::Auto)),
            ..ResolveOptions::default()
        },
    )
    .with_tsconfig_traversal_limit(1, 10);
    assert_eq!(resolver.resolve_tsconfig(&root_config).unwrap_err(), expected_err);
    assert_eq!(fs.take_reads(), vec![root_config.clone(), dir.join("tsconfig.app.json")]);
    assert_eq!(resolver.resolve(dir.join("app"), "@shared/util"), Err(expected_err.clone()));
    assert_eq!(
        resolver.resolve_file(dir.join("app/index.ts"), "@shared/util"),
        Err(expected_err.clone())
    );
    assert_eq!(
        resolver.resolve_dts(dir.join("app/index.ts"), "@shared/util"),
        Err(expected_err.clone())
    );

    // Combined work limit = 4 charges the repeat visit to `tsconfig.base.json` from
    // `tsconfig.node.json` (work 5 > 4) even though `tsconfig.base.json` was already staged.
    let fs = CountingFs::default();
    let resolver = ResolverGeneric::new_with_file_system(
        fs.clone(),
        ResolveOptions {
            tsconfig: Some(manual_tsconfig(root_config.clone(), TsconfigReferences::Auto)),
            ..ResolveOptions::default()
        },
    )
    .with_tsconfig_traversal_limit(10, 4);
    assert_eq!(resolver.resolve_tsconfig(&root_config).unwrap_err(), expected_err);
    assert_eq!(
        fs.take_reads(),
        vec![
            root_config,
            dir.join("tsconfig.app.json"),
            dir.join("tsconfig.base.json"),
            dir.join("tsconfig.node.json"),
        ]
    );
}

#[test]
fn discovery_with_fallback_candidate_propagates_limit_error() {
    let dir = fixture_dir("discovery-fallback");
    let root_config = dir.join("tsconfig.json");
    let outside = dir.join("sub/outside.ts");
    let inside = dir.join("sub/included/inside.ts");
    let expected_err = ResolveError::TsconfigTraversalLimit(root_config.clone());

    // `sub/tsconfig.json` is the nearest fallback candidate (work 1), while walking up to
    // `tsconfig.json` -> `base1.json` -> `base2.json` hits work 4 > 3. Discovery must return
    // the typed limit error rather than swallowing it into `sub/tsconfig.json`.
    for discovery in [TsconfigDiscovery::Auto, TsconfigDiscovery::AutoStrict] {
        let resolver = Resolver::new(ResolveOptions {
            extensions: vec![".ts".into()],
            tsconfig: Some(discovery),
            ..ResolveOptions::default()
        })
        .with_tsconfig_traversal_limit(10, 3);

        // Cold call fails with the typed error.
        assert_eq!(resolver.find_tsconfig(&outside).unwrap_err(), expected_err);
        assert_eq!(resolver.resolve_file(&outside, "@root/target"), Err(expected_err.clone()));
        assert_eq!(resolver.resolve_dts(&outside, "@root/target"), Err(expected_err.clone()));

        // Warm call on the same resolver (`sub/tsconfig.json` is cached in `sub`) still fails.
        assert_eq!(resolver.find_tsconfig(&outside).unwrap_err(), expected_err);

        // A file owned directly by the valid under-limit `sub/tsconfig.json` still resolves.
        let owner = resolver.find_tsconfig(&inside).unwrap().unwrap();
        assert_eq!(owner.path(), dir.join("sub/tsconfig.json"));
    }

    // With allowance (depth 2, work 4), discovery reaches `tsconfig.json` and resolves `@root/*`.
    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    })
    .with_tsconfig_traversal_limit(2, 4);
    assert_eq!(resolver.find_tsconfig(&outside).unwrap().unwrap().path(), root_config);
    assert_eq!(
        resolver.resolve_file(&outside, "@root/target").map(|r| r.full_path()),
        Ok(dir.join("src/target.ts"))
    );
}

#[test]
fn owner_search_cycle_with_fallback_propagates_limit_error() {
    let dir = fixture_dir("cycle-owner-search");
    let main_file = dir.join("src/main.ts");
    let a_config = dir.join("a/tsconfig.json");
    let expected_err = ResolveError::TsconfigTraversalLimit(a_config.clone());

    // Loading `tsconfig.json` -> `a` -> `b` -> cut `a` consumes 4 work; checking `b`'s ownership
    // loads cut reference `a` (work 5 > 4) even though `OwnerSearch` already has `a` as fallback.
    for discovery in [
        TsconfigDiscovery::Auto,
        manual_tsconfig(dir.join("tsconfig.json"), TsconfigReferences::Auto),
    ] {
        let resolver = Resolver::new(ResolveOptions {
            extensions: vec![".ts".into()],
            tsconfig: Some(discovery.clone()),
            ..ResolveOptions::default()
        })
        .with_tsconfig_traversal_limit(10, 4);

        // Cold and warm calls must both return the typed error, never the fallback owner `a`.
        assert_eq!(resolver.find_tsconfig(&main_file).unwrap_err(), expected_err);
        assert_eq!(resolver.find_tsconfig(&main_file).unwrap_err(), expected_err);

        // Under-limit allowance (work 5) succeeds and selects `a/tsconfig.json`.
        let ok_resolver = Resolver::new(ResolveOptions {
            extensions: vec![".ts".into()],
            tsconfig: Some(discovery),
            ..ResolveOptions::default()
        })
        .with_tsconfig_traversal_limit(10, 5);
        assert_eq!(ok_resolver.find_tsconfig(&main_file).unwrap().unwrap().path(), a_config);
    }
}

#[test]
fn cold_and_warm_calls_respect_allowance_without_caching_unfinished_graph() {
    let dir = fixture_dir("shared-base");
    let root_config = dir.join("tsconfig.json");
    let app_config = dir.join("tsconfig.app.json");
    let app_file = dir.join("app/index.ts");
    let node_file = dir.join("node/index.ts");
    let expected_err = ResolveError::TsconfigTraversalLimit(root_config.clone());

    // 1. Failed cold call must discard staged entries so warm calls cannot bypass the limit.
    let fs = CountingFs::default();
    let resolver = ResolverGeneric::new_with_file_system(
        fs.clone(),
        ResolveOptions {
            extensions: vec![".ts".into()],
            tsconfig: Some(TsconfigDiscovery::Auto),
            ..ResolveOptions::default()
        },
    )
    .with_tsconfig_traversal_limit(10, 4);

    assert_eq!(resolver.find_tsconfig(&app_file).unwrap_err(), expected_err);
    assert_eq!(fs.take_reads().len(), 4);

    // Warm retry on the same file and a sibling file still fail and still perform the full 4 reads
    // because no partial entries from the unfinished graph were committed to the cache.
    assert_eq!(resolver.find_tsconfig(&app_file).unwrap_err(), expected_err);
    assert_eq!(fs.take_reads().len(), 4);
    assert_eq!(resolver.resolve_file(&node_file, "@shared/util"), Err(expected_err.clone()));

    // 2. Warm cache hit on a valid smaller subgraph (`tsconfig.app.json`) still respects the
    // depth limit when reached from a larger graph (`tsconfig.json` -> `tsconfig.app.json` -> `tsconfig.base.json`).
    let depth_resolver = Resolver::new(ResolveOptions {
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    })
    .with_tsconfig_traversal_limit(1, 10);
    assert_eq!(depth_resolver.resolve_tsconfig(&app_config).unwrap().path(), app_config);
    assert_eq!(depth_resolver.resolve_tsconfig(&root_config).unwrap_err(), expected_err);

    // 3. Warm cache hit on a valid smaller subgraph (`tsconfig.app.json`) still respects the
    // work limit when reached from a larger graph.
    let work_resolver = Resolver::new(ResolveOptions {
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    })
    .with_tsconfig_traversal_limit(10, 4);
    assert_eq!(work_resolver.resolve_tsconfig(&app_config).unwrap().path(), app_config);
    assert_eq!(work_resolver.resolve_tsconfig(&root_config).unwrap_err(), expected_err);
    assert_eq!(work_resolver.find_tsconfig(&app_file).unwrap_err(), expected_err);
}

#[test]
fn ordinary_missing_and_invalid_targets_preserve_diagnostics() {
    let dir = fixture_dir("ordinary-diagnostics");
    let root_config = dir.join("tsconfig.json");
    let options = ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    };

    for resolver in
        [Resolver::new(options.clone()), Resolver::new(options).with_tsconfig_traversal_limit(4, 8)]
    {
        let tsconfig = resolver.resolve_tsconfig(&root_config).unwrap();
        let diagnostics = tsconfig.diagnostics();
        assert_eq!(diagnostics.len(), 3, "{diagnostics:?}");
        assert_eq!(diagnostics[0].error, ResolveError::TsconfigNotFound(dir.join("missing.json")));
        assert!(
            matches!(
                &diagnostics[1].error,
                ResolveError::TsconfigLoadFailed { path, source }
                    if *path == dir.join("broken.json") && matches!(**source, ResolveError::Json(_))
            ),
            "{diagnostics:?}"
        );
        assert_eq!(diagnostics[2].error, ResolveError::TsconfigNotFound(dir.join("missing-ref")));

        // Valid base config still applies and resolves aliases under the limit.
        let resolved =
            resolver.resolve_file(dir.join("src/index.ts"), "@ok/mod").map(|r| r.full_path());
        assert_eq!(resolved, Ok(dir.join("src/mod.ts")));
    }
}
