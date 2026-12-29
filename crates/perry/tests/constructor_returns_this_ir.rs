//! The call of a derived constructor of another module returns its `this`: the
//! construction asks `js_ctor_return_override` only for another value (#17663).
//! What a program prints is `tests/parity/language/class/constructor-returns-this.ts`.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn a_returned_this_skips_the_runtime_call() {
    let dir = tempfile::tempdir().expect("tempdir");
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    write(
        "derived.ts",
        "export class Base { a: any; constructor(x: any) { this.a = x; } }\n\
         export class Derived extends Base { b: any; constructor(x: any) { super(x); this.b = x; } }\n",
    );
    write(
        "main.ts",
        "import { Derived } from './derived.ts';\nlet n = 0;\n\
         for (let i = 0; i < 10; i++) n += new Derived(i).b;\nconsole.log(n);\n",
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
    assert_eq!(String::from_utf8_lossy(&run.stdout), "45\n");
    let entry = std::fs::read_to_string(ll.join("main_ts.ll")).expect("IR of the entry module");
    let branches: Vec<&str> = entry
        .lines()
        .filter(|line| line.contains("br i1") && line.contains("%ctor_ret.override"))
        .collect();
    assert!(!branches.is_empty(), "no construction compares its result");
    for branch in branches {
        let condition = branch
            .trim()
            .trim_start_matches("br i1 ")
            .split(',')
            .next()
            .unwrap();
        let definition = entry
            .lines()
            .find(|line| line.trim().starts_with(&format!("{condition} = ")))
            .expect("the condition is defined");
        assert!(
            definition.contains("= or i1 "),
            "only undefined skips the call: {definition}"
        );
    }
}
