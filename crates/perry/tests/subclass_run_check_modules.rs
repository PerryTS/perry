//! A base class' constructor compares its receiver with the layouts of up to
//! eight subclasses that other modules declare, before it asks the runtime
//! whether its stores fill the object in place (#17663): the runtime's answer
//! was a third of the instructions of `new Derived()`. What a program prints is
//! `tests/parity/language/class/subclass-run-check.ts`.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

/// How many classes' layouts the module of `Base` names, with `count`
/// subclasses of it in another module and `local` after it in its own.
fn layouts_named(count: usize, local: &str) -> usize {
    let dir = tempfile::tempdir().expect("tempdir");
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    write(
        "base.ts",
        &format!("export class Base {{ a: any; constructor(x: any) {{ this.a = x; }} }}\n{local}"),
    );
    let mut below = String::from("import { Base } from './base.ts';\n");
    let mut names = Vec::new();
    for i in 0..count {
        below.push_str(&format!(
            "export class D{i} extends Base {{ b{i}: any; constructor(x: any) {{ super(x); this.b{i} = x; }} }}\n"
        ));
        names.push(format!("D{i}"));
    }
    write("below.ts", &below);
    let names = names.join(", ");
    write(
        "main.ts",
        &format!(
            "import {{ {names} }} from './below.ts';\nlet n = 0;\n\
             for (const K of [{names}]) for (let i = 0; i < 10; i++) n += (new K(i) as any).a;\n\
             console.log(n);\n"
        ),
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
    assert!(
        run.status.success(),
        "{}: {}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        format!("{}\n", 45 * count)
    );
    let base = std::fs::read_to_string(ll.join("base_ts.ll")).expect("IR of the base module");
    let ids: BTreeSet<String> = base
        .split("@perry_layout_class_")
        .skip(1)
        .map(|rest| rest.chars().take_while(char::is_ascii_digit).collect())
        .collect();
    ids.len()
}

#[test]
fn the_base_knows_the_layouts_of_subclasses_in_other_modules() {
    assert_eq!(layouts_named(3, ""), 4);
}

#[test]
fn a_base_with_many_subclasses_elsewhere_names_only_its_own() {
    assert_eq!(layouts_named(9, ""), 1);
}

/// A subclass in the module of the base is none of the eight, also when its
/// prototype has no static layout.
#[test]
fn a_subclass_beside_the_base_does_not_count() {
    let local = "const name: any = ['m', 1].join('');\n\
        export class Own extends Base { [name]() { return 1; } }\n\
        if (new Own(1).a !== 1) throw new Error('Own');\n";
    assert!(layouts_named(8, local) >= 9);
}
