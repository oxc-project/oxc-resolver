//! Tsconfig tests: auto discovery of the tsconfig that owns an importer.

use std::{env, path::PathBuf};

use oxc_resolver::{ResolveError, ResolveOptions, Resolver, TsconfigDiscovery};

fn fixture() -> PathBuf {
    env::current_dir().unwrap().join("fixtures/integration/tsconfig-symlink")
}

/// A scenario of the conformance suite, see `napi/tests/tsconfig-conformance.test.mjs`.
fn conformance_fixture(scenario: &str) -> PathBuf {
    env::current_dir().unwrap().join("fixtures/tsconfig-conformance").join(scenario)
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

/// What a tsconfig `extends` and cannot be loaded does not take the tsconfig down with it: its
/// own `paths` still apply.
#[test]
fn tsconfig_with_broken_extends_still_applies() {
    let resolver = resolver();
    for (scenario, importer, specifier, expected) in [
        ("extends-missing-package", "a.ts", "@app/x", "src/x.ts"),
        ("extends-circular", "src/b.ts", "@/a", "src/a.ts"),
    ] {
        let dir = conformance_fixture(scenario);
        let resolved_path =
            resolver.resolve_file(dir.join(importer), specifier).map(|r| r.full_path());
        assert_eq!(resolved_path, Ok(dir.join(expected)), "{scenario}");
    }
}

/// The tsconfig says what it could not load.
#[test]
fn broken_extends_is_reported() {
    let dir = conformance_fixture("extends-missing-package");
    let tsconfig = resolver().find_tsconfig(dir.join("a.ts")).unwrap().unwrap();
    let diagnostics = tsconfig.diagnostics();
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].path, dir.join("tsconfig.json"));
    assert_eq!(
        diagnostics[0].error,
        ResolveError::TsconfigNotFound(PathBuf::from("@acme/base/tsconfig.json"))
    );
    assert_eq!(tsconfig.extended_paths(), [] as [PathBuf; 0]);
}

/// `extended_paths` lists every file a tsconfig read through `extends`, nearest first.
#[test]
fn extended_paths_follow_the_extends_chain() {
    let dir = env::current_dir().unwrap().join("fixtures/tsconfig/cases/extends-chain");
    let tsconfig = resolver().resolve_tsconfig(&dir).unwrap();
    assert_eq!(
        tsconfig.extended_paths(),
        [dir.join("intermediate-tsconfig.json"), dir.join("base-tsconfig.json")]
    );
    assert_eq!(tsconfig.diagnostics(), []);
}

/// `a/tsconfig.json` and `b/tsconfig.json` extend each other, each after a base of its own.
/// The circular `extends` is cut short where it leads back to the tsconfig the load started
/// from, so each of the two gets the `paths` of the other one's base, whichever is loaded first.
#[test]
fn circular_extends_does_not_depend_on_lookup_order() {
    let dir = conformance_fixture("extends-circular-lookup-order");
    let a = |resolver: &Resolver| {
        let path = resolver.resolve_file(dir.join("a/src/main.ts"), "@/target");
        assert_eq!(path.map(|r| r.full_path()), Ok(dir.join("x/target.ts")));
    };
    let b = |resolver: &Resolver| {
        let path = resolver.resolve_file(dir.join("b/src/main.ts"), "@/target");
        assert_eq!(path.map(|r| r.full_path()), Ok(dir.join("y/target.ts")));
    };

    let resolver = resolver();
    a(&resolver);
    b(&resolver);

    let resolver = self::resolver();
    b(&resolver);
    a(&resolver);
}

/// A tsconfig that is not valid JSON fails the files it is the nearest tsconfig of. It is
/// skipped for a file that has a nearer tsconfig, whichever of the two is looked up first.
#[test]
fn unparsable_tsconfig_above_the_nearest_one() {
    let dir = conformance_fixture("unparsable-ancestor-config");

    // `app/tsconfig.json` does not include `app/scripts`, so the search goes on to the
    // tsconfig above it.
    let below_nearer = |resolver: &Resolver| {
        let resolved_path = resolver
            .resolve_file(dir.join("app/scripts/tool.ts"), "./helper")
            .map(|r| r.full_path());
        assert_eq!(resolved_path, Ok(dir.join("app/scripts/helper.ts")));
    };
    let nearest = |resolver: &Resolver| {
        let error = resolver.resolve_file(dir.join("shared/x.ts"), "./x").unwrap_err();
        assert!(
            matches!(&error, ResolveError::TsconfigLoadFailed { path, .. } if *path == dir.join("tsconfig.json")),
            "{error:?}"
        );
    };

    let resolver = self::resolver();
    below_nearer(&resolver);
    nearest(&resolver);

    let resolver = self::resolver();
    nearest(&resolver);
    below_nearer(&resolver);
}

/// Where `extends: "<package>"` finds the config inside the package.
#[test]
fn extends_looks_up_a_package() {
    let resolver = resolver();
    for (scenario, expected) in [
        // The `tsconfig` field of `package.json`.
        ("extends-package-tsconfig-field", "src/a.ts"),
        // An export under the `require` condition, the one TypeScript uses.
        ("extends-package-require-only", "src/a.ts"),
        // Unlike TypeScript: the `main` field of `package.json`,
        ("extends-package-main-field", "src/a.ts"),
        // and `import` first when a package exports the config under both conditions.
        ("extends-package-conditions", "esm/a.ts"),
    ] {
        let dir = conformance_fixture(scenario);
        let resolved_path =
            resolver.resolve_file(dir.join("src/b.ts"), "@/a").map(|r| r.full_path());
        assert_eq!(resolved_path, Ok(dir.join(expected)), "{scenario}");
    }
}
