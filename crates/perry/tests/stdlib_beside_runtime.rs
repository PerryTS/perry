//! A host link takes the stdlib only from the directory of the runtime. When
//! none is there it warns and links without one, also when the search order
//! holds a stdlib of another build.
//!
//! `cc` is a stand-in that writes its arguments down and fails, so the case
//! reads the link line and needs no stdlib that can be linked.
#![cfg(target_os = "linux")]

#[path = "support/runtime_archive.rs"]
mod runtime_archive;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const RUNTIME: &str = "libperry_runtime.a";
const STDLIB: &str = "libperry_stdlib.a";
const WARNING: &str = "Warning: this program needs `libperry_stdlib.a`";

/// Far above what an unoptimized perry needs for the program below.
const LIMIT: Duration = Duration::from_secs(300);

/// The archives a CI job has built (`PERRY_RUNTIME_DIR`), as in the suites
/// that leave the variable to perry; without it those of the support module,
/// which builds perry and both archives when they are missing.
fn archives() -> PathBuf {
    match std::env::var_os("PERRY_RUNTIME_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => runtime_archive::runtime_dir(),
    }
}

/// Runs `command` and returns what it said. One that does not end is killed
/// and fails the test with that text.
fn run(command: &mut Command, project: &Path) -> String {
    let said = project.join("said");
    let file = fs::File::create(&said).unwrap();
    let mut child = command
        .stdin(std::process::Stdio::null())
        .stdout(file.try_clone().unwrap())
        .stderr(file)
        .spawn()
        .unwrap();
    let start = Instant::now();
    let ended = loop {
        if child.try_wait().unwrap().is_some() {
            break true;
        }
        if start.elapsed() > LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            break false;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let said = String::from_utf8_lossy(&fs::read(said).unwrap()).into_owned();
    assert!(
        ended,
        "perry did not end within {LIMIT:?}; it said:\n{said}"
    );
    said
}

/// Compiles a program that needs the stdlib in `project`, with the runtime
/// from `project/own`. Returns what perry said and the link line.
fn compile(project: &Path) -> (String, String) {
    let archives = archives();
    let own = project.join("own");
    for name in [RUNTIME.to_string(), format!("{RUNTIME}.gc-effects")] {
        let archive = archives.join(&name);
        let archive =
            fs::canonicalize(&archive).unwrap_or_else(|e| panic!("{}: {e}", archive.display()));
        symlink(archive, own.join(&name)).unwrap();
    }
    let tools = project.join("tools");
    fs::create_dir(&tools).unwrap();
    let line = project.join("link-line");
    let cc = tools.join("cc");
    fs::write(
        &cc,
        format!("#!/bin/sh\necho \"$@\" >> '{}'\nexit 1\n", line.display()),
    )
    .unwrap();
    fs::set_permissions(&cc, fs::Permissions::from_mode(0o755)).unwrap();
    let mut path = tools.into_os_string();
    path.push(":");
    path.push(std::env::var_os("PATH").unwrap());

    fs::write(project.join("package.json"), "{}").unwrap();
    fs::write(
        project.join("main.ts"),
        "import { createHash } from \"node:crypto\";\n\
         console.log(createHash(\"sha256\").update(\"abc\").digest(\"hex\"));\n",
    )
    .unwrap();
    let mut perry = Command::new(env!("CARGO_BIN_EXE_perry"));
    perry
        .current_dir(project)
        .env("PATH", path)
        .env("PERRY_RUNTIME_DIR", &own)
        .env_remove("PERRY_LIB_DIR")
        .args(["compile", "main.ts", "-o", "main"]);
    let said = run(&mut perry, project);
    let line = fs::read_to_string(line).unwrap_or_else(|_| panic!("no link ran:\n{said}"));
    assert!(
        line.contains(RUNTIME),
        "no runtime in the link line: {line}"
    );
    (said, line)
}

fn empty_archive(dir: &Path, name: &str) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join(name), "!<arch>\n").unwrap();
}

#[test]
fn a_stdlib_of_another_directory_is_named_and_not_linked() {
    let project = tempfile::tempdir().unwrap();
    let project = fs::canonicalize(project.path()).unwrap();
    fs::create_dir(project.join("own")).unwrap();
    let elsewhere = Path::new("target/release");
    empty_archive(&project.join(elsewhere), STDLIB);
    // Perry's own directory is searched before the cwd and may hold a stdlib
    // as well, so the named one is not always this one. Neither is linked.
    let (said, line) = compile(&project);
    assert_eq!(said.matches(WARNING).count(), 1, "{said}");
    for part in [
        format!(
            "Runtime used:    {}",
            project.join("own").join(RUNTIME).display()
        ),
        format!(
            "Stdlib expected: {}",
            project.join("own").join(STDLIB).display()
        ),
        "Stdlib not used: ".to_string(),
    ] {
        assert!(said.contains(&part), "no `{part}` in:\n{said}");
    }
    assert!(!line.contains("perry_stdlib"), "{line}");
}
