use super::*;

/// The runtime parts behind a value that a closed addon was handed, changed or
/// made. One program per value: a part that one of them links would hide that
/// another lacks it.
const PROGRAMS: [(&str, &str, &str); 6] = [
    (
        "stream",
        "addon.echo(process.stdout).write('stream\\n')",
        "stream\n",
    ),
    (
        "process",
        "addon.echo(process).stdout.write('process\\n')",
        "process\n",
    ),
    (
        "proxy",
        "console.log(addon.echo(new Proxy({}, { get: (_, key) => 'trap ' + String(key) })).name)",
        "trap name\n",
    ),
    ("bigint", "console.log(String(addon.echo(5n) + 2n))", "7\n"),
    (
        "bigint-view",
        "const at = addon.wide()[0]\nconsole.log(typeof at, String(at), String(at * at))",
        "bigint -4 16\n",
    ),
    (
        "regexp",
        "console.log('a\\u212ab'.split(addon.unicode(/k/)).join('|'))",
        "a|b\n",
    ),
];

#[test]
fn a_closed_addon_brings_what_the_values_it_touches_need() {
    if !require_tool("clang") {
        return;
    }
    #[cfg(windows)]
    if !require_tool("llvm-dlltool") {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let package = root.join("node_modules/fixture-addon");
    std::fs::create_dir_all(&package).expect("create fixture package");
    for (path, text) in [
        (
            root.join("package.json"),
            r#"{"private":true,"perry":{"nativeAddons":["fixture-addon"]}}"#,
        ),
        (
            package.join("package.json"),
            r#"{"name":"fixture-addon","version":"1.0.0","main":"addon.node"}"#,
        ),
    ] {
        std::fs::write(path, text).expect("write fixture");
    }
    compile_addon_from(root, &package, include_str!("closed_addon.c"), &[]);
    let bytes = std::fs::read(package.join("addon.node")).expect("read addon");
    let addon = object::File::parse(&*bytes).expect("parse addon");
    let reach = addon_imports::addon_reach(&addon).expect("read addon reach");
    assert_eq!(format!("{reach:?}"), "{Typedarray}");

    for (name, body, expected) in PROGRAMS {
        let entry = root.join(format!("{name}.js"));
        std::fs::write(
            &entry,
            format!("const addon = require('fixture-addon')\n{body}\n"),
        )
        .expect("write program");
        let executable = root.join(if cfg!(windows) { "app.exe" } else { "app" });
        let compile = compile_app(root, &entry, &executable);
        assert!(
            compile.status.success(),
            "{name}\n{}",
            String::from_utf8_lossy(&compile.stderr)
        );
        let output = run(Command::new(&executable), name);
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{name}");
        // The Windows addon imports from `app.exe`, which Node is not.
        if cfg!(unix) && command_available("node") {
            let mut node = Command::new("node");
            node.arg(&entry);
            let output = run(node, name);
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                expected,
                "Node: {name}"
            );
        }
    }
}
