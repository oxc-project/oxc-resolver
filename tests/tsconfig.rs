//! Tsconfig tests: auto discovery of the tsconfig that owns an importer.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use oxc_resolver::{
    ResolveError, ResolveOptions, Resolver, TsconfigDiscovery, TsconfigOptions, TsconfigReferences,
};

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

/// [resolver] with strict discovery.
fn strict_resolver() -> Resolver {
    Resolver::new(ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(TsconfigDiscovery::AutoStrict),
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

/// `root-dirs/tsconfig.json` extends `gen/tsconfig.json`, which declares
/// `rootDirs: ["..", "./types"]`, the way SvelteKit maps `./$types`. TypeScript resolves
/// `./data` from `src/consumer.ts` to `gen/types/src/data.ts` through `link` as well as `real`.
#[test]
fn root_dirs_through_symlinked_directory() {
    let dir = fixture();
    let resolver = resolver();
    for root in ["link", "real"] {
        let importer = dir.join(root).join("root-dirs/src/consumer.ts");
        let resolved_path = resolver.resolve_file(&importer, "./data").map(|r| r.full_path());
        assert_eq!(resolved_path, Ok(dir.join("real/root-dirs/gen/types/src/data.ts")), "{root}");
    }
}

/// A configured tsconfig and the importer need not be reached through the same directory
/// for `rootDirs` to apply.
#[test]
fn root_dirs_of_configured_tsconfig_through_symlinked_directory() {
    let dir = fixture();
    for config_root in ["link", "real"] {
        let resolver = Resolver::new(ResolveOptions {
            extensions: vec![".ts".into()],
            tsconfig: Some(TsconfigDiscovery::Manual(TsconfigOptions {
                config_file: dir.join(config_root).join("root-dirs/tsconfig.json"),
                references: TsconfigReferences::Disabled,
            })),
            ..ResolveOptions::default()
        });
        for importer_root in ["link", "real"] {
            let importer = dir.join(importer_root).join("root-dirs/src/consumer.ts");
            let resolved_path = resolver.resolve_file(&importer, "./data").map(|r| r.full_path());
            assert_eq!(
                resolved_path,
                Ok(dir.join("real/root-dirs/gen/types/src/data.ts")),
                "tsconfig through {config_root}, importer through {importer_root}"
            );
        }
    }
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

/// A tsconfig whose `extends` target is not valid JSON still loads, and lists the target in
/// `extended_paths`, so that a watcher picks up the fix of the broken file (#1011).
#[test]
fn unparsable_extends_is_listed_in_extended_paths() {
    let dir = env::current_dir().unwrap().join("fixtures/tsconfig/cases/extends-unparsable");
    let tsconfig = resolver().resolve_tsconfig(&dir).unwrap();
    assert_eq!(tsconfig.compiler_options.module.as_deref(), Some("ESNext"));
    assert_eq!(tsconfig.extended_paths(), [dir.join("base.json")]);
    let diagnostics = tsconfig.diagnostics();
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].path, dir.join("tsconfig.json"));
    assert!(
        matches!(
            &diagnostics[0].error,
            ResolveError::TsconfigLoadFailed { path, source }
                if *path == dir.join("base.json") && matches!(**source, ResolveError::Json(_))
        ),
        "{diagnostics:?}"
    );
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

/// Project references are a graph: a file belongs to the project that lists it, however many
/// references away, and each project maps `@owner` to a file of its own.
#[test]
fn references_form_a_graph() {
    let resolver = resolver();
    for (scenario, importer, owner) in [
        // A reference of a reference.
        ("references-nested", "src/main.ts", "owner/leaf.ts"),
        // Projects that reference each other.
        ("references-cycle", "src/a/main.ts", "owner/a.ts"),
        ("references-cycle", "src/b/main.ts", "owner/b.ts"),
        // A file listed by two projects that reference each other belongs to the first.
        ("references-cycle-shared-file", "src/main.ts", "owner/a.ts"),
        // `tsconfig.a.json` lists the file, but so does a project it references, which makes
        // it a file of that project. `tsconfig.b.json`, the next reference, lists it alone.
        ("references-direct-over-indirect", "src/main.ts", "owner/b.ts"),
    ] {
        let dir = conformance_fixture(scenario);
        let resolved_path =
            resolver.resolve_file(dir.join(importer), "@owner").map(|r| r.full_path());
        assert_eq!(resolved_path, Ok(dir.join(owner)), "{scenario} {importer}");
    }
}

/// Which project owns a file does not depend on the files that were looked up before it.
#[test]
fn references_owner_does_not_depend_on_lookup_order() {
    let dir = conformance_fixture("references-lookup-order");
    let checks = [
        // In no project: `pkg/tsconfig.lib.json` only includes `pkg/src`.
        ("pkg/generated/index.ts", None),
        ("other/src/index.ts", Some("other/owner.ts")),
        ("pkg/src/index.ts", Some("pkg/owner.ts")),
    ];
    let check = |resolver: &Resolver, (importer, owner): (&str, Option<&str>)| {
        let resolved_path =
            resolver.resolve_file(dir.join(importer), "@owner").map(|r| r.full_path());
        assert_eq!(resolved_path.ok(), owner.map(|owner| dir.join(owner)), "{importer}");
    };

    let forward = resolver();
    for importer_and_owner in checks {
        check(&forward, importer_and_owner);
    }
    let backward = resolver();
    for importer_and_owner in checks.into_iter().rev() {
        check(&backward, importer_and_owner);
    }
}

/// A configured tsconfig stands for the whole graph of projects it references.
#[test]
fn manual_tsconfig_follows_nested_references() {
    let dir = conformance_fixture("references-nested");
    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(TsconfigDiscovery::Manual(TsconfigOptions {
            config_file: dir.join("tsconfig.json"),
            references: TsconfigReferences::Auto,
        })),
        ..ResolveOptions::default()
    });
    let owner = Ok(dir.join("owner/leaf.ts"));

    // `tsconfig.json` references `tsconfig.mid.json`, which references `tsconfig.leaf.json`.
    let tsconfig = resolver.resolve_tsconfig(dir.join("tsconfig.json")).unwrap();
    let mid = &tsconfig.references_resolved[0];
    assert_eq!(mid.path, dir.join("tsconfig.mid.json"));
    assert_eq!(mid.references_resolved[0].path, dir.join("tsconfig.leaf.json"));

    // An importing file belongs to `tsconfig.leaf.json`, which lists it.
    let resolved_path = resolver.resolve_file(dir.join("src/main.ts"), "@owner");
    assert_eq!(resolved_path.map(|r| r.full_path()), owner);

    // Without an importing file, the `paths` of every project in the graph are tried.
    let resolved_path = resolver.resolve(dir.join("src"), "@owner");
    assert_eq!(resolved_path.map(|r| r.full_path()), owner);
}

/// A file that no tsconfig lists gets the nearest tsconfig (#1345). TypeScript has such a file
/// in the project of a file that imports it, which a resolver cannot know. With strict
/// discovery the file has no tsconfig.
#[test]
fn file_no_tsconfig_lists_gets_the_nearest_tsconfig() {
    #[rustfmt::skip]
    let cases = [
        // `tsconfig.json` has `include: ["src"]`.
        ("imported-outside-include", "scripts/tool.ts", "@/x", "lib/x.ts"),
        // `tsconfig.json` has `files: []` and references a project that does not list the
        // importer either. The `paths` are those of `tsconfig.json` itself.
        ("solution-unowned-file", "stories/story.ts", "@app/util", "src/libs/util.ts"),
    ];
    for (scenario, importer, specifier, expected) in cases {
        let dir = conformance_fixture(scenario);
        let importer = dir.join(importer);

        let resolved = resolver().resolve_file(&importer, specifier).map(|r| r.full_path());
        assert_eq!(resolved, Ok(dir.join(expected)), "{scenario}");

        let resolved = strict_resolver().resolve_file(&importer, specifier).map(|r| r.full_path());
        assert_eq!(resolved, Err(ResolveError::NotFound(specifier.into())), "{scenario} strict");
    }
}

/// The nearest tsconfig is the last resort. A tsconfig further up that lists the file comes
/// first, as it does in TypeScript, whatever the mode.
#[test]
fn tsconfig_that_lists_the_file_comes_before_the_nearest_one() {
    let dir = conformance_fixture("ancestor-config-owns-file");
    // `app/tsconfig.json` has `include: ["src"]`, `tsconfig.json` includes everything.
    let importer = dir.join("app/scripts/tool.ts");
    for resolver in [resolver(), strict_resolver()] {
        let resolved = resolver.resolve_file(&importer, "@owner").map(|r| r.full_path());
        assert_eq!(resolved, Ok(dir.join("owner/root.ts")));
    }

    // No tsconfig lists a `.svelte` file, so this one stays with the nearest tsconfig. The
    // one further up would list it only if TypeScript compiled it, which does not count.
    let importer = dir.join("app/scripts/widget.svelte");
    let resolved = resolver().resolve_file(&importer, "@owner").map(|r| r.full_path());
    assert_eq!(resolved, Ok(dir.join("app/owner/app.ts")));
    let resolved = strict_resolver().resolve_file(&importer, "@owner").map(|r| r.full_path());
    assert_eq!(resolved, Err(ResolveError::NotFound("@owner".into())));
}

/// `tsconfig.json` only references `tsconfig.app.json`, whose `include: ["src"]` turns the
/// importers down for their extension alone: a `.svelte` file, and a `.js` file without
/// `allowJs`. They get `tsconfig.app.json` and its `paths` rather than `tsconfig.json`, which
/// has none. With strict discovery they have no tsconfig.
#[test]
fn file_typescript_does_not_compile_gets_the_project_around_it() {
    let dir = conformance_fixture("solution-non-typescript-file");
    for importer in ["src/App.svelte", "src/legacy.js"] {
        let importer = dir.join(importer);

        let resolved = resolver().resolve_file(&importer, "@/a").map(|r| r.full_path());
        assert_eq!(resolved, Ok(dir.join("src/a.ts")), "{importer:?}");

        let resolved = strict_resolver().resolve_file(&importer, "@/a").map(|r| r.full_path());
        assert_eq!(resolved, Err(ResolveError::NotFound("@/a".into())), "{importer:?} strict");
    }
}

/// `include` and `exclude` list the files TypeScript lists. Each case is a file of a conformance
/// scenario and what its import resolves to with strict discovery, where a file that the
/// tsconfig does not list has no tsconfig and so no `paths`.
#[test]
fn include_and_exclude_follow_typescript() {
    #[rustfmt::skip]
    let cases = [
        // Wildcards skip directories and files starting with a dot.
        ("hidden-directory-default-include", ".storybook/main.ts", "@/a", None),
        ("hidden-directory-default-include", ".hidden.ts", "@/a", None),
        ("hidden-directory-glob-include", ".test/fails.ts", "~/src/works", None),
        // `include: [".storybook/**/*"]` names the directory.
        ("hidden-directory-named-include", ".storybook/main.ts", "@/a", Some("src/a.ts")),
        ("hidden-directory-named-include", ".storybook/.generated/gen.ts", "@/a", None),
        // `include: [".config"]` names a file: a name with a dot is not taken for a directory.
        ("hidden-directory-named-include", ".config/tool.ts", "@/a", None),
        // Wildcards skip package directories.
        ("package-directories", "bower_components/widget/index.ts", "@/a", None),
        ("package-directories", "jspm_packages/widget/index.ts", "@/a", None),
        // Wildcards skip `.min.js` files, unless the pattern names `.min.js`.
        ("min-js-excluded", "src/lib.min.js", "@/a", None),
        ("min-js-excluded", "vendor/lib.min.js", "@/a", Some("src/a.ts")),
        // `exclude` covers everything below what it matches.
        ("exclude-directory-and-glob", "src/v1.0/old.ts", "@/a", None),
        ("exclude-directory-and-glob", "src/x/__tests__/deep/t.ts", "@/a", None),
        // Without `exclude`, `outDir` and `declarationDir` are excluded.
        ("out-dir-default-exclude", "dist/gen.ts", "@/a", None),
        ("out-dir-inherited", "dist/gen.ts", "@/a", None),
        ("out-dir-inherited", "types/gen.ts", "@/a", None),
        ("out-dir-inherited", "src/b.ts", "@/a", Some("src/a.ts")),
        ("exclude-empty-keeps-out-dir", "dist/gen.ts", "@/a", Some("src/a.ts")),
        // `src/**`, `lib/**/../lib` and `tools/*.{ts,tsx}` list nothing.
        ("include-specs-that-match-nothing", "src/b.ts", "@/a", None),
        ("include-specs-that-match-nothing", "lib/b.ts", "@/a", None),
        ("include-specs-that-match-nothing", "tools/b.ts", "@/a", None),
    ];
    for (scenario, importer, specifier, expected) in cases {
        let dir = conformance_fixture(scenario);
        let importer = dir.join(importer);

        let resolved = strict_resolver().resolve_file(&importer, specifier).map(|r| r.full_path());
        let expected = expected
            .map(|path| dir.join(path))
            .ok_or_else(|| ResolveError::NotFound(specifier.into()));
        assert_eq!(resolved, expected, "{importer:?}");

        // By default each of these files has the tsconfig, as the nearest one.
        let resolved = resolver().resolve_file(&importer, specifier);
        assert!(resolved.is_ok(), "{importer:?} by default");
    }
}

/// A file may be given with a `.` or a `..` in its path, or with a separator too many. It is
/// the file that `files` and `include` list under its plain path.
#[test]
fn importer_path_is_normalized() {
    #[rustfmt::skip]
    let cases = [
        // `files: ["src/main.ts"]`
        ("files-list", ["src/main.ts", "src/./main.ts", "./src/main.ts", "src//main.ts", "shared/../src/main.ts"], "shared/a.ts"),
        // No `include`, which is `**/*`.
        ("out-dir-inherited", ["src/b.ts", "src/./b.ts", "./src/b.ts", "src//b.ts", "dist/../src/b.ts"], "src/a.ts"),
    ];
    for (scenario, importers, expected) in cases {
        let dir = conformance_fixture(scenario);
        for importer in importers {
            let path =
                strict_resolver().resolve_file(dir.join(importer), "@/a").map(|r| r.full_path());
            assert_eq!(path, Ok(dir.join(expected)), "{scenario} {importer}");
        }
    }
}

/// A path may begin with two separators: on Windows a path on a network share does, and so
/// does a canonicalized path (`\\?\C:\project`). The `include` of its tsconfig, which begins
/// the same way, still lists it.
#[test]
fn importer_path_with_a_network_root() {
    let dir = conformance_fixture("out-dir-inherited");
    let assert_resolved = |dir: &Path| {
        let path = strict_resolver().resolve_file(dir.join("src").join("b.ts"), "@/a");
        let path = path.map(|r| r.full_path());
        assert!(path.as_ref().is_ok_and(|path| path.ends_with("src/a.ts")), "{dir:?} {path:?}");
    };

    // `\\?\C:\…` on Windows.
    assert_resolved(&fs::canonicalize(&dir).unwrap());

    // Elsewhere, `//home` is `/home`.
    #[cfg(not(windows))]
    assert_resolved(Path::new(&format!("/{}", dir.display())));
}

/// A configured tsconfig may be given as a path relative to the working directory. Its
/// `include`, and that of the tsconfigs it references, still match the importing files, whose
/// paths are absolute.
#[test]
fn manual_tsconfig_given_as_a_relative_path() {
    let scenario = "fixtures/tsconfig-conformance/references-nested";
    let dir = env::current_dir().unwrap().join(scenario);
    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(TsconfigDiscovery::Manual(TsconfigOptions {
            config_file: PathBuf::from(scenario).join("tsconfig.json"),
            references: TsconfigReferences::Auto,
        })),
        ..ResolveOptions::default()
    });

    // `tsconfig.leaf.json`, two references away, lists the importer and has the `paths`.
    // The result is relative to the working directory, as the tsconfig is.
    let path = resolver.resolve_file(dir.join("src/main.ts"), "@owner").unwrap().full_path();
    assert_eq!(env::current_dir().unwrap().join(path), dir.join("owner/leaf.ts"));
}

/// `jsconfig.json` is found like `tsconfig.json` (#1478), and has `allowJs` on.
#[test]
fn jsconfig_is_discovered() {
    let new_resolver = |tsconfig| {
        Resolver::new(ResolveOptions {
            extensions: vec![".ts".into(), ".js".into()],
            tsconfig: Some(tsconfig),
            ..ResolveOptions::default()
        })
    };
    let strict = new_resolver(TsconfigDiscovery::AutoStrict);
    let default = new_resolver(TsconfigDiscovery::Auto);

    #[rustfmt::skip]
    let cases = [
        // A `jsconfig.json` on its own.
        ("jsconfig", "src/a.js", "s/b", "src/b.js"),
        // Beside a `tsconfig.json`, which lists the TypeScript file and not the JavaScript one.
        ("jsconfig-beside-tsconfig", "src/a.ts", "@owner", "owner/tsconfig.ts"),
        ("jsconfig-beside-tsconfig", "src/b.js", "@owner", "owner/jsconfig.ts"),
        // Above a `tsconfig.json` with `include: ["src"]`.
        ("jsconfig-above-tsconfig", "app/src/index.ts", "@owner", "app/owner/tsconfig.ts"),
        ("jsconfig-above-tsconfig", "app/scripts/tool.js", "@owner", "owner/jsconfig.ts"),
        ("jsconfig-above-tsconfig", "app/scripts/tool-types.ts", "@owner", "owner/jsconfig.ts"),
        // The `allowJs: false` that it inherits does not turn `allowJs` off.
        ("jsconfig-extends-allow-js-false", "src/a.js", "@/b", "src/b.js"),
    ];
    for (scenario, importer, specifier, expected) in cases {
        let dir = conformance_fixture(scenario);
        for resolver in [&strict, &default] {
            let resolved =
                resolver.resolve_file(dir.join(importer), specifier).map(|r| r.full_path());
            assert_eq!(resolved, Ok(dir.join(expected)), "{scenario} {importer}");
        }
    }

    // Its own `allowJs: false` does.
    let dir = conformance_fixture("jsconfig-allow-js-false");
    let resolved = strict.resolve_file(dir.join("src/a.js"), "@/b").map(|r| r.full_path());
    assert_eq!(resolved, Err(ResolveError::NotFound("@/b".into())));
}

#[test]
fn explicit_null_is_not_inherited() {
    let strict = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into(), ".js".into()],
        tsconfig: Some(TsconfigDiscovery::AutoStrict),
        ..ResolveOptions::default()
    });

    #[rustfmt::skip]
    let cases = [
        // `paths: null` clears the inherited `paths`.
        ("extends-paths-null", "src/b.ts", "@/a", None),
        // In an `extends` array it clears the `paths` of the tsconfigs before it,
        ("extends-array-null/direct", "src/b.ts", "@/a", None),
        // unless the `null` is in a tsconfig further down or further to the front.
        ("extends-array-null/indirect", "src/b.ts", "@/a", Some("src/a.ts")),
        ("extends-array-null/reversed", "src/b.ts", "@/a", Some("src/a.ts")),
        // `files`, `include` and `exclude` set to `null` are back at their default, so the
        // tsconfig lists these files.
        ("extends-specs-null/include", "scripts/tool.ts", "@/a", Some("src/a.ts")),
        ("extends-specs-null/exclude", "src/generated/gen.ts", "@/a", Some("src/a.ts")),
        ("extends-specs-null/files", "src/b.ts", "@/a", Some("src/a.ts")),
        // An `outDir` that is not inherited is not excluded.
        ("extends-out-dir-null", "dist/gen.ts", "@/a", Some("src/a.ts")),
        // Without the inherited `baseUrl`, `paths` are relative to the tsconfig they are in.
        ("extends-base-url-null", "src/b.ts", "@/a", Some("src/a.ts")),
        // `allowJs: null` in a `jsconfig.json` counts when it extends another tsconfig.
        ("jsconfig-allow-js-null/alone", "src/a.js", "@/b", Some("src/b.js")),
        ("jsconfig-allow-js-null/extending", "src/a.js", "@/b", None),
        // `null` in place of an object or an array reads as a missing key.
        ("null-compiler-options-and-references", "options/b.ts", "@/a", Some("src/a.ts")),
        ("null-compiler-options-and-references", "references/b.ts", "@/a", Some("src/a.ts")),
    ];
    for (scenario, importer, specifier, expected) in cases {
        let dir = conformance_fixture(scenario);
        let resolved = strict.resolve_file(dir.join(importer), specifier).map(|r| r.full_path());
        let expected = expected
            .map(|expected| dir.join(expected))
            .ok_or_else(|| ResolveError::NotFound(specifier.into()));
        assert_eq!(resolved, expected, "{scenario} {importer}");
    }
}

#[test]
fn module_suffixes_from_tsconfig() {
    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into(), ".tsx".into(), ".d.ts".into()],
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    });
    let dir = conformance_fixture("module-suffixes");

    #[rustfmt::skip]
    let cases = [
        // `moduleSuffixes: [".ios", ""]`: the suffix goes before the extension,
        ("src/main.ts", "./util", Some("src/util.ios.ts")),
        ("src/main.ts", "./util.ts", Some("src/util.ios.ts")),
        ("src/main.ts", "./decl", Some("src/decl.ios.d.ts")),
        ("src/main.ts", "./directory", Some("src/directory/index.ios.ts")),
        // also for the `main` and the `exports` of a package.
        ("src/main.ts", "main-pkg", Some("node_modules/main-pkg/lib/index.ios.ts")),
        ("src/main.ts", "exports-pkg", Some("node_modules/exports-pkg/src/index.ios.ts")),
        // `""` is the file without a suffix.
        ("src/main.ts", "./plain", Some("src/plain.ts")),
        // Every suffix is tried with an extension before the next extension is.
        ("src/main.ts", "./order", Some("src/order.ts")),
        // A tsconfig inherits the suffixes, replaces them, or clears them with `null`.
        ("inherited/src/main.ts", "./thing", Some("inherited/src/thing.ios.ts")),
        ("overridden/src/main.ts", "./thing", Some("overridden/src/thing.native.ts")),
        ("cleared/src/main.ts", "./thing", Some("cleared/src/thing.ts")),
        // `moduleSuffixes: [".native"]`: without `""`, the file without a suffix is not found.
        ("no-empty-suffix/src/main.ts", "./suffixed", Some("no-empty-suffix/src/suffixed.native.ts")),
        ("no-empty-suffix/src/main.ts", "./plain", None),
    ];
    for (importer, specifier, expected) in cases {
        let path = resolver.resolve_file(dir.join(importer), specifier).map(|r| r.full_path());
        let expected = expected
            .map(|expected| dir.join(expected))
            .ok_or_else(|| ResolveError::NotFound(specifier.into()));
        assert_eq!(path, expected, "{importer} {specifier}");

        // Declaration files are resolved with the same suffixes.
        let path = resolver.resolve_dts(dir.join(importer), specifier).map(|r| r.full_path());
        assert_eq!(path, expected, "resolve_dts {importer} {specifier}");
    }

    // A file TypeScript does not resolve is found by its own name, with or without `""`.
    let importer = dir.join("no-empty-suffix/src/main.ts");
    let path = resolver.resolve_file(importer, "./style.css").map(|r| r.full_path());
    assert_eq!(path, Ok(dir.join("no-empty-suffix/src/style.css")));

    // A tsconfig that is configured applies to `resolve` too.
    let manual = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(TsconfigDiscovery::Manual(TsconfigOptions {
            config_file: dir.join("tsconfig.json"),
            references: TsconfigReferences::Auto,
        })),
        ..ResolveOptions::default()
    });
    let path = manual.resolve(dir.join("src"), "./util").map(|r| r.full_path());
    assert_eq!(path, Ok(dir.join("src/util.ios.ts")));
    let path = manual.resolve_dts(dir.join("src/main.ts"), "./util").map(|r| r.full_path());
    assert_eq!(path, Ok(dir.join("src/util.ios.ts")));
}

/// With `moduleSuffixes: [".ios", ""]`, the file that stands for `./name` is `name.ios.ts` and
/// then `name.ts`. Each is looked up in the browser field of `package.json` before it is
/// looked for, like a file that is found without suffixes.
#[test]
fn module_suffixes_go_through_the_browser_field() {
    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into()],
        tsconfig: Some(TsconfigDiscovery::Auto),
        alias_fields: vec![vec!["browser".into()]],
        ..ResolveOptions::default()
    });
    let dir = conformance_fixture("module-suffixes").join("browser-field");
    let resolve = |specifier: &str| {
        resolver.resolve_file(dir.join("src/main.ts"), specifier).map(|r| r.full_path())
    };

    // `"./src/ignored.ios.ts": false`
    assert_eq!(resolve("./ignored"), Err(ResolveError::Ignored(dir.join("src/ignored.ios.ts"))));
    // `"./src/replaced.ios.ts": "./src/replacement.ts"`
    assert_eq!(resolve("./replaced"), Ok(dir.join("src/replacement.ts")));
    // `"./src/plain.ts": "./src/plain.browser.ts"`, and there is no `plain.ios.ts`.
    assert_eq!(resolve("./plain"), Ok(dir.join("src/plain.browser.ts")));
    // `"./src/both.ts": "./src/plain.browser.ts"`, but `both.ios.ts` comes first.
    assert_eq!(resolve("./both"), Ok(dir.join("src/both.ios.ts")));
}

#[test]
fn custom_conditions_from_tsconfig() {
    let new_resolver = |alias_fields| {
        Resolver::new(ResolveOptions {
            extensions: vec![".ts".into()],
            tsconfig: Some(TsconfigDiscovery::Auto),
            alias_fields,
            ..ResolveOptions::default()
        })
    };
    let resolver = new_resolver(vec![]);
    let dir = conformance_fixture("custom-conditions");

    #[rustfmt::skip]
    let cases = [
        // `customConditions: ["source"]` matches in `exports` and in `imports`.
        ("src/main.ts", "dep", "node_modules/dep/source.ts"),
        ("src/main.ts", "#internal", "src/internal.source.ts"),
        // A tsconfig inherits the conditions, replaces them, or clears them with `null`.
        ("inherited/main.ts", "dep", "node_modules/dep/source.ts"),
        ("overridden/main.ts", "dep", "node_modules/dep/other.ts"),
        ("cleared/main.ts", "dep", "node_modules/dep/default.ts"),
    ];
    for (importer, specifier, expected) in cases {
        let path = resolver.resolve_file(dir.join(importer), specifier).map(|r| r.full_path());
        assert_eq!(path, Ok(dir.join(expected)), "{importer} {specifier}");

        // Declaration files are resolved with the same conditions.
        let path = resolver.resolve_dts(dir.join(importer), specifier).map(|r| r.full_path());
        assert_eq!(path, Ok(dir.join(expected)), "resolve_dts {importer} {specifier}");
    }

    // The conditions still apply after the `browser` field of a package sends the resolve
    // somewhere else: `browser-pkg` is `dep` there.
    let path = new_resolver(vec![vec!["browser".into()]])
        .resolve_file(dir.join("src/main.ts"), "browser-pkg")
        .map(|r| r.full_path());
    assert_eq!(path, Ok(dir.join("node_modules/dep/source.ts")));

    // The error for a package that exports nothing under them names them.
    let error = resolver.resolve_file(dir.join("src/main.ts"), "no-match").unwrap_err();
    let ResolveError::PackagePathNotExported { conditions, .. } = error else {
        panic!("unexpected error: {error:?}");
    };
    assert_eq!(conditions.names(), ["source"]);
}

#[test]
fn resolve_dts_discovers_the_tsconfig() {
    let dir = conformance_fixture("out-dir-inherited");
    for resolver in [resolver(), strict_resolver()] {
        let path = resolver.resolve_dts(dir.join("src/b.ts"), "@/a").map(|r| r.full_path());
        assert_eq!(path, Ok(dir.join("src/a.ts")));
    }
}
