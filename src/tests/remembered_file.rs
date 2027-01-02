//! A path remembers the file that was found for it, see `CachedPath::loaded`.
//! Every request here is made more than once, or after another one for the same path.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::{
    AliasValue, ResolveContext, ResolveError, ResolveOptions, Resolver, Restriction,
    TsconfigDiscovery,
};

fn fixture() -> PathBuf {
    super::fixture_root().join("unit/remembered-file")
}

fn browser() -> ResolveOptions {
    ResolveOptions { alias_fields: vec![vec!["browser".into()]], ..ResolveOptions::default() }
}

/// Resolvers that share a cache can find different files for the same path.
#[test]
fn shared_cache() {
    let f = fixture();
    let js = Resolver::default();
    let ts = js.clone_with_options(ResolveOptions {
        extensions: vec![".ts".into()],
        ..ResolveOptions::default()
    });
    let browser = js.clone_with_options(browser());
    assert!(Arc::ptr_eq(&js.cache, &ts.cache) && Arc::ptr_eq(&js.cache, &browser.cache));

    for _ in 0..2 {
        for _ in 0..2 {
            for (resolver, expected) in
                [(&js, "file.js"), (&ts, "file.ts"), (&browser, "other.js"), (&js, "file.js")]
            {
                let path = resolver.resolve(&f, "./file").map(|r| r.full_path());
                assert_eq!(path, Ok(f.join(expected)));
            }
        }
        js.clear_cache();
    }
}

/// The query of an alias belongs to the request that it makes, not to the path.
#[test]
fn alias_with_query() {
    let f = fixture();
    let absolute = |name: &str| f.join(name).to_string_lossy().into_owned();
    let resolver = Resolver::new(ResolveOptions {
        alias: vec![(absolute("file.js"), vec![AliasValue::Path(absolute("other.js?query"))])],
        ..ResolveOptions::default()
    });
    for _ in 0..2 {
        let path = resolver.resolve(&f, "./file").map(|r| r.full_path());
        assert_eq!(path, Ok(f.join("other.js?query")));
    }
}

/// `./lib/x.js` is not mapped again while the mapping to `./lib/x.js` is followed.
#[test]
fn browser_field_of_nested_package() {
    let f = fixture().join("nested");
    let resolver = Resolver::new(browser());
    for _ in 0..2 {
        for (request, expected) in [("./start.js", "lib/x.js"), ("./lib/x.js", "lib/lib/x.js")] {
            let path = resolver.resolve(&f, request).map(|r| r.full_path());
            assert_eq!(path, Ok(f.join(expected)), "{request}");
        }
    }
}

/// An import has to be fully specified, and an alias in the "browser" field does not.
#[test]
fn fully_specified() {
    let f = fixture();
    let resolver = Resolver::new(ResolveOptions {
        fully_specified: true,
        alias: vec![("alias".into(), vec![AliasValue::from("./file")])],
        ..ResolveOptions::default()
    });
    for _ in 0..2 {
        let path = resolver.resolve(&f, "alias").map(|r| r.full_path());
        assert_eq!(path, Ok(f.join("file.js")));
        let path = resolver.resolve(&f, "./file").map(|r| r.full_path());
        assert_eq!(path, Err(ResolveError::NotFound("./file".into())));
    }
}

/// `moduleSuffixes` of the tsconfig of the importing file select another file.
#[test]
fn module_suffixes() {
    let f = fixture();
    let resolver = Resolver::new(ResolveOptions {
        tsconfig: Some(TsconfigDiscovery::Auto),
        ..ResolveOptions::default()
    });
    for _ in 0..2 {
        for (file, request, expected) in [
            ("index.js", "./file", "file.js"),
            ("suffixes/index.js", "../file", "file.ios.js"),
            ("index.js", "./file", "file.js"),
        ] {
            let path = resolver.resolve_file(f.join(file), request).map(|r| r.full_path());
            assert_eq!(path, Ok(f.join(expected)), "{file}");
        }
    }
}

/// The files that were looked for are reported every time.
#[test]
fn dependencies() {
    let f = fixture();
    let resolver = Resolver::default();
    for _ in 0..2 {
        resolver.resolve(&f, "./file").unwrap();
        let mut ctx = ResolveContext::default();
        resolver.resolve_with_context(&f, "./file", None, &mut ctx).unwrap();
        assert!(ctx.file_dependencies.contains(&f.join("file.js")));
        assert!(ctx.missing_dependencies.contains(&f.join("file")));
    }
}

/// A restriction is asked every time, as it can be any function.
#[test]
fn restriction() {
    let f = fixture();
    let allowed = Arc::new(AtomicBool::new(true));
    let resolver = Resolver::new(ResolveOptions {
        restrictions: vec![Restriction::Fn(Arc::new({
            let allowed = Arc::clone(&allowed);
            move |_| allowed.load(Ordering::Relaxed)
        }))],
        ..ResolveOptions::default()
    });
    let path = resolver.resolve(&f, "./file").map(|r| r.full_path());
    assert_eq!(path, Ok(f.join("file.js")));
    allowed.store(false, Ordering::Relaxed);
    assert_eq!(resolver.resolve(&f, "./file"), Err(ResolveError::NotFound("./file".into())));
}
