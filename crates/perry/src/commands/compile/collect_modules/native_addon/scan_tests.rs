//! Which packages a `"*"` in `compilePackages` leaves out, and what it asks.

use super::*;
use perry_parser::reads::Evidence;
use std::fs;
use std::path::Path;

/// A package with a source file, a `lib` directory and `files`.
fn package(root: &Path, extra: &str, files: &[&str]) {
    fs::create_dir_all(root.join("lib")).unwrap();
    let json = format!(r#"{{"name":"pkg","version":"1.0.0"{extra}}}"#);
    fs::write(root.join("package.json"), json).unwrap();
    for file in ["index.js", "lib/util.js"].iter().chain(files) {
        let file = root.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "").unwrap();
    }
}

#[test]
fn a_wildcard_leaves_out_a_package_with_an_addon_at_every_level() {
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().join("node_modules/parent");
    let nested = parent.join("node_modules/@scope/nested");
    for marker in ["addon.node", "binding.gyp", "prebuilds/linux-x64/a.node"] {
        package(&parent, "", &[]);
        package(&nested, "", &[marker]);
        assert!(package_has_unsupported_node_addon(&nested), "{marker}");
        // It is the nested package's, not that of the package around it.
        assert!(!package_has_unsupported_node_addon(&parent), "{marker}");
        fs::remove_dir_all(&nested).unwrap();
    }
    // Only the search of a package that is named exactly goes deeper.
    package(&nested, "", &["build/Release/addon.node"]);
    assert!(!package_has_unsupported_node_addon(&nested));
    assert_eq!(node_addon_marker(&nested).unwrap().0, "*.node");
}

#[test]
fn a_package_with_a_perry_library_and_a_directory_named_node_are_no_addon() {
    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("library");
    let extra = r#","perry":{"nativeLibrary":{}}"#;
    package(&library, extra, &["addon.node"]);
    assert!(!package_has_unsupported_node_addon(&library));
    let directory = dir.path().join("directory");
    package(&directory, "", &["for.node/index.js"]);
    assert!(!package_has_unsupported_node_addon(&directory));
}

/// A kept build asks every question again, so one for each file of each
/// installed package is most of the time of an unchanged compile.
#[test]
fn a_wildcard_asks_nothing_about_the_files_of_a_package() {
    let dir = tempfile::tempdir().unwrap();
    package(dir.path(), "", &["README.md", "tsconfig.json"]);
    let (addon, log) = Evidence::of(true, || package_has_unsupported_node_addon(dir.path()));
    assert!(!addon);
    let mut names: Vec<_> = (log.files().unwrap().iter())
        .map(|read| read.path.strip_prefix(dir.path()).unwrap().to_owned())
        .collect();
    names.sort();
    names.dedup();
    let expected = ["", "binding.gyp", "package.json", "prebuilds"];
    assert_eq!(names, expected.map(PathBuf::from));
}
