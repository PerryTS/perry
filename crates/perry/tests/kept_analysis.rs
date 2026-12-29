//! A build that takes the whole-program analysis of an earlier build over
//! writes the objects a full build writes, and an edit analyses again.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

const MAIN: &str = "import { twice } from './dep';\n\
    class Box { v: number; constructor(v: number) { this.v = v; } }\n\
    const boxes = [new Box(1), new Box(2)];\n\
    for (const b of boxes) console.log(twice(b.v));\n";
const DEP: &str = "export function twice(n: number) { return n * 2; }\n";

/// The objects of one build, and what it says about the analysis.
fn build(project: &Path, args: &[&str]) -> (BTreeMap<String, Vec<u8>>, String) {
    let out = project.join("out");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir(&out).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(&out)
        .args(["compile", "../main.ts", "--no-link", "--no-auto-optimize"])
        .arg("--cache-dir")
        .arg(project.join("cache"))
        .args(args)
        .env("PERRY_CODEGEN_PROGRESS", "phases")
        .env_remove("PERRY_NO_CACHE")
        .env_remove("PERRY_DISABLE_BUILD_CACHE")
        .env_remove("PERRY_OBJECT_CACHE_BUILD_ID")
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&result.stderr).into_owned();
    assert!(result.status.success(), "{log}");
    let objects: BTreeMap<_, _> = std::fs::read_dir(&out)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read(&path).unwrap())
        })
        .collect();
    assert!(!objects.is_empty(), "{log}");
    let line = log.lines().find(|l| l.contains("whole-program analysis"));
    (objects, line.unwrap_or_else(|| panic!("{log}")).to_owned())
}

#[test]
fn a_kept_analysis_gives_the_same_objects_and_an_edit_analyses_again() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path();
    let write = |name: &str, text: &str| std::fs::write(project.join(name), text).unwrap();
    write("package.json", "{\"name\":\"kept-analysis\"}\n");
    write("dep.ts", DEP);
    write("main.ts", MAIN);

    let (first, how) = build(project, &[]);
    assert!(how.contains(" done "), "{how}");
    let (second, how) = build(project, &[]);
    assert!(how.contains(" reused "), "{how}");
    assert!(first == second, "the same objects");
    let (fresh, how) = build(project, &["--no-cache"]);
    assert!(how.contains(" done "), "{how}");
    assert!(first == fresh, "the objects of a build without the cache");

    write("dep.ts", &DEP.replace("n * 2", "n * 3"));
    let (edited, how) = build(project, &[]);
    assert!(how.contains(" done "), "{how}");
    assert!(first != edited, "the edit is in the objects");
}
