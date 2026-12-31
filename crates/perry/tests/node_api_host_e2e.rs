//! End-to-end gate for #8523's Node-API host.
//!
//! This builds a real `.node` shared library, compiles a Perry executable that
//! imports it, proves the addon called symbols exported by that executable,
//! and then corrupts the shipped payload to prove runtime authentication is
//! live. The fixture uses direct Node-API C calls so no Node/V8 runtime can
//! accidentally make the test green.

#![cfg(any(unix, windows))]

#[path = "../src/commands/compile/collect_modules/native_addon/imports.rs"]
mod addon_imports;

use object::Object;

/// Names of the exports made by name; ordinal-only exports are skipped.
fn named_exports(file: &object::File<'_>, context: &str) -> Vec<Vec<u8>> {
    file.exports()
        .expect(context)
        .map(|export| export.expect(context))
        .filter_map(|export| match export.name() {
            object::NameOrOrdinal::Name(name) => Some(name.to_vec()),
            object::NameOrOrdinal::Ordinal(_) => None,
        })
        .collect()
}
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const ADDON_C: &str = include_str!("fixtures/node_api_host/addon.c");
#[cfg(unix)]
const ADDON_OPEN_WORLD_C: &str = include_str!("fixtures/node_api_host/addon_open_world.c");
#[cfg(unix)]
const ADDON_OPEN_WORLD_MAIN: &str = include_str!("fixtures/node_api_host/addon_open_world_main.js");
#[cfg(unix)]
const ADDON_OPEN_WORLD_EXPECTED: &str =
    include_str!("fixtures/node_api_host/addon_open_world_expected.txt");
#[cfg(unix)]
const ADDON_V10_C: &str = include_str!("fixtures/node_api_host/addon_v10.c");
#[cfg(unix)]
const ADDON_V10_MAIN: &str = include_str!("fixtures/node_api_host/addon_v10_main.js");
#[cfg(unix)]
const ADDON_V10_EXPECTED: &str = include_str!("fixtures/node_api_host/addon_v10_expected.txt");
#[cfg(unix)]
const ADDON_EXIT_FINALIZER_C: &str = include_str!("fixtures/node_api_host/addon_exit_finalizer.c");
#[cfg(unix)]
const ADDON_EXIT_FINALIZER_MAIN: &str =
    include_str!("fixtures/node_api_host/addon_exit_finalizer_main.js");
#[cfg(unix)]
const ADDON_SCOPE_RETURN_C: &str = include_str!("fixtures/node_api_host/addon_scope_return.c");
#[cfg(unix)]
const ADDON_SCOPE_RETURN_MAIN: &str =
    include_str!("fixtures/node_api_host/addon_scope_return_main.js");
#[cfg(unix)]
const ADDON_SCOPE_RETURN_EXPECTED: &str =
    include_str!("fixtures/node_api_host/addon_scope_return_expected.txt");
#[cfg(unix)]
const ADDON_NULLS_C: &str = include_str!("fixtures/node_api_host/addon_nulls.c");
#[cfg(unix)]
const ADDON_NULLS_MAIN: &str = include_str!("fixtures/node_api_host/addon_nulls_main.mjs");
#[cfg(unix)]
const ADDON_NULLS_EXPECTED: &str = include_str!("fixtures/node_api_host/addon_nulls_expected.txt");
#[cfg(unix)]
const ADDON_WORKER_WORK_C: &str = include_str!("fixtures/node_api_host/addon_worker_work.c");
#[cfg(unix)]
const ADDON_WORKER_WORK_MAIN: &str =
    include_str!("fixtures/node_api_host/addon_worker_work_main.mjs");
#[cfg(unix)]
const ADDON_WORKER_WORK_WORKER: &str =
    include_str!("fixtures/node_api_host/addon_worker_work_worker.mjs");
#[cfg(unix)]
const ADDON_WORKER_WORK_EXPECTED: &str =
    include_str!("fixtures/node_api_host/addon_worker_work_expected.txt");
#[cfg(unix)]
const ADDON_SELF_REGISTERED_C: &str =
    include_str!("fixtures/node_api_host/addon_self_registered.c");
#[cfg(unix)]
const ADDON_SELF_REGISTERED_MAIN: &str =
    include_str!("fixtures/node_api_host/addon_self_registered_main.mjs");
#[cfg(unix)]
const ADDON_SELF_REGISTERED_WORKER: &str =
    include_str!("fixtures/node_api_host/addon_self_registered_worker.mjs");
#[cfg(unix)]
const ADDON_SELF_REGISTERED_EXPECTED: &str =
    include_str!("fixtures/node_api_host/addon_self_registered_expected.txt");
#[cfg(unix)]
const ADDON_NAMED_PROPS_C: &str = include_str!("fixtures/node_api_host/addon_named_props.c");
#[cfg(unix)]
const ADDON_NAMED_PROPS_MAIN: &str =
    include_str!("fixtures/node_api_host/addon_named_props_main.js");
#[cfg(unix)]
const ADDON_NAMED_PROPS_EXPECTED: &str =
    include_str!("fixtures/node_api_host/addon_named_props_expected.txt");
#[cfg(unix)]
const ADDON_TYPEDARRAY_INFO_C: &str =
    include_str!("fixtures/node_api_host/addon_typedarray_info.c");
#[cfg(unix)]
const ADDON_TYPEDARRAY_INFO_MAIN: &str =
    include_str!("fixtures/node_api_host/addon_typedarray_info_main.js");
#[cfg(unix)]
const ADDON_TYPEDARRAY_INFO_EXPECTED: &str =
    include_str!("fixtures/node_api_host/addon_typedarray_info_expected.txt");
#[cfg(target_os = "linux")]
const ADDON_LAZY_SYMBOL_C: &str = include_str!("fixtures/node_api_host/addon_lazy_symbol.c");
#[cfg(target_os = "linux")]
const ADDON_LAZY_SYMBOL_MAIN: &str =
    include_str!("fixtures/node_api_host/addon_lazy_symbol_main.js");
#[cfg(target_os = "linux")]
const ADDON_LAZY_SYMBOL_EXPECTED: &str =
    include_str!("fixtures/node_api_host/addon_lazy_symbol_expected.txt");
#[cfg(windows)]
const ADDON_DEF: &str = include_str!("fixtures/node_api_host/addon.def");
#[cfg(windows)]
const ADDON_LOOKUP_C: &str = include_str!("fixtures/node_api_host/addon_lookup.c");
const HOST_SYMBOLS: &str =
    include_str!("../../perry-runtime-manifest/src/node_api_host_symbols.txt");

/// The names that `host` exports. A Windows host gives every Node-API name that
/// it does not link one shared address: those are not served. `napi_run_script`
/// shows the address: an addon that names it is open, and an open one is refused
/// nothing.
fn served_exports(host: &object::File<'_>) -> BTreeSet<String> {
    let mut by_address = BTreeMap::<u64, Vec<String>>::new();
    for export in host.exports().expect("read host exports") {
        let export = export.expect("read host export");
        if let (object::NameOrOrdinal::Name(name), object::ExportTarget::Address { address }) =
            (export.name(), export.target())
        {
            let name = String::from_utf8_lossy(name);
            by_address
                .entry(address)
                .or_default()
                .push(name.trim_start_matches('_').to_string());
        }
    }
    by_address
        .into_values()
        .filter(|names| names.len() == 1 || !names.iter().any(|name| name == "napi_run_script"))
        .flatten()
        .collect()
}

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonical Perry workspace")
}

fn command_available(name: &str) -> bool {
    Command::new(name).arg("--version").output().is_ok()
}

fn require_tool(name: &str) -> bool {
    if command_available(name) {
        return true;
    }
    if std::env::var_os("CI").is_some() || std::env::var_os("PERRY_REQUIRE_NODE_API_E2E").is_some()
    {
        panic!("required Node-API e2e tool `{name}` is unavailable");
    }
    eprintln!("SKIP: `{name}` is unavailable; set PERRY_REQUIRE_NODE_API_E2E=1 to require it");
    false
}

fn run(mut command: Command, subject: &str) -> Output {
    let output = command.output().unwrap_or_else(|error| {
        panic!("could not run {subject}: {error}");
    });
    assert!(
        output.status.success(),
        "{subject} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn compile_addon(root: &Path, package: &Path) {
    compile_addon_from(root, package, ADDON_C, &[]);
}

fn compile_addon_from(root: &Path, package: &Path, code: &str, link: &[&str]) {
    let source = root.join("addon.c");
    std::fs::write(&source, code).expect("write addon C fixture");
    let addon = package.join("addon.node");

    #[cfg(windows)]
    {
        let definition = root.join("addon.def");
        let import_library = root.join("app.lib");
        std::fs::write(&definition, ADDON_DEF).expect("write addon export definition");
        let machine = match std::env::consts::ARCH {
            "x86_64" => "i386:x86-64",
            "aarch64" => "arm64",
            arch => panic!("unsupported Windows Node-API fixture architecture `{arch}`"),
        };
        let mut dlltool = Command::new("llvm-dlltool");
        dlltool
            .current_dir(root)
            .arg("-m")
            .arg(machine)
            .arg("-d")
            .arg(&definition)
            .arg("-l")
            .arg(&import_library);
        run(dlltool, "llvm-dlltool import-library generation");

        let mut clang = Command::new("clang");
        clang
            .current_dir(root)
            .arg("-shared")
            .arg("-o")
            .arg(&addon)
            .arg(&source)
            .arg(&import_library)
            .args(link);
        run(clang, "Windows Node-API fixture build");
    }

    #[cfg(unix)]
    {
        let mut clang = Command::new("clang");
        clang.current_dir(root).arg("-shared");
        #[cfg(not(target_os = "macos"))]
        clang.arg("-fPIC");
        #[cfg(target_os = "macos")]
        clang.args(["-undefined", "dynamic_lookup"]);
        clang.arg("-o").arg(&addon).arg(&source).args(link);
        run(clang, "Unix Node-API fixture build");
    }

    assert!(addon.is_file(), "fixture addon was not produced");
}

fn compile_app(root: &Path, entry: &Path, output: &Path) -> Output {
    let mut command = Command::new(perry_bin());
    command
        .current_dir(root)
        .env("PERRY_WORKSPACE_ROOT", workspace_root())
        .arg("compile")
        .arg(entry)
        .arg("-o")
        .arg(output)
        .arg("--no-cache");
    if std::env::var_os("PERRY_E2E_VERBOSE").is_some() {
        command.arg("-vv");
    }
    command.output().expect("run perry compile")
}

fn compile_bunfs_app(root: &Path, entry: &Path, output: &Path) -> Output {
    let mut command = Command::new(perry_bin());
    command
        .current_dir(root)
        .env("PERRY_WORKSPACE_ROOT", workspace_root())
        .arg("compile")
        .arg(entry)
        .arg("-o")
        .arg(output)
        .arg("--bunfs-root")
        .arg(root)
        .arg("--no-cache");
    if std::env::var_os("PERRY_E2E_VERBOSE").is_some() {
        command.arg("-vv");
    }
    command.output().expect("run bunfs perry compile")
}

fn find_node_file(path: &Path) -> Option<PathBuf> {
    let mut entries = std::fs::read_dir(path)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    entries.sort();
    for path in entries {
        if path.extension().and_then(|extension| extension.to_str()) == Some("node") {
            return Some(path);
        }
        if path.is_dir()
            && let Some(found) = find_node_file(&path)
        {
            return Some(found);
        }
    }
    None
}

fn npm_e2e_required() -> bool {
    std::env::var_os("CI").is_some()
        || std::env::var("PERRY_REQUIRE_NPM_E2E").ok().as_deref() == Some("1")
}

fn install_pinned_package(root: &Path, package: &str, subject: &str) -> bool {
    let required = npm_e2e_required();
    if !command_available("npm") {
        if required {
            panic!("npm is required for the {subject} gate");
        }
        eprintln!("SKIP: npm is unavailable; set PERRY_REQUIRE_NPM_E2E=1 to require {subject}");
        return false;
    }

    let install = Command::new("npm")
        .current_dir(root)
        .args([
            "install",
            "--ignore-scripts",
            "--no-audit",
            "--no-fund",
            package,
        ])
        .output();
    match install {
        Ok(output) if output.status.success() => true,
        Ok(output) if required => {
            panic!(
                "npm install for {subject} failed\nstdout:\n{}\nstderr:\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        Ok(output) => {
            eprintln!(
                "SKIP: npm install for {subject} failed (offline?)\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
            false
        }
        Err(error) if required => panic!("could not run npm for {subject}: {error}"),
        Err(error) => {
            eprintln!("SKIP: could not run npm for {subject}: {error}");
            false
        }
    }
}

#[test]
fn real_node_api_addon_resolves_from_host_and_authenticates_sidecar() {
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
    std::fs::write(
        root.join("package.json"),
        r#"{
  "name": "perry-node-api-e2e",
  "private": true,
  "perry": {
    "compilePackages": ["fixture-addon"],
    "allow": { "compilePackages": ["fixture-addon"] },
    "nativeAddons": ["fixture-addon"]
  }
}"#,
    )
    .expect("write project manifest");
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"fixture-addon","version":"1.0.0","main":"index.js"}"#,
    )
    .expect("write addon manifest");
    std::fs::write(
        package.join("index.js"),
        "module.exports = require(\"./addon.node\")\n",
    )
    .expect("write addon wrapper");
    let entry = root.join("main.ts");
    std::fs::write(
        &entry,
        r#"const addon = require("fixture-addon")
console.log("node-api-answer", addon.answer)
console.log("node-api-add", addon.add(19, 23))
const direct = { exports: {} }
process.dlopen(direct, "fixture-addon/addon.node")
console.log("node-api-cache", direct.exports === addon)
"#,
    )
    .expect("write Perry entry");
    compile_addon(root, &package);

    let executable = root.join(if cfg!(windows) { "app.exe" } else { "app" });
    let compile = compile_app(root, &entry, &executable);
    assert!(
        compile.status.success(),
        "Perry Node-API compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    assert!(executable.is_file(), "host executable was not produced");

    let host_bytes = std::fs::read(&executable).expect("read host executable");
    let host = object::File::parse(&*host_bytes).expect("parse host executable");
    let exported = served_exports(&host);
    let inventory = HOST_SYMBOLS
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_whitespace().next())
        .collect::<BTreeSet<_>>();

    // Match the host's CommonJS setup so the budget measures the Node-API
    // host, not the unrelated cost of introducing CommonJS into a plain script.
    let control_entry = root.join("control.ts");
    std::fs::write(
        &control_entry,
        r#"const addon = { answer: 8523, add: (left: number, right: number) => left + right }
console.log("node-api-answer", addon.answer)
console.log("node-api-add", addon.add(19, 23))
const direct = { exports: addon }
console.log("node-api-cache", direct.exports === addon)
module.exports = addon
"#,
    )
    .expect("write no-addon size control");
    let control_executable = root.join(if cfg!(windows) {
        "control.exe"
    } else {
        "control"
    });
    let control_compile = compile_app(root, &control_entry, &control_executable);
    assert!(
        control_compile.status.success(),
        "no-addon control compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&control_compile.stdout),
        String::from_utf8_lossy(&control_compile.stderr)
    );
    let control_bytes = std::fs::read(&control_executable).expect("read no-addon control");
    let control = object::File::parse(&*control_bytes).expect("parse no-addon control");
    let control_node_exports = named_exports(&control, "read no-addon exports")
        .into_iter()
        .filter(|export| {
            let name = String::from_utf8_lossy(export);
            let name = name.trim_start_matches('_');
            name.starts_with("napi_") || name.starts_with("node_api_")
        })
        .map(|export| String::from_utf8_lossy(&export).to_string())
        .collect::<Vec<_>>();
    assert!(
        control_node_exports.is_empty(),
        "no-addon executable leaked Node-API exports: {control_node_exports:?}"
    );
    let control_sidecar = control_executable.with_file_name(format!(
        "{}.perry-native",
        control_executable.file_name().unwrap().to_string_lossy()
    ));
    assert!(
        !control_sidecar.exists(),
        "no-addon graph must not produce a Node-API sidecar"
    );
    std::fs::write(
        root.join("package.json"),
        r#"{"name":"perry-node-api-e2e","private":true}"#,
    )
    .expect("remove unused native-addon policy for zero-byte control");
    // Reuse the output name: Mach-O ad-hoc signing embeds the executable's
    // basename, so changing it alone can change the binary length.
    let unconfigured_compile = compile_app(root, &control_entry, &control_executable);
    assert!(
        unconfigured_compile.status.success(),
        "unconfigured no-addon control compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&unconfigured_compile.stdout),
        String::from_utf8_lossy(&unconfigured_compile.stderr)
    );
    assert_eq!(
        control_bytes.len(),
        std::fs::metadata(&control_executable)
            .expect("stat unconfigured no-addon control")
            .len() as usize,
        "an unused perry.nativeAddons policy must have a zero-byte executable delta"
    );
    let host_delta = host_bytes.len().saturating_sub(control_bytes.len());
    eprintln!(
        "node-api-size host={} control={} delta={host_delta}",
        host_bytes.len(),
        control_bytes.len()
    );
    // 596184 bytes on macOS arm64 and 686592 on Windows x64, plus 7 to 10 %.
    let budget = if cfg!(target_os = "macos") { 640 } else { 720 } * 1024;
    assert!(
        host_delta <= budget,
        "Node-API host executable delta is {host_delta} bytes; budget is {budget} bytes"
    );

    let sidecar = executable.with_file_name(format!(
        "{}.perry-native",
        executable.file_name().unwrap().to_string_lossy()
    ));
    let manifest_bytes =
        std::fs::read(sidecar.join("manifest.json")).expect("read Node-API sidecar manifest");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&manifest_bytes).expect("parse sidecar manifest");
    assert_eq!(manifest["napi_version"], 10);
    assert_eq!(
        manifest["addons"][0]["logical_id"],
        "fixture-addon/addon.node"
    );
    let relative_entry = manifest["addons"][0]["entry"]
        .as_str()
        .expect("manifest addon entry");
    let staged_addon = relative_entry
        .split('/')
        .fold(sidecar.clone(), |path, part| path.join(part));
    let staged_bytes = std::fs::read(&staged_addon).expect("read staged addon");
    let staged_hash = perry_codec::hex::encode(Sha256::digest(&staged_bytes));
    let file_record = manifest["addons"][0]["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|file| file["path"] == relative_entry)
        .expect("entry hash record");
    assert_eq!(file_record["sha256"], staged_hash);
    assert_eq!(file_record["size"], staged_bytes.len() as u64);

    let addon = object::File::parse(&*staged_bytes).expect("parse staged addon");
    let imports = addon_imports::imported_symbol_names(&addon).expect("read staged addon imports");
    let imported_names = imports
        .iter()
        .map(|name| {
            String::from_utf8_lossy(name)
                .trim_start_matches('_')
                .to_string()
        })
        .collect::<BTreeSet<_>>();
    for required in [
        "napi_create_int32",
        "napi_create_function",
        "napi_get_cb_info",
        "napi_get_value_int32",
        "napi_set_named_property",
    ] {
        assert!(
            imported_names.contains(required),
            "fixture must import `{required}` so the gate proves it resolved"
        );
        assert!(exported.contains(required), "host must export `{required}`");
    }
    // A native addon reaches what its Node-API imports reach: the host
    // exports exactly the inventory symbols this closed addon imports.
    let host_node_api = inventory
        .iter()
        .filter(|name| exported.contains(**name))
        .copied()
        .collect::<BTreeSet<_>>();
    let imported_node_api =
        addon_imports::node_api_imports(&addon).expect("read staged addon Node-API imports");
    assert_eq!(
        host_node_api,
        imported_node_api
            .iter()
            .map(String::as_str)
            .collect::<BTreeSet<_>>(),
        "a closed addon's host exports the Node-API symbols it imports"
    );
    // An addon reaches what its Node-API imports reach: this one only makes
    // and fills values, so it is closed and the host links like the control.
    assert!(
        addon_imports::addon_reach(&addon)
            .expect("read staged addon reach")
            .is_empty(),
        "the fixture addon reads no global, property or prototype: closed"
    );
    #[cfg(windows)]
    for import in addon.imports().expect("read PE import libraries") {
        let import = import.expect("read PE import");
        if matches!(import.name(), object::NameOrOrdinal::Name(name) if name.starts_with(b"napi_"))
        {
            assert_eq!(
                String::from_utf8_lossy(import.library()).to_ascii_lowercase(),
                "app.exe",
                "Node-API import must resolve from the Perry host executable"
            );
        }
    }

    let run_output = run(Command::new(&executable), "compiled Node-API host");
    let stdout = String::from_utf8_lossy(&run_output.stdout);
    assert!(stdout.contains("node-api-answer 8523"), "stdout: {stdout}");
    assert!(stdout.contains("node-api-add 42"), "stdout: {stdout}");
    assert!(stdout.contains("node-api-cache true"), "stdout: {stdout}");

    let entry_parent = relative_entry
        .rsplit_once('/')
        .map(|(parent, _)| parent)
        .unwrap_or(".");
    let unverified_relative = format!("{entry_parent}/unverified.node");
    let unverified_addon = unverified_relative
        .split('/')
        .fold(sidecar.clone(), |path, part| path.join(part));
    std::fs::write(&unverified_addon, &staged_bytes).expect("write unverified addon entry");
    manifest["addons"][0]["entry"] = serde_json::Value::String(unverified_relative.clone());
    std::fs::write(
        sidecar.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).expect("serialize manifest with unverified entry"),
    )
    .expect("point manifest at unverified addon entry");
    let unverified_run = Command::new(&executable)
        .output()
        .expect("run Node-API host with unverified entry");
    assert!(
        !unverified_run.status.success(),
        "unverified addon entry unexpectedly ran"
    );
    let diagnostic = format!(
        "{}{}",
        String::from_utf8_lossy(&unverified_run.stdout),
        String::from_utf8_lossy(&unverified_run.stderr)
    );
    assert!(diagnostic.contains("ERR_DLOPEN_FAILED"), "{diagnostic}");
    assert!(
        diagnostic.contains("not listed among its verified payload files"),
        "unverified entry diagnostic did not identify missing authentication: {diagnostic}"
    );
    std::fs::write(sidecar.join("manifest.json"), &manifest_bytes)
        .expect("restore original Node-API manifest");
    std::fs::remove_file(unverified_addon).expect("remove unverified addon entry");

    let mut tampered = staged_bytes;
    tampered.push(0xA5);
    std::fs::write(&staged_addon, tampered).expect("tamper staged addon");
    let tampered_run = Command::new(&executable)
        .output()
        .expect("run tampered Node-API host");
    assert!(
        !tampered_run.status.success(),
        "tampered addon unexpectedly ran"
    );
    let diagnostic = format!(
        "{}{}",
        String::from_utf8_lossy(&tampered_run.stdout),
        String::from_utf8_lossy(&tampered_run.stderr)
    );
    assert!(diagnostic.contains("ERR_DLOPEN_FAILED"), "{diagnostic}");
    assert!(
        diagnostic.contains("expected") || diagnostic.contains("SHA-256"),
        "tamper diagnostic did not identify payload integrity: {diagnostic}"
    );

    std::fs::write(
        root.join("package.json"),
        r#"{
  "name": "perry-node-api-e2e",
  "private": true,
  "perry": {
    "compilePackages": ["fixture-addon"],
    "allow": { "compilePackages": ["fixture-addon"] }
  }
}"#,
    )
    .expect("remove addon authorization");
    let denied = compile_app(
        root,
        &entry,
        &root.join(if cfg!(windows) {
            "denied.exe"
        } else {
            "denied"
        }),
    );
    assert!(
        !denied.status.success(),
        "unlisted addon compile unexpectedly passed"
    );
    let denied_diagnostic = format!(
        "{}{}",
        String::from_utf8_lossy(&denied.stdout),
        String::from_utf8_lossy(&denied.stderr)
    );
    assert!(
        denied_diagnostic.contains("perry.nativeAddons"),
        "denied compile omitted policy guidance: {denied_diagnostic}"
    );
}

/// An addon as node-gyp links it: it delay-loads the host. The host has what
/// the addon imports and what its text names; a name built at run time ends
/// the program with a message.
#[cfg(windows)]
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
        ADDON_LOOKUP_C,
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

/// #10456 / #10461: addons declaring Node-API 9 and 10 load, the version 9
/// and 10 entry points behave like Node 26, per-module facts follow the addon
/// whose code runs, and `napi_typeof` reports compiled classes as functions.
/// The same fixture runs under Node when it provides Node-API 10, and both
/// must print the checked-in transcript.
#[cfg(unix)]
#[test]
fn node_api_10_addons_match_node() {
    if !require_tool("clang") {
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let package = root.join("node_modules/fixture-v10");
    std::fs::create_dir_all(&package).expect("create fixture package");
    std::fs::write(
        root.join("package.json"),
        r#"{
  "name": "perry-node-api-v10-e2e",
  "private": true,
  "perry": {
    "compilePackages": ["fixture-v10"],
    "allow": { "compilePackages": ["fixture-v10"] },
    "nativeAddons": ["fixture-v10"]
  }
}"#,
    )
    .expect("write project manifest");
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"fixture-v10","version":"1.0.0","main":"index.js"}"#,
    )
    .expect("write addon manifest");
    std::fs::write(
        package.join("index.js"),
        r#"exports.current = require("./current.node")
exports.legacy = require("./legacy.node")
exports.loadNewer = () => require("./newer.node")
"#,
    )
    .expect("write addon wrapper");
    let source = root.join("addon_v10.c");
    std::fs::write(&source, ADDON_V10_C).expect("write Node-API 10 fixture");
    for (version, name) in [(10, "current"), (8, "legacy"), (11, "newer")] {
        let mut clang = Command::new("clang");
        clang.current_dir(root).arg("-shared");
        #[cfg(not(target_os = "macos"))]
        clang.arg("-fPIC");
        #[cfg(target_os = "macos")]
        clang.args(["-undefined", "dynamic_lookup"]);
        clang
            .arg(format!("-DFIXTURE_API_VERSION={version}"))
            .arg("-o")
            .arg(package.join(format!("{name}.node")))
            .arg(&source);
        run(clang, "Node-API 10 fixture build");
    }
    let entry = root.join("main.js");
    std::fs::write(&entry, ADDON_V10_MAIN).expect("write Node-API 10 entry");

    let executable = root.join("app");
    let compile = compile_app(root, &entry, &executable);
    assert!(
        compile.status.success(),
        "Node-API 10 compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let sidecar = root.join("app.perry-native");
    let manifest: serde_json::Value = serde_json::from_slice(
        &std::fs::read(sidecar.join("manifest.json")).expect("read Node-API 10 manifest"),
    )
    .expect("parse Node-API 10 manifest");
    assert_eq!(manifest["napi_version"], 10);

    let perry = Command::new(&executable)
        .current_dir(root)
        .output()
        .expect("run Node-API 10 executable");
    assert_eq!(
        String::from_utf8_lossy(&perry.stdout),
        ADDON_V10_EXPECTED,
        "Perry must print Node's Node-API 10 transcript\nstderr:\n{}",
        String::from_utf8_lossy(&perry.stderr)
    );
    assert!(perry.status.success(), "status: {:?}", perry.status);

    let newer = Command::new(&executable)
        .current_dir(root)
        .env("FIXTURE_LOAD_NEWER", "1")
        .output()
        .expect("run Node-API 11 rejection");
    let newer_stdout = String::from_utf8_lossy(&newer.stdout);
    assert!(
        newer_stdout.contains("newer rejected ERR_DLOPEN_FAILED")
            && newer_stdout.contains(
                "addon requests Node-API version 11, but Perry supports versions 1 through 10"
            ),
        "a Node-API 11 addon must be rejected before it initializes: {newer_stdout}"
    );

    let node_api_version = Command::new("node")
        .args(["-p", "process.versions.napi"])
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .and_then(|version| version.trim().parse::<u32>().ok());
    match node_api_version {
        Some(version) if version >= 10 => {
            let node = run(
                {
                    let mut command = Command::new("node");
                    command.current_dir(root).arg(&entry);
                    command
                },
                "Node-API 10 Node differential",
            );
            assert_eq!(
                String::from_utf8_lossy(&node.stdout),
                ADDON_V10_EXPECTED,
                "the checked-in transcript must still be Node's"
            );
        }
        _ => eprintln!("SKIP: Node with Node-API 10 is unavailable for the differential"),
    }
}

/// `process.exit()` ends the process without tearing the Node-API environment
/// down (Node's `reallyExit` skips `FreeEnvironment`): no thread-safe function
/// finalizer and no environment cleanup hook runs. The natural end of the loop
/// runs them in Node's order: the cleanup queue (cleanup hooks, async cleanup
/// hooks and thread-safe functions) newest first, then the finalizers of the
/// closed thread-safe functions.
#[cfg(unix)]
#[test]
fn process_exit_skips_node_api_environment_teardown() {
    if !require_tool("clang") {
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let package = root.join("node_modules/fixture-exit-finalizer");
    std::fs::create_dir_all(&package).expect("create fixture package");
    std::fs::write(
        root.join("package.json"),
        r#"{
  "name": "perry-node-api-exit-e2e",
  "private": true,
  "perry": {
    "compilePackages": ["fixture-exit-finalizer"],
    "allow": { "compilePackages": ["fixture-exit-finalizer"] },
    "nativeAddons": ["fixture-exit-finalizer"]
  }
}"#,
    )
    .expect("write project manifest");
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"fixture-exit-finalizer","version":"1.0.0","main":"index.js"}"#,
    )
    .expect("write addon manifest");
    std::fs::write(
        package.join("index.js"),
        "module.exports = require(\"./addon.node\")\n",
    )
    .expect("write addon wrapper");
    let source = root.join("addon_exit_finalizer.c");
    std::fs::write(&source, ADDON_EXIT_FINALIZER_C).expect("write exit finalizer fixture");
    let mut clang = Command::new("clang");
    clang.current_dir(root).arg("-shared");
    #[cfg(not(target_os = "macos"))]
    clang.arg("-fPIC");
    #[cfg(target_os = "macos")]
    clang.args(["-undefined", "dynamic_lookup"]);
    clang.arg("-o").arg(package.join("addon.node")).arg(&source);
    run(clang, "exit finalizer fixture build");
    let entry = root.join("main.js");
    std::fs::write(&entry, ADDON_EXIT_FINALIZER_MAIN).expect("write exit finalizer entry");

    let executable = root.join("app");
    let compile = compile_app(root, &entry, &executable);
    assert!(
        compile.status.success(),
        "exit finalizer compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );

    let check = |program: &Path, args: &[&Path], subject: &str| {
        let exit = Command::new(program)
            .current_dir(root)
            .args(args)
            .env("FIXTURE_MODE", "exit")
            .output()
            .unwrap_or_else(|error| panic!("could not run {subject}: {error}"));
        assert_eq!(
            String::from_utf8_lossy(&exit.stdout),
            "held\n",
            "{subject}: process.exit() must not run Node-API teardown\nstderr:\n{}",
            String::from_utf8_lossy(&exit.stderr)
        );
        assert_eq!(exit.status.code(), Some(3), "{subject}: exit status");

        let natural = Command::new(program)
            .current_dir(root)
            .args(args)
            .env("FIXTURE_MODE", "natural")
            .output()
            .unwrap_or_else(|error| panic!("could not run {subject}: {error}"));
        assert_eq!(
            String::from_utf8_lossy(&natural.stdout),
            "held\ncleanup\nasync-cleanup\ncleanup-first\nfinalized\n",
            "{subject}: the natural end must run Node-API teardown in Node's order\nstderr:\n{}",
            String::from_utf8_lossy(&natural.stderr)
        );
        assert!(
            natural.status.success(),
            "{subject}: status {:?}",
            natural.status
        );
    };
    check(&executable, &[], "compiled Node-API exit program");
    if command_available("node") {
        check(Path::new("node"), &[entry.as_path()], "Node differential");
    } else {
        eprintln!("SKIP: node is unavailable for the differential");
    }
}

/// A Node-API callback that closes its own handle scope before it returns the
/// object it built there returns that object (node-addon-api's
/// `Napi::HandleScope` shape), as under Node.
#[cfg(unix)]
#[test]
fn objects_built_in_a_closed_callback_scope_are_returned() {
    if !require_tool("clang") {
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let package = root.join("node_modules/fixture-scope-return");
    std::fs::create_dir_all(&package).expect("create fixture package");
    std::fs::write(
        root.join("package.json"),
        r#"{
  "name": "perry-node-api-scope-return-e2e",
  "private": true,
  "perry": {
    "compilePackages": ["fixture-scope-return"],
    "allow": { "compilePackages": ["fixture-scope-return"] },
    "nativeAddons": ["fixture-scope-return"]
  }
}"#,
    )
    .expect("write project manifest");
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"fixture-scope-return","version":"1.0.0","main":"index.js"}"#,
    )
    .expect("write addon manifest");
    std::fs::write(
        package.join("index.js"),
        "module.exports = require(\"./addon.node\")\n",
    )
    .expect("write addon wrapper");
    let source = root.join("addon_scope_return.c");
    std::fs::write(&source, ADDON_SCOPE_RETURN_C).expect("write scope return fixture");
    let mut clang = Command::new("clang");
    clang.current_dir(root).arg("-shared");
    #[cfg(not(target_os = "macos"))]
    clang.arg("-fPIC");
    #[cfg(target_os = "macos")]
    clang.args(["-undefined", "dynamic_lookup"]);
    clang.arg("-o").arg(package.join("addon.node")).arg(&source);
    run(clang, "scope return fixture build");
    let entry = root.join("main.js");
    std::fs::write(&entry, ADDON_SCOPE_RETURN_MAIN).expect("write scope return entry");

    let executable = root.join("app");
    let compile = compile_app(root, &entry, &executable);
    assert!(
        compile.status.success(),
        "scope return compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let perry = Command::new(&executable)
        .current_dir(root)
        .output()
        .expect("run scope return executable");
    assert_eq!(
        String::from_utf8_lossy(&perry.stdout),
        ADDON_SCOPE_RETURN_EXPECTED,
        "Perry must return the objects Node returns\nstderr:\n{}",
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
            "scope return Node differential",
        );
        assert_eq!(
            String::from_utf8_lossy(&node.stdout),
            ADDON_SCOPE_RETURN_EXPECTED,
            "the checked-in transcript must still be Node's"
        );
    } else {
        eprintln!("SKIP: node is unavailable for the differential");
    }
}

/// A package whose entry is the `.node` file itself answers a literal request
/// with its exports, and the host takes the null arguments Node takes.
#[cfg(unix)]
#[test]
fn a_package_that_is_an_addon_and_the_nulls_it_passes_match_node() {
    if !require_tool("clang") {
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let binding = root.join("node_modules/fixture-binding");
    let wrapper = root.join("node_modules/fixture-wrapper");
    std::fs::create_dir_all(&binding).expect("create binding package");
    std::fs::create_dir_all(&wrapper).expect("create wrapper package");
    std::fs::write(
        root.join("package.json"),
        r#"{
  "name": "perry-node-api-nulls-e2e",
  "private": true,
  "perry": {
    "compilePackages": ["fixture-wrapper"],
    "allow": { "compilePackages": ["fixture-wrapper"] },
    "nativeAddons": ["fixture-binding"]
  }
}"#,
    )
    .expect("write project manifest");
    std::fs::write(
        binding.join("package.json"),
        r#"{"name":"fixture-binding","version":"1.0.0","main":"addon.node"}"#,
    )
    .expect("write binding manifest");
    std::fs::write(
        wrapper.join("package.json"),
        r#"{"name":"fixture-wrapper","version":"1.0.0","main":"index.js","dependencies":{"fixture-binding":"1.0.0"}}"#,
    )
    .expect("write wrapper manifest");
    std::fs::write(
        wrapper.join("index.js"),
        "let binding;\ntry { binding = require(\"fixture-binding\"); } catch (error) { binding = error; }\nmodule.exports = binding;\n",
    )
    .expect("write wrapper");
    let source = root.join("addon_nulls.c");
    std::fs::write(&source, ADDON_NULLS_C).expect("write nulls fixture");
    let mut clang = Command::new("clang");
    clang.current_dir(root).arg("-shared");
    #[cfg(not(target_os = "macos"))]
    clang.arg("-fPIC");
    #[cfg(target_os = "macos")]
    clang.args(["-undefined", "dynamic_lookup"]);
    clang.arg("-o").arg(binding.join("addon.node")).arg(&source);
    run(clang, "nulls fixture build");
    let entry = root.join("main.mjs");
    std::fs::write(&entry, ADDON_NULLS_MAIN).expect("write nulls entry");

    let executable = root.join("app");
    let compile = compile_app(root, &entry, &executable);
    assert!(
        compile.status.success(),
        "nulls compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let perry = Command::new(&executable)
        .current_dir(root)
        .output()
        .expect("run nulls executable");
    assert_eq!(
        String::from_utf8_lossy(&perry.stdout),
        ADDON_NULLS_EXPECTED,
        "Perry must print Node's transcript\nstderr:\n{}",
        String::from_utf8_lossy(&perry.stderr)
    );
    assert!(perry.status.success(), "status: {:?}", perry.status);
    if command_available("node") {
        let mut command = Command::new("node");
        command.current_dir(root).arg(&entry);
        let node = run(command, "nulls Node differential");
        assert_eq!(
            String::from_utf8_lossy(&node.stdout),
            ADDON_NULLS_EXPECTED,
            "the checked-in transcript must still be Node's"
        );
    } else {
        eprintln!("SKIP: node is unavailable for the differential");
    }
}

/// An addon that registers itself from a constructor loads in every thread,
/// also after another one loaded it or a worker with it ended. Its package is
/// not in `compilePackages`, and its `package.json` is still readable data.
#[cfg(unix)]
#[test]
fn an_addon_that_registers_itself_loads_in_every_thread() {
    if !require_tool("clang") {
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let package = root.join("node_modules/fixture-self-registered");
    std::fs::create_dir_all(&package).expect("create fixture package");
    std::fs::write(
        root.join("package.json"),
        r#"{
  "name": "perry-node-api-self-registered-e2e",
  "private": true,
  "perry": { "nativeAddons": ["fixture-self-registered"] }
}"#,
    )
    .expect("write project manifest");
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"fixture-self-registered","version":"1.2.3","main":"addon.node"}"#,
    )
    .expect("write addon manifest");
    let source = root.join("addon_self_registered.c");
    std::fs::write(&source, ADDON_SELF_REGISTERED_C).expect("write self-registered fixture");
    let mut clang = Command::new("clang");
    clang.current_dir(root).arg("-shared");
    #[cfg(not(target_os = "macos"))]
    clang.arg("-fPIC");
    #[cfg(target_os = "macos")]
    clang.args(["-undefined", "dynamic_lookup"]);
    clang.arg("-o").arg(package.join("addon.node")).arg(&source);
    run(clang, "self-registered fixture build");
    let entry = root.join("main.mjs");
    std::fs::write(&entry, ADDON_SELF_REGISTERED_MAIN).expect("write self-registered entry");
    std::fs::write(root.join("worker.mjs"), ADDON_SELF_REGISTERED_WORKER).expect("write worker");

    let executable = root.join("app");
    let compile = compile_app(root, &entry, &executable);
    assert!(
        compile.status.success(),
        "self-registered compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let perry = Command::new(&executable)
        .current_dir(root)
        .output()
        .expect("run self-registered executable");
    assert_eq!(
        String::from_utf8_lossy(&perry.stdout),
        ADDON_SELF_REGISTERED_EXPECTED,
        "Perry must print Node's transcript\nstderr:\n{}",
        String::from_utf8_lossy(&perry.stderr)
    );
    assert!(perry.status.success(), "status: {:?}", perry.status);
    if command_available("node") {
        let mut command = Command::new("node");
        command.current_dir(root).arg(&entry);
        let node = run(command, "self-registered Node differential");
        assert_eq!(
            String::from_utf8_lossy(&node.stdout),
            ADDON_SELF_REGISTERED_EXPECTED,
            "the checked-in transcript must still be Node's"
        );
    } else {
        eprintln!("SKIP: node is unavailable for the differential");
    }
}

/// A terminated worker waits for the async work of its addon, as in Node.
#[cfg(unix)]
#[test]
fn a_worker_ends_after_the_async_work_of_its_addon() {
    if !require_tool("clang") {
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let package = root.join("node_modules/fixture-worker-work");
    std::fs::create_dir_all(&package).expect("create fixture package");
    std::fs::write(
        root.join("package.json"),
        r#"{
  "name": "perry-node-api-worker-work-e2e",
  "private": true,
  "perry": { "nativeAddons": ["fixture-worker-work"] }
}"#,
    )
    .expect("write project manifest");
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"fixture-worker-work","version":"1.2.3","main":"addon.node"}"#,
    )
    .expect("write addon manifest");
    let source = root.join("addon_worker_work.c");
    std::fs::write(&source, ADDON_WORKER_WORK_C).expect("write worker-work fixture");
    let mut clang = Command::new("clang");
    clang.current_dir(root).arg("-shared");
    #[cfg(not(target_os = "macos"))]
    clang.arg("-fPIC");
    #[cfg(target_os = "macos")]
    clang.args(["-undefined", "dynamic_lookup"]);
    clang.arg("-o").arg(package.join("addon.node")).arg(&source);
    run(clang, "worker-work fixture build");
    let entry = root.join("main.mjs");
    std::fs::write(&entry, ADDON_WORKER_WORK_MAIN).expect("write worker-work entry");
    std::fs::write(root.join("worker.mjs"), ADDON_WORKER_WORK_WORKER).expect("write worker");

    let executable = root.join("app");
    let compile = compile_app(root, &entry, &executable);
    assert!(
        compile.status.success(),
        "worker-work compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let perry = Command::new(&executable)
        .current_dir(root)
        .output()
        .expect("run worker-work executable");
    assert_eq!(
        String::from_utf8_lossy(&perry.stdout),
        ADDON_WORKER_WORK_EXPECTED,
        "Perry must print Node's transcript\nstderr:\n{}",
        String::from_utf8_lossy(&perry.stderr)
    );
    assert!(perry.status.success(), "status: {:?}", perry.status);
    if command_available("node") {
        let mut command = Command::new("node");
        command.current_dir(root).arg(&entry);
        let node = run(command, "worker-work Node differential");
        assert_eq!(
            String::from_utf8_lossy(&node.stdout),
            ADDON_WORKER_WORK_EXPECTED,
            "the checked-in transcript must still be Node's"
        );
    } else {
        eprintln!("SKIP: node is unavailable for the differential");
    }
}

/// A native addon reaches what its Node-API imports reach. This one reads
/// the global object and calls what it finds (`napi_get_global`,
/// `napi_get_named_property`, `napi_call_function`): it is open, so the
/// program is a dynamic-code site (`Function` from a runtime string) and
/// reaches every builtin module as `process.getBuiltinModule` does.
#[cfg(unix)]
#[test]
fn open_addon_reaches_function_and_builtin_modules() {
    if !require_tool("clang") {
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let package = root.join("node_modules/fixture-open-world");
    std::fs::create_dir_all(&package).expect("create fixture package");
    std::fs::write(
        root.join("package.json"),
        r#"{
  "name": "perry-node-api-open-world-e2e",
  "private": true,
  "perry": {
    "compilePackages": ["fixture-open-world"],
    "allow": { "compilePackages": ["fixture-open-world"] },
    "nativeAddons": ["fixture-open-world"]
  }
}"#,
    )
    .expect("write project manifest");
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"fixture-open-world","version":"1.0.0","main":"index.js"}"#,
    )
    .expect("write addon manifest");
    std::fs::write(
        package.join("index.js"),
        "module.exports = require(\"./addon.node\")\n",
    )
    .expect("write addon wrapper");
    let source = root.join("addon_open_world.c");
    std::fs::write(&source, ADDON_OPEN_WORLD_C).expect("write open addon fixture");
    let addon = package.join("addon.node");
    let mut clang = Command::new("clang");
    clang.current_dir(root).arg("-shared");
    #[cfg(not(target_os = "macos"))]
    clang.arg("-fPIC");
    #[cfg(target_os = "macos")]
    clang.args(["-undefined", "dynamic_lookup"]);
    clang.arg("-o").arg(&addon).arg(&source);
    run(clang, "open addon fixture build");
    let addon_bytes = std::fs::read(&addon).expect("read open addon");
    let addon_file = object::File::parse(&*addon_bytes).expect("parse open addon");
    assert!(
        addon_imports::addon_reach(&addon_file)
            .expect("read open addon reach")
            .contains(&perry_runtime_manifest::NodeApiReach::World),
        "napi_get_global makes the addon open"
    );
    let entry = root.join("main.js");
    std::fs::write(&entry, ADDON_OPEN_WORLD_MAIN).expect("write open addon entry");

    let executable = root.join("app");
    let compile = compile_app(root, &entry, &executable);
    assert!(
        compile.status.success(),
        "open addon compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    eprintln!(
        "node-api-size open={}",
        std::fs::metadata(&executable)
            .expect("stat open addon executable")
            .len()
    );
    // An open addon can look any export up at run time: the host exports
    // its whole inventory.
    let host_bytes = std::fs::read(&executable).expect("read open addon host");
    let host = object::File::parse(&*host_bytes).expect("parse open addon host");
    let exported = named_exports(&host, "read open addon host exports")
        .into_iter()
        .map(|export| {
            String::from_utf8_lossy(&export)
                .trim_start_matches('_')
                .to_string()
        })
        .collect::<BTreeSet<_>>();
    let missing = HOST_SYMBOLS
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_whitespace().next())
        .filter(|name| !exported.contains(*name))
        .collect::<Vec<_>>();
    assert!(
        missing.is_empty(),
        "an open addon's host omitted Node-API exports: {missing:?}"
    );
    let perry = Command::new(&executable)
        .current_dir(root)
        .output()
        .expect("run open addon executable");
    assert_eq!(
        String::from_utf8_lossy(&perry.stdout),
        ADDON_OPEN_WORLD_EXPECTED,
        "an open addon must reach Function and every builtin module\nstderr:\n{}",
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
            "open addon Node differential",
        );
        assert_eq!(
            String::from_utf8_lossy(&node.stdout),
            ADDON_OPEN_WORLD_EXPECTED,
            "the checked-in transcript must still be Node's"
        );
    } else {
        eprintln!("SKIP: node is unavailable for the differential");
    }
}

/// Node-API named property operations are V8's `Object::Set`, `Get` and `Has`
/// on whatever object they are given: a setter on the prototype runs instead
/// of an own property appearing, numeric-like names are index keys (in key
/// order and on arrays), a refused write (a frozen object, a read-only
/// inherited property) is no error, and objects the addon builds with named
/// stores read back in JavaScript with their keys in store order. An own
/// addon store must shadow an inherited data value in compiled reads too.
#[cfg(unix)]
#[test]
fn named_property_operations_match_node() {
    if !require_tool("clang") {
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let package = root.join("node_modules/fixture-named-props");
    std::fs::create_dir_all(&package).expect("create fixture package");
    std::fs::write(
        root.join("package.json"),
        r#"{
  "name": "perry-node-api-named-props-e2e",
  "private": true,
  "perry": {
    "compilePackages": ["fixture-named-props"],
    "allow": { "compilePackages": ["fixture-named-props"] },
    "nativeAddons": ["fixture-named-props"]
  }
}"#,
    )
    .expect("write project manifest");
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"fixture-named-props","version":"1.0.0","main":"index.js"}"#,
    )
    .expect("write addon manifest");
    std::fs::write(
        package.join("index.js"),
        "module.exports = require(\"./addon.node\")\n",
    )
    .expect("write addon wrapper");
    let source = root.join("addon_named_props.c");
    std::fs::write(&source, ADDON_NAMED_PROPS_C).expect("write named props fixture");
    let mut clang = Command::new("clang");
    clang.current_dir(root).arg("-shared");
    #[cfg(not(target_os = "macos"))]
    clang.arg("-fPIC");
    #[cfg(target_os = "macos")]
    clang.args(["-undefined", "dynamic_lookup"]);
    clang.arg("-o").arg(package.join("addon.node")).arg(&source);
    run(clang, "named props fixture build");
    let entry = root.join("main.js");
    std::fs::write(&entry, ADDON_NAMED_PROPS_MAIN).expect("write named props entry");

    let executable = root.join("app");
    let compile = compile_app(root, &entry, &executable);
    assert!(
        compile.status.success(),
        "named props compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let perry = Command::new(&executable)
        .current_dir(root)
        .output()
        .expect("run named props executable");
    assert_eq!(
        String::from_utf8_lossy(&perry.stdout),
        ADDON_NAMED_PROPS_EXPECTED,
        "Perry must answer the named property operations as Node does\nstderr:\n{}",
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
            "named props Node differential",
        );
        assert_eq!(
            String::from_utf8_lossy(&node.stdout),
            ADDON_NAMED_PROPS_EXPECTED,
            "the checked-in transcript must still be Node's"
        );
    } else {
        eprintln!("SKIP: node is unavailable for the differential");
    }
}

/// napi_get_typedarray_info and napi_create_typedarray answer as Node does:
/// Node's `napi_typedarray_type` numbering, length, byte offset and data for
/// plain, offset, Buffer, detached and out-of-bounds views, a NULL data
/// pointer once detached, and the same ArrayBuffer as `view.buffer`.
#[cfg(unix)]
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

/// An addon that references a symbol nothing defines, on a path it never
/// calls, loads with the default binding and runs (Node's `process.dlopen`
/// defaults to `RTLD_LAZY`; prebuilt addons built against another ICU major
/// rely on it), while an explicit `os.constants.dlopen.RTLD_NOW` still
/// rejects it at load. Linux only: the fixture leaves the symbol undefined
/// in an ELF shared object linked with `-z lazy`.
#[cfg(target_os = "linux")]
#[test]
fn addon_with_an_undefined_symbol_on_an_unused_path_loads_lazily() {
    if !require_tool("clang") {
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let package = root.join("node_modules/fixture-lazy-symbol");
    std::fs::create_dir_all(&package).expect("create fixture package");
    std::fs::write(
        root.join("package.json"),
        r#"{
  "name": "perry-node-api-lazy-symbol-e2e",
  "private": true,
  "perry": {
    "compilePackages": ["fixture-lazy-symbol"],
    "allow": { "compilePackages": ["fixture-lazy-symbol"] },
    "nativeAddons": ["fixture-lazy-symbol"]
  }
}"#,
    )
    .expect("write project manifest");
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"fixture-lazy-symbol","version":"1.0.0","main":"index.js"}"#,
    )
    .expect("write addon manifest");
    std::fs::write(
        package.join("index.js"),
        "module.exports = require(\"./addon.node\")\n",
    )
    .expect("write addon wrapper");
    let source = root.join("addon_lazy_symbol.c");
    std::fs::write(&source, ADDON_LAZY_SYMBOL_C).expect("write lazy symbol fixture");
    let mut clang = Command::new("clang");
    clang
        .current_dir(root)
        .args(["-shared", "-fPIC", "-Wl,-z,lazy", "-o"])
        .arg(package.join("addon.node"))
        .arg(&source);
    run(clang, "lazy symbol fixture build");
    let entry = root.join("main.js");
    std::fs::write(&entry, ADDON_LAZY_SYMBOL_MAIN).expect("write lazy symbol entry");

    let executable = root.join("app");
    let compile = compile_app(root, &entry, &executable);
    assert!(
        compile.status.success(),
        "lazy symbol compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let perry = Command::new(&executable)
        .current_dir(root)
        .output()
        .expect("run lazy symbol executable");
    assert_eq!(
        String::from_utf8_lossy(&perry.stdout),
        ADDON_LAZY_SYMBOL_EXPECTED,
        "Perry must bind addon symbols as Node does\nstderr:\n{}",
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
            "lazy symbol Node differential",
        );
        assert_eq!(
            String::from_utf8_lossy(&node.stdout),
            ADDON_LAZY_SYMBOL_EXPECTED,
            "the checked-in transcript must still be Node's"
        );
    } else {
        eprintln!("SKIP: node is unavailable for the differential");
    }
}

/// An ES module reaches an addon through a CommonJS file of its package, by
/// `createRequire`, as sharp does. The program needs no `node_modules`, and the
/// package is only in `nativeAddons`.
#[test]
fn a_created_require_of_a_package_survives_source_removal() {
    if !require_tool("clang") {
        return;
    }
    #[cfg(windows)]
    if !require_tool("llvm-dlltool") {
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let package = root.join("node_modules/fixture-entry");
    std::fs::create_dir_all(&package).expect("create fixture package");
    for (file, text) in [
        (
            "package.json",
            r#"{
  "name": "perry-created-require-e2e",
  "private": true,
  "perry": { "nativeAddons": ["fixture-entry"] }
}"#,
        ),
        (
            "node_modules/fixture-entry/package.json",
            r#"{"name":"fixture-entry","version":"1.2.3","exports":{"./x.node":"./index.cjs","./data.json":"./data.json"}}"#,
        ),
        (
            "node_modules/fixture-entry/index.cjs",
            "module.exports = require('./addon.node');",
        ),
        ("node_modules/fixture-entry/data.json", r#"{"data":7}"#),
        (
            "main.mjs",
            r#"import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
console.log(require("fixture-entry/x.node").answer);
console.log(createRequire(import.meta.url)("fixture-entry/data.json").data);
"#,
        ),
    ] {
        std::fs::write(root.join(file), text).expect("write fixture");
    }
    compile_addon(root, &package);

    let executable = root.join(if cfg!(windows) { "app.exe" } else { "app" });
    let compile = compile_app(root, &root.join("main.mjs"), &executable);
    assert!(
        compile.status.success(),
        "created-require compile failed\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    std::fs::remove_dir_all(root.join("node_modules")).expect("remove node_modules");
    let mut command = Command::new(&executable);
    command.current_dir(root);
    let output = run(command, "program without node_modules");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "8523\n7\n");
}

#[test]
fn bun_import_meta_require_project_addon_survives_source_removal() {
    if !require_tool("clang") {
        return;
    }
    #[cfg(windows)]
    if !require_tool("llvm-dlltool") {
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let extracted = dir.path().join("extracted");
    let native = extracted.join("native");
    let build = dir.path().join("build");
    std::fs::create_dir_all(&native).expect("create project addon directory");
    std::fs::create_dir_all(&build).expect("create build directory");
    std::fs::write(
        extracted.join("package.json"),
        r#"{
  "name": "perry-bun-root-addon-e2e",
  "private": true,
  "perry": {
    "nativeAddonPaths": ["native/addon.node"]
  }
}"#,
    )
    .expect("write project addon policy");
    compile_addon(&extracted, &native);

    let entry = extracted.join("main.js");
    std::fs::write(
        &entry,
        r#"const load = import.meta.require;
const addonPath = new URL("./native/addon.node", import.meta.url).pathname;
const first = load(addonPath);
const r = import.meta.require;
const second = r("./native/addon.node");
const third = r("/$bunfs/root/native/addon.node");
const fourth = import.meta.require(new URL("./native/addon.node", import.meta.url).pathname);
console.log("bun-root-node-api", first.add(19, 23), second.answer, third === first, fourth === first);
"#,
    )
    .expect("write import.meta.require entry");

    let executable = build.join(if cfg!(windows) { "app.exe" } else { "app" });
    let compile = compile_bunfs_app(&extracted, &entry, &executable);
    assert!(
        compile.status.success(),
        "project Node-API compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let sidecar = executable.with_file_name(format!(
        "{}.perry-native",
        executable.file_name().unwrap().to_string_lossy()
    ));
    let manifest: serde_json::Value = serde_json::from_slice(
        &std::fs::read(sidecar.join("manifest.json")).expect("read project addon manifest"),
    )
    .expect("parse project addon manifest");
    assert_eq!(
        manifest["path_allowlist"],
        serde_json::json!(["native/addon.node"])
    );
    assert_eq!(
        manifest["addons"][0]["logical_id"],
        "$project/native/addon.node"
    );
    assert_eq!(manifest["addons"][0]["package"], "$project");
    assert_eq!(
        manifest["addons"][0]["files"]
            .as_array()
            .expect("project addon files")
            .len(),
        1,
        "an exact project path must not implicitly ship its directory"
    );

    let install = dir.path().join("install");
    std::fs::create_dir_all(&install).expect("create install directory");
    let installed = install.join(executable.file_name().unwrap());
    let installed_sidecar = install.join(sidecar.file_name().unwrap());
    std::fs::rename(&executable, &installed).expect("relocate executable");
    std::fs::rename(&sidecar, &installed_sidecar).expect("relocate addon sidecar");
    std::fs::remove_dir_all(&extracted).expect("remove Bun extraction source tree");
    assert!(
        !extracted.exists(),
        "source tree must be gone before runtime"
    );

    let output = run(
        Command::new(&installed),
        "relocated Bun import.meta.require Node-API host",
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("bun-root-node-api 42 8523 true true"),
        "stdout: {stdout}"
    );
}

#[test]
fn dynamic_import_meta_require_addon_path_is_rejected_with_declaration_help() {
    let dir = tempfile::tempdir().expect("tempdir");
    let native = dir.path().join("native");
    std::fs::create_dir_all(&native).expect("create native directory");
    // Configuration validates existence and path containment before module
    // collection. The dynamic-path diagnostic fires before binary inspection,
    // so an inert marker is sufficient for this negative gate.
    std::fs::write(native.join("addon.node"), b"not loaded").expect("write addon marker");
    std::fs::write(
        dir.path().join("package.json"),
        r#"{
  "name": "perry-dynamic-root-addon-e2e",
  "private": true,
  "perry": {
    "nativeAddonPaths": ["native/addon.node"]
  }
}"#,
    )
    .expect("write project addon policy");
    let entry = dir.path().join("main.js");
    std::fs::write(
        &entry,
        "const load = import.meta.require; load(process.env.ADDON_PATH);\n",
    )
    .expect("write dynamic addon entry");
    let output = dir.path().join(if cfg!(windows) {
        "dynamic.exe"
    } else {
        "dynamic"
    });
    let compile = compile_app(dir.path(), &entry, &output);
    assert!(
        !compile.status.success(),
        "dynamic import.meta.require addon path unexpectedly compiled"
    );
    let diagnostic = format!(
        "{}{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    assert!(
        diagnostic.contains("cannot statically prove"),
        "{diagnostic}"
    );
    assert!(
        diagnostic.contains("perry.nativeAddonPaths"),
        "{diagnostic}"
    );
}

#[test]
fn published_napi_rs_addon_runs_sync_and_async_work() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::write(
        root.join("package.json"),
        r#"{"name":"perry-napi-rs-e2e","private":true}"#,
    )
    .expect("write napi-rs project manifest");
    if !install_pinned_package(root, "@napi-rs/snappy@1.0.2", "published napi-rs") {
        return;
    }

    let modules = root.join("node_modules");
    let wrapper = modules.join("@napi-rs/snappy");
    let binding = find_node_file(&modules.join("@napi-rs"))
        .expect("npm installed a platform-specific napi-rs .node payload");
    assert!(
        !binding.starts_with(&wrapper),
        "fixture must exercise wrapper-to-platform-package authorization"
    );
    let from_scope = binding
        .strip_prefix(wrapper.parent().unwrap())
        .expect("binding under @napi-rs scope");
    let specifier = from_scope
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    std::fs::write(
        wrapper.join("index.js"),
        format!("module.exports = require('../{specifier}')\n"),
    )
    .expect("write static napi-rs platform wrapper");
    std::fs::write(
        root.join("package.json"),
        r#"{
  "name": "perry-napi-rs-e2e",
  "private": true,
  "perry": {
    "compilePackages": ["@napi-rs/snappy"],
    "allow": { "compilePackages": ["@napi-rs/snappy"] },
    "nativeAddons": ["@napi-rs/snappy"]
  }
}"#,
    )
    .expect("write napi-rs Perry policy");
    let entry = root.join("main.js");
    std::fs::write(
        &entry,
        r#"const snappy = require("@napi-rs/snappy")
const input = Buffer.from("napi-rs works")
const compressed = snappy.compressSync(input)
console.log("napi-rs-sync", snappy.uncompressSync(compressed).toString())
snappy.compress(input).then((asyncCompressed) => {
  console.log("napi-rs-async", snappy.uncompressSync(asyncCompressed).toString())
})
"#,
    )
    .expect("write napi-rs entry");

    let executable = root.join(if cfg!(windows) {
        "napi_rs.exe"
    } else {
        "napi_rs"
    });
    let compile = compile_app(root, &entry, &executable);
    assert!(
        compile.status.success(),
        "published napi-rs compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let perry = run(
        Command::new(&executable),
        "published napi-rs Perry executable",
    );
    let perry_stdout = String::from_utf8_lossy(&perry.stdout);
    assert!(
        perry_stdout.contains("napi-rs-sync napi-rs works"),
        "stdout: {perry_stdout}"
    );
    assert!(
        perry_stdout.contains("napi-rs-async napi-rs works"),
        "stdout: {perry_stdout}"
    );

    if command_available("node") {
        let node = run(
            {
                let mut command = Command::new("node");
                command.current_dir(root).arg(&entry);
                command
            },
            "published napi-rs Node differential",
        );
        assert_eq!(
            perry.stdout, node.stdout,
            "Perry and Node must observe identical sync/async napi-rs results"
        );
    }
}

#[test]
fn parcel_watcher_snapshot_stream_matches_node() {
    if !command_available("node") {
        if npm_e2e_required() {
            panic!("Node is required for the @parcel/watcher differential gate");
        }
        eprintln!(
            "SKIP: Node is unavailable; set PERRY_REQUIRE_NPM_E2E=1 to require @parcel/watcher"
        );
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    // Native watcher events use canonical paths (macOS aliases /var to /private/var).
    let canonical_root = dir
        .path()
        .canonicalize()
        .expect("canonical watcher project");
    let root = canonical_root.as_path();
    std::fs::write(
        root.join("package.json"),
        r#"{"name":"perry-parcel-watcher-e2e","private":true}"#,
    )
    .expect("write watcher project manifest");
    if !install_pinned_package(
        root,
        "@parcel/watcher@2.5.1",
        "@parcel/watcher differential",
    ) {
        return;
    }
    let watcher_node = find_node_file(&root.join("node_modules/@parcel"))
        .expect("pinned @parcel/watcher must install its real watcher.node payload");
    assert_eq!(
        watcher_node.file_name().and_then(|name| name.to_str()),
        Some("watcher.node")
    );
    let watcher_package_root = watcher_node
        .parent()
        .expect("watcher platform package root");
    let watcher_manifest: serde_json::Value = serde_json::from_slice(
        &std::fs::read(watcher_package_root.join("package.json"))
            .expect("read watcher platform package manifest"),
    )
    .expect("parse watcher platform package manifest");
    let watcher_package = watcher_manifest["name"]
        .as_str()
        .expect("watcher platform package name");
    assert!(
        watcher_package.starts_with("@parcel/watcher-"),
        "unexpected watcher platform package `{watcher_package}`"
    );
    std::fs::write(
        root.join("package.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "name": "perry-parcel-watcher-e2e",
            "private": true,
            "perry": {
                "compilePackages": [watcher_package],
                "allow": { "compilePackages": [watcher_package] },
                "nativeAddons": [watcher_package]
            }
        }))
        .unwrap(),
    )
    .expect("write exact watcher platform policy");

    let script = |tree: &Path, snapshot: &Path| {
        let tree = serde_json::to_string(tree.to_string_lossy().as_ref()).unwrap();
        let snapshot = serde_json::to_string(snapshot.to_string_lossy().as_ref()).unwrap();
        let watcher_package = serde_json::to_string(watcher_package).unwrap();
        format!(
            r#"const fs = require("fs")
const path = require("path")
const watcher = require({watcher_package})
const root = {tree}
const snapshot = {snapshot}
fs.mkdirSync(root, {{ recursive: true }})
fs.writeFileSync(path.join(root, "existing.txt"), "one")
fs.writeFileSync(path.join(root, "renamed-before.txt"), "rename")
fs.writeFileSync(path.join(root, "deleted.txt"), "delete")
watcher.writeSnapshot(root, snapshot, {{ backend: "brute-force" }}).then(() => {{
  fs.writeFileSync(path.join(root, "existing.txt"), "a longer updated value")
  fs.writeFileSync(path.join(root, "created.txt"), "created")
  fs.renameSync(path.join(root, "renamed-before.txt"), path.join(root, "renamed-after.txt"))
  fs.unlinkSync(path.join(root, "deleted.txt"))
  return watcher.getEventsSince(root, snapshot, {{ backend: "brute-force" }})
}}).then((events) => {{
  const normalized = events.map((event) => ({{
    type: event.type,
    path: path.relative(root, event.path).replace(/\\/g, "/")
  }})).sort((left, right) => left.path.localeCompare(right.path) || left.type.localeCompare(right.type))
  console.log(JSON.stringify(normalized))
}})
"#
        )
    };

    let node_entry = root.join("watcher-node.js");
    std::fs::write(
        &node_entry,
        script(&root.join("tree-node"), &root.join("node.snapshot")),
    )
    .expect("write Node watcher differential entry");
    let node = run(
        {
            let mut command = Command::new("node");
            command.current_dir(root).arg(&node_entry);
            command
        },
        "real @parcel/watcher snapshot stream under Node",
    );

    // FSEvents can lag behind immediate writes on macOS. The brute-force
    // backend compares snapshots synchronously.
    // Require a live oracle: equal empty streams must never pass this gate.
    let expected = serde_json::json!([
        {"type": "create", "path": "created.txt"},
        {"type": "delete", "path": "deleted.txt"},
        {"type": "update", "path": "existing.txt"},
        {"type": "create", "path": "renamed-after.txt"},
        {"type": "delete", "path": "renamed-before.txt"}
    ]);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&node.stdout).expect("watcher oracle events"),
        expected,
        "real watcher must observe all five fixture changes"
    );

    let perry_entry = root.join("watcher-perry.js");
    std::fs::write(
        &perry_entry,
        script(&root.join("tree-perry"), &root.join("perry.snapshot")),
    )
    .expect("write Perry watcher differential entry");
    let executable = root.join(if cfg!(windows) {
        "watcher-perry.exe"
    } else {
        "watcher-perry"
    });
    let compile = compile_app(root, &perry_entry, &executable);
    assert!(
        compile.status.success(),
        "@parcel/watcher compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let sidecar = executable.with_file_name(format!(
        "{}.perry-native",
        executable.file_name().unwrap().to_string_lossy()
    ));
    assert!(
        sidecar.is_dir(),
        "the program must ship watcher.node beside it"
    );

    let perry = run(
        {
            let mut command = Command::new(&executable);
            command.current_dir(root);
            command
        },
        "Perry @parcel/watcher snapshot stream",
    );
    assert_eq!(
        perry.stdout,
        node.stdout,
        "Perry and Node must produce the same coalesced snapshot stream\ncompile:\n{}",
        String::from_utf8_lossy(&compile.stdout)
    );
}

#[path = "fixtures/node_api_host/addon_handed_values.rs"]
mod addon_handed_values;

#[path = "fixtures/node_api_host/closed_addon.rs"]
mod closed_addon;
#[path = "fixtures/node_api_host/computed_require.rs"]
mod computed_require;
#[path = "fixtures/node_api_host/exported_loader.rs"]
mod exported_loader;

#[path = "fixtures/node_api_host/payload.rs"]
mod payload;
