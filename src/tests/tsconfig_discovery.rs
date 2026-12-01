//! Tests for tsconfig discovery
//!
//! Tests that tsconfig.json can be auto-discovered when no explicit tsconfig option is provided.

use crate::{ResolveError, ResolveOptions, Resolver, TsconfigDiscovery};

#[test]
fn tsconfig_discovery() {
    super::tsconfig_paths::tsconfig_resolve_impl(/* tsconfig_discovery */ true);
}

/// An extensionless file is owned through a `files` entry — a literal exact-path
/// match — even when a *nearer* `tsconfig.json` exists that does not list it (an
/// `include` glob cannot match an extensionless path). Ownership belongs to the
/// outer config that lists `sub/ccc` in `files`, so only its `@x/*` alias applies.
///
/// Previously `claims_ownership_of` returned `true` for every extensionless path,
/// so the nearer `sub/tsconfig.json` wrongly claimed `ccc` by proximity.
#[test]
fn extensionless_file_owned_via_files_array() {
    let f = super::fixture_root().join("tsconfig/cases/extensionless-file");

    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    });

    let importer = f.join("sub/ccc");

    // Owned by the outer config (via `files`), not the nearer `sub/tsconfig.json`.
    let tsconfig = resolver.find_tsconfig(&importer).unwrap().unwrap();
    assert_eq!(tsconfig.path, f.join("tsconfig.json"));

    // The outer `@x/*` alias applies.
    let resolved_path = resolver.resolve_file(&importer, "@x/foo").map(|r| r.full_path());
    assert_eq!(resolved_path, Ok(f.join("x/foo.ts")));

    // The nearer config's `@y/*` alias does not (it does not own the file).
    let not_owned = resolver.resolve_file(&importer, "@y/foo").map(|r| r.full_path());
    assert_eq!(not_owned, Err(ResolveError::NotFound("@y/foo".into())));
}

#[test]
fn tsconfig_discovery_virtual_file_importer() {
    let f = super::fixture_root().join("tsconfig");

    let resolver = Resolver::new(ResolveOptions {
        tsconfig: Some(TsconfigDiscovery::Auto),
        cwd: Some(f.join("cases/index")),
        ..ResolveOptions::default()
    });

    let resolved_path =
        resolver.resolve_file("\0virtual-module/foo.js", "random-import").map(|f| f.full_path());
    assert_eq!(resolved_path, Err(ResolveError::NotFound("random-import".into())));
}

/// When a tsconfig.json exists but is not readable (e.g. permission denied),
/// auto-discovery should skip it and return `Ok(None)` instead of erroring.
#[test]
fn tsconfig_discovery_skips_unreadable_file() {
    // Outside `fixtures/tsconfig`, whose root tsconfig.json would otherwise be discovered.
    let dir = super::fixture_root().join("invalid").join("tsconfig-unreadable");
    let options =
        ResolveOptions { tsconfig: Some(TsconfigDiscovery::Auto), ..ResolveOptions::default() };
    let file_path = dir.join("main.ts");

    // Control: the tsconfig is discovered when it is readable.
    let tsconfig = Resolver::new(options.clone()).find_tsconfig(&file_path).unwrap();
    assert_eq!(
        tsconfig.map(|tsconfig| tsconfig.path().to_path_buf()),
        Some(dir.join("tsconfig.json"))
    );

    let fs = super::UnreadableFs { unreadable_path: dir.join("tsconfig.json") };
    let resolver = crate::ResolverGeneric::new_with_file_system(fs, options);

    // Should return Ok(None), not an error
    let result = resolver.find_tsconfig(&file_path);
    assert!(
        matches!(&result, Ok(None)),
        "expected Ok(None) for unreadable tsconfig, got {result:?}",
    );
}

#[test]
fn tsconfig_discovery_query_params() {
    let f = super::fixture_root().join("tsconfig/cases/query-params");

    let resolver = Resolver::new(ResolveOptions {
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    });

    let p = f.join("src/index.ts");
    let expected_tsconfig = f.join("tsconfig.app.json");

    let tsconfig = resolver.find_tsconfig(&p).unwrap().unwrap();
    assert_eq!(tsconfig.path, expected_tsconfig);

    let path_with_both = format!("{}?custom=foo#fragment", p.display());
    let tsconfig = resolver.find_tsconfig(&path_with_both).unwrap().unwrap();
    assert_eq!(tsconfig.path, expected_tsconfig,);
}

#[test]
fn tsconfig_discovery_with_inherited_include_from_subdirectory() {
    let f = super::fixture_root().join("tsconfig/cases/extends-include-from-subdirectory");

    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    });

    let importer = f.join("src/a.ts");
    let tsconfig = resolver.find_tsconfig(&importer).unwrap().unwrap();
    assert_eq!(tsconfig.path, f.join("tsconfig.json"));

    let resolved_path = resolver.resolve_file(&importer, "@/b").map(|r| r.full_path());
    assert_eq!(resolved_path, Ok(f.join("src/b.ts")));
}

/// A JavaScript project keeps its `paths` in `jsconfig.json`; editors read it
/// like a tsconfig, so `Auto` discovers it when a directory has no `tsconfig.json`.
/// It does not set `allowJs`, which TypeScript turns on for a `jsconfig.json`, so
/// the config owns the `.jsx` file that imports through its alias.
#[test]
fn jsconfig_discovered_without_tsconfig() {
    let f = super::fixture_root().join("tsconfig/cases/jsconfig");

    let resolver = Resolver::new(ResolveOptions {
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    });

    let importer = f.join("source/app.jsx");
    let tsconfig = resolver.find_tsconfig(&importer).unwrap().unwrap();
    assert_eq!(tsconfig.path, f.join("jsconfig.json"));

    let resolved_path =
        resolver.resolve_file(&importer, "source/styles/application.css").map(|r| r.full_path());
    assert_eq!(resolved_path, Ok(f.join("source/styles/application.css")));
}

/// `tsconfig.json` wins over a `jsconfig.json` in the same directory.
#[test]
fn tsconfig_preferred_over_jsconfig() {
    let f = super::fixture_root().join("tsconfig/cases/jsconfig-and-tsconfig");

    let resolver = Resolver::new(ResolveOptions {
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    });

    let importer = f.join("index.js");
    let tsconfig = resolver.find_tsconfig(&importer).unwrap().unwrap();
    assert_eq!(tsconfig.path, f.join("tsconfig.json"));

    let resolved_path = resolver.resolve_file(&importer, "@/foo").map(|r| r.full_path());
    assert_eq!(resolved_path, Ok(f.join("ts/foo.js")));
}

/// A `jsconfig.json` that turns `allowJs` off explicitly keeps it off, so it does
/// not own `.js` files and its alias does not apply to them.
#[test]
fn jsconfig_explicit_allow_js_false_is_kept() {
    let f = super::fixture_root().join("tsconfig/cases/jsconfig-allow-js-false");

    let resolver = Resolver::new(ResolveOptions {
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    });

    let importer = f.join("app.js");
    let not_owned = resolver.resolve_file(&importer, "@/foo").map(|r| r.full_path());
    assert_eq!(not_owned, Err(ResolveError::NotFound("@/foo".into())));
}
