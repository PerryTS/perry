use super::*;

/// What a function of an addon gets as `this`, what `napi_instanceof`,
/// `napi_coerce_to_string` and a revoked Proxy report, and what a promise of
/// the addon does with a thenable are Node's. The program's top-level classes
/// read the required addon.
#[test]
fn an_addon_at_the_edges_of_values_matches_node() {
    if !require_tool("clang") {
        return;
    }
    #[cfg(windows)]
    if !require_tool("llvm-dlltool") {
        return;
    }
    const MAIN: &str = include_str!("addon_edges_main.js");
    const EXPECTED: &str = include_str!("addon_edges_expected.txt");
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let native = root.join("native");
    std::fs::create_dir_all(&native).expect("create the addon's folder");
    std::fs::write(
        root.join("package.json"),
        r#"{"private":true,"perry":{"nativeAddonPaths":["native/addon.node"]}}"#,
    )
    .expect("write project manifest");
    compile_addon_from(root, &native, include_str!("addon_edges.c"), &[]);
    let entry = root.join("main.js");
    std::fs::write(&entry, MAIN).expect("write entry");
    let executable = root.join(if cfg!(windows) { "app.exe" } else { "app" });
    let compiled = compile_app(root, &entry, &executable);
    assert!(
        compiled.status.success(),
        "edges compile failed\nstderr:\n{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let mut app = Command::new(&executable);
    app.current_dir(root);
    let output = run(app, "edges executable");
    assert_eq!(String::from_utf8_lossy(&output.stdout), EXPECTED);

    // On Windows the fixture imports from `app.exe`, which Node is not.
    if cfg!(unix) && command_available("node") {
        let mut node = Command::new("node");
        node.current_dir(root).arg(&entry);
        let node = run(node, "edges Node differential");
        assert_eq!(
            String::from_utf8_lossy(&node.stdout),
            EXPECTED,
            "the checked-in transcript must still be Node's"
        );
    }
}
