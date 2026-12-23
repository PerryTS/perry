//! A method call on `new K()` whose body takes a typed-f64 receiver. With
//! whole-program facts off, the certified call left a guard block empty and
//! the compile failed.

use std::process::Command;

fn compile_and_run(facts: &str) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("main.ts");
    let output = dir.path().join("main_bin");
    let source = "class K { a: number = 3; m(x: number) { return 255 + this.a; } }\n\
                  function t() { console.log(new K().m(Number('1'))); }\n\
                  t();\n";
    std::fs::write(&entry, source).expect("write entry");
    let compile = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir.path())
        .env("PERRY_PROGRAM_FACTS", facts)
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&output)
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "perry compile failed\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&output).output().expect("run compiled binary");
    String::from_utf8_lossy(&run.stdout).into_owned()
}

#[test]
fn a_certified_call_with_a_numeric_receiver_compiles_without_facts() {
    assert_eq!(compile_and_run("0"), "258\n");
}

#[test]
fn a_certified_call_with_a_numeric_receiver_compiles_with_facts() {
    assert_eq!(compile_and_run("1"), "258\n");
}
