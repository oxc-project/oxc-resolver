//! Tests for `Resolution::package_json`.

use crate::Resolver;

#[test]
fn test() {
    let f = super::fixture_root().join("integration/misc");

    let resolver = Resolver::default();

    let data = [
        (f.clone(), "package-json-nested"),
        // Nested package.json do not participate in module resolution.
        (f.clone(), "package-json-nested/foo"),
        (f.clone(), "package-json-nested/foo/bar"),
    ];

    let resolved_package_json_path = f.join("node_modules/package-json-nested/package.json");

    for (path, request) in data {
        let package_json =
            resolver.resolve(&path, request).ok().and_then(|f| f.package_json().cloned());
        let package_json_path = package_json.as_ref().map(|p| &p.path);
        let package_json_name = package_json.as_ref().and_then(|p| p.name());
        assert_eq!(package_json_path, Some(&resolved_package_json_path), "{path:?} {request}");
        assert_eq!(package_json_name, Some("package-json-nested"), "{path:?} {request}");
    }
}

/// The `package.json` of the package directory is found without reading the directories
/// between it and the resolved file.
#[test]
fn nested_directories_are_not_read() {
    use crate::ResolveContext;

    let f = super::fixture_root().join("integration/misc");
    let package = f.join("node_modules/package-json-nested");
    let request = "package-json-nested/foo/bar/baz/index.js";

    let mut ctx = ResolveContext::default();
    let resolution = Resolver::default().resolve_with_context(&f, request, None, &mut ctx).unwrap();

    assert_eq!(resolution.path(), package.join("foo/bar/baz/index.js"));
    assert_eq!(
        resolution.package_json().map(|p| p.path.clone()),
        Some(package.join("package.json"))
    );
    for nested in ["foo", "foo/bar", "foo/bar/baz"] {
        let package_json = package.join(nested).join("package.json");
        assert!(!ctx.file_dependencies.contains(&package_json), "{package_json:?}");
        assert!(!ctx.missing_dependencies.contains(&package_json), "{package_json:?}");
    }
}

/// A package directory without a `package.json` takes the one closest to it.
#[test]
fn package_directory_without_package_json() {
    let f = super::fixture_root().join("integration/misc");
    let package = f.join("node_modules/package-json-nested-only");

    let resolver = Resolver::default();

    let data = [
        ("package-json-nested-only", None),
        ("package-json-nested-only/dir/sub", Some("dir")),
        ("package-json-nested-only/dir/sub/index.js", Some("dir")),
    ];

    for (request, name) in data {
        let package_json = resolver.resolve(&f, request).unwrap().package_json().cloned();
        let package_json_path = package_json.as_ref().map(|p| p.path.clone());
        let package_json_name = package_json.as_ref().and_then(|p| p.name());
        assert_eq!(package_json_path, name.map(|_| package.join("dir/package.json")), "{request}");
        assert_eq!(package_json_name, name, "{request}");
    }
}

/// An invalid `package.json` below the package directory is not read, so it fails nothing.
#[test]
fn nested_invalid_package_json() {
    let f = super::fixture_root().join("integration/misc");
    let package = f.join("node_modules/package-json-nested-invalid");

    let resolution =
        Resolver::default().resolve(&f, "package-json-nested-invalid/invalid/index.js").unwrap();

    assert_eq!(resolution.path(), package.join("invalid/index.js"));
    assert_eq!(
        resolution.package_json().map(|p| p.path.clone()),
        Some(package.join("package.json"))
    );
}

#[test]
fn adjacent_to_node_modules() {
    let f = super::fixture_root().join("integration/misc");

    let resolver = Resolver::default();

    // populate cache
    let _ = resolver.resolve(&f, "package-json-nested");

    let path = f.join("dir-with-index");
    let request = "./index.js";
    let resolved_package_json_path = f.join("package.json");

    let package_json = resolver.resolve(&path, request).unwrap().package_json().cloned();
    let package_json_path = package_json.as_ref().map(|p| &p.path);
    let package_json_name = package_json.as_ref().and_then(|p| p.name());
    assert_eq!(package_json_path, Some(&resolved_package_json_path));
    assert_eq!(package_json_name, Some("misc"));
}

#[test]
fn package_json_with_symlinks_true() {
    use crate::ResolveOptions;

    let f = super::fixture_root().join("integration/misc");
    let resolver = Resolver::new(ResolveOptions { symlinks: true, ..ResolveOptions::default() });

    let path = f.join("dir-with-index");
    let request = "./index.js";
    let resolved_package_json_path = f.join("package.json");

    let package_json = resolver.resolve(&path, request).unwrap().package_json().cloned();
    let package_json_path = package_json.as_ref().map(|p| &p.path);
    assert_eq!(package_json_path, Some(&resolved_package_json_path));
}

#[test]
#[cfg(not(target_os = "windows"))] // MemoryFS's path separator is always `/` so the test will not pass in windows.
fn test_corrupted_package_json() {
    use std::path::Path;

    use super::memory_fs::MemoryFS;
    use crate::{ResolveError, ResolveOptions, ResolverGeneric};

    // Test scenarios for various corrupted package.json files
    let scenarios = [
        ("empty_file", "", "File is empty"),
        ("null_byte_at_start", "\0", "expected value"),
        ("json_with_embedded_null", "{\"name\":\0\"test\"}", "expected value"),
        ("trailing_comma", "{\"name\":\"test\",}", "trailing comma"),
        ("unclosed_brace", "{\"name\":\"test\"", "EOF while parsing"),
        ("invalid_escape", "{\"name\":\"test\\x\"}", "escape"),
    ];

    for (name, content, expected_message_contains) in scenarios {
        let mut fs = MemoryFS::default();

        // Write corrupted package.json
        fs.add_file(Path::new("/test/package.json"), content);

        // Create a simple index.js so resolution can proceed
        fs.add_file(Path::new("/test/index.js"), "export default 42;");

        // Create resolver with VFS
        let resolver = ResolverGeneric::new_with_file_system(fs, ResolveOptions::default());

        // Attempt to resolve - should fail with JSONError
        let result = resolver.resolve(Path::new("/test"), "./index.js");

        match result {
            Err(ResolveError::Json(json_error)) => {
                assert!(
                    json_error
                        .message
                        .to_lowercase()
                        .contains(&expected_message_contains.to_lowercase()),
                    "Test case '{name}': Expected error message to contain '{expected_message_contains}', but got: {}",
                    json_error.message
                );
                assert!(
                    json_error.path.ends_with("package.json"),
                    "Test case '{name}': Expected path to end with 'package.json', but got: {:?}",
                    json_error.path
                );
            }
            Err(other_error) => {
                panic!("Test case '{name}': Expected JSONError but got: {other_error:?}");
            }
            Ok(resolution) => {
                panic!(
                    "Test case '{name}': Expected error but resolution succeeded: {resolution:?}"
                );
            }
        }
    }
}
