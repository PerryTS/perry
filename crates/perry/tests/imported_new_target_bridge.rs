//! `new` of a class of another module publishes `new.target` around the
//! constructor call only when a constructor that runs can read it (#17663):
//! the bridge was a third of the instructions of such a construction. What a
//! program prints is `tests/parity/language/class/imported-new-target.ts`.

use std::path::PathBuf;
use std::process::Command;

/// How often the entry module enters the `new.target` bridge.
fn bridges(base: &str) -> usize {
    let dir = tempfile::tempdir().expect("tempdir");
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    write("base.ts", base);
    write(
        "derived.ts",
        "import { Base } from './base.ts';\n\
         export class Derived extends Base { b: any; constructor(x: any) { super(x); this.b = x; } }\n",
    );
    write(
        "main.ts",
        "import { Base } from './base.ts';\nimport { Derived } from './derived.ts';\n\
         let n = 0;\n\
         for (let i = 0; i < 10; i++) n += (new Base(i) as any).a + new Derived(i).b;\n\
         console.log(n);\n",
    );
    let ll = dir.path().join("ll");
    std::fs::create_dir(&ll).unwrap();
    let compile = Command::new(PathBuf::from(env!("CARGO_BIN_EXE_perry")))
        .current_dir(dir.path())
        .args(["compile", "main.ts", "-o", "main_bin"])
        .env("PERRY_NO_CACHE", "1")
        .env("PERRY_SAVE_LL", &ll)
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(dir.path().join("main_bin")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), "90\n");
    let entry = std::fs::read_to_string(ll.join("main_ts.ll")).expect("IR of the entry module");
    entry
        .lines()
        .filter(|line| line.contains("call ") && line.contains("@js_new_target_enter"))
        .count()
}

#[test]
fn imported_constructors_that_do_not_read_new_target_get_no_bridge() {
    assert_eq!(
        bridges("export class Base { a: any; constructor(x: any) { this.a = x; } }\n"),
        0
    );
}

#[test]
fn a_base_that_reads_new_target_keeps_the_bridge_of_every_class_below() {
    assert_eq!(
        bridges(
            "export class Base { a: any; constructor(x: any) { this.a = x; \
             if (new.target === undefined) throw new Error('no target'); } }\n"
        ),
        2
    );
}
