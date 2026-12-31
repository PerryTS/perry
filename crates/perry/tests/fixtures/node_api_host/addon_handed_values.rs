#[cfg(unix)]
use super::*;

/// An addon writes the objects it is handed (as an argument, `this`, a kept
/// reference, through a callback or another object), and compiled reads after
/// the call see what it wrote, as in Node; with checked facts too.
#[cfg(unix)]
#[test]
fn values_handed_to_a_required_addon_match_node() {
    if !require_tool("clang") {
        return;
    }
    const MAIN: &str = include_str!("addon_handed_values_main.js");
    const EXPECTED: &str = include_str!("addon_handed_values_expected.txt");
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::create_dir_all(root.join("native")).expect("create the addon's folder");
    std::fs::write(
        root.join("package.json"),
        r#"{"private":true,"type":"module","perry":{"nativeAddonPaths":["native/addon.node"]}}"#,
    )
    .expect("write project manifest");
    std::fs::write(
        root.join("reexport.cjs"),
        "exports.native = require(\"module\").createRequire(__filename)(\"./native/addon.node\");\n",
    )
    .expect("write the re-exporting module");
    let source = root.join("addon_handed_values.c");
    std::fs::write(&source, include_str!("addon_handed_values.c")).expect("write addon source");
    let mut clang = Command::new("clang");
    clang.current_dir(root).arg("-shared");
    #[cfg(not(target_os = "macos"))]
    clang.arg("-fPIC");
    #[cfg(target_os = "macos")]
    clang.args(["-undefined", "dynamic_lookup"]);
    clang
        .arg("-o")
        .arg(root.join("native/addon.node"))
        .arg(&source);
    run(clang, "handed values fixture build");
    let entry = root.join("main.js");
    std::fs::write(&entry, MAIN).expect("write entry");

    for checked in [false, true] {
        let executable = root.join(if checked { "app-checked" } else { "app" });
        let mut compile = Command::new(perry_bin());
        compile
            .current_dir(root)
            .env("PERRY_WORKSPACE_ROOT", workspace_root())
            .arg("compile")
            .arg(&entry)
            .arg("-o")
            .arg(&executable)
            .arg("--no-cache");
        if checked {
            compile.env("PERRY_VERIFY_FACTS", "1");
        }
        run(compile, "handed values compile");
        let mut app = Command::new(&executable);
        app.current_dir(root);
        let output = run(app, "handed values executable");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            EXPECTED,
            "checked facts: {checked}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    if command_available("node") {
        let mut node = Command::new("node");
        node.current_dir(root).arg(&entry);
        let node = run(node, "handed values Node differential");
        assert_eq!(
            String::from_utf8_lossy(&node.stdout),
            EXPECTED,
            "the checked-in transcript must still be Node's"
        );
    } else {
        eprintln!("SKIP: node is unavailable for the differential");
    }
}
