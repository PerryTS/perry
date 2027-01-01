//! The size limits of R-INLINE-LOOP: however many calls of loop helpers a
//! program has, in one module or in many, the code their copies add stops at
//! the limit. `PERRY_INLINE_LOOP_HELPER=unlimited` is the control.

// A compiler on Windows cannot name the frame of a copied helper (LLVM-C.dll has
// no way to write the inline chains), so each helper stays a function there.
#![cfg(not(windows))]

use std::path::Path;
use std::process::Command;

/// `SMALL_GROWTH` of `perry_transform::inline::loop_helper`.
const LIMIT: usize = 28_000;

/// A helper with `lines` statements in its loop.
fn helper(name: &str, lines: usize) -> String {
    let body: String = (0..lines)
        .map(|i| format!("s = s + a[i + {i}] * {};", i + 3))
        .collect();
    format!(
        "function {name}(a: Float64Array, n: number): number {{ let s = 0; for (let i = 0; i < n; i++) {{ {body} }} return s; }}\n"
    )
}

/// A function per call of `name`, each with it in a loop.
fn callers(name: &str, calls: usize) -> String {
    let one = |i: usize| {
        format!(
            "function {name}_{i}(a: Float64Array, n: number): number {{ let r = 0; for (let j = 0; j < n; j++) r = r + {name}(a, j); return r; }}\ntotal += {name}_{i}(data, size);\n"
        )
    };
    (0..calls).map(one).collect()
}

const HEAD: &str = "const size = Number(process.argv[2] ?? 3), data = new Float64Array(99).fill(1.5);\nlet total = 0;\n";

struct Compiled {
    /// Bytes the plan adds by its estimate, and the copies it makes.
    added: usize,
    copies: usize,
    ir_bytes: usize,
    /// The limit, and whether it is that of the whole program.
    limit: Option<(usize, bool)>,
}

fn compile(modules: &[String], mode: &str) -> Compiled {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = write(dir.path(), modules);
    let ll = dir.path().join("ll");
    std::fs::create_dir_all(&ll).expect("ll dir");
    let out = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir.path())
        .arg("compile")
        .arg(&entry)
        .args(["--no-cache", "--no-link", "-o"])
        .arg(dir.path().join("out"))
        .env("PERRY_SAVE_LL", &ll)
        .env("PERRY_INLINE_LOOP_HELPER", mode)
        .output()
        .expect("run perry compile");
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "compile failed\n{text}");
    let plan = plan(&text);
    let added = plan
        .iter()
        .filter(|l| l.starts_with("# loop helper plan ") && l.ends_with(": admitted"))
        .map(|l| {
            let rest = l.split(" adds ").nth(1).expect("adds");
            let n = rest.split(':').next().expect("a number");
            n.parse::<usize>().expect("a number")
        })
        .sum();
    let ir_bytes = std::fs::read_dir(&ll)
        .expect("ll dir")
        .map(|e| e.expect("entry").metadata().expect("metadata").len() as usize)
        .sum();
    Compiled {
        added,
        copies: plan.iter().filter(|l| l.ends_with(" copied")).count(),
        ir_bytes,
        limit: plan.iter().rfind(|l| l.contains(" limit ")).map(|l| {
            let rest = l.split(" limit ").nth(1).expect("limit");
            let n = rest.split(',').next().expect("a number");
            (n.parse().expect("a number"), l.contains("total: Some("))
        }),
    }
}

/// The plan's lines, of the last walk where the compiler walked twice.
fn plan(stderr: &str) -> Vec<String> {
    let lines = stderr.lines().filter(|l| l.starts_with("# loop helper "));
    let mut lines: Vec<String> = lines.map(str::to_owned).collect();
    if let Some(at) = lines.iter().position(|l| l.contains("total: Some(")) {
        lines.drain(..at);
    }
    lines
}

fn write(dir: &Path, modules: &[String]) -> std::path::PathBuf {
    let mut entry = String::new();
    for (i, text) in modules.iter().enumerate() {
        std::fs::write(
            dir.join(format!("m{i}.ts")),
            format!("{HEAD}{text}export const sum = total;\n"),
        )
        .expect("write module");
        entry.push_str(&format!("import {{ sum as s{i} }} from \"./m{i}\";\n"));
    }
    for i in 0..modules.len() {
        entry.push_str(&format!("console.log(s{i});\n"));
    }
    std::fs::write(dir.join("main.ts"), entry).expect("write entry");
    dir.join("main.ts")
}

/// The growth of `modules` stays inside the limit, and without the limits it
/// would not. `some`: the limit leaves room for a few copies.
fn check(what: &str, modules: &[String], some: bool) {
    let off = compile(modules, "0");
    let on = compile(modules, "diag");
    let all = compile(modules, "diag,unlimited");
    assert_eq!((off.added, off.copies), (0, 0), "{what}");
    assert!(on.added <= LIMIT, "{what}: adds {}", on.added);
    assert_eq!(on.copies > 0, some, "{what}: {} copies", on.copies);
    assert!(all.added > 5 * LIMIT, "{what}: adds {}", all.added);
    assert!(all.copies > 5 * on.copies.max(1), "{what}");
    // IR text to a byte of the estimate.
    let ratio = (all.ir_bytes - off.ir_bytes) / all.added;
    let grown = on.ir_bytes.saturating_sub(off.ir_bytes);
    println!(
        "{what}: plan {} of {}, copies {} of {}, IR +{grown} of +{} bytes, {ratio} to an estimated byte",
        on.added,
        all.added,
        on.copies,
        all.copies,
        all.ir_bytes - off.ir_bytes
    );
    assert!(
        grown <= 2 * LIMIT * ratio,
        "{what}: the IR grows by {grown} bytes"
    );
}

#[test]
fn copies_of_one_large_helper_stop_at_the_limit() {
    let calls = |n| vec![helper("walk", 13) + &callers("walk", n)];
    check("one module", &calls(200), false);
    let spread: Vec<String> = (0..50)
        .map(|_| helper("walk", 13) + &callers("walk", 4))
        .collect();
    check("50 modules", &spread, false);
}

#[test]
fn copies_of_many_small_helpers_stop_at_the_limit() {
    let small = |i: usize| {
        let name = format!("h{i}");
        helper(&name, 1) + &callers(&name, 2)
    };
    check("one module", &[(0..48).map(small).collect()], true);
    let spread: Vec<String> = (0..24)
        .map(|_| (0..2).map(small).collect::<String>())
        .collect();
    check("24 modules", &spread, true);
}

/// The files of the compile cache, by name.
fn entries(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            entries(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// The limit runs out in the middle of the program. Which calls became copies
/// before that is the same with any number of threads and with a warm cache,
/// and so is the program, byte for byte. A program with modules that run at
/// build time stores no objects, so the cache is compared without those.
#[test]
fn a_program_gets_the_same_copies_every_time() {
    let dir = tempfile::tempdir().expect("tempdir");
    let modules: Vec<String> = (0..24)
        .map(|i| {
            let name = format!("h{i}");
            helper(&name, 1 + i % 3) + &callers(&name, 2)
        })
        .collect();
    let entry = write(dir.path(), &modules);
    let run = |jobs: &str, cache: bool, at_build: bool| {
        let mut perry = Command::new(env!("CARGO_BIN_EXE_perry"));
        perry
            .current_dir(dir.path())
            .arg("compile")
            .arg(&entry)
            .arg("-o")
            .arg(dir.path().join("out"))
            .env("PERRY_INLINE_LOOP_HELPER", "diag")
            .env("PERRY_MODULE_JOBS", jobs)
            .env("PERRY_CODEGEN_UNIT_JOBS", jobs);
        if !at_build {
            perry.env("PERRY_CTEVAL", "0");
        }
        if cache {
            perry.arg("--cache-dir").arg(dir.path().join("cache"));
        } else {
            perry.arg("--no-cache");
        }
        let out = perry.output().expect("run perry compile");
        let text = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "compile failed\n{text}");
        let plan = plan(&text);
        let bin = std::fs::read(dir.path().join("out")).expect("the program");
        std::fs::remove_file(dir.path().join("out")).expect("remove the program");
        let mut files = Vec::new();
        entries(&dir.path().join("cache"), &mut files);
        files.retain(|f| f.extension().is_some_and(|e| e == "o"));
        files.sort();
        (plan, bin, files)
    };
    let (plan, bin, _) = run("1", false, true);
    let (again, same, _) = run("8", false, true);
    assert_eq!(plan, again, "8 threads, modules run at build time");
    assert!(bin == same, "8 threads, modules run at build time");
    let (plan, bin, none) = run("1", false, false);
    assert!(none.is_empty());
    let count = |end: &str| plan.iter().filter(|l| l.ends_with(end)).count();
    assert!(count(" copied") > 1, "{plan:#?}");
    assert!(count(": the limit of the program") > 1, "{plan:#?}");
    let mut stored = Vec::new();
    for (what, jobs, cache) in [
        ("8 threads", "8", false),
        ("8 threads, cold cache", "8", true),
        ("8 threads, warm cache", "8", true),
        ("1 thread, warm cache", "1", true),
    ] {
        let (again, same, files) = run(jobs, cache, false);
        assert_eq!(plan, again, "{what}");
        assert!(bin == same, "{what}: another program");
        assert_eq!(files.is_empty(), !cache, "{what}");
        if !stored.is_empty() {
            assert_eq!(stored, files, "{what}: compiled again");
        }
        stored = files;
    }
}

/// A large program gets a thousandth of its code and not what a small one
/// may have, although its first modules are small: the copies wait for the
/// size of the whole program. There is no class here, so nothing else makes
/// the compiler walk twice.
#[test]
fn the_first_modules_of_a_large_program_get_no_more() {
    let small = |i: usize| {
        let name = format!("h{i}");
        helper(&name, 1) + &callers(&name, 2)
    };
    let mut modules: Vec<String> = (0..4).map(small).collect();
    let alone = compile(&modules, "diag");
    assert!(alone.copies > 1);
    assert_eq!(alone.limit, Some((LIMIT, false)));
    let lines = |i: usize| -> String {
        let line = |k: usize| format!("t = t * {} + n;", i + k);
        let body: String = (0..50).map(line).collect();
        format!(
            "function f{i}(n: number): number {{ let t = n; {body} return t; }}\ntotal += f{i}(size);\n"
        )
    };
    modules.push((0..120).map(lines).collect());
    let large = compile(&modules, "diag");
    let (limit, whole) = large.limit.expect("a limit");
    assert!(whole, "one walk");
    assert!(limit > 0 && limit < LIMIT / 4, "limit {limit}");
    assert!(large.added <= limit, "adds {} of {limit}", large.added);
}

/// A call repeats where its function is called in a loop, directly or
/// through others, and only there it becomes a copy.
#[test]
fn a_call_is_copied_where_a_loop_repeats_it() {
    let program = |start: &str| {
        // Two calls outside the loop of their function, which keeps it a function.
        helper("walk", 1)
            + "function step(a: Float64Array, n: number): number { let r = walk(a, n); r = r + walk(a, n + 1); for (let j = 0; j < 3; j++) r = r / 2; return r; }\n"
            + "function outer(a: Float64Array, n: number): number { return step(a, n) + step(a, n + 2); }\n"
            + start
    };
    let copies = |start: &str| compile(&[program(start)], "diag").copies;
    assert_eq!(copies("total += outer(data, size);\n"), 0);
    assert_eq!(
        copies("for (let i = 0; i < size; i++) total += step(data, i);\n"),
        2
    );
    assert_eq!(
        copies("for (let i = 0; i < size; i++) total += outer(data, i);\n"),
        2
    );
}

/// The programs that compare copied helpers with node do run copies: here
/// with every limit off, since one module may have only a few. The same
/// program without a copy is the control.
#[test]
fn the_programs_compared_with_node_run_copies() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/parity/language");
    let run = |file: &Path, mode: &str, units: &str| {
        let dir = tempfile::tempdir().expect("tempdir");
        let bin = dir.path().join("out");
        let out = Command::new(env!("CARGO_BIN_EXE_perry"))
            .arg("compile")
            .arg(file)
            .args(["--no-cache", "-o"])
            .arg(&bin)
            .env("PERRY_INLINE_LOOP_HELPER", mode)
            .env("PERRY_CODEGEN_UNITS", units)
            .output()
            .expect("run perry compile");
        let text = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "compile failed\n{text}");
        // The last walk of the program is the one that is compiled.
        let named = |end: &str| -> Vec<String> {
            let line = |l: &str| Some(l.strip_prefix("# loop helper ")?.strip_suffix(end)?.into());
            let mut names: Vec<String> = text.lines().filter_map(line).collect();
            names.sort();
            names.dedup();
            names
        };
        let ran = Command::new(&bin).output().expect("run the program");
        (named(" copied"), named(" emptied"), ran.stdout)
    };
    // Per program: helpers that are copied, and those of them nothing else
    // reaches, so that only the copies are left.
    let of = |prefix: &str, ids: &[usize]| -> Vec<String> {
        ids.iter().map(|i| format!("{prefix}{i}")).collect()
    };
    let names = |list: &str| -> Vec<String> { list.split(' ').map(Into::into).collect() };
    let mut frames = of("sum", &[1, 2, 3, 4, 6, 7, 10, 11]);
    frames.extend(names("fill1 fill2 last"));
    let mut reached = of("s", &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]);
    reached.extend(names("own renamed byDefault activate"));
    let programs = [
        ("error/loop-helper-frames.ts", &frames, frames.clone()),
        (
            "typed-array/loop-helper-in-caller.ts",
            &names("lower shift runs crcPage countDown"),
            // `find` calls `lower` twice in one expression: the second call
            // stays, and `lower` with it.
            names("shift runs crcPage"),
        ),
        ("typed-array/loop-helper-still-reached.ts", &reached, vec![]),
        (
            "typed-array/loop-helper-direct-eval.ts",
            &names("total"),
            vec![],
        ),
    ];
    for (file, copied, emptied) in programs {
        let path = tests.join(file);
        let (got, gone, on) = run(&path, "unlimited,diag", "1");
        for name in copied {
            assert!(got.contains(name), "{file}: no copy of {name} in {got:?}");
        }
        for name in &emptied {
            assert!(
                gone.contains(name),
                "{file}: {name} kept its body, {gone:?}"
            );
        }
        if emptied.is_empty() {
            assert!(gone.is_empty(), "{file}: emptied {gone:?}");
        }
        let (none, _, off) = run(&path, "0", "1");
        assert!(none.is_empty(), "{file}: {none:?}");
        // A stack trace without copies can miss a function that LLVM inlined.
        if !file.starts_with("error/") {
            assert!(on == off, "{file}: another output with copies");
        }
        // A helper and its caller in different codegen units.
        let (_, _, split) = run(&path, "unlimited", "4");
        // On macOS a stack can list a function twice when a program is
        // compiled in several units, with copies or without.
        if cfg!(not(target_os = "macos")) || !file.starts_with("error/") {
            assert!(on == split, "{file}: another output from four units");
        }
    }
}

/// `err.stack` names a copied helper that only the inline-frame records reach,
/// whichever codegen unit defines it. GNU ld dropped the function records of
/// five of these helpers from four units: their frames were missing.
#[test]
fn a_copied_helper_keeps_its_frame_in_every_split() {
    const COUNT: usize = 12;
    let mut source = String::new();
    for i in 1..=COUNT {
        source.push_str(&format!(
            "function sum{i}(a: Uint8Array, n: number): number {{ let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }}\n"
        ));
    }
    for i in 1..=COUNT {
        source.push_str(&format!(
            "function call{i}(a: Uint8Array, n: number): number {{ let r = 0; for (let j = 0; j < 2; j++) r = r + sum{i}(a, n); return r; }}\n"
        ));
    }
    let calls: Vec<String> = (1..=COUNT).map(|i| format!("call{i}")).collect();
    source.push_str(&format!(
        r#"const bad: any = {{ valueOf(): number {{ throw new RangeError("no"); }} }};
const u = new Uint8Array([1, 2, 3, 4]);
const calls = [{}];
for (let i = 0; i < calls.length; i++) {{
  try {{ calls[i](u, bad); }} catch (e) {{
    const names = String((e as Error).stack).split("\n").slice(1).map((l) => l.trim().split(" ")[1].split(".").pop());
    console.log(names.slice(0, 3).join());
  }}
}}
export {{}};
"#,
        calls.join(", ")
    ));
    let want: String = (1..=COUNT)
        .map(|i| format!("valueOf,sum{i},call{i}\n"))
        .collect();
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("main.ts");
    std::fs::write(&entry, source).expect("write entry");
    for units in ["1", "2", "4"] {
        let bin = dir.path().join(format!("out{units}"));
        let compile = Command::new(env!("CARGO_BIN_EXE_perry"))
            .arg("compile")
            .arg(&entry)
            .args(["--no-cache", "-o"])
            .arg(&bin)
            .env("PERRY_INLINE_LOOP_HELPER", "unlimited")
            .env("PERRY_CODEGEN_UNITS", units)
            .output()
            .expect("run perry compile");
        let text = String::from_utf8_lossy(&compile.stderr);
        assert!(compile.status.success(), "compile failed\n{text}");
        let run = Command::new(&bin).output().expect("run the program");
        let got = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success() && got == want, "{units} units:\n{got}");
    }
}
