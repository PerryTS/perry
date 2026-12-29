//! Programs in C, Python, Go and Rust call one C library of native files,
//! on one thread and on 16 threads at once. Every caller prints the lines
//! that Node prints for the same TypeScript.

use std::path::Path;
use std::process::Command;

/// The library: every number type, objects, a linked stack, arrays of the
/// caller, a class with an array, constants and one top-level `let`.
const CALC: &str = include_str!("fixtures/native_callers/calc.ts");

const CALLER_C: &str = include_str!("fixtures/native_callers/caller.c");
const CALLER_PYTHON: &str = include_str!("fixtures/native_callers/caller.py");
const CALLER_GO: &str = include_str!("fixtures/native_callers/caller.go");
const CALLER_RUST: &str = include_str!("fixtures/native_callers/caller.rs");

/// What `fixtures/native_callers/expected.mjs` prints: Node calls the
/// functions of `calc.ts` as the callers do.
const EXPECTED: &str = include_str!("fixtures/native_callers/expected.txt");

/// What the 16 threads add to the counter of the library: thread `t` adds
/// `t + 1` each time.
const SUM_OF_STEPS: u64 = 136;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Language {
    C,
    Python,
    Go,
    Rust,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Shared,
    Static,
}

/// Puts the memory package where an import finds it.
fn install_memory_package(dir: &Path) {
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/perry-native");
    let installed = dir.join("node_modules/@perryts/native");
    std::fs::create_dir_all(installed.join("src")).expect("a package directory");
    std::fs::copy(package.join("package.json"), installed.join("package.json"))
        .expect("copy package.json");
    for file in std::fs::read_dir(package.join("src")).expect("the package source") {
        let file = file.expect("a source file");
        let target = installed.join("src").join(file.file_name());
        std::fs::copy(file.path(), target).expect("copy a source file");
    }
}

fn has_tool(name: &str) -> bool {
    let found = Command::new(name).arg("--version").output().is_ok();
    if !found {
        eprintln!("skipped: there is no `{name}` here");
    }
    found
}

/// Compiles `calc.ts` in `dir` to `libcalc` and `calc.h`.
fn library(dir: &Path, kind: Kind) {
    std::fs::write(dir.join("calc.ts"), CALC).expect("write calc.ts");
    install_memory_package(dir);
    let output_type = match kind {
        Kind::Shared => "cdylib",
        Kind::Static => "cstaticlib",
    };
    let compiled = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .args(["compile", "calc.ts", "--output-type", output_type])
        .arg("--no-cache")
        .output()
        .expect("run perry compile");
    assert!(compiled.status.success(), "{compiled:?}");
    assert!(dir.join("calc.h").exists(), "{compiled:?}");
}

/// A library whose function starts 8 threads and joins them.
const POOL: &str = include_str!("fixtures/native_callers/pool.ts");
const POOL_CALLER: &str = include_str!("fixtures/native_callers/pool_caller.c");
/// What `fixtures/native_callers/pool_expected.mjs` prints: Node calls
/// `pool.ts` as the caller does on one thread.
const POOL_EXPECTED: &str = include_str!("fixtures/native_callers/pool_expected.txt");

/// A C program calls the library with threads, built as `kind`: on one
/// thread, then from 16 threads at once with one counter for all.
fn c_calls_the_library_with_threads(kind: Kind, flags: &[&str]) {
    if !has_tool("cc") {
        return;
    }
    let dir = tempfile::tempdir().expect("a directory");
    let dir = dir.path();
    std::fs::write(dir.join("pool.ts"), POOL).expect("write pool.ts");
    std::fs::write(dir.join("pool_caller.c"), POOL_CALLER).expect("write the caller");
    install_memory_package(dir);
    let output_type = match kind {
        Kind::Shared => "cdylib",
        Kind::Static => "cstaticlib",
    };
    let compiled = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .args(["compile", "pool.ts", "--output-type", output_type])
        .arg("--no-cache")
        .args(flags)
        .output()
        .expect("run perry compile");
    assert!(compiled.status.success(), "{compiled:?}");
    let header = std::fs::read_to_string(dir.join("pool.h")).expect("the header");
    assert!(
        header.contains("uint32_t sumOn8(uint32_t *values, "),
        "{header}"
    );
    let rpath = format!("-Wl,-rpath,{}", dir.to_str().expect("a name in UTF-8"));
    let mut cc = Command::new("cc");
    cc.current_dir(dir)
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic"])
        .args(["-pthread", "-O1", "pool_caller.c"]);
    match kind {
        Kind::Shared => cc.args(["-L.", "-lpool", rpath.as_str()]),
        Kind::Static => cc.args(["libpool.a", "-lm"]),
    };
    cc.args(["-o", "pool_caller"]);
    build(cc, "cc");
    let run = |mode: &str, rounds: u32| {
        let ran = Command::new(dir.join("pool_caller"))
            .args([mode, &rounds.to_string()])
            .output()
            .expect("run the caller");
        assert_eq!(ran.status.code(), Some(0), "{ran:?}");
        // A debug build has nothing to report.
        assert_eq!(String::from_utf8_lossy(&ran.stderr), "");
        String::from_utf8_lossy(&ran.stdout).into_owned()
    };
    assert_eq!(run("one", 0), POOL_EXPECTED);
    // 16 callers, 8 threads of the library for each call: 100 calls each
    // start 12,800 threads, and every value adds one to the counter.
    let rounds = 100;
    let shared = (3 + 16 * rounds) * 8000;
    assert_eq!(
        run("threads", rounds),
        format!("{POOL_EXPECTED}threads 16 wrong 0\nshared {shared}\n")
    );
}

#[test]
fn c_calls_a_shared_library_that_starts_threads() {
    c_calls_the_library_with_threads(Kind::Shared, &[]);
}

#[test]
fn c_calls_a_static_library_that_starts_threads() {
    c_calls_the_library_with_threads(Kind::Static, &[]);
}

#[test]
fn c_calls_a_debug_shared_library_that_starts_threads() {
    c_calls_the_library_with_threads(Kind::Shared, &["--native-debug"]);
}

#[test]
fn c_calls_a_debug_static_library_that_starts_threads() {
    c_calls_the_library_with_threads(Kind::Static, &["--native-debug"]);
}

fn shared_library_name() -> &'static str {
    match cfg!(target_vendor = "apple") {
        true => "libcalc.dylib",
        false => "libcalc.so",
    }
}

fn build(mut command: Command, what: &str) {
    let built = command.output().expect("run a build tool");
    assert!(built.status.success(), "{what}: {built:?}");
}

/// Builds the caller of a language against the library in `dir`. The result
/// runs it; the program finds a shared library by the full path of `dir`,
/// which the build stores in it.
fn caller(dir: &Path, language: Language, kind: Kind) -> Command {
    let place = dir.to_str().expect("a directory name in UTF-8");
    let rpath = format!("-Wl,-rpath,{place}");
    match language {
        Language::C => {
            std::fs::write(dir.join("caller.c"), CALLER_C).expect("write the caller");
            let mut cc = Command::new("cc");
            cc.current_dir(dir)
                .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic"])
                .args(["-pthread", "-O1", "caller.c"]);
            match kind {
                Kind::Shared => cc.args(["-L.", "-lcalc", rpath.as_str()]),
                Kind::Static => cc.args(["libcalc.a", "-lm"]),
            };
            cc.args(["-o", "caller_c"]);
            build(cc, "cc");
            Command::new(dir.join("caller_c"))
        }
        Language::Python => {
            assert_eq!(kind, Kind::Shared, "ctypes loads shared libraries only");
            std::fs::write(dir.join("caller.py"), CALLER_PYTHON).expect("write the caller");
            let mut python = Command::new(if cfg!(windows) { "python" } else { "python3" });
            python
                .arg(dir.join("caller.py"))
                .arg(dir.join(shared_library_name()))
                .arg(dir.join("calc.h"));
            python
        }
        Language::Go => {
            std::fs::write(dir.join("caller.go"), CALLER_GO).expect("write the caller");
            let flags = match kind {
                Kind::Shared => format!("-L{place} -lcalc {rpath}"),
                Kind::Static => format!("{place}/libcalc.a -lm"),
            };
            let mut go = Command::new("go");
            go.current_dir(dir)
                .env("CGO_ENABLED", "1")
                .env("CGO_CFLAGS", format!("-I{place}"))
                .env("CGO_LDFLAGS", flags)
                // Nothing comes from the network.
                .env("GOTOOLCHAIN", "local")
                .env("GOPROXY", "off")
                .args(["build", "-o", "caller_go", "caller.go"]);
            build(go, "go");
            Command::new(dir.join("caller_go"))
        }
        Language::Rust => {
            std::fs::write(dir.join("caller.rs"), CALLER_RUST).expect("write the caller");
            let mut rustc = Command::new("rustc");
            rustc
                .current_dir(dir)
                .args(["--edition", "2021", "-O", "caller.rs", "-o", "caller_rs"])
                .args(["-L", "native=."]);
            match kind {
                Kind::Shared => rustc
                    .args(["-l", "dylib=calc"])
                    .arg(format!("-Clink-arg={rpath}")),
                Kind::Static => rustc.args(["-l", "static=calc"]),
            };
            build(rustc, "rustc");
            Command::new(dir.join("caller_rs"))
        }
    }
}

/// Whether the tools of a caller are here. The library itself is linked by
/// `cc`, and so are the programs of Go and Rust.
fn has_tools(language: Language) -> bool {
    let own = match language {
        Language::C => return has_tool("cc"),
        Language::Python => "python3",
        // `go` has no `--version`; that it starts is enough.
        Language::Go => "go",
        Language::Rust => "rustc",
    };
    has_tool(own) && has_tool("cc")
}

/// The rounds each of the 16 threads repeats, and how often each adds to the
/// counter. A round is 160 calls of the library, and the rounds of a thread
/// take about a second; an interpreter makes far fewer calls in that time.
fn load(language: Language) -> (u32, u64) {
    match language {
        Language::C | Language::Rust => (400_000, 200_000),
        Language::Go => (80_000, 200_000),
        Language::Python => (2_000, 20_000),
    }
}

fn on_one_thread(language: Language, kind: Kind) {
    if !has_tools(language) {
        return;
    }
    let dir = tempfile::tempdir().expect("a directory");
    library(dir.path(), kind);
    let ran = caller(dir.path(), language, kind)
        .args(["one", "0", "0"])
        .output()
        .expect("run the caller");
    assert_eq!(ran.status.code(), Some(0), "{ran:?}");
    assert_eq!(String::from_utf8_lossy(&ran.stdout), EXPECTED, "{ran:?}");
}

/// Each thread works on objects and arrays of its own and must get what one
/// thread gets; then all add to the one counter under the caller's lock.
fn on_16_threads(language: Language, kind: Kind) {
    if !has_tools(language) {
        return;
    }
    let dir = tempfile::tempdir().expect("a directory");
    library(dir.path(), kind);
    let (rounds, adds) = load(language);
    let ran = caller(dir.path(), language, kind)
        .args(["threads", &rounds.to_string(), &adds.to_string()])
        .output()
        .expect("run the caller");
    assert_eq!(ran.status.code(), Some(0), "{ran:?}");
    let printed = String::from_utf8_lossy(&ran.stdout);
    // The last line says for how long all 16 threads were at work together.
    let (results, together) = printed
        .trim_end()
        .rsplit_once('\n')
        .expect("more than one line");
    // The counter stands at 12 after the calls of the first thread.
    let shared = 12 + adds * SUM_OF_STEPS;
    assert_eq!(
        results,
        format!("{EXPECTED}threads 16 agree\nshared {shared}"),
        "{ran:?}"
    );
    let together: i64 = together
        .strip_prefix("together ")
        .and_then(|time| time.parse().ok())
        .expect("the time together");
    eprintln!(
        "{language:?}, {kind:?}: 16 threads of {rounds} rounds ran together for {together} ms"
    );
    assert!(together > 0, "the threads did not run at the same time");
}

#[test]
fn c_calls_the_shared_library_on_one_thread() {
    on_one_thread(Language::C, Kind::Shared);
}

#[test]
fn c_calls_the_shared_library_on_16_threads() {
    on_16_threads(Language::C, Kind::Shared);
}

#[test]
fn c_calls_the_static_library_on_one_thread() {
    on_one_thread(Language::C, Kind::Static);
}

#[test]
fn c_calls_the_static_library_on_16_threads() {
    on_16_threads(Language::C, Kind::Static);
}

#[test]
fn python_calls_the_shared_library_on_one_thread() {
    on_one_thread(Language::Python, Kind::Shared);
}

#[test]
fn python_calls_the_shared_library_on_16_threads() {
    on_16_threads(Language::Python, Kind::Shared);
}

#[test]
fn go_calls_the_shared_library_on_one_thread() {
    on_one_thread(Language::Go, Kind::Shared);
}

#[test]
fn go_calls_the_shared_library_on_16_threads() {
    on_16_threads(Language::Go, Kind::Shared);
}

#[test]
fn go_calls_the_static_library_on_one_thread() {
    on_one_thread(Language::Go, Kind::Static);
}

#[test]
fn go_calls_the_static_library_on_16_threads() {
    on_16_threads(Language::Go, Kind::Static);
}

#[test]
fn rust_calls_the_shared_library_on_one_thread() {
    on_one_thread(Language::Rust, Kind::Shared);
}

#[test]
fn rust_calls_the_shared_library_on_16_threads() {
    on_16_threads(Language::Rust, Kind::Shared);
}

#[test]
fn rust_calls_the_static_library_on_one_thread() {
    on_one_thread(Language::Rust, Kind::Static);
}

#[test]
fn rust_calls_the_static_library_on_16_threads() {
    on_16_threads(Language::Rust, Kind::Static);
}

/// Without the caller's lock the counter is shared memory without
/// protection, as a C global is, and additions get lost. How many is chance,
/// so this only prints the total.
#[test]
#[ignore = "shows a race; nothing is checked"]
fn without_a_lock_the_counter_loses_additions() {
    if !has_tools(Language::C) {
        return;
    }
    let dir = tempfile::tempdir().expect("a directory");
    library(dir.path(), Kind::Shared);
    let ran = caller(dir.path(), Language::C, Kind::Shared)
        .args(["unguarded", "0", "2000000"])
        .output()
        .expect("run the caller");
    assert_eq!(ran.status.code(), Some(0), "{ran:?}");
    let printed = String::from_utf8_lossy(&ran.stdout);
    eprintln!("{}", printed.lines().last().unwrap_or_default());
}
