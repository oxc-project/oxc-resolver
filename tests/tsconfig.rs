//! Tsconfig tests: auto discovery of the tsconfig that owns an importer.

use std::{env, path::PathBuf};

use oxc_resolver::{ResolveOptions, Resolver, TsconfigDiscovery};

fn fixture() -> PathBuf {
    env::current_dir().unwrap().join("fixtures/integration/tsconfig-symlink")
}

fn resolver() -> Resolver {
    Resolver::new(ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    })
}

/// `link` is a symlink to `real`. An importer below `link` is matched against `files`, `include`
/// and `exclude` under the path it was given, so those are anchored at the directory each
/// tsconfig was reached through, not at its real directory.
#[test]
fn auto_discovery_through_symlinked_directory() {
    let dir = fixture();
    let resolver = resolver();

    // `own` declares `include: ["src"]` itself; `inherited` gets `include: ["../src"]` from
    // `config/tsconfig.base.json`.
    for project in ["own", "inherited"] {
        for root in ["link", "real"] {
            let importer = dir.join(root).join(project).join("src/a.ts");
            let resolved_path = resolver.resolve_file(&importer, "@/b").map(|r| r.full_path());
            assert_eq!(
                resolved_path,
                Ok(dir.join("real").join(project).join("src/b.ts")),
                "{project} through {root}"
            );
        }
    }
}

/// `package/node_modules/shared-config` is a symlink to `shared-config`. A base config that
/// `extends` finds as a package is read from its real path, as TypeScript does, so the
/// `include: ["../package/src"]` of `shared-config/base.json` is relative to `shared-config`.
#[test]
fn auto_discovery_with_base_config_from_symlinked_package() {
    let dir = fixture().join("real/package");
    let resolved_path = resolver().resolve_file(dir.join("src/a.ts"), "@/b").map(|r| r.full_path());
    assert_eq!(resolved_path, Ok(dir.join("src/b.ts")));
}

/// The `paths` a tsconfig inherits through `extends` are built once and shared with the other
/// tsconfigs inheriting them, unless they are anchored differently.
#[test]
fn paths_inherited_by_many_tsconfigs() {
    let dir = env::current_dir().unwrap().join("fixtures/integration/tsconfig-shared-paths");
    let resolver = resolver();
    let resolve = |project: &str, specifier: &str| {
        let importer = dir.join(project).join("src/index.ts");
        resolver.resolve_file(importer, specifier).map(|r| r.full_path()).ok()
    };

    // `a` and `b` inherit `tsconfig.base.json` as is, so they share its `paths`.
    for project in ["a", "b"] {
        assert_eq!(resolve(project, "#shared/util"), Some(dir.join("shared/util.ts")), "{project}");
        assert_eq!(resolve(project, "#lib/x"), Some(dir.join("lib/x.ts")), "{project}");
    }

    // `c` inherits the same `paths`, but anchors them at its own `baseUrl`.
    assert_eq!(resolve("c", "#lib/x"), Some(dir.join("c/lib/x.ts")));
    assert_eq!(resolve("c", "#shared/util"), None);

    // `d` and `e` inherit `tsconfig.template.json`, where `${configDir}` is their own directory.
    assert_eq!(resolve("d", "#own/only-d"), Some(dir.join("d/src/only-d.ts")));
    assert_eq!(resolve("e", "#own/only-e"), Some(dir.join("e/src/only-e.ts")));
    assert_eq!(resolve("d", "#own/only-e"), None);
    assert_eq!(resolve("e", "#own/only-d"), None);
}
