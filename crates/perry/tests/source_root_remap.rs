//! Regression test: `--source-root` bakes module paths
//! relative to a root instead of the build directory.
//!
//! A module under the root sees `<root>/a/b.js` as `<target>/a/b.js` in
//! `__dirname`, `__filename` and `import.meta.{url,dirname,filename}`, in every
//! module (entry and `createRequire`d sibling alike), while compile-time
//! resolution keeps using the real files, so
//! `require('./lib/sibling.cjs')` (with `const require = createRequire(import.meta.url)`)
//! still works.
//! Without the option the real absolute paths are baked, unchanged.

use std::path::{Path, PathBuf};
use std::process::Command;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

const MAIN: &str = r#"import { createRequire } from "node:module";
console.log("dirname=" + __dirname);
console.log("filename=" + __filename);
console.log("meta.url=" + import.meta.url);
console.log("meta.dirname=" + import.meta.dirname);
console.log("meta.filename=" + import.meta.filename);
const require = createRequire(import.meta.url);
const sibling = require("./lib/sibling.cjs");
console.log("sibling.answer=" + sibling.answer);
console.log("sibling.dirname=" + sibling.dirname);
console.log("sibling.filename=" + sibling.filename);
"#;

const SIBLING: &str = r#"module.exports = {
  answer: 42,
  dirname: __dirname,
  filename: __filename,
};
"#;

/// The path as a program sees it, without the `\\?\` of `canonicalize` on Windows.
fn real_path(path: &Path) -> PathBuf {
    let path = path.canonicalize().expect("canonical path");
    PathBuf::from(path.to_str().unwrap().trim_start_matches(r"\\?\"))
}

fn program_of(entry: &Path) -> PathBuf {
    entry.with_file_name(format!("main_bin{}", std::env::consts::EXE_SUFFIX))
}

/// A file URL without a drive names no path on Windows, in Node too: a program
/// with such a root gives `createRequire` its path there.
fn write_rooted_project(tmp: &Path) -> (PathBuf, PathBuf) {
    let (project, entry) = write_project(tmp);
    if cfg!(windows) {
        let main = MAIN.replace(
            "createRequire(import.meta.url)",
            "createRequire(__filename)",
        );
        std::fs::write(&entry, main).expect("write main");
    }
    (project, entry)
}

/// Lay out `<tmp>/project/src/{main.ts,lib/sibling.cjs}` and return the
/// canonical project root plus the entry path.
fn write_project(tmp: &Path) -> (PathBuf, PathBuf) {
    let project = tmp.join("project");
    std::fs::create_dir_all(project.join("src/lib")).expect("create project dirs");
    std::fs::write(project.join("src/main.ts"), MAIN).expect("write main");
    std::fs::write(project.join("src/lib/sibling.cjs"), SIBLING).expect("write sibling");
    let project = real_path(&project);
    let entry = project.join("src").join("main.ts");
    (project, entry)
}

fn compile_and_run(entry: &Path, extra: &[&str], env: &[(&str, &str)]) -> String {
    let output = program_of(entry);
    let mut cmd = Command::new(perry_bin());
    cmd.current_dir(entry.parent().unwrap())
        .arg("compile")
        .arg(entry)
        .arg("-o")
        .arg(&output)
        .args(extra);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let compile = cmd.output().expect("run perry compile");
    assert!(
        compile.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&output).output().expect("run compiled binary");
    assert!(
        run.status.success(),
        "compiled binary failed\nstatus: {:?}\nstdout:\n{}\nstderr:\n{}",
        run.status,
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    String::from_utf8_lossy(&run.stdout).into_owned()
}

fn expected(base: &str) -> String {
    let sep = if base.contains('\\') { '\\' } else { '/' };
    let url = base.replace('\\', "/").replace(' ', "%20");
    let url = format!("/{url}").replacen("//", "/", 1);
    let url = url.trim_end_matches('/');
    format!(
        "dirname={base}{sep}src\n\
         filename={base}{sep}src{sep}main.ts\n\
         meta.url=file://{url}/src/main.ts\n\
         meta.dirname={base}{sep}src\n\
         meta.filename={base}{sep}src{sep}main.ts\n\
         sibling.answer=42\n\
         sibling.dirname={base}{sep}src{sep}lib\n\
         sibling.filename={base}{sep}src{sep}lib{sep}sibling.cjs\n"
    )
}

#[test]
fn source_root_rebases_baked_paths_onto_slash() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (project, entry) = write_rooted_project(tmp.path());
    let stdout = compile_and_run(&entry, &["--source-root", project.to_str().unwrap()], &[]);
    assert_eq!(stdout, expected(""));
    // The entry path, module registrations and worker/dynamic-require keys
    // are baked into the binary too, not only the values the program prints.
    let binary = std::fs::read(program_of(&entry)).expect("read compiled binary");
    let needle = project.to_str().unwrap().as_bytes();
    assert!(
        !binary.windows(needle.len()).any(|w| w == needle),
        "compiled binary still contains the build directory {}",
        project.display()
    );
}

#[test]
fn source_root_target_replaces_the_root() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (project, entry) = write_rooted_project(tmp.path());
    let stdout = compile_and_run(
        &entry,
        &[
            "--source-root",
            project.to_str().unwrap(),
            "--source-root-target",
            "/app",
        ],
        &[],
    );
    assert_eq!(stdout, expected("/app"));
}

#[test]
fn without_source_root_real_paths_are_baked() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (project, entry) = write_project(tmp.path());
    let stdout = compile_and_run(&entry, &[], &[]);
    assert_eq!(stdout, expected(project.to_str().unwrap()));
}

/// `--source-root-target @entry` bakes no absolute path: the program sees the
/// source root as the directory its image is in at run time, so the same
/// binary moved to another directory reports (and requires from) that one.
#[test]
fn entry_target_follows_the_image_at_run_time() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (project, entry) = write_project(tmp.path());
    compile_and_run(
        &entry,
        &[
            "--source-root",
            project.to_str().unwrap(),
            "--source-root-target",
            "@entry",
        ],
        &[],
    );
    let binary = program_of(&entry);
    let bytes = std::fs::read(&binary).expect("read compiled binary");
    let needle = project.to_str().unwrap().as_bytes();
    assert!(
        !bytes.windows(needle.len()).any(|w| w == needle),
        "compiled binary still contains the build directory {}",
        project.display()
    );
    std::fs::remove_dir_all(&project).expect("remove the build directory");
    for install in ["installed/one", "moved elsewhere/two"] {
        let dir = tmp.path().join(install);
        std::fs::create_dir_all(&dir).expect("create install dir");
        let installed = dir.join(binary.file_name().unwrap());
        // The build directory (and the binary in it) is gone: install the bytes read above.
        std::fs::write(&installed, &bytes).expect("install binary");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&installed, std::fs::Permissions::from_mode(0o755))
                .expect("make the installed binary executable");
        }
        let run = Command::new(&installed)
            .output()
            .expect("run installed binary");
        assert!(
            run.status.success(),
            "installed binary failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        let base = real_path(&dir);
        assert_eq!(
            String::from_utf8_lossy(&run.stdout),
            expected(base.to_str().unwrap())
        );
    }
}

const MOVED: &str = r#"import { createRequire } from "node:module";
import { join } from "node:path";
console.log(__dirname);
console.log(__filename);
console.log(import.meta.url);
const require = createRequire(import.meta.url);
const sibling = require("./lib/sibling.cjs");
console.log(sibling.filename);
const name = ["sib", "ling.cjs"].join("");
console.log(require(join(__dirname, "lib", name)) === sibling);
const joined = __dirname + "/lib/x";
const note = `${__dirname} (see https://example.com/a)`;
console.log(joined);
console.log(note);
"#;

/// A moved `@entry` program has the paths Node shows for that folder: on
/// Windows with `\`, so a compiled module is found by a path the program joins.
#[test]
fn entry_target_has_the_paths_of_the_platform() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (project, entry) = write_project(tmp.path());
    std::fs::write(&entry, MOVED).expect("write main");
    let binary = project.join("app.exe");
    let compile = Command::new(perry_bin())
        .current_dir(&project)
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&binary)
        .arg("--source-root")
        .arg(&project)
        .args(["--source-root-target", "@entry"])
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "perry compile failed\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let dir = tmp.path().join("moved here");
    std::fs::create_dir_all(&dir).expect("create install dir");
    let dir = real_path(&dir);
    let installed = dir.join("app.exe");
    std::fs::rename(&binary, &installed).expect("move the program");
    std::fs::remove_dir_all(&project).expect("remove the build directory");

    let run = Command::new(&installed)
        .output()
        .expect("run moved program");
    let src = dir.join("src");
    let main = src.join("main.ts");
    let url = main.to_str().unwrap().replace('\\', "/");
    let url = format!(
        "file:///{}",
        url.trim_start_matches('/').replace(' ', "%20")
    );
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        format!(
            "{0}\n{1}\n{url}\n{2}\ntrue\n{0}/lib/x\n{0} (see https://example.com/a)\n",
            src.display(),
            main.display(),
            src.join("lib").join("sibling.cjs").display()
        ),
        "stderr:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
}
