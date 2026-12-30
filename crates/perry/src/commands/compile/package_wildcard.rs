//! Which entry `require` takes in a package `compilePackages` does not list.
//!
//! A `"*"` or `"@scope/*"` there is expanded into the packages the project
//! root sees. A module in another folder can see more of them. Those are
//! compiled file by file as the walk reaches them, and an `import` of one
//! needs nothing else. A `require` must still name the package's `require`
//! entry, so the CommonJS wrapper asks here about the copy it would load.

use perry_parser::reads::AskPath;
use std::collections::HashSet;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::path::Path;

use super::resolve::{
    ancestor_node_modules_dirs, has_perry_native_library, has_perry_native_module,
};

/// The wildcards of `compilePackages`, and the host's allow policy.
#[derive(Debug, Clone, Default, PartialEq, Hash)]
pub struct PackageWildcard {
    universal: bool,
    scopes: Vec<String>,
    allow: Vec<String>,
}

impl PackageWildcard {
    /// `None` when `packages` holds no wildcard.
    pub(super) fn of(packages: &HashSet<String>, allow: &[String]) -> Option<Self> {
        let universal = packages.contains("*");
        let mut scopes: Vec<String> = packages
            .iter()
            .filter_map(|p| p.strip_suffix("/*").map(str::to_string))
            .collect();
        scopes.sort();
        (universal || !scopes.is_empty()).then(|| Self {
            universal,
            scopes,
            allow: allow.to_vec(),
        })
    }

    fn selects(&self, name: &str) -> bool {
        self.universal
            || self.scopes.iter().any(|scope| {
                name.strip_prefix(scope.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
            })
    }

    /// Asked of one installed copy, the one a module in `module_dir` loads:
    /// another copy of the package may hold a native addon. A package Perry
    /// implements itself, or that holds one, keeps its own route.
    fn takes_copy_beside(&self, package: &str, module_dir: &Path) -> bool {
        self.selects(package)
            && super::allowlist_matches(package, &self.allow)
            && !perry_hir::is_native_module(package)
            && ancestor_node_modules_dirs(module_dir)
                .into_iter()
                .map(|node_modules| node_modules.join(package))
                .find(|root| root.ask_is_dir())
                .is_some_and(|root| {
                    !has_perry_native_library(&root)
                        && !has_perry_native_module(&root)
                        && !super::collect_modules::package_has_unsupported_node_addon(&root)
                })
    }
}

/// The packages whose `require` entry a CommonJS module takes.
#[derive(Clone, Copy)]
pub(crate) struct RequirePackages<'a> {
    pub(super) listed: &'a HashSet<String>,
    pub(super) wildcard: Option<&'a PackageWildcard>,
    /// `@parcel/watcher` is the npm original, not Perry's facade.
    pub(super) watcher_original: bool,
    /// Where an import that is found nowhere else is looked up.
    pub(super) project_root: Option<&'a Path>,
    pub(super) bunfs_root: Option<&'a Path>,
}

impl<'a> From<&'a HashSet<String>> for RequirePackages<'a> {
    fn from(listed: &'a HashSet<String>) -> Self {
        Self {
            listed,
            wildcard: None,
            watcher_original: false,
            project_root: None,
            bunfs_root: None,
        }
    }
}

impl RequirePackages<'_> {
    /// Tells apart two sets of packages.
    pub(super) fn digest(&self) -> u64 {
        let hasher = BuildHasherDefault::<DefaultHasher>::default();
        (self.listed.iter()).fold(hasher.hash_one(self.wildcard), |all, name| {
            all.wrapping_add(hasher.hash_one(name))
        })
    }

    pub(super) fn takes(&self, package: &str, source_path: &Path) -> bool {
        self.listed.contains("*")
            || self.listed.contains(package)
            || self.wildcard.is_some_and(|wildcard| {
                source_path
                    .parent()
                    .is_some_and(|dir| wildcard.takes_copy_beside(package, dir))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(dir: &Path, name: &str, addon: bool) {
        let root = dir.join("node_modules").join(name);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("package.json"), format!(r#"{{"name":"{name}"}}"#)).unwrap();
        if addon {
            std::fs::write(root.join("binding.gyp"), "{}").unwrap();
        }
    }

    fn takes(tokens: &[&str], allow: &[&str], package: &str, module: &Path) -> bool {
        let tokens: HashSet<String> = tokens.iter().map(|t| t.to_string()).collect();
        let allow: Vec<String> = allow.iter().map(|t| t.to_string()).collect();
        let wildcard = PackageWildcard::of(&tokens, &allow);
        let listed = tokens.into_iter().filter(|t| !t.contains('*')).collect();
        RequirePackages {
            listed: &listed,
            wildcard: wildcard.as_ref(),
            watcher_original: false,
            project_root: None,
            bunfs_root: None,
        }
        .takes(package, module)
    }

    #[test]
    fn the_wildcard_and_the_policy_decide_about_a_package_beside_a_module() {
        let dir = tempfile::tempdir().unwrap();
        package(&dir.path().join("sub"), "nested", false);
        package(&dir.path().join("sub"), "@scope/nested", false);
        let module = dir.path().join("sub/entry.cjs");
        assert!(takes(&["*"], &["*"], "nested", &module));
        assert!(takes(&["*"], &["nested"], "nested", &module));
        assert!(takes(&["@scope/*"], &["*"], "@scope/nested", &module));
        assert!(!takes(&["@scope/*"], &["*"], "nested", &module));
        assert!(!takes(&["*"], &["other"], "nested", &module));
        assert!(!takes(&["other"], &["*"], "nested", &module));
        assert!(!takes(&["*"], &["*"], "missing", &module));
        assert!(!takes(&["*"], &["*"], "nested", &dir.path().join("a.cjs")));
    }

    /// One copy of a package holds a native addon, another does not.
    #[test]
    fn a_native_addon_counts_for_its_own_copy() {
        let dir = tempfile::tempdir().unwrap();
        for (pure, addon) in [("a", "b"), ("b", "a")] {
            let root = dir.path().join(format!("{pure}{addon}"));
            package(&root.join(pure), "nat", false);
            package(&root.join(addon), "nat", true);
            for _ in 0..2 {
                assert!(takes(&["*"], &["*"], "nat", &root.join(pure).join("m.cjs")));
                assert!(!takes(
                    &["*"],
                    &["*"],
                    "nat",
                    &root.join(addon).join("m.cjs")
                ));
            }
        }
    }
}
