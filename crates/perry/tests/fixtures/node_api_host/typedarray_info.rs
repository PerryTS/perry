use super::*;

const ADDON_TYPEDARRAY_INFO_C: &str = include_str!("addon_typedarray_info.c");
const ADDON_TYPEDARRAY_INFO_MAIN: &str = include_str!("addon_typedarray_info_main.js");
const ADDON_TYPEDARRAY_INFO_EXPECTED: &str = include_str!("addon_typedarray_info_expected.txt");

/// napi_get_typedarray_info and napi_create_typedarray answer as Node does:
/// Node's `napi_typedarray_type` numbering, length, byte offset and data for
/// plain, offset, Buffer, detached and out-of-bounds views, a NULL data
/// pointer once detached, and the same ArrayBuffer as `view.buffer`.
#[test]
fn typedarray_info_matches_node() {
    if !require_tool("clang") {
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let package = root.join("node_modules/fixture-typedarray-info");
    std::fs::create_dir_all(&package).expect("create fixture package");
    std::fs::write(
        root.join("package.json"),
        r#"{
  "name": "perry-node-api-typedarray-info-e2e",
  "private": true,
  "perry": {
    "compilePackages": ["fixture-typedarray-info"],
    "allow": { "compilePackages": ["fixture-typedarray-info"] },
    "nativeAddons": ["fixture-typedarray-info"]
  }
}"#,
    )
    .expect("write project manifest");
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"fixture-typedarray-info","version":"1.0.0","main":"index.js"}"#,
    )
    .expect("write addon manifest");
    std::fs::write(
        package.join("index.js"),
        "module.exports = require(\"./addon.node\")\n",
    )
    .expect("write addon wrapper");
    let source = root.join("addon_typedarray_info.c");
    std::fs::write(&source, ADDON_TYPEDARRAY_INFO_C).expect("write typedarray info fixture");
    let mut clang = Command::new("clang");
    clang.current_dir(root).arg("-shared");
    #[cfg(not(target_os = "macos"))]
    clang.arg("-fPIC");
    #[cfg(target_os = "macos")]
    clang.args(["-undefined", "dynamic_lookup"]);
    clang.arg("-o").arg(package.join("addon.node")).arg(&source);
    run(clang, "typedarray info fixture build");
    let entry = root.join("main.js");
    std::fs::write(&entry, ADDON_TYPEDARRAY_INFO_MAIN).expect("write typedarray info entry");

    let executable = root.join("app");
    let compile = compile_app(root, &entry, &executable);
    assert!(
        compile.status.success(),
        "typedarray info compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let perry = Command::new(&executable)
        .current_dir(root)
        .output()
        .expect("run typedarray info executable");
    assert_eq!(
        String::from_utf8_lossy(&perry.stdout),
        ADDON_TYPEDARRAY_INFO_EXPECTED,
        "Perry must answer typed-array info as Node does\nstderr:\n{}",
        String::from_utf8_lossy(&perry.stderr)
    );
    assert!(perry.status.success(), "status: {:?}", perry.status);
    if command_available("node") {
        let node = run(
            {
                let mut command = Command::new("node");
                command.current_dir(root).arg(&entry);
                command
            },
            "typedarray info Node differential",
        );
        assert_eq!(
            String::from_utf8_lossy(&node.stdout),
            ADDON_TYPEDARRAY_INFO_EXPECTED,
            "the checked-in transcript must still be Node's"
        );
    } else {
        eprintln!("SKIP: node is unavailable for the differential");
    }
}
