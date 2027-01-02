//! <https://github.com/webpack/enhanced-resolve/blob/main/test/extensions.test.js>

use rustc_hash::FxHashSet;

use crate::{EnforceExtension, Resolution, ResolveContext, ResolveError, ResolveOptions, Resolver};

#[test]
fn extensions() {
    let f = super::fixture().join("extensions");

    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into(), ".js".into()],
        ..ResolveOptions::default()
    });

    #[rustfmt::skip]
    let pass = [
        ("should resolve according to order of provided extensions", "./foo", "foo.ts"),
        ("should resolve according to order of provided extensions (dir index)", "./dir", "dir/index.ts"),
        ("should resolve according to main field in module root", ".", "index.js"),
        // This is a core module
        // ("should resolve single file module before directory", "module", "node_modules/module.js"),
        ("should resolve trailing slash directory before single file", "module/", "node_modules/module/index.ts"),
    ];

    for (comment, request, expected_path) in pass {
        let resolved_path = resolver.resolve(&f, request).map(|r| r.full_path());
        let expected = f.join(expected_path);
        assert_eq!(resolved_path, Ok(expected), "{comment} {request} {expected_path}");
    }

    #[rustfmt::skip]
    let fail = [
        ("not resolve to file when request has a trailing slash (relative)", "./foo.js/", "./foo.js/".into())
    ];

    for (comment, request, expected_error) in fail {
        let resolution = resolver.resolve(&f, request);
        let error = ResolveError::NotFound(expected_error);
        assert_eq!(resolution, Err(error), "{comment} {request} {resolution:?}");
    }
}

// should default enforceExtension to true when extensions includes an empty string
#[test]
fn default_enforce_extension() {
    let f = super::fixture().join("extensions");

    let mut ctx = ResolveContext::default();
    let resolved = Resolver::new(ResolveOptions {
        extensions: vec![".ts".into(), String::new(), ".js".into()],
        ..ResolveOptions::default()
    })
    .resolve_with_context(&f, "./foo", None, &mut ctx);

    assert_eq!(resolved.map(Resolution::into_path_buf), Ok(f.join("foo.ts")));
    assert_eq!(
        ctx.file_dependencies,
        FxHashSet::from_iter([f.join("foo.ts"), f.join("package.json")])
    );
    assert!(ctx.missing_dependencies.is_empty());
}

// should respect enforceExtension when extensions includes an empty string
#[test]
fn respect_enforce_extension() {
    let f = super::fixture().join("extensions");

    let mut ctx = ResolveContext::default();
    let resolved = Resolver::new(ResolveOptions {
        enforce_extension: EnforceExtension::Disabled,
        extensions: vec![".ts".into(), String::new(), ".js".into()],
        ..ResolveOptions::default()
    })
    .resolve_with_context(&f, "./foo", None, &mut ctx);

    assert_eq!(resolved.map(Resolution::into_path_buf), Ok(f.join("foo.ts")));
    assert_eq!(
        ctx.file_dependencies,
        FxHashSet::from_iter([f.join("foo.ts"), f.join("package.json")])
    );
    assert_eq!(ctx.missing_dependencies, FxHashSet::from_iter([f.join("foo")]));
}

#[test]
fn multi_dot_extension() {
    let f = super::fixture().join("extensions");

    let resolver = Resolver::new(ResolveOptions {
        // Test for `.d.ts`, not part of enhanced-resolve.
        extensions: vec![".a.b.c".into(), ".d.ts".into(), ".ts".into(), ".js".into()],
        extension_alias: vec![(".ts".into(), vec![".ts".into(), ".d.ts".into()])],
        ..ResolveOptions::default()
    });

    #[rustfmt::skip]
    let pass = [
        ("should resolve according to order of provided extensions", "./foo", "foo.ts"),
        ("should resolve .d.ts for .ts", "./bar.ts", "bar.d.ts"),
        ("should resolve file with extension", "./app.module", "app.module.js")
    ];

    for (comment, request, expected_path) in pass {
        let resolved_path = resolver.resolve(&f, request).map(|r| r.full_path());
        let expected = f.join(expected_path);
        assert_eq!(resolved_path, Ok(expected), "{comment} {request} {expected_path}");
    }

    #[rustfmt::skip]
    let fail = [
        ("not resolve to file", "./index.", "./index.".into())
    ];

    for (comment, request, expected_error) in fail {
        let resolution = resolver.resolve(&f, request);
        let error = ResolveError::NotFound(expected_error);
        assert_eq!(resolution, Err(error), "{comment} {request} {resolution:?}");
    }
}

#[test]
#[should_panic = "All extensions must start with a leading dot"]
fn without_leading_dot() {
    let _ = Resolver::new(ResolveOptions {
        extensions: vec!["ts".into(), "js".into()],
        ..ResolveOptions::default()
    });
}

#[test]
fn extension_combinations() {
    let f = super::fixture().join("extensions");

    let resolver = Resolver::new(ResolveOptions {
        extensions: vec![".jsx".into(), ".tsx".into(), ".js".into(), ".ts".into()],
        ..ResolveOptions::default()
    });

    let pass = [
        ("should resolve file with explicit extension", "./foo.ts", "foo.ts"),
        ("should resolve directory index", "./dir/index.ts", "dir/index.ts"),
    ];

    for (comment, request, expected_path) in pass {
        let resolved_path = resolver.resolve(&f, request).map(|r| r.full_path());
        let expected = f.join(expected_path);
        assert_eq!(resolved_path, Ok(expected), "{comment} {request} {expected_path}");
    }
}

// What is found for a path is remembered. It is not what another resolver finds that shares the
// cache, nor what is found where the "browser" field or `alias` has something else.
#[test]
#[cfg(not(target_os = "windows"))] // MemoryFS's path separator is always `/`.
fn found_again() {
    use std::path::Path;

    use super::memory_fs::MemoryFS;
    use crate::{AliasValue, ResolveContext, ResolverGeneric};

    let file_system = MemoryFS::new(&[
        ("/p/package.json", r#"{ "browser": { "./mapped.js": "./a", "./ignored.ts": false } }"#),
        ("/p/a.js", ""),
        ("/p/a.ts", ""),
        ("/p/only.ts", ""),
        ("/p/mapped.js", ""),
        ("/p/ignored.ts", ""),
        ("/p/dir/index.js", ""),
        ("/p/dir/index.ts", ""),
        ("/p/dir/main.ts", ""),
    ]);
    let options = ResolveOptions {
        extensions: vec![".ts".into(), ".js".into()],
        extension_alias: vec![(".js".into(), vec![".ts".into(), ".js".into()])],
        alias_fields: vec![vec!["browser".into()]],
        ..ResolveOptions::default()
    };
    let resolver = ResolverGeneric::new_with_file_system(file_system, options.clone());
    let reversed = resolver.clone_with_options(ResolveOptions {
        extensions: vec![".js".into(), ".ts".into()],
        extension_alias: vec![],
        main_files: vec!["main".into(), "index".into()],
        ..options.clone()
    });
    let aliased = resolver.clone_with_options(ResolveOptions {
        alias: vec![("/p/a.ts".into(), vec![AliasValue::from("/p/only.ts")])],
        ..options
    });

    // What each of the three finds, where `None` is an error.
    let data = [
        ("./a", [Some("/p/a.ts"), Some("/p/a.js"), Some("/p/only.ts")]),
        ("./a.js", [Some("/p/a.ts"), Some("/p/a.js"), Some("/p/only.ts")]),
        ("./only", [Some("/p/only.ts"); 3]),
        ("./only.js", [Some("/p/only.ts"), None, Some("/p/only.ts")]),
        ("./dir", [Some("/p/dir/index.ts"), Some("/p/dir/main.ts"), Some("/p/dir/index.ts")]),
        ("./mapped", [Some("/p/a.ts"), Some("/p/a.js"), Some("/p/only.ts")]),
        ("./ignored", [None; 3]),
        ("./missing", [None; 3]),
    ];
    for _ in 0..2 {
        for (specifier, expected) in data {
            for (resolver, expected) in [&resolver, &reversed, &aliased].into_iter().zip(expected) {
                for _ in 0..2 {
                    let found = resolver.resolve("/p", specifier).ok().map(|r| r.full_path());
                    assert_eq!(found.as_deref(), expected.map(Path::new), "{specifier}");
                }
            }
        }
        resolver.clear_cache();
    }

    // The files that were looked for are reported each time.
    resolver.resolve("/p", "./only.js").unwrap();
    let mut context = ResolveContext::default();
    resolver.resolve_with_context("/p", "./dir", None, &mut context).unwrap();
    assert!(context.file_dependencies.contains(Path::new("/p/dir/index.ts")));
    assert!(context.missing_dependencies.contains(Path::new("/p/dir.ts")));
}
