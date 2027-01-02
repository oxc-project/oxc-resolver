use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    error::ResolveError,
    tsconfig::{TsConfig, TsconfigModuleOptions},
};

#[derive(Debug, Default, Clone)]
pub struct ResolveContext<'a> {
    pub fully_specified: bool,

    pub query: Option<String>,

    pub fragment: Option<String>,

    /// Files that was found on file system.
    pub file_dependencies: Option<Vec<PathBuf>>,

    /// Dependencies that was not found on file system.
    pub missing_dependencies: Option<Vec<PathBuf>>,

    /// The current resolving alias for bailing recursion alias.
    pub resolving_alias: Option<String>,

    /// How many files were looked for, to remember which of them was there. `None` when that is
    /// not to be remembered: the "browser" field or `alias` had something else for one of them.
    pub candidates: Option<u8>,

    /// For avoiding infinite recursion, which will cause stack overflow.
    pub depth: u8,

    pub resolve_file: bool,

    /// The importing file, for the first lookup in a package map.
    pub package_map_parent: Option<&'a Path>,

    /// Matching an "imports" key that can end with the query or fragment of the request.
    pub imports_postfix: bool,

    /// `customConditions` and `moduleSuffixes` of the tsconfig the resolve started with.
    ///
    /// They are kept here and not read off the tsconfig that is passed along, because they
    /// also go for the parts of a resolve that are not given a tsconfig.
    pub tsconfig_module_options: Option<Arc<TsconfigModuleOptions>>,

    /// The tsconfig `resolve_dts` takes `paths` and `baseUrl` from.
    pub dts_tsconfig: Option<Arc<TsConfig>>,
}

impl ResolveContext<'_> {
    pub fn with_fully_specified(&mut self, yes: bool) {
        self.fully_specified = yes;
    }

    pub fn with_query_fragment(&mut self, query: Option<&str>, fragment: Option<&str>) {
        if let Some(query) = query {
            self.query.replace(query.to_string());
        }
        if let Some(fragment) = fragment {
            self.fragment.replace(fragment.to_string());
        }
    }

    pub fn init_file_dependencies(&mut self) {
        self.file_dependencies.replace(vec![]);
        self.missing_dependencies.replace(vec![]);
    }

    pub fn add_file_dependency(&mut self, dep: &Path) {
        if let Some(deps) = &mut self.file_dependencies {
            deps.push(dep.to_path_buf());
        }
    }

    pub fn add_missing_dependency(&mut self, dep: &Path) {
        if let Some(deps) = &mut self.missing_dependencies {
            deps.push(dep.to_path_buf());
        }
    }

    /// Whether `key` is one of the `customConditions` of the tsconfig.
    pub fn is_custom_condition(&self, key: &str) -> bool {
        self.tsconfig_module_options
            .as_ref()
            .is_some_and(|options| options.custom_conditions.iter().any(|c| c == key))
    }

    /// The tsconfig options, when it has `moduleSuffixes`.
    pub fn module_suffixes(&self) -> Option<Arc<TsconfigModuleOptions>> {
        self.tsconfig_module_options
            .as_ref()
            .filter(|options| !options.module_suffixes.is_empty())
            .cloned()
    }

    pub fn with_resolving_alias(&mut self, alias: String) {
        self.resolving_alias = Some(alias);
    }

    /// Increases the context's depth in order to detect recursion.
    ///
    /// ### Errors
    ///
    /// * [ResolveError::Recursion]
    pub fn test_for_infinite_recursion(&mut self) -> Result<(), ResolveError> {
        self.depth += 1;
        // 64 should be more than enough for detecting infinite recursion.
        if self.depth > 64 {
            return Err(ResolveError::Recursion);
        }
        Ok(())
    }
}
