//! `import.meta.dir`, `file` and `path` exist in a program that imports from Bun and
//! are absent, as in Node, from every other one.

use std::path::Path;
use std::process::Command;

const PRINT: &str = r#"
const meta: any = import.meta;
console.log(String(import.meta.dir), String(import.meta.file), String(import.meta.path));
console.log(String(meta.dir), "dir" in import.meta, Object.keys(meta).join());
"#;

const NODE_KEYS: &str = "dirname,filename,main,resolve,url";

fn write(root: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn run(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// Compile `src/main.ts` with the project root baked as `/`, and run it.
fn compile_and_run(files: &[(&str, &str)], args: &[&str]) -> String {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    write(&root, files);
    let binary = root.join("app");
    run(Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(&root)
        .arg("compile")
        .arg(root.join("src/main.ts"))
        .arg("-o")
        .arg(&binary)
        .arg("--source-root")
        .arg(&root)
        .args(args)
        .env("PERRY_NO_CACHE", "1")
        .env("PERRY_NO_AUTO_OPTIMIZE", "1"));
    run(&mut Command::new(binary))
}

fn present(dir: &str, file: &str) -> String {
    format!("{dir} {file} {dir}/{file}\n{dir} true {NODE_KEYS}\n")
}

fn absent() -> String {
    format!("undefined undefined undefined\nundefined false {NODE_KEYS}\n")
}

#[test]
fn a_program_without_bun_has_nodes_import_meta() {
    assert_eq!(compile_and_run(&[("src/main.ts", PRINT)], &[]), absent());
}

#[test]
fn a_type_only_import_does_not_use_bun() {
    let main = format!("import type {{ BunFile }} from \"bun\";\n{PRINT}");
    assert_eq!(compile_and_run(&[("src/main.ts", &main)], &[]), absent());
}

#[test]
fn an_import_and_the_platform_each_give_the_names() {
    let expected = present("/src", "main.ts");
    for (head, args) in [
        (
            "import { stringWidth } from \"bun\"; stringWidth(\"a\");\n",
            &[][..],
        ),
        ("", &["--platform", "bun"]),
    ] {
        let main = format!("{head}{PRINT}");
        assert_eq!(
            compile_and_run(&[("src/main.ts", &main)], args),
            expected,
            "{head:?} {args:?}"
        );
    }
}

/// A re-export of Bun's namespace is no import, but needs Bun as well.
#[test]
fn a_reexport_of_bun_gives_the_names() {
    let main = format!("export * as runtime from \"bun\";\n{PRINT}");
    assert_eq!(
        compile_and_run(&[("src/main.ts", &main)], &[]),
        present("/src", "main.ts")
    );
}

/// A module for Bun and Node names the global behind a test that is false here.
#[test]
fn a_guarded_bun_global_does_not_use_bun() {
    let dep = "export const read = (p: string) =>
        typeof Bun !== \"undefined\" ? Bun.file(p).text() : p;";
    let main = "import \"./dep\"; console.log(typeof Bun, import.meta.dir);";
    let files = [("src/main.ts", main), ("src/dep.ts", dep)];
    assert_eq!(compile_and_run(&files, &[]), "undefined undefined\n");
    assert_eq!(
        compile_and_run(&files, &["--platform", "bun"]),
        "object /src\n"
    );
}

/// The order in which modules are lowered must not matter: `lib/dep.ts` and
/// the entry read the names, and only the module lowered last imports from Bun.
#[test]
fn one_module_that_uses_bun_gives_every_module_the_names() {
    let main = format!("import \"./lib/dep\";\nimport \"./last\";\n{PRINT}");
    let output = compile_and_run(
        &[
            ("src/main.ts", &main),
            ("src/lib/dep.ts", PRINT),
            (
                "src/last.ts",
                "import { stringWidth } from \"bun\"; stringWidth(\"a\");",
            ),
        ],
        &[],
    );
    assert_eq!(
        output,
        present("/src/lib", "dep.ts") + &present("/src", "main.ts")
    );
}
