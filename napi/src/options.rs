use std::{collections::HashMap, ffi::CStr, path::PathBuf, ptr, sync::Arc};

use napi::{Either, Status, bindgen_prelude::FromNapiValue, check_status, sys};
use napi_derive::napi;
use regress::Regex;

/// Module Resolution Options
///
/// Options are directly ported from [enhanced-resolve](https://github.com/webpack/enhanced-resolve#resolver-options).
///
/// See [webpack resolve](https://webpack.js.org/configuration/resolve/) for information and examples
#[derive(Debug, Clone)]
#[napi(object, object_to_js = false)]
pub struct NapiResolveOptions {
    /// Discover tsconfig automatically or use the specified tsconfig.json path.
    ///
    /// * `'auto'`: find the tsconfig of each importing file, starting from the `tsconfig.json`
    ///   or `jsconfig.json` nearest to it. A file that no tsconfig lists in `files` or
    ///   `include` gets the nearest one. This works with `resolveFileSync` and
    ///   `resolveFileAsync`.
    /// * `'auto-strict'`: like `'auto'`, but a file that no tsconfig lists gets no tsconfig.
    /// * `TsconfigOptions`: use the given tsconfig for every importing file.
    ///
    /// Default `None`
    #[napi(ts_type = "'auto' | 'auto-strict' | TsconfigOptions")]
    pub tsconfig: Option<Either<String, TsconfigOptions>>,

    /// Alias for [ResolveOptions::alias] and [ResolveOptions::fallback].
    ///
    /// For the second value of the tuple, `None -> AliasValue::Ignore`, Some(String) ->
    /// AliasValue::Path(String)`
    /// Create aliases to import or require certain modules more easily.
    /// A trailing $ can also be added to the given object's keys to signify an exact match.
    /// Default `{}`
    pub alias: Option<HashMap<String, Vec<Option<String>>>>,

    /// A list of alias fields in description files.
    /// Specify a field, such as `browser`, to be parsed according to [this specification](https://github.com/defunctzombie/package-browser-field-spec).
    /// Can be a path to json object such as `["path", "to", "exports"]`.
    ///
    /// Default `[]`
    #[napi(ts_type = "(string | string[])[]")]
    pub alias_fields: Option<Vec<StrOrStrListType>>,

    /// Condition names for exports field which defines entry points of a package.
    /// The key order in the exports field is significant. During condition matching, earlier entries have higher priority and take precedence over later entries.
    ///
    /// Default `[]`
    pub condition_names: Option<Vec<String>>,

    /// If true, it will not allow extension-less files.
    /// So by default `require('./foo')` works if `./foo` has a `.js` extension,
    /// but with this enabled only `require('./foo.js')` will work.
    ///
    /// Default to `true` when [ResolveOptions::extensions] contains an empty string.
    /// Use `Some(false)` to disable the behavior.
    /// See <https://github.com/webpack/enhanced-resolve/pull/285>
    ///
    /// Default None, which is the same as `Some(false)` when the above empty rule is not applied.
    pub enforce_extension: Option<EnforceExtension>,

    /// A list of exports fields in description files.
    /// Can be a path to json object such as `["path", "to", "exports"]`.
    ///
    /// Default `[["exports"]]`.
    #[napi(ts_type = "(string | string[])[]")]
    pub exports_fields: Option<Vec<StrOrStrListType>>,

    /// Fields from `package.json` which are used to provide the internal requests of a package
    /// (requests starting with # are considered internal).
    ///
    /// Can be a path to a JSON object such as `["path", "to", "imports"]`.
    ///
    /// Default `[["imports"]]`.
    #[napi(ts_type = "(string | string[])[]")]
    pub imports_fields: Option<Vec<StrOrStrListType>>,

    /// An object which maps extension to extension aliases.
    ///
    /// Default `{}`
    pub extension_alias: Option<HashMap<String, Vec<String>>>,

    /// Attempt to resolve these extensions in order.
    /// If multiple files share the same name but have different extensions,
    /// will resolve the one with the extension listed first in the array and skip the rest.
    ///
    /// Default `[".js", ".json", ".node"]`
    pub extensions: Option<Vec<String>>,

    /// Redirect module requests when normal resolving fails.
    ///
    /// Default `{}`
    pub fallback: Option<HashMap<String, Vec<Option<String>>>>,

    /// Request passed to resolve is already fully specified and extensions or main files are not resolved for it (they are still resolved for internal requests).
    ///
    /// See also webpack configuration [resolve.fullySpecified](https://webpack.js.org/configuration/module/#resolvefullyspecified)
    ///
    /// Default `false`
    pub fully_specified: Option<bool>,

    /// A list of main fields in description files
    ///
    /// Default `["main"]`.
    #[napi(ts_type = "string | string[]")]
    pub main_fields: Option<StrOrStrListType>,

    /// The filename to be used while resolving directories.
    ///
    /// Default `["index"]`
    pub main_files: Option<Vec<String>>,

    /// A list of directories to resolve modules from, can be absolute path or folder name.
    ///
    /// Default `["node_modules"]`
    #[napi(ts_type = "string | string[]")]
    pub modules: Option<StrOrStrListType>,

    /// Resolve to a context instead of a file.
    ///
    /// Default `false`
    pub resolve_to_context: Option<bool>,

    /// Prefer to resolve module requests as relative requests instead of using modules from node_modules directories.
    ///
    /// Default `false`
    pub prefer_relative: Option<bool>,

    /// Prefer to resolve server-relative urls as absolute paths before falling back to resolve in ResolveOptions::roots.
    ///
    /// Default `false`
    pub prefer_absolute: Option<bool>,

    /// A list of resolve restrictions to restrict the paths that a request can be resolved on.
    ///
    /// Each entry is one of
    /// * a string: the resolved path must be inside this directory.
    /// * a `RegExp`: the resolved path must match it. The `i`, `m`, `s`, `u` and `v` flags are
    ///   honoured; `g` and `y` are ignored.
    /// * a `Restriction` object: `{ path }` or `{ regex }`, where `regex` is the source of a
    ///   regular expression without flags.
    ///
    /// A path is allowed when it passes every restriction.
    ///
    /// Default `[]`
    #[napi(ts_type = "Array<string | RegExp | Restriction>")]
    pub restrictions: Option<Vec<RestrictionEntry>>,

    /// A list of directories where requests of server-relative URLs (starting with '/') are resolved.
    /// On non-Windows systems these requests are resolved as an absolute path first.
    ///
    /// Default `[]`
    pub roots: Option<Vec<String>>,

    /// Whether to resolve symlinks to their symlinked location.
    /// When enabled, symlinked resources are resolved to their real path, not their symlinked location.
    /// Note that this may cause module resolution to fail when using tools that symlink packages (like npm link).
    ///
    /// Default `true`
    pub symlinks: Option<bool>,

    /// Whether to read the `NODE_PATH` environment variable and append its entries to `modules`.
    ///
    /// `NODE_PATH` is a deprecated Node.js feature that is not part of ESM resolution.
    /// Set this to `false` to disable the behavior.
    ///
    /// Default `true`
    pub node_path: Option<bool>,

    /// Whether to parse [module.builtinModules](https://nodejs.org/api/module.html#modulebuiltinmodules) or not.
    /// For example, "zlib" will throw [crate::ResolveError::Builtin] when set to true.
    ///
    /// Default `false`
    pub builtin_modules: Option<bool>,

    /// Resolve [ResolveResult::moduleType].
    ///
    /// Default `false`
    pub module_type: Option<bool>,

    /// Allow `exports` field in `require('../directory')`.
    ///
    /// This is not part of the spec but some vite projects rely on this behavior.
    /// See
    /// * <https://github.com/vitejs/vite/pull/20252>
    /// * <https://github.com/nodejs/node/issues/58827>
    ///
    /// Default: `false`
    pub allow_package_exports_in_directory_resolve: Option<bool>,

    /// How `resolveDtsSync` / `resolveDtsAsync` select an entry from the package.json
    /// `typesVersions` field.
    ///
    /// * `'latest'` or `true`: match as if the compiler were newer than any version range,
    ///   e.g. `*` and `>=3.1` match, `<=5.6` doesn't.
    /// * a TypeScript version such as `'6.0.3'`: match version ranges against it,
    ///   the same as `ts.resolveModuleName` running on that version.
    /// * `false`: ignore the `typesVersions` field.
    ///
    /// Unless it is `false`, versioned types conditions such as `types@>=5.2` in
    /// `exports` / `imports` also match when their range matches and `types` is in
    /// `conditionNames`.
    ///
    /// Default `'latest'`
    #[napi(ts_type = "boolean | 'latest' | (string & {})")]
    pub types_versions: Option<Either<bool, String>>,
}

#[napi]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnforceExtension {
    Auto,
    Enabled,
    Disabled,
}

/// Restriction object for [NapiResolveOptions::restrictions].
/// Specify exactly one of `path` and `regex`.
#[napi(object)]
#[derive(Debug, Clone)]
pub struct Restriction {
    pub path: Option<String>,
    pub regex: Option<String>,
}

/// Tsconfig Options
///
/// Derived from [tsconfig-paths-webpack-plugin](https://github.com/dividab/tsconfig-paths-webpack-plugin#options)
#[napi(object)]
#[derive(Debug, Clone)]
pub struct TsconfigOptions {
    /// Allows you to specify where to find the TypeScript configuration file.
    /// You may provide
    /// * a relative path to the configuration file. It will be resolved relative to cwd.
    /// * an absolute path to the configuration file.
    pub config_file: String,

    /// Support for Typescript Project References.
    ///
    /// * `'auto'`: use the `references` field from tsconfig of `config_file`.
    #[napi(ts_type = "'auto'")]
    pub references: Option<String>,
}

/// An entry of [NapiResolveOptions::restrictions]: a path string, a `RegExp` or a [Restriction].
#[derive(Debug, Clone)]
pub enum RestrictionEntry {
    Path(String),
    Regex { source: String, flags: String },
    Object(Restriction),
}

impl RestrictionEntry {
    /// Whether `value` is an instance of the global `RegExp`.
    unsafe fn is_regexp(env: sys::napi_env, value: sys::napi_value) -> napi::Result<bool> {
        unsafe {
            let mut global = ptr::null_mut();
            check_status!(sys::napi_get_global(env, &raw mut global))?;
            let mut constructor = ptr::null_mut();
            check_status!(sys::napi_get_named_property(
                env,
                global,
                c"RegExp".as_ptr(),
                &raw mut constructor
            ))?;
            let mut result = false;
            check_status!(sys::napi_instanceof(env, value, constructor, &raw mut result))?;
            Ok(result)
        }
    }

    unsafe fn get_string_property(
        env: sys::napi_env,
        object: sys::napi_value,
        name: &CStr,
    ) -> napi::Result<String> {
        unsafe {
            let mut value = ptr::null_mut();
            check_status!(sys::napi_get_named_property(
                env,
                object,
                name.as_ptr(),
                &raw mut value
            ))?;
            String::from_napi_value(env, value)
        }
    }
}

impl FromNapiValue for RestrictionEntry {
    unsafe fn from_napi_value(env: sys::napi_env, napi_val: sys::napi_value) -> napi::Result<Self> {
        unsafe {
            let mut value_type = 0;
            check_status!(sys::napi_typeof(env, napi_val, &raw mut value_type))?;
            match value_type {
                sys::ValueType::napi_string => {
                    Ok(Self::Path(String::from_napi_value(env, napi_val)?))
                }
                sys::ValueType::napi_object if Self::is_regexp(env, napi_val)? => Ok(Self::Regex {
                    source: Self::get_string_property(env, napi_val, c"source")?,
                    flags: Self::get_string_property(env, napi_val, c"flags")?,
                }),
                sys::ValueType::napi_object => {
                    Ok(Self::Object(Restriction::from_napi_value(env, napi_val)?))
                }
                _ => Err(napi::Error::new(
                    Status::InvalidArg,
                    "A restriction must be a string, a RegExp, or an object with `path` or `regex`",
                )),
            }
        }
    }
}

fn regex_restriction(re: Regex) -> oxc_resolver::Restriction {
    oxc_resolver::Restriction::Fn(Arc::new(move |path| re.find(&path.to_string_lossy()).is_some()))
}

impl TryFrom<RestrictionEntry> for oxc_resolver::Restriction {
    type Error = napi::Error;

    fn try_from(val: RestrictionEntry) -> napi::Result<Self> {
        match val {
            RestrictionEntry::Path(path) => Ok(Self::Path(PathBuf::from(path))),
            RestrictionEntry::Regex { source, flags } => {
                Regex::with_flags(&source, flags.as_str()).map(regex_restriction).map_err(|e| {
                    napi::Error::from_reason(format!("Invalid regex /{source}/{flags}: {e}"))
                })
            }
            RestrictionEntry::Object(restriction) => restriction.try_into(),
        }
    }
}

impl TryFrom<Restriction> for oxc_resolver::Restriction {
    type Error = napi::Error;

    fn try_from(val: Restriction) -> napi::Result<Self> {
        match (val.path, val.regex) {
            (None, None) => Err(napi::Error::from_reason("Should specify path or regex")),
            (None, Some(regex)) => Regex::new(&regex)
                .map(regex_restriction)
                .map_err(|e| napi::Error::from_reason(format!("Invalid regex: {e}"))),
            (Some(path), None) => Ok(oxc_resolver::Restriction::Path(PathBuf::from(path))),
            (Some(_), Some(_)) => Err(napi::Error::from_reason(
                "Restriction can't be path and regex at the same time",
            )),
        }
    }
}

impl From<EnforceExtension> for oxc_resolver::EnforceExtension {
    fn from(val: EnforceExtension) -> Self {
        match val {
            EnforceExtension::Auto => oxc_resolver::EnforceExtension::Auto,
            EnforceExtension::Enabled => oxc_resolver::EnforceExtension::Enabled,
            EnforceExtension::Disabled => oxc_resolver::EnforceExtension::Disabled,
        }
    }
}

impl TryFrom<TsconfigOptions> for oxc_resolver::TsconfigOptions {
    type Error = napi::Error;

    fn try_from(val: TsconfigOptions) -> napi::Result<Self> {
        Ok(oxc_resolver::TsconfigOptions {
            config_file: PathBuf::from(val.config_file),
            references: match val.references {
                Some(string) if string.as_str() == "auto" => oxc_resolver::TsconfigReferences::Auto,
                Some(opt) => {
                    return Err(napi::Error::from_reason(format!(
                        "`{opt}` is not a valid option for tsconfig references"
                    )));
                }
                None => oxc_resolver::TsconfigReferences::Disabled,
            },
        })
    }
}

type StrOrStrListType = Either<String, Vec<String>>;
pub struct StrOrStrList(pub StrOrStrListType);

impl From<StrOrStrList> for Vec<String> {
    fn from(val: StrOrStrList) -> Self {
        match val {
            StrOrStrList(Either::A(s)) => Vec::from([s]),
            StrOrStrList(Either::B(a)) => a,
        }
    }
}
