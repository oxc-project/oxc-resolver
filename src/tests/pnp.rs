//! Not part of enhanced_resolve's test suite
//!
//! enhanced_resolve's test <https://github.com/webpack/enhanced-resolve/blob/main/test/pnp.test.js>
//! cannot be ported over because it uses mocks on `pnpApi` provided by the runtime.

use std::{fs, path::Path};

use crate::{AliasValue, ResolveError, ResolveError::NotFound, ResolveOptions, Resolver};

#[test]
fn pnp_basic() {
    let fixture = super::fixture_root().join("pnp");

    let resolver = Resolver::new(ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: true,
        extensions: vec![".js".into()],
        condition_names: vec!["import".into()],
        ..ResolveOptions::default()
    });

    assert_eq!(
        resolver.resolve(&fixture, "is-even").map(|r| r.full_path()),
        Ok(fixture.join(
            ".yarn/cache/is-even-npm-1.0.0-9f726520dc-2728cc2f39.zip/node_modules/is-even/index.js"
        ))
    );

    assert_eq!(
        resolver.resolve(&fixture, "lodash.zip").map(|r| r.full_path()),
        Ok(fixture.join(
            ".yarn/cache/lodash.zip-npm-4.2.0-5299417ec8-e596da80a6.zip/node_modules/lodash.zip/index.js"
        ))
    );

    assert_eq!(
        resolver
            .resolve(
                fixture.join(
                    ".yarn/cache/is-even-npm-1.0.0-9f726520dc-2728cc2f39.zip/node_modules/is-even"
                ),
                "is-odd"
            )
            .map(|r| r.full_path()),
        Ok(fixture.join(
            ".yarn/cache/is-odd-npm-0.1.2-9d980a9da8-7dc6c6fd00.zip/node_modules/is-odd/index.js"
        )),
    );

    assert_eq!(
        resolver.resolve(&fixture, "is-odd").map(|r| r.full_path()),
        Ok(fixture.join(
            ".yarn/cache/is-odd-npm-3.0.1-93c3c3f41b-89ee2e353c.zip/node_modules/is-odd/index.js"
        )),
    );

    assert_eq!(
        resolver.resolve(&fixture, "preact").map(|r| r.full_path()),
        Ok(fixture.join(
            ".yarn/cache/preact-npm-10.28.2-a02cd8b867-eb60bf526e.zip/node_modules/preact/dist/preact.mjs"
        )),
    );

    assert_eq!(
        resolver.resolve(&fixture, "preact/devtools").map(|r| r.full_path()),
        Ok(fixture.join(
            ".yarn/cache/preact-npm-10.28.2-a02cd8b867-eb60bf526e.zip/node_modules/preact/devtools/dist/devtools.mjs"
        )),
    );

    assert_eq!(
        resolver.resolve(&fixture, "pnpapi").map(|r| r.full_path()),
        Ok(fixture.join(".pnp.cjs")),
    );
}

#[test]
fn resolve_in_pnp_linked_folder() {
    let fixture = super::fixture_root().join("pnp");

    let resolver = Resolver::new(ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: true,
        extensions: vec![".js".into()],
        condition_names: vec!["import".into()],
        ..ResolveOptions::default()
    });

    assert_eq!(
        resolver.resolve(&fixture, "lib/lib.js").map(|r| r.full_path()),
        Ok(fixture.join("shared/lib.js"))
    );
}

#[test]
fn resolve_pnp_pkg_should_failed_while_disable_pnp_mode() {
    let fixture = super::fixture_root().join("pnp");

    let resolver = Resolver::default();

    assert_eq!(
        resolver.resolve(&fixture, "is-even").map(|r| r.full_path()),
        Err(NotFound("is-even".to_string()))
    );
}

#[test]
fn resolve_package_deep_link() {
    let fixture = super::fixture_root().join("pnp");

    let resolver = Resolver::new(ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: true,
        ..ResolveOptions::default()
    });

    assert_eq!(
        resolver.resolve(fixture.join("shared"), "beachball/lib/commands/bump.js").map(|r| r.full_path()),
        Ok(fixture.join(
          ".yarn/cache/beachball-npm-2.54.0-050eafd5c8-4dd08576af.zip/node_modules/beachball/lib/commands/bump.js"
      )),
    );
}

#[test]
fn resolve_pnp_nested_package_json() {
    let fixture = super::fixture_root().join("pnp");

    let resolver = Resolver::new(ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: true,
        main_fields: vec!["module".into(), "main".into()],
        ..ResolveOptions::default()
    });

    assert_eq!(
        resolver.resolve(&fixture, "@atlaskit/pragmatic-drag-and-drop/combine").map(|r| r.full_path()),
        Ok(fixture.join(
            ".yarn/cache/@atlaskit-pragmatic-drag-and-drop-npm-1.7.3-a09c04b71c-d7c6e1a2e4.zip/node_modules/@atlaskit/pragmatic-drag-and-drop/dist/esm/entry-point/combine.js"
        ))
    );
}

#[test]
fn resolve_npm_protocol_alias() {
    let fixture = super::fixture_root().join("pnp");

    let resolver = Resolver::new(ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: true,
        ..ResolveOptions::default()
    });

    assert_eq!(
        resolver.resolve(&fixture, "custom-minimist").map(|r| r.full_path()),
        Ok(fixture.join(
            ".yarn/cache/minimist-npm-1.2.8-d7af7b1dce-19d3fcdca0.zip/node_modules/minimist/index.js"
        ))
    );

    assert_eq!(
        resolver.resolve(&fixture, "@custom/pragmatic-drag-and-drop").map(|r| r.full_path()),
        Ok(fixture.join(
            ".yarn/cache/@atlaskit-pragmatic-drag-and-drop-npm-1.7.3-a09c04b71c-d7c6e1a2e4.zip/node_modules/@atlaskit/pragmatic-drag-and-drop/dist/cjs/index.js"
        ))
    );

    assert_eq!(
        resolver.resolve(&fixture, "pragmatic-drag-and-drop").map(|r| r.full_path()),
        Ok(fixture.join(
            ".yarn/cache/@atlaskit-pragmatic-drag-and-drop-npm-1.7.3-a09c04b71c-d7c6e1a2e4.zip/node_modules/@atlaskit/pragmatic-drag-and-drop/dist/cjs/index.js"
        ))
    );
}

#[test]
fn resolve_npm_protocol_alias_exports() {
    let fixture = super::fixture_root().join("pnp");

    let resolver = Resolver::new(ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: true,
        condition_names: vec!["node".into(), "require".into()],
        ..ResolveOptions::default()
    });

    // `aliased-pathe` is `npm:pathe`, whose `package.json` is named `pathe`.
    // `./utils` only exists through `exports`, there is no `utils` file or directory.
    assert_eq!(
        resolver.resolve(&fixture, "aliased-pathe").map(|r| r.full_path()),
        Ok(fixture
            .join(".yarn/cache/pathe-npm-2.0.3-0924246ee0-c118dc5a8b.zip/node_modules/pathe/dist/index.cjs"))
    );

    assert_eq!(
        resolver.resolve(&fixture, "aliased-pathe/utils").map(|r| r.full_path()),
        Ok(fixture
            .join(".yarn/cache/pathe-npm-2.0.3-0924246ee0-c118dc5a8b.zip/node_modules/pathe/dist/utils.cjs"))
    );

    // A file outside `exports` still resolves through an alias, as it did before `exports` applied
    assert_eq!(
        resolver.resolve(&fixture, "aliased-pathe/dist/utils.cjs").map(|r| r.full_path()),
        Ok(fixture
            .join(".yarn/cache/pathe-npm-2.0.3-0924246ee0-c118dc5a8b.zip/node_modules/pathe/dist/utils.cjs"))
    );

    // A package installed under its own name keeps enforcing its `exports`
    assert!(matches!(
        resolver.resolve(&fixture, "preact/dist/preact.js"),
        Err(ResolveError::PackagePathNotExported { .. })
    ));

    // `exports` take precedence over `main` (`./dist/index.cjs`)
    let resolver = resolver.clone_with_options(ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: true,
        condition_names: vec!["node".into(), "import".into()],
        ..ResolveOptions::default()
    });
    assert_eq!(
        resolver.resolve(&fixture, "aliased-pathe").map(|r| r.full_path()),
        Ok(fixture
            .join(".yarn/cache/pathe-npm-2.0.3-0924246ee0-c118dc5a8b.zip/node_modules/pathe/dist/index.mjs"))
    );
}

/// `linked-exports` is a linked package whose `package.json` has another name. Each of its
/// exports has a file named like the subpath next to `package.json`, which the file lookup finds.
#[test]
fn resolve_exports_of_package_with_another_name() {
    let fixture = super::fixture_root().join("pnp");
    let package = fixture.join("linked-exports");

    let options = ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: true,
        condition_names: vec!["node".into(), "require".into()],
        ..ResolveOptions::default()
    };
    let resolver = Resolver::new(options.clone());
    let resolve = |specifier: &str| resolver.resolve(&fixture, specifier).map(|r| r.full_path());

    assert_eq!(resolve("linked-exports/valid"), Ok(package.join("lib/valid.js")));

    // The targets `./entry/` and `./main/` are directories, not `entry.js` and `main.js`
    assert_eq!(resolve("linked-exports/entry"), Ok(package.join("entry/index.js")));
    assert_eq!(
        resolve("linked-exports/entry-file"),
        Err(NotFound("linked-exports/entry-file".to_string()))
    );

    // A directory is looked for, and the export is a file
    let context_resolver =
        resolver.clone_with_options(ResolveOptions { resolve_to_context: true, ..options.clone() });
    assert_eq!(
        context_resolver.resolve(&fixture, "linked-exports/valid").map(|r| r.full_path()),
        Ok(package.join("valid"))
    );

    // An export matches, but its target is missing
    assert_eq!(
        resolve("linked-exports/missing"),
        Err(NotFound("linked-exports/missing".to_string()))
    );

    // An export matches, but its target is invalid
    assert_eq!(
        resolve("linked-exports/invalid"),
        Err(ResolveError::InvalidPackageTarget(
            "lib/valid.js".to_string(),
            "./invalid".to_string(),
            package.join("package.json"),
        ))
    );

    // Not exported: neither `.` nor the file is in `exports`
    assert_eq!(resolve("linked-exports"), Ok(package.join("main.js")));
    assert_eq!(resolve("linked-exports/lib/valid.js"), Ok(package.join("lib/valid.js")));

    // The target is redirected to a file another package does not export. That error is not
    // about `linked-exports/browser`, which is exported.
    let browser_resolver = resolver.clone_with_options(ResolveOptions {
        alias_fields: vec![vec!["browser".into()]],
        ..options
    });
    assert!(matches!(
        browser_resolver.resolve(&fixture, "linked-exports/browser"),
        Err(ResolveError::PackagePathNotExported { subpath, .. }) if subpath == "./dist/preact.js"
    ));

    // The `browser` field of the package maps both requests to `./browser.js`. An export that
    // matches comes first, as it does in `node_modules`.
    assert_eq!(
        browser_resolver.resolve(&fixture, "linked-exports/missing").map(|r| r.full_path()),
        Err(NotFound("linked-exports/missing".to_string()))
    );
    assert_eq!(
        browser_resolver.resolve(&fixture, "linked-exports/unexported").map(|r| r.full_path()),
        Ok(package.join("browser.js"))
    );
}

#[test]
fn exports_match_the_normalized_subpath() {
    let fixture = super::fixture_root().join("pnp");
    let package = fixture.join("linked-exports");

    let resolver = Resolver::new(ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: true,
        condition_names: vec!["node".into(), "require".into()],
        ..ResolveOptions::default()
    });
    let resolve = |specifier: &str| resolver.resolve(&fixture, specifier).map(|r| r.full_path());

    // Yarn normalizes the subpath before it reads `exports`
    for specifier in [
        "linked-exports//valid",
        "linked-exports/./valid",
        "linked-exports/valid/.",
        "linked-exports/x/../valid",
        "linked-exports/../linked-exports/valid",
    ] {
        assert_eq!(resolve(specifier), Ok(package.join("lib/valid.js")), "{specifier}");
    }
    for (specifier, normalized) in [
        ("preact/", "preact"),
        ("preact//", "preact"),
        ("preact/x/..", "preact"),
        ("preact//devtools", "preact/devtools"),
    ] {
        let expected = resolve(normalized).unwrap();
        assert_eq!(resolve(specifier), Ok(expected), "{specifier}");
    }
    // A path outside the package is not looked up in its `exports`
    assert_eq!(resolve("linked-exports/../shared/lib.js"), Ok(fixture.join("shared/lib.js")));

    // A package with the same name enforces its `exports`, for the normalized subpath only: this
    // is not the export `./x/*`.
    assert_eq!(
        resolve("linked-same-name/x/file"),
        Ok(fixture.join("linked-same-name/lib/valid.js"))
    );
    for specifier in ["linked-same-name/unexported", "linked-same-name/x/../unexported"] {
        assert!(
            matches!(
                resolve(specifier),
                Err(ResolveError::PackagePathNotExported { subpath, .. }) if subpath == "./unexported"
            ),
            "{specifier}"
        );
    }
}

#[test]
fn exports_of_the_package_a_path_leads_to() {
    let fixture = super::fixture_root().join("pnp");
    let package = fixture.join("linked-exports");

    let resolver = Resolver::new(ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: true,
        condition_names: vec!["node".into(), "require".into()],
        ..ResolveOptions::default()
    });
    let resolve = |specifier: &str| resolver.resolve(&fixture, specifier).map(|r| r.full_path());

    // `..` leads to another package, whose `exports` apply
    for specifier in ["linked-same-name/../linked-exports/valid", "lib/../linked-exports/valid"] {
        assert_eq!(resolve(specifier), Ok(package.join("lib/valid.js")), "{specifier}");
    }
    assert_eq!(
        resolve("linked-same-name/../linked-exports/missing"),
        Err(NotFound("linked-same-name/../linked-exports/missing".to_string()))
    );
    // Files outside `exports` only resolve when the alias itself is requested
    assert_eq!(resolve("linked-exports/main.js"), Ok(package.join("main.js")));
    for specifier in ["linked-same-name/../linked-exports/main.js", "lib/../linked-exports/main.js"]
    {
        assert!(
            matches!(resolve(specifier), Err(ResolveError::PackagePathNotExported { .. })),
            "{specifier}"
        );
    }
    assert_eq!(resolve("linked-same-name/../shared/lib.js"), Ok(fixture.join("shared/lib.js")));

    // `exports` of a package that is not the requested one are enforced too
    for specifier in ["lib/../linked-same-name/unexported", "outer/inner/unexported"] {
        assert!(
            matches!(
                resolve(specifier),
                Err(ResolveError::PackagePathNotExported { subpath, .. }) if subpath == "./unexported"
            ),
            "{specifier}"
        );
    }

    // The workspace `inner` is nested in `outer`, which has the export `./inner/feature`
    let outer = fixture.join("outer");
    assert_eq!(resolve("outer/feature"), Ok(outer.join("from-outer.js")));
    for directory in [&fixture, &outer] {
        assert_eq!(
            resolver.resolve(directory, "outer/inner/feature").map(|r| r.full_path()),
            Ok(outer.join("inner/from-inner.js"))
        );
    }

    // So is `portal-inner` in `portal-outer`, which are in a directory named `node_modules`
    assert_eq!(
        resolve("portal-outer/inner/feature"),
        Ok(fixture.join("portals/node_modules/portal-outer/inner/from-inner.js"))
    );

    // `pnpIgnorePatterns` has this directory, so the subpath is not normalized, as in Node
    let ignored = fixture.join("ignored");
    assert_eq!(
        resolver.resolve(&ignored, "standalone/legal").map(|r| r.full_path()),
        Ok(ignored.join("legal.js"))
    );
    assert!(matches!(
        resolver.resolve(&ignored, "standalone/x/../legal"),
        Err(ResolveError::PackagePathNotExported { .. })
    ));

    // A package that refers to itself
    let same_name = fixture.join("linked-same-name");
    let resolve_self =
        |specifier: &str| resolver.resolve(&same_name, specifier).map(|r| r.full_path());
    for specifier in ["linked-same-name/x/file", "linked-same-name//x/file"] {
        assert_eq!(resolve_self(specifier), Ok(same_name.join("lib/valid.js")), "{specifier}");
    }
    assert!(matches!(
        resolve_self("linked-same-name/x/../unexported"),
        Err(ResolveError::PackagePathNotExported { .. })
    ));
    assert_eq!(
        resolve_self("linked-same-name/../linked-exports/valid"),
        Ok(package.join("lib/valid.js"))
    );
}

/// Copies the workspace `outer`, `inner` in it and the manifest, whose locations are relative.
fn copy_nested_workspaces(project: &Path) -> Resolver {
    let fixture = super::fixture_root().join("pnp");
    fs::create_dir_all(project.join("outer/inner")).unwrap();
    for file in [
        ".pnp.cjs",
        "outer/package.json",
        "outer/from-outer.js",
        "outer/inner/package.json",
        "outer/inner/from-inner.js",
    ] {
        fs::copy(fixture.join(file), project.join(file)).unwrap();
    }
    Resolver::new(ResolveOptions {
        cwd: Some(project.to_path_buf()),
        yarn_pnp: true,
        ..ResolveOptions::default()
    })
}

#[test]
fn nested_workspaces_of_other_projects() {
    let root = std::env::temp_dir().join(format!("oxc-resolver-pnp-{}", std::process::id()));
    let resolve = |resolver: &Resolver, project: &Path, specifier: &str| {
        resolver.resolve(project, specifier).map(|r| r.full_path())
    };

    // The project itself is in `node_modules`
    let project = root.join("node_modules/project");
    let resolver = copy_nested_workspaces(&project);
    let in_node_modules = resolve(&resolver, &project, "outer/inner/feature");
    // This file exists, but is in no package of the project
    fs::write(root.join("node_modules/outside.js"), "").unwrap();
    let outside = resolve(&resolver, &project, "outer/../../outside.js");

    // `outer/package.json` is invalid. It is not the one of the package that the path is in.
    let project = root.join("project");
    let resolver = copy_nested_workspaces(&project);
    fs::write(project.join("outer/package.json"), "{").unwrap();
    let invalid_outer = resolve(&resolver, &project, "outer/inner/feature");

    fs::remove_dir_all(&root).unwrap();
    for path in [in_node_modules.unwrap(), invalid_outer.unwrap()] {
        assert!(path.ends_with("outer/inner/from-inner.js"), "{}", path.display());
    }
    assert_eq!(outside, Err(NotFound("outer/../../outside.js".to_string())));
}

#[test]
fn failed_exports_do_not_change_the_file_lookup() {
    let fixture = super::fixture_root().join("pnp");
    let package = fixture.join("linked-exports");

    let options =
        ResolveOptions { cwd: Some(fixture.clone()), yarn_pnp: true, ..ResolveOptions::default() };
    let resolver = Resolver::new(options.clone());

    // `./skipped` is `["lib/valid.js?skipped#skipped", null]`: the first target is invalid and
    // skipped, the second makes the subpath not exported.
    for (specifier, query, fragment) in [
        ("linked-exports/skipped", None, None),
        ("linked-exports/skipped?query", Some("?query"), None),
        ("linked-exports/skipped?query#fragment", Some("?query"), Some("#fragment")),
        ("linked-exports/skipped#fragment", None, Some("#fragment")),
    ] {
        let resolution = resolver.resolve(&fixture, specifier).unwrap();
        assert_eq!(resolution.path(), package.join("skipped.js"), "{specifier}");
        assert_eq!(resolution.query(), query, "{specifier}");
        assert_eq!(resolution.fragment(), fragment, "{specifier}");
    }

    // `./candidates` is `["lib/valid.js?skipped#skipped", "./lib/valid.js"]`. `./fragment#input`
    // is an export of its own with a missing target, `./lib/missing.js?failed`, so the request is
    // tried again as `./fragment` with the fragment `#input`.
    for (specifier, query, fragment) in [
        ("linked-exports/candidates", None, None),
        ("linked-exports/candidates?query#input", Some("?query"), Some("#input")),
        ("linked-exports/fragment#input", None, Some("#input")),
        // There is a file `valid.js` too
        ("linked-exports/valid#input", None, Some("#input")),
        ("linked-exports/valid?query#input", Some("?query"), Some("#input")),
    ] {
        let resolution = resolver.resolve(&fixture, specifier).unwrap();
        assert_eq!(resolution.path(), package.join("lib/valid.js"), "{specifier}");
        assert_eq!(resolution.query(), query, "{specifier}");
        assert_eq!(resolution.fragment(), fragment, "{specifier}");
    }

    // `fallback` gets the query and fragment of the request, not `?failed`. The `#` is escaped to
    // only look for the export `./fragment#input`.
    let fallback_resolver = resolver.clone_with_options(ResolveOptions {
        fallback: vec![(
            "linked-exports/fragment#input$".into(),
            vec![AliasValue::from("./linked-exports/main.js")],
        )],
        ..options.clone()
    });
    let resolution =
        fallback_resolver.resolve(&fixture, "linked-exports/fragment\0#input?caller#keep").unwrap();
    assert_eq!(resolution.path(), package.join("main.js"));
    assert_eq!(resolution.query(), Some("?caller"));
    assert_eq!(resolution.fragment(), Some("#keep"));

    // The same for a package that refers to itself: `./broken` is `./missing.js?export#export`
    let fallback_resolver = resolver.clone_with_options(ResolveOptions {
        fallback: vec![(
            "outer/tmp/../broken$".into(),
            vec![AliasValue::from(fixture.join("outer/fallback.js").to_str().unwrap())],
        )],
        ..options.clone()
    });
    for directory in [fixture.clone(), fixture.join("outer")] {
        let resolution =
            fallback_resolver.resolve(&directory, "outer/tmp/../broken?caller#keep").unwrap();
        assert_eq!(resolution.path(), fixture.join("outer/fallback.js"));
        assert_eq!(resolution.query(), Some("?caller"));
        assert_eq!(resolution.fragment(), Some("#keep"));
    }

    // `.` is exported as `./index`. Without a subpath, `fully_specified` does not apply.
    let fully_specified_resolver =
        resolver.clone_with_options(ResolveOptions { fully_specified: true, ..options.clone() });
    for directory in [fixture.clone(), fixture.join("outer")] {
        for specifier in ["outer", "outer/", "outer//", "outer/x/.."] {
            assert_eq!(
                fully_specified_resolver.resolve(&directory, specifier).map(|r| r.full_path()),
                Ok(fixture.join("outer/index.js")),
                "{specifier}"
            );
        }
    }

    // `./shim#input` and `./shim` are redirected to a `./shim.js` each, and only the second one
    // exists. Trying it after the first is not a recursion.
    let browser_resolver = resolver.clone_with_options(ResolveOptions {
        alias_fields: vec![vec!["browser".into()]],
        ..options.clone()
    });
    let resolution = browser_resolver.resolve(&fixture, "linked-exports/shim#input").unwrap();
    assert_eq!(resolution.path(), package.join("shim/shim.js"));
    assert_eq!(resolution.fragment(), Some("#input"));

    // With `extension_alias`, a target that is a directory turns `fully_specified` off. The
    // request must not resolve to `directory.js`, which takes adding an extension.
    let resolver = resolver.clone_with_options(ResolveOptions {
        fully_specified: true,
        extension_alias: vec![(".js".into(), vec![".ts".into(), ".js".into()])],
        ..options
    });
    assert_eq!(
        resolver.resolve(&fixture, "linked-exports/directory").map(|r| r.full_path()),
        Err(NotFound("linked-exports/directory".to_string()))
    );
    assert_eq!(
        resolver.resolve(&fixture, "linked-exports/skipped").map(|r| r.full_path()),
        Err(NotFound("linked-exports/skipped".to_string()))
    );
}

#[test]
#[cfg(target_endian = "little")]
fn resolve_global_cache() {
    let home_dir = dirs::home_dir().unwrap();

    #[cfg(windows)]
    let global_cache = home_dir.join("AppData\\Local\\Yarn\\Berry\\cache");
    #[cfg(not(windows))]
    let global_cache = home_dir.join(".yarn/berry/cache");

    let fixture = super::fixture_root().join("pnp/global-pnp");
    let resolver = Resolver::new(ResolveOptions {
        cwd: Some(fixture),
        yarn_pnp: true,
        ..ResolveOptions::default()
    });

    assert_eq!(
        resolver
            .resolve(
                global_cache
                    .join("source-map-support-npm-0.5.21-09ca99e250-10c0.zip")
                    .join("node_modules")
                    .join("source-map-support")
                    .join(""),
                "source-map"
            )
            .map(|r| r.full_path()),
        Ok(global_cache
            .join("source-map-npm-0.6.1-1a3621db16-10c0.zip")
            .join("node_modules")
            .join("source-map")
            .join("source-map.js")),
    );
}

#[test]
fn test_resolve_tsconfig_extends_with_pnp() {
    let fixture = super::fixture_root().join("pnp");
    let resolver = Resolver::new(ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: true,
        ..ResolveOptions::default()
    });

    let resolution = resolver.resolve_tsconfig(&fixture).expect("resolved");
    let compiler_options = &resolution.compiler_options;
    assert_eq!(compiler_options.target, Some("esnext".to_string()));
}

#[test]
fn test_non_pnp_enabled_base() {
    let fixture = super::fixture_root().join("pnp");

    let base_resolver = Resolver::new(ResolveOptions::default());

    let resolver = base_resolver.clone_with_options(ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: true,
        extensions: vec![".js".into()],
        condition_names: vec!["import".into()],
        ..ResolveOptions::default()
    });

    assert_eq!(
        resolver.resolve(&fixture, "is-even").map(|r| r.full_path()),
        Ok(fixture.join(
            ".yarn/cache/is-even-npm-1.0.0-9f726520dc-2728cc2f39.zip/node_modules/is-even/index.js"
        ))
    );
}

#[test]
fn test_cache_preserved_when_not_toggling_yarn_pnp() {
    let fixture = super::fixture_root().join("pnp");

    // Start with a PnP-enabled resolver
    let base_resolver = Resolver::new(ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: true,
        extensions: vec![".js".into()],
        condition_names: vec!["import".into()],
        ..ResolveOptions::default()
    });

    // Clone with different options but keeping yarn_pnp: true
    // With the bug from 9ae9056, this would create a new cache unnecessarily
    let cloned_resolver = base_resolver.clone_with_options(ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: true,
        extensions: vec![".js".into(), ".json".into()], // Different extensions
        condition_names: vec!["import".into()],
        ..ResolveOptions::default()
    });

    // The cache should be shared (same Arc pointer)
    // This assertion would FAIL with the buggy code from 9ae9056
    assert!(
        base_resolver.shares_cache_with(&cloned_resolver),
        "Cache should be preserved when yarn_pnp is not toggled"
    );

    // Verify both resolvers still work correctly
    assert_eq!(
        cloned_resolver.resolve(&fixture, "is-even").map(|r| r.full_path()),
        Ok(fixture.join(
            ".yarn/cache/is-even-npm-1.0.0-9f726520dc-2728cc2f39.zip/node_modules/is-even/index.js"
        ))
    );
}

#[test]
fn test_cache_recreated_when_toggling_yarn_pnp_on() {
    let fixture = super::fixture_root().join("pnp");

    // Start with a non-PnP resolver
    let base_resolver = Resolver::new(ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: false,
        extensions: vec![".js".into()],
        ..ResolveOptions::default()
    });

    // Clone with yarn_pnp: true (toggle on)
    let cloned_resolver = base_resolver.clone_with_options(ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: true,
        extensions: vec![".js".into()],
        condition_names: vec!["import".into()],
        ..ResolveOptions::default()
    });

    // The cache should NOT be shared (different Arc)
    assert!(
        !base_resolver.shares_cache_with(&cloned_resolver),
        "Cache should be recreated when toggling yarn_pnp on"
    );

    // And the new resolver should work with PnP
    assert_eq!(
        cloned_resolver.resolve(&fixture, "is-even").map(|r| r.full_path()),
        Ok(fixture.join(
            ".yarn/cache/is-even-npm-1.0.0-9f726520dc-2728cc2f39.zip/node_modules/is-even/index.js"
        ))
    );
}

#[test]
fn test_cache_recreated_when_toggling_yarn_pnp_off() {
    let fixture = super::fixture_root().join("pnp");

    // Start with a PnP-enabled resolver
    let base_resolver = Resolver::new(ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: true,
        extensions: vec![".js".into()],
        condition_names: vec!["import".into()],
        ..ResolveOptions::default()
    });

    // Clone with yarn_pnp: false (toggle off)
    let cloned_resolver = base_resolver.clone_with_options(ResolveOptions {
        cwd: Some(fixture.clone()),
        yarn_pnp: false,
        extensions: vec![".js".into()],
        ..ResolveOptions::default()
    });

    // The cache should NOT be shared (different Arc)
    assert!(
        !base_resolver.shares_cache_with(&cloned_resolver),
        "Cache should be recreated when toggling yarn_pnp off"
    );

    // Verify the cloned resolver works without PnP
    assert_eq!(
        cloned_resolver.resolve(&fixture, "is-even").map(|r| r.full_path()),
        Err(crate::ResolveError::NotFound("is-even".to_string()))
    );
}
