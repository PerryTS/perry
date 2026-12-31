use super::*;

/// An addon as node-gyp links it: it delay-loads the host. The host has what
/// the addon imports and what its text names; a name built at run time ends
/// the program with a message.
#[test]
fn an_addon_that_looks_functions_up_gets_those_its_file_names() {
    if !require_tool("clang") || !require_tool("llvm-dlltool") {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let package = root.join("node_modules/fixture-addon");
    std::fs::create_dir_all(&package).expect("create fixture package");
    for (path, text) in [
        (
            root.join("package.json"),
            r#"{"name":"lookup","private":true,"perry":{"nativeAddons":["fixture-addon"]}}"#,
        ),
        (
            package.join("package.json"),
            r#"{"name":"fixture-addon","version":"1.0.0","main":"index.js"}"#,
        ),
        (
            package.join("index.js"),
            "module.exports = require('./addon.node')\n",
        ),
        (
            root.join("main.ts"),
            "const addon = require('fixture-addon')\nconsole.log(addon.lookup(0))\nconsole.log(addon.lookup(1))\n",
        ),
    ] {
        std::fs::write(path, text).expect("write fixture");
    }
    compile_addon_from(
        root,
        &package,
        include_str!("addon_lookup.c"),
        &["-Wl,/delayload:app.exe", "-ldelayimp"],
    );

    let bytes = std::fs::read(package.join("addon.node")).expect("read addon");
    let addon = object::File::parse(&*bytes).expect("parse addon");
    let named = addon_imports::node_api_imports(&addon).expect("read addon names");
    assert!(named.contains("napi_create_function"), "{named:?}");
    assert!(named.contains("napi_create_double"), "{named:?}");
    assert!(!named.contains("napi_create_symbol"), "{named:?}");
    let reach = addon_imports::addon_reach(&addon).expect("read addon reach");
    assert!(reach.is_empty(), "{reach:?}");

    let executable = root.join("app.exe");
    let compile = compile_app(root, &root.join("main.ts"), &executable);
    assert!(
        compile.status.success(),
        "compile failed\n{}\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let host_bytes = std::fs::read(&executable).expect("read host");
    let served = served_exports(&object::File::parse(&*host_bytes).expect("parse host"));
    assert!(served.is_superset(&named), "{served:?}");
    assert!(!served.contains("napi_create_symbol"), "{served:?}");

    let output = Command::new(&executable).output().expect("run host");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "4.5\n", "{stderr}");
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("addon.node called a Node-API function that this program does not contain"),
        "{stderr}"
    );
}
