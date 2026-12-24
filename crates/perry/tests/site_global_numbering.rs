//! Callables of one module are lowered by several threads, and each thread
//! numbers its per-site globals from zero. The merge must renumber every one
//! of them: a missed one failed the build with "redefinition of global".

use std::path::Path;
use std::process::Command;

fn compile(dir: &Path, source: &str, jobs: &str, contracts: bool, extra: &[&str]) {
    let entry = dir.join("main.ts");
    std::fs::write(&entry, source).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_perry"));
    cmd.current_dir(dir)
        .env("PERRY_NO_CACHE", "1")
        .env("PERRY_LOWERING_JOBS", jobs)
        .env_remove("PERRY_VERIFY_FACTS")
        .env_remove("PERRY_CHECK_CONTRACTS")
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(dir.join("app"))
        .args(extra);
    if contracts {
        cmd.env("PERRY_CHECK_CONTRACTS", "1");
    }
    let out = cmd.output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "jobs={jobs}: {stderr}");
}

/// Enough closures for the threads to start, each with a site of its own.
#[test]
fn reads_of_accessor_globals_in_many_closures_compile() {
    let mut source = String::from("const fs: Array<() => number> = [];\n");
    for i in 0..72 {
        let global = ["performance", "navigator", "crypto"][i % 3];
        source.push_str(&format!(
            "fs.push(() => {{ const t = {global}; return t !== undefined ? {i} : -1; }});\n"
        ));
    }
    source.push_str("let n = 0;\nfor (const f of fs) n += f();\nconsole.log(n);\n");
    for jobs in ["1", "4"] {
        let dir = tempfile::tempdir().unwrap();
        compile(dir.path(), &source, jobs, false, &[]);
        let out = Command::new(dir.path().join("app")).output().unwrap();
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout), "2556\n");
    }
}

/// A check build gives each proven read the class ids it admits. The fault
/// was in the module's code, so nothing has to be linked.
#[test]
fn witnesses_of_proven_reads_in_many_closures_compile() {
    let mut source = String::from(
        "class P { a: number; b: string; constructor(a: number) { this.a = a; this.b = 's' + a; } }\n\
         const ps: P[] = [new P(1), new P(2)];\nconst fs: Array<(p: P) => string> = [];\n",
    );
    for i in 0..72 {
        source.push_str(&format!("fs.push((p: P): string => p.b + p.a + '{i}');\n"));
    }
    source.push_str(
        "let n = 0;\nfor (const f of fs) for (const p of ps) n += f(p).length;\nconsole.log(n);\n",
    );
    for jobs in ["1", "4"] {
        let dir = tempfile::tempdir().unwrap();
        compile(dir.path(), &source, jobs, true, &["--no-link"]);
    }
}
