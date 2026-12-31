//! perry refuses a runtime or stdlib archive built from sources that declare
//! other built-ins than its own realm tables, and does so before the facts are
//! solved. The same holds for the UI archive where that brings the runtime
//! (Android); Geisterhand's archives are built after codegen, so those are
//! refused at the link.
//!
//! The archives here hold a build stamp and nothing else: the refusal reads no
//! more, and a compile that gets past it fails at the archives' missing
//! `.gc-effects` sidecar or at the link.
//!
//! Sabotage check: drop the `check_archives` call in run_pipeline.rs and the
//! facts are solved before the refusal; drop the stdlib from it and the second
//! case fails. Drop the UI library from it and the Android cases fail; drop it
//! from link_stage.rs and the Geisterhand case fails.

use perry_codegen::realm_manifest::REALM_TABLE_ID;
use std::path::Path;
use std::process::Command;

const PROGRAM: &str = r#"
class Counter {
  count = 0;
  add(n: number): number {
    if (n < 0) throw new RangeError("negative");
    return (this.count += n);
  }
}
const c = new Counter();
for (let i = 0; i < process.argv.length; i++) c.add(i);
console.log(c.count);
"#;

const UI_PROGRAM: &str = r#"
import { App, Text } from "perry/ui";
App({ title: "t", width: 100, height: 100, body: Text("hello") });
"#;

const OTHER_TABLE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// What perry says to a pair of archives with these tables, and whether it
/// solved the program's facts.
fn compile(runtime_table: &str, stdlib_table: &str) -> (String, bool) {
    let dir = tempfile::tempdir().unwrap();
    let archives = dir.path().join("target/lane");
    std::fs::create_dir_all(&archives).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    for (name, table) in [
        ("perry_runtime", runtime_table),
        ("perry_stdlib", stdlib_table),
    ] {
        let stamp = format!(
            "!<arch>\nPERRY_RUNTIME_BUILD_STAMP_V1|version={version}|build=src:00|table={table}\0"
        );
        for file in [format!("lib{name}.a"), format!("{name}.lib")] {
            std::fs::write(archives.join(file), &stamp).unwrap();
        }
    }
    let entry = dir.path().join("main.ts");
    std::fs::write(&entry, PROGRAM).unwrap();
    let facts = dir.path().join("facts.txt");
    let out = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir.path())
        .env("PERRY_RUNTIME_DIR", &archives)
        .env("PERRY_FACTS_DUMP", &facts)
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(dir.path().join("main"))
        .output()
        .expect("run perry compile");
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.status.success(), "linked empty archives:\n{said}");
    (said, facts.exists())
}

fn assert_refused(archive: &str, (said, solved): (String, bool)) {
    let archive = Path::new("target/lane").join(archive);
    let perry = Path::new(env!("CARGO_BIN_EXE_perry"));
    for part in [
        "was built with other realm tables than this Perry compiler",
        OTHER_TABLE,
        REALM_TABLE_ID,
        archive.to_str().unwrap(),
        perry.file_name().unwrap().to_str().unwrap(),
        "cargo build --profile lane -p perry -p perry-runtime-static -p perry-stdlib-static",
    ] {
        assert!(said.contains(part), "no `{part}` in:\n{said}");
    }
    assert!(!solved, "the facts were solved before the refusal:\n{said}");
}

#[test]
fn a_runtime_with_another_table_is_refused() {
    let name = if cfg!(windows) {
        "perry_runtime.lib"
    } else {
        "libperry_runtime.a"
    };
    assert_refused(name, compile(OTHER_TABLE, REALM_TABLE_ID));
}

#[test]
fn a_stdlib_with_another_table_is_refused() {
    let name = if cfg!(windows) {
        "perry_stdlib.lib"
    } else {
        "libperry_stdlib.a"
    };
    assert_refused(name, compile(REALM_TABLE_ID, OTHER_TABLE));
}

/// The same archives under perry's own table id get past the check: the facts
/// are solved, and what fails is that the archives are empty.
#[test]
fn a_pair_with_the_same_table_is_not_refused() {
    let (said, solved) = compile(REALM_TABLE_ID, REALM_TABLE_ID);
    assert!(!said.contains("realm tables"), "{said}");
    assert!(solved, "no facts were solved:\n{said}");
}

/// An archive that is a build stamp with this table, or with none.
fn write_archive(path: &Path, table: Option<&str>) {
    let version = env!("CARGO_PKG_VERSION");
    let table = table.map_or(String::new(), |table| format!("|table={table}"));
    let stamp =
        format!("!<arch>\nPERRY_RUNTIME_BUILD_STAMP_V1|version={version}|build=src:00{table}\0");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, stamp).unwrap();
}

/// An archive without a stamp whose symbol index says it defines `symbol`.
fn write_unstamped_archive(path: &Path, symbol: &str) {
    let member = |name: &str, data: &[u8]| {
        let size = data.len();
        let header = format!("{name:<16}{:<12}{:<6}{:<6}{:<8}{size:<10}`\n", 0, 0, 0, 644);
        let padding: &[u8] = if size % 2 == 1 { b"\n" } else { b"" };
        [header.as_bytes(), data, padding].concat()
    };
    // The index: the number of symbols, where the member of each starts, and
    // the names.
    let index = |start: u32| {
        let mut data = [1u32.to_be_bytes(), start.to_be_bytes()].concat();
        data.extend(symbol.bytes().chain([0]));
        member("/", &data)
    };
    let mut archive = b"!<arch>\n".to_vec();
    let start = archive.len() + index(0).len();
    archive.extend(index(start as u32));
    archive.extend(member("ui.o/", b"no object"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, archive).unwrap();
}

/// [`compile_for`] Android of the perry/ui program with a UI archive that is a
/// stamp with this table.
fn compile_android_ui(
    dir: &Path,
    ui_table: Option<&str>,
    configure: impl FnOnce(&mut Command),
) -> (String, bool) {
    write_archive(&dir.join("target/lane/libperry_ui_android.a"), ui_table);
    compile_for("android", UI_PROGRAM, dir, configure)
}

/// `perry compile --target <target>` of `program` in `dir`, whose `target/lane`
/// gets a runtime and a stdlib with perry's own table. Returns what perry says
/// and whether it solved the facts.
fn compile_for(
    target: &str,
    program: &str,
    dir: &Path,
    configure: impl FnOnce(&mut Command),
) -> (String, bool) {
    let archives = dir.join("target/lane");
    for name in ["libperry_runtime.a", "libperry_stdlib.a"] {
        write_archive(&archives.join(name), Some(REALM_TABLE_ID));
    }
    let entry = dir.join("main.ts");
    std::fs::write(&entry, program).unwrap();
    let facts = dir.join("facts.txt");
    let mut perry = Command::new(env!("CARGO_BIN_EXE_perry"));
    perry
        .current_dir(dir)
        .env("PERRY_RUNTIME_DIR", &archives)
        .env("PERRY_FACTS_DUMP", &facts)
        // The link needs the NDK: without it, a compile that is not refused
        // stops there.
        .env_remove("ANDROID_NDK_HOME")
        .args(["compile", "--target", target])
        .arg(&entry)
        .arg("-o")
        .arg(dir.join("main"));
    configure(&mut perry);
    let out = perry.output().expect("run perry compile");
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.status.success(), "linked empty archives:\n{said}");
    (said, facts.exists())
}

#[test]
fn an_android_ui_library_with_another_table_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    assert_refused(
        "libperry_ui_android.a",
        compile_android_ui(dir.path(), Some(OTHER_TABLE), |_| {}),
    );
}

#[test]
fn an_android_ui_library_without_a_table_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (said, solved) = compile_android_ui(dir.path(), None, |_| {});
    for part in [
        "UI library was built with other realm tables",
        "libperry_ui_android.a",
        "not named (the archive is older than this check)",
    ] {
        assert!(said.contains(part), "no `{part}` in:\n{said}");
    }
    assert!(!solved, "the facts were solved before the refusal:\n{said}");
}

#[test]
fn an_android_ui_library_with_the_same_table_is_not_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (said, solved) = compile_android_ui(dir.path(), Some(REALM_TABLE_ID), |_| {});
    assert!(!said.contains("realm tables"), "{said}");
    assert!(solved, "no facts were solved:\n{said}");
}

/// A runtime from before the stamp is still a runtime.
#[test]
fn an_android_ui_library_with_a_runtime_and_no_stamp_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let ui = dir.path().join("target/lane/libperry_ui_android.a");
    write_unstamped_archive(&ui, "js_array_alloc");
    let (said, solved) = compile_for("android", UI_PROGRAM, dir.path(), |_| {});
    for part in ["UI library does not match", "has no build stamp"] {
        assert!(said.contains(part), "no `{part}` in:\n{said}");
    }
    assert!(!solved, "the facts were solved before the refusal:\n{said}");
}

/// The UI archives of watchOS and visionOS hold no runtime: there is nothing in
/// them to check, before the solve or at the link. The compile then fails for
/// want of Xcode, or at the empty archives.
#[test]
fn a_ui_library_without_a_runtime_is_not_refused() {
    for (target, program) in [
        ("watchos", PROGRAM),
        ("watchos", UI_PROGRAM),
        ("visionos", UI_PROGRAM),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let ui = format!("target/lane/libperry_ui_{target}.a");
        write_unstamped_archive(&dir.path().join(ui), "_perry_ui_text_create");
        let (said, solved) = compile_for(target, program, dir.path(), |_| {});
        for refusal in ["does not match this Perry", "realm tables"] {
            assert!(!said.contains(refusal), "{target}:\n{said}");
        }
        assert!(solved, "{target}: no facts were solved:\n{said}");
        assert!(said.contains("Linking ("), "{target}: no link:\n{said}");
    }
}

/// What perry says when the UI archive cargo builds for Geisterhand has this
/// table and every other archive has perry's own. The cargo on the PATH reports
/// four stamp-only archives as built.
#[cfg(unix)]
fn compile_android_geisterhand(ui_table: Option<&str>) -> String {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("workspace");
    for name in ["perry-runtime", "perry-ui-geisterhand"] {
        std::fs::create_dir_all(workspace.join("crates").join(name)).unwrap();
    }
    let mut messages = String::new();
    for (name, table) in [
        ("perry_runtime", Some(REALM_TABLE_ID)),
        ("perry_stdlib", Some(REALM_TABLE_ID)),
        ("perry_ui_android", ui_table),
        ("perry_ui_geisterhand", None),
    ] {
        let archive = workspace.join(format!("target/geisterhand/release/lib{name}.a"));
        write_archive(&archive, table);
        messages.push_str(&format!(
            "{{\"reason\":\"compiler-artifact\",\"target\":{{\"name\":\"{name}\",\
             \"crate_types\":[\"staticlib\"]}},\"filenames\":[\"{}\"]}}\n",
            archive.display()
        ));
    }
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("messages"), messages).unwrap();
    let cargo = bin.join("cargo");
    std::fs::write(&cargo, "#!/bin/sh\nexec cat \"${0%/*}/messages\"\n").unwrap();
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut path = vec![bin];
    path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    let path = std::env::join_paths(path).unwrap();
    let (said, _) = compile_android_ui(dir.path(), Some(REALM_TABLE_ID), |perry| {
        perry
            .arg("--enable-geisterhand")
            .env("PATH", path)
            .env("PERRY_WORKSPACE_ROOT", &workspace);
    });
    assert!(said.contains("Preparing Geisterhand libraries"), "{said}");
    said
}

/// Geisterhand's UI archive is there only at the link, and is checked there.
#[cfg(unix)]
#[test]
fn a_geisterhand_ui_library_with_another_table_is_refused() {
    let refused = "UI library was built with other realm tables than this Perry compiler";
    let archive = "target/geisterhand/release/libperry_ui_android.a";
    for (table, named) in [
        (Some(OTHER_TABLE), OTHER_TABLE),
        (None, "not named (the archive is older than this check)"),
    ] {
        let said = compile_android_geisterhand(table);
        for part in [refused, archive, named, REALM_TABLE_ID] {
            assert!(said.contains(part), "no `{part}` in:\n{said}");
        }
    }
    let said = compile_android_geisterhand(Some(REALM_TABLE_ID));
    assert!(!said.contains("realm tables"), "{said}");
}
