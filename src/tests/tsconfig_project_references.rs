//! Tests for tsconfig project references

use super::manual_tsconfig;
use crate::{ResolveError, ResolveOptions, Resolver, TsconfigDiscovery, TsconfigReferences};

#[test]
fn auto() {
    let f = super::fixture_root().join("tsconfig/cases/project-references");

    // The following resolver's `config_file` has defined it's own paths alias which has higher priority
    // some cases will work without references
    let resolver = Resolver::new(ResolveOptions {
        tsconfig: Some(manual_tsconfig(f.join("app"), TsconfigReferences::Auto)),
        ..ResolveOptions::default()
    });

    #[rustfmt::skip]
    let pass = [
        // Test normal paths alias
        (f.join("app/index.ts"), "@/index.ts", f.join("app/aliased/index.ts")),
        (f.join("app/index.ts"), "@/../index.ts", f.join("app/index.ts")),
        // Test project reference
        (f.join("project-a/index.ts"), "@/index.ts", f.join("project-a/aliased/index.ts")),
        (f.join("project-b/src/aliased/index.ts"), "@/index.ts", f.join("project-b/src/aliased/index.ts")),
        // Does not have paths alias
        (f.join("project-a/index.ts"), "./index.ts", f.join("project-a/index.ts")),
        (f.join("project-c/index.ts"), "./index.ts", f.join("project-c/index.ts")),
        // Template variable
        {
            let file = f.parent().unwrap().join("paths-template-variable/src/foo.js");
            (file.clone(), "foo", file)
        }
    ];

    for (path, request, expected) in pass {
        let resolved_path = resolver.resolve_file(&path, request).map(|f| f.full_path());
        assert_eq!(resolved_path, Ok(expected), "{request} {path:?}");
    }

    // The following resolver's `config_file` has no `paths` alias with `references` enabled
    let no_paths_resolver = Resolver::new(ResolveOptions {
        tsconfig: Some(manual_tsconfig(
            f.join("app/tsconfig.nopaths.json"),
            TsconfigReferences::Auto,
        )),
        ..ResolveOptions::default()
    });

    #[rustfmt::skip]
    let pass = [
        // Test normal paths alias
        (f.join("app"), "@/index.ts", Err(ResolveError::NotFound("@/index.ts".into()))),
        (f.join("app"), "@/../index.ts", Ok(f.join("app/index.ts"))),
        // Test project reference
        (f.join("project-a"), "@/index.ts", Ok(f.join("project-a/aliased/index.ts"))),
        (f.join("project-b/src"), "@/index.ts", Ok(f.join("project-b/src/aliased/index.ts"))),
        // Does not have paths alias
        (f.join("project-a"), "./index.ts", Ok(f.join("project-a/index.ts"))),
        (f.join("project-c"), "./index.ts", Ok(f.join("project-c/index.ts"))),
        // Template variable
        {
            let dir = f.parent().unwrap().join("paths-template-variable");
            (dir.clone(), "foo", Ok(dir.join("src/foo.js")))
        }
    ];

    for (path, request, expected) in pass {
        let resolved_path = no_paths_resolver.resolve(&path, request).map(|f| f.full_path());
        assert_eq!(resolved_path, expected, "{request} {path:?}");
    }
}

#[test]
fn disabled() {
    let f = super::fixture_root().join("tsconfig/cases/project-references");

    // The following resolver's `config_file` has defined it's own paths alias which has higher priority
    // some cases will work without references
    let resolver = Resolver::new(ResolveOptions {
        tsconfig: Some(manual_tsconfig(f.join("app"), TsconfigReferences::Disabled)),
        ..ResolveOptions::default()
    });

    // The following resolver's `config_file` has no `paths` alias with `references` enabled
    let no_paths_resolver = Resolver::new(ResolveOptions {
        tsconfig: Some(manual_tsconfig(
            f.join("app/tsconfig.nopaths.json"),
            TsconfigReferences::Disabled,
        )),
        ..ResolveOptions::default()
    });

    #[rustfmt::skip]
    let pass = [
        // Test normal paths alias
        (f.join("app"), "@/index.ts", Ok(f.join("app/aliased/index.ts"))),
        (f.join("app"), "@/../index.ts", Ok(f.join("app/index.ts"))),
        // Test project reference
        (f.join("project-a"), "@/index.ts", Ok(f.join("app/aliased/index.ts"))),
        (f.join("project-b/src"), "@/index.ts", Ok(f.join("app/aliased/index.ts"))),
        // Does not have paths alias
        (f.join("project-a"), "./index.ts", Ok(f.join("project-a/index.ts"))),
        (f.join("project-c"), "./index.ts", Ok(f.join("project-c/index.ts"))),
    ];

    for (path, request, expected) in pass {
        let resolved_path = resolver.resolve(&path, request).map(|f| f.full_path());
        assert_eq!(resolved_path, expected, "{request} {path:?}");
    }

    #[rustfmt::skip]
    let pass = [
        // Test normal paths alias
        (f.join("app"), "@/index.ts", Err(ResolveError::NotFound("@/index.ts".into()))),
        (f.join("app"), "#/../index.ts", Ok(f.join("app/index.ts"))), // This works because "#/../index.ts" is resolved as "./index.ts"
        // Test project reference
        (f.join("project-a"), "@/index.ts", Err(ResolveError::NotFound("@/index.ts".into()))),
        (f.join("project-b/src"), "@/index.ts", Err(ResolveError::NotFound("@/index.ts".into()))),
        // Does not have paths alias
        (f.join("project-a"), "./index.ts", Ok(f.join("project-a/index.ts"))),
        (f.join("project-c"), "./index.ts", Ok(f.join("project-c/index.ts"))),
    ];

    for (path, request, expected) in pass {
        let resolved_path = no_paths_resolver.resolve(&path, request).map(|f| f.full_path());
        assert_eq!(resolved_path, expected, "{request} {path:?}");
    }
}

#[test]
fn references_with_extends() {
    let f = super::fixture_root().join("tsconfig/cases/project-references/extends");

    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into(), ".tsx".into()],
        tsconfig: Some(manual_tsconfig(f.clone(), TsconfigReferences::Auto)),
        ..ResolveOptions::default()
    });

    let file = f.join("src").join("src").join("index.tsx");
    let resolved_path = resolver.resolve_file(file, "@/pages").map(|f| f.full_path());

    assert_eq!(resolved_path, Ok(f.join("src/pages/index.tsx")));
}

#[test]
fn referenced_paths_win_over_root_with_no_paths() {
    let f = super::fixture_root().join("tsconfig/cases/project-references-priority");

    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    });

    let resolved_path =
        resolver.resolve_file(f.join("app/index.ts"), "1/foo").map(|f| f.full_path());

    assert_eq!(resolved_path, Ok(f.join("lib/foo.ts")));
}

#[test]
fn sibling_reference_without_paths_does_not_shadow_parent() {
    // https://github.com/unrs/unrs-resolver/issues/221
    // The referenced `tsconfig.node.json` lives in the same directory as the parent and
    // has no `paths`; it must not take over alias resolution for the parent's files.
    let f = super::fixture_root().join("tsconfig/cases/project-references-sibling-paths");

    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(manual_tsconfig(f.join("tsconfig.json"), TsconfigReferences::Auto)),
        ..ResolveOptions::default()
    });

    let expected = f.join("src/utils/helper.ts");
    assert_eq!(
        resolver.resolve(f.join("src"), "$/utils/helper").map(|r| r.full_path()),
        Ok(expected.clone()),
    );
    assert_eq!(
        resolver.resolve_file(f.join("src/app.ts"), "$/utils/helper").map(|r| r.full_path()),
        Ok(expected),
    );
}

#[test]
fn directory_fallback_to_parent_paths_for_unmapped_reference() {
    // `resolve()` only hands an importer directory to the reference-aware lookup, so
    // ownership cannot be established: a reference without a mapping falls back to the
    // parent's `paths` (the pre-1.12 `[ref_paths, self_paths].concat()` semantics).
    let f = super::fixture_root().join("tsconfig/cases/project-references");

    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(manual_tsconfig(f.join("app"), TsconfigReferences::Auto)),
        ..ResolveOptions::default()
    });

    assert_eq!(
        resolver.resolve(f.join("project-c"), "@/index.ts").map(|r| r.full_path()),
        Ok(f.join("app/aliased/index.ts")),
    );
    assert_eq!(
        resolver.resolve_file(f.join("project-c/index.ts"), "@/index.ts"),
        Err(ResolveError::NotFound("@/index.ts".into())),
    );
}

#[test]
fn walk_up_when_ref_files_does_not_cover_file() {
    let f = super::fixture_root().join("tsconfig/cases/project-references-walk-up/files-misses");

    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    });

    let tsconfig = resolver.find_tsconfig(f.join("pkg-a/src/bar.ts")).unwrap().unwrap();
    assert_eq!(tsconfig.path(), f.join("tsconfig.json"));

    let resolved_path =
        resolver.resolve_file(f.join("pkg-a/src/bar.ts"), "@/foo").map(|f| f.full_path());
    assert_eq!(resolved_path, Err(ResolveError::NotFound("@/foo".into())));
}

#[test]
fn walk_up_when_ref_excludes_file() {
    let f = super::fixture_root().join("tsconfig/cases/project-references-walk-up/exclude-pattern");

    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    });

    let tsconfig = resolver.find_tsconfig(f.join("pkg-a/src/excluded/bar.ts")).unwrap().unwrap();
    assert_eq!(tsconfig.path(), f.join("tsconfig.json"));

    let resolved_path =
        resolver.resolve_file(f.join("pkg-a/src/excluded/bar.ts"), "@/foo").map(|f| f.full_path());
    assert_eq!(resolved_path, Err(ResolveError::NotFound("@/foo".into())));
}

#[test]
fn referenced_config_allow_js_uses_own_setting() {
    // A Vite-style solution `tsconfig.json` (empty `include`, only `references`)
    // does not set `allowJs`, but the referenced `tsconfig.app.json` does. When
    // resolving from a `.js` file, the solution must defer to the referenced
    // project — whose own `allowJs` lets it claim the file — so its `paths`
    // alias applies. Previously the solution checked the *parent's* `allowJs`,
    // which dropped the `.js` file before any reference was consulted.
    let f = super::fixture_root().join("tsconfig/cases/project-references-ref-allow-js");

    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".js".into(), ".ts".into()],
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    });

    let resolved_path =
        resolver.resolve_file(f.join("src/index.js"), "@alias/foo.js").map(|f| f.full_path());
    assert_eq!(resolved_path, Ok(f.join("src/foo.js")));
}

/// Counterpart to `referenced_config_allow_js_uses_own_setting` for `allowJs`
/// *off*. The referenced project lists `src/**/*.js` in `include`, but with
/// `allowJs` off a `.js` file is not part of its program (TypeScript drops the
/// extension before the globs are consulted), so in strict mode it must not
/// claim a `.js` importer through the solution. A `.ts` importer the same
/// `include` genuinely covers still routes through it.
///
/// The default mode does not leave the `.js` importer without a tsconfig: it
/// gets the project that turns it down only for its extension.
#[test]
fn referenced_config_drops_js_when_allow_js_off() {
    let f = super::fixture_root().join("tsconfig/cases/referenced-allow-js-off");

    let resolver = |tsconfig| {
        Resolver::new(ResolveOptions {
            extensions: vec![".ts".into(), ".js".into()],
            tsconfig: Some(tsconfig),
            ..ResolveOptions::default()
        })
    };
    let strict = resolver(TsconfigDiscovery::AutoStrict);
    let default = resolver(TsconfigDiscovery::Auto);

    // `.ts` importer: covered by `src/**/*.ts`, so `@lib/*` resolves.
    for resolver in [&strict, &default] {
        let covered =
            resolver.resolve_file(f.join("src/consumer.ts"), "@lib/foo.ts").map(|f| f.full_path());
        assert_eq!(covered, Ok(f.join("src/foo.ts")));
    }

    // `.js` importer: dropped because `allowJs` is off, so `@lib/*` does not
    // apply and the alias is left unresolved.
    let dropped =
        strict.resolve_file(f.join("src/consumer.js"), "@lib/foo.ts").map(|f| f.full_path());
    assert_eq!(dropped, Err(ResolveError::NotFound("@lib/foo.ts".into())));

    // By default it belongs to the project that would list it with `allowJs` on.
    let relaxed =
        default.resolve_file(f.join("src/consumer.js"), "@lib/foo.ts").map(|f| f.full_path());
    assert_eq!(relaxed, Ok(f.join("src/foo.ts")));
}

#[test]
fn root_paths_apply_to_default_include_files() {
    let f = super::fixture_root().join("tsconfig/cases/project-references-default-include");

    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    });

    let resolved_path =
        resolver.resolve_file(f.join("index.ts"), "@app/util").map(|f| f.full_path());
    assert_eq!(resolved_path, Ok(f.join("src/util.ts")));
}

/// Regression test for <https://github.com/vitejs/vite/issues/22047>.
///
/// A solution-style root `tsconfig.json` (`"files": []` + `references`) whose
/// referenced project declares `paths` and explicitly includes non-TS
/// extensions (`src/**/*.vue`, `src/**/*.svelte`), as scaffolded by Vite. An
/// import originating from such a non-TS file must resolve through the
/// referenced project's `paths`, exactly like an import from a `.ts` file.
///
/// Previously the importer's extension was rejected before the `include` globs
/// were consulted, so a `.vue` / `.svelte` importer never matched the
/// referenced project and the empty solution root (which owns no `paths`) was
/// selected, leaving the `@/*` alias unresolved.
#[test]
fn solution_style_non_ts_extensions() {
    let f = super::fixture_root().join("tsconfig/cases/solution-style-non-ts");

    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into(), ".tsx".into(), ".vue".into(), ".svelte".into()],
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    });

    let hello = f.join("src/components/HelloWorld.vue");

    #[rustfmt::skip]
    let pass = [
        // `.vue` importer (the original bug) resolves the alias.
        (f.join("src/App.vue"),       "@/components/HelloWorld.vue", hello.clone()),
        // Any explicitly-included extension works, not just `.vue`.
        (f.join("src/Widget.svelte"), "@/components/HelloWorld.vue", hello.clone()),
        // `.ts` importers keep working (no regression).
        (f.join("src/main.ts"),       "@/components/HelloWorld.vue", hello),
        (f.join("src/main.ts"),       "@/util.ts",                   f.join("src/util.ts")),
    ];

    for (path, request, expected) in pass {
        let resolved_path = resolver.resolve_file(&path, request).map(|f| f.full_path());
        assert_eq!(resolved_path, Ok(expected), "{request} from {path:?}");
    }

    // The referenced project owns the `.vue` / `.svelte` / `.ts` files through
    // its `include` globs, so auto-discovery selects it for those importers...
    for importer in ["src/App.vue", "src/Widget.svelte", "src/main.ts"] {
        let tsconfig = resolver.find_tsconfig(f.join(importer)).unwrap().unwrap();
        assert_eq!(tsconfig.path, f.join("tsconfig.app.json"), "find_tsconfig for {importer}");
    }

    // ...while a file whose extension is not matched by any `include` glob
    // (here `.css`) is owned by no project. Strict discovery finds no config for
    // it (it would land in an inferred project). The default gives it the nearest
    // config, the solution root, and not the referenced project.
    let strict = Resolver::new(ResolveOptions {
        tsconfig: Some(TsconfigDiscovery::AutoStrict),
        ..ResolveOptions::default()
    });
    assert!(strict.find_tsconfig(f.join("src/styles.css")).unwrap().is_none());
    let nearest = resolver.find_tsconfig(f.join("src/styles.css")).unwrap().unwrap();
    assert_eq!(nearest.path, f.join("tsconfig.json"));

    // Either way the `@/*` alias (declared only by the referenced project) does
    // not leak into the `.css` file.
    for resolver in [&resolver, &strict] {
        let leaked = resolver
            .resolve_file(f.join("src/styles.css"), "@/components/HelloWorld.vue")
            .map(|f| f.full_path());
        assert_eq!(leaked, Err(ResolveError::NotFound("@/components/HelloWorld.vue".into())));
    }
}

/// A nearer child `tsconfig.json` whose `include` does not cover a non-TS
/// importer must not intercept it; auto-discovery walks past it to an ancestor
/// solution project that genuinely includes the file.
///
/// `src/feature/tsconfig.json` only includes `**/*.ts`, so it does not own
/// `src/feature/App.vue`. The solution root references a project that includes
/// `src/**/*.vue` and owns the `@/*` alias, so the `.vue` importer must resolve
/// through it.
///
/// Previously `claims_ownership_of` returned `true` for *every* non-TS importer
/// (a blanket "use the nearest tsconfig" shortcut). The child therefore claimed
/// `App.vue` and the walk stopped there, so `@/*` — which the child does not
/// declare — never resolved.
#[test]
fn solution_style_nested_non_ts_walks_up() {
    let f = super::fixture_root().join("tsconfig/cases/solution-style-non-ts");

    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into(), ".vue".into()],
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    });

    let importer = f.join("src/feature/App.vue");

    // The `.vue` importer resolves the solution project's `@/*` alias.
    let resolved_path =
        resolver.resolve_file(&importer, "@/components/HelloWorld.vue").map(|f| f.full_path());
    assert_eq!(resolved_path, Ok(f.join("src/components/HelloWorld.vue")));

    // Auto-discovery routes the importer to the referenced project that owns
    // `@/*`, not the nearer child `tsconfig.json` (which does not cover it).
    let tsconfig = resolver.find_tsconfig(&importer).unwrap().unwrap();
    assert_eq!(tsconfig.path, f.join("tsconfig.app.json"));

    // A `.ts` file the child *does* include stays owned by the child — the walk
    // only continues for files the nearer config does not cover.
    let local = resolver.find_tsconfig(f.join("src/feature/local.ts")).unwrap().unwrap();
    assert_eq!(local.path, f.join("src/feature/tsconfig.json"));

    // A `.js` file with `allowJs` off is not part of the child's program, so
    // the child does not own it and — like the `.vue` above — the walk
    // continues up. No ancestor owns a bare `.js` either, so strict discovery
    // finds no config for it (it would land in an inferred project), and the
    // default falls back to the nearest config, the child.
    let strict = Resolver::new(ResolveOptions {
        tsconfig: Some(TsconfigDiscovery::AutoStrict),
        ..ResolveOptions::default()
    });
    assert!(strict.find_tsconfig(f.join("src/feature/legacy.js")).unwrap().is_none());
    let nearest = resolver.find_tsconfig(f.join("src/feature/legacy.js")).unwrap().unwrap();
    assert_eq!(nearest.path, f.join("src/feature/tsconfig.json"));
}

/// When a tsconfig's `references` target does not exist, the tsconfig still loads, as it does
/// in TypeScript, and reports the missing reference as a diagnostic.
#[test]
fn test_references_not_found() {
    let f = super::fixture_root().join("tsconfig/cases/references-not-found");

    let resolver = Resolver::new(ResolveOptions {
        tsconfig: Some(manual_tsconfig(f.join("tsconfig.json"), TsconfigReferences::Auto)),
        ..ResolveOptions::default()
    });

    let tsconfig = resolver.resolve_tsconfig(&f).unwrap();
    assert!(tsconfig.references_resolved.is_empty());
    let diagnostics = tsconfig.diagnostics();
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].path, f.join("tsconfig.json"));
    assert_eq!(diagnostics[0].error, ResolveError::TsconfigNotFound(f.join("nonexistent")));
}

/// When a tsconfig's `references` target exists but is not readable (e.g. permission denied),
/// the tsconfig still loads and reports a `TsconfigLoadFailed` wrapping an `IOError`.
#[test]
fn test_references_unreadable_file() {
    let f = super::fixture_root().join("tsconfig/cases/references-unreadable");

    let fs = super::UnreadableFs { unreadable_path: f.join("referenced/tsconfig.json") };
    let resolver = crate::ResolverGeneric::new_with_file_system(
        fs,
        ResolveOptions {
            tsconfig: Some(manual_tsconfig(f.join("tsconfig.json"), TsconfigReferences::Auto)),
            ..ResolveOptions::default()
        },
    );

    let tsconfig = resolver.resolve_tsconfig(&f).unwrap();
    assert!(tsconfig.references_resolved.is_empty());
    let diagnostics = tsconfig.diagnostics();
    assert!(
        matches!(
            diagnostics,
            [diagnostic] if matches!(
                &diagnostic.error,
                ResolveError::TsconfigLoadFailed { source, .. }
                    if matches!(source.as_ref(), ResolveError::IOError(_))
            )
        ),
        "expected TsconfigLoadFailed wrapping IOError for unreadable references target, got {diagnostics:?}",
    );
}

// ---------------------------------------------------------------------------
// Ported from typescript-go: self reference and multiple references
// ---------------------------------------------------------------------------

#[test]
fn references_self() {
    let f = super::fixture_root().join("tsconfig/cases/references-self");

    let resolver = Resolver::new(ResolveOptions {
        tsconfig: Some(manual_tsconfig(f.join("tsconfig.json"), TsconfigReferences::Auto)),
        ..ResolveOptions::default()
    });

    // A tsconfig that references itself is reported and not listed as its own reference.
    let tsconfig = resolver.resolve_tsconfig(&f).unwrap();
    assert!(tsconfig.references_resolved.is_empty());
    let diagnostics = tsconfig.diagnostics();
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].error, ResolveError::TsconfigSelfReference(f.join("tsconfig.json")));
}

#[test]
fn project_references_both_resolve_via_their_own_paths() {
    let f = super::fixture_root().join("tsconfig/cases/references-multi");

    let resolver = Resolver::new(ResolveOptions {
        tsconfig: Some(TsconfigDiscovery::Auto),
        extensions: vec![".ts".into()],
        ..ResolveOptions::default()
    });

    let resolved_path =
        resolver.resolve_file(f.join("pkg-a/index.ts"), "@shared/lib").map(|r| r.full_path());
    assert_eq!(resolved_path, Ok(f.join("shared/lib.ts")));

    let resolved_path =
        resolver.resolve_file(f.join("pkg-b/index.ts"), "@shared/lib").map(|r| r.full_path());
    assert_eq!(resolved_path, Ok(f.join("shared/lib.ts")));
}

// The owner of a file when references are nested, come together again or form a cycle, and when
// a tsconfig further up leads back to the ones that were searched.
#[test]
#[cfg(not(target_os = "windows"))] // MemoryFS's path separator is always `/`.
fn owner_in_nested_references() {
    use super::memory_fs::MemoryFS;
    use crate::ResolverGeneric;

    let file_system = MemoryFS::new(&[
        (
            "/tsconfig.json",
            r#"{
                "include": ["packages/**/*", "scripts"],
                "references": [{ "path": "packages/a" }, { "path": "packages/b" }]
            }"#,
        ),
        (
            "/packages/a/tsconfig.json",
            r#"{ "include": ["src"], "references": [{ "path": "../b" }, { "path": "../c" }] }"#,
        ),
        (
            "/packages/b/tsconfig.json",
            r#"{ "include": ["src", "../a/src/in-b.ts"], "references": [{ "path": "../c" }] }"#,
        ),
        (
            "/packages/c/tsconfig.json",
            r#"{ "include": ["src", "../a/src/in-c.ts"], "references": [{ "path": "../d" }] }"#,
        ),
        ("/packages/d/tsconfig.json", r#"{ "files": ["src/d.ts", "../../scripts/in-d.ts"] }"#),
        ("/cycle/x/tsconfig.json", r#"{ "references": [{ "path": "../y" }] }"#),
        (
            "/cycle/y/tsconfig.json",
            r#"{ "include": ["src", "../x/shared"], "references": [{ "path": "../x" }] }"#,
        ),
    ]);
    let resolver = ResolverGeneric::new_with_file_system(
        file_system,
        ResolveOptions { tsconfig: Some(TsconfigDiscovery::Auto), ..ResolveOptions::default() },
    );

    let owners = [
        ("/packages/a/src/a.ts", "/packages/a/tsconfig.json"),
        ("/packages/a/src/in-b.ts", "/packages/b/tsconfig.json"),
        ("/packages/a/src/in-c.ts", "/packages/c/tsconfig.json"),
        ("/packages/d/src/d.ts", "/packages/d/tsconfig.json"),
        ("/scripts/in-d.ts", "/packages/d/tsconfig.json"),
        ("/scripts/other.ts", "/tsconfig.json"),
        // No project of its own lists these.
        ("/packages/a/test.ts", "/tsconfig.json"),
        ("/packages/d/src/other.ts", "/tsconfig.json"),
        ("/packages/c/src/app.vue", "/packages/c/tsconfig.json"),
        // Both tsconfigs of the cycle list the second one, and each references the other.
        ("/cycle/x/src/x.ts", "/cycle/x/tsconfig.json"),
        ("/cycle/x/shared/x.ts", "/cycle/x/tsconfig.json"),
        ("/cycle/y/src/y.ts", "/cycle/y/tsconfig.json"),
    ];
    for (file, owner) in owners {
        let tsconfig = resolver.find_tsconfig(file).unwrap().unwrap();
        assert_eq!(tsconfig.path(), std::path::Path::new(owner), "{file}");
    }
}
