use super::*;
use std::collections::BTreeMap;

#[test]
fn project_addon_require_and_resolve_share_the_authorized_id() {
    for manifest in [r#"{"name":"named-project"}"#, r#"{"private":true}"#] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("package.json"), manifest).unwrap();
        let native = dir.path().join("native");
        std::fs::create_dir(&native).unwrap();
        let addon = native.join("addon.node");
        std::fs::write(&addon, []).unwrap();
        let paths = BTreeMap::from([(addon.canonicalize().unwrap(), "native/addon.node".into())]);
        let source = "module.exports = { addon: require('./addon.node'), id: require.resolve('./addon.node') };";
        let (wrapped, offset) = wrap_commonjs_with_addon_paths(
            source,
            &native.join("index.cjs"),
            crate::commands::compile::cjs_wrap::WrapOptions {
                native_addon_paths: Some(&paths),
                ..Default::default()
            },
            &mut Vec::new(),
            None,
        );
        assert!(
            wrapped.contains("process.dlopen(nativeModule, \"$project/native/addon.node\")"),
            "{manifest}: {wrapped}"
        );
        assert!(
            wrapped.contains(
                "if (specifier === \"./addon.node\") return \"$project/native/addon.node\";"
            ),
            "{wrapped}"
        );
        assert!(offset.is_some(), "debug source mapping is retained");
    }
}

#[test]
fn exact_project_mapping_wins_over_nested_package_name() {
    let dir = tempfile::tempdir().unwrap();
    let native = dir.path().join("native");
    std::fs::create_dir(&native).unwrap();
    std::fs::write(native.join("package.json"), r#"{"name":"nested-vendor"}"#).unwrap();
    let addon = native.join("addon.node");
    std::fs::write(&addon, []).unwrap();
    let paths = BTreeMap::from([(addon.canonicalize().unwrap(), "native/addon.node".into())]);
    let (wrapped, _) = wrap_commonjs_with_addon_paths(
        "module.exports = require('./native/../native/addon.node');",
        &dir.path().join("index.cjs"),
        crate::commands::compile::cjs_wrap::WrapOptions {
            native_addon_paths: Some(&paths),
            ..Default::default()
        },
        &mut Vec::new(),
        None,
    );
    assert!(
        wrapped.contains("process.dlopen(nativeModule, \"$project/native/addon.node\")"),
        "{wrapped}"
    );
    assert!(!wrapped.contains("nested-vendor/addon.node"));
}

#[test]
fn package_addon_keeps_its_package_logical_id() {
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().join("node_modules/demo-addon");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join("package.json"), r#"{"name":"demo-addon"}"#).unwrap();
    std::fs::write(package.join("addon.node"), []).unwrap();
    let (wrapped, _) = wrap_commonjs_with_addon_paths(
        "module.exports = require('./addon.node');",
        &package.join("index.cjs"),
        crate::commands::compile::cjs_wrap::WrapOptions {
            native_addon_paths: Some(&BTreeMap::new()),
            ..Default::default()
        },
        &mut Vec::new(),
        None,
    );
    assert!(
        wrapped.contains("process.dlopen(nativeModule, \"demo-addon/addon.node\")"),
        "{wrapped}"
    );
}

#[test]
fn a_package_whose_entry_is_an_addon_loads_its_exports() {
    let dir = tempfile::tempdir().unwrap();
    let modules = dir.path().join("node_modules");
    let package = modules.join("demo-binding");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"demo-binding","main":"demo.node"}"#,
    )
    .unwrap();
    std::fs::write(package.join("demo.node"), []).unwrap();
    for specifier in ["demo-binding", "demo-binding/demo.node"] {
        let (wrapped, _) = wrap_commonjs_with_addon_paths(
            &format!("const binding = require('{specifier}'); module.exports = binding;"),
            &dir.path().join("index.cjs"),
            crate::commands::compile::cjs_wrap::WrapOptions::default(),
            &mut Vec::new(),
            None,
        );
        assert!(
            wrapped.contains("process.dlopen(nativeModule, \"demo-binding/demo.node\")"),
            "{wrapped}"
        );
        // The collector checks the approval of what the wrapper imports.
        assert!(
            wrapped
                .lines()
                .any(|line| line.starts_with("import _req_") && line.contains("demo")),
            "{wrapped}"
        );
    }
}

/// The addon's exports exist once the body's `require` ran, and the wrapper
/// imports nothing for an addon file: a class that reads its alias stays in
/// the body, and with it the alias.
#[test]
fn a_class_that_reads_an_addon_stays_in_the_body() {
    let dir = tempfile::tempdir().unwrap();
    let addon = dir.path().join("addon.node");
    std::fs::write(&addon, []).unwrap();
    let paths = BTreeMap::from([(addon.canonicalize().unwrap(), "addon.node".into())]);
    let (wrapped, _) = wrap_commonjs_with_addon_paths(
        "const addon = require('./addon.node');\nclass Plain {}\nclass Reader extends addon.Base { static made = addon.make(); }\nmodule.exports = { Plain, Reader };",
        &dir.path().join("index.cjs"),
        crate::commands::compile::cjs_wrap::WrapOptions {
            native_addon_paths: Some(&paths),
            ..Default::default()
        },
        &mut Vec::new(),
        None,
    );
    assert!(!wrapped.contains("_req_0"), "{wrapped}");
    let body = wrapped.find("const addon = require('./addon.node');");
    let at = |text: &str| wrapped.find(text);
    assert!(body.is_some(), "the alias stays in the body: {wrapped}");
    assert!(at("class Plain") < body, "{wrapped}");
    assert!(at("class Reader") > body, "{wrapped}");
}
