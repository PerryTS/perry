//! `perry.permissions` at run time: a program text that the build did not read
//! does not run, whoever holds `Function`, and the program's own calls do.
//! What the build puts in (the marks and the read texts) and what the runtime
//! checks have to agree, so this links a program.

use std::path::Path;
use std::process::{Command, Output};

fn compile_and_run(root: &Path) -> Output {
    let binary = root.join("main_bin");
    let compile = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(root)
        .args(["compile", "main.ts", "--no-cache", "-o"])
        .arg(&binary)
        .env("PERRY_NO_AUTO_OPTIMIZE", "1")
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "{}{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    Command::new(binary).output().expect("run the program")
}

#[test]
fn a_limited_package_runs_only_the_texts_that_the_build_read() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let package = root.join("node_modules/dep");
    std::fs::create_dir_all(&package).expect("mkdir package");
    let write = |path: &Path, text: &str| std::fs::write(path, text).expect("write");
    write(
        &package.join("package.json"),
        r#"{ "name": "dep", "version": "1.0.0", "type": "module", "main": "index.js" }"#,
    );
    write(
        &package.join("index.js"),
        r#"const maker = Reflect.get(() => {}, "constructor");
export const computed = (text) => maker(text)();
export const read = () => (() => {}).constructor("return 2")();
export const same = (list) => new list.constructor(list.length).length;
"#,
    );
    write(
        &root.join("main.ts"),
        r#"import { computed, read, same } from "dep";
const text = process.argv[2] ?? "return 1";
const F = Function;
console.log((Function as any)(text)(), Function?.(text)(), eval?.(text.slice(7)));
console.log(Function(text)(), new Function("a", text)(0), eval(text.slice(7)));
console.log(new F(text)(), F.apply(null, ["a", text])(0), (0, eval)(text.slice(7)));
console.log(read(), same([1, 2, 3]));
try {
  console.log(computed(text));
} catch (error: any) {
  console.log(error.name, error.message.startsWith("perry.permissions: "));
}
"#,
    );
    let with = |permissions: &str| {
        let settings = format!(
            r#"{{ "name": "app", "type": "module", "perry": {{
                "compilePackages": ["dep"], "allow": {{ "compilePackages": ["dep"] }}
                {permissions} }} }}"#
        );
        write(&root.join("package.json"), &settings);
        let run = compile_and_run(root);
        String::from_utf8_lossy(&run.stdout).into_owned()
    };
    assert_eq!(
        with(r#", "permissions": { "*": [] }"#),
        "1 1 1\n1 1 1\n1 1 1\n2 3\nEvalError true\n"
    );
    assert_eq!(
        with(r#", "permissions": { "dep": ["*"], "*": [] }"#),
        "1 1 1\n1 1 1\n1 1 1\n2 3\n1\n"
    );
    assert_eq!(with(""), "1 1 1\n1 1 1\n1 1 1\n2 3\n1\n");
}
