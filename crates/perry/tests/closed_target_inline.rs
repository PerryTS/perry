//! A call site the whole-program facts close over its receiver classes calls
//! exactly the bodies those classes resolve to; such a body that fits the
//! guarded-specialization budget joins the early inliner (`alwaysinline` in
//! the pre-optimization IR), so the call boundary can disappear. A body that
//! can record frames joins only where an inlined call names its inline chain
//! (R-INLINE-FRAMES), so an error's stack still lists its frame; elsewhere it
//! keeps its call. Nothing is admitted without the proof: a method reachable
//! only through a receiver the facts cannot close, in a program that rewrites
//! the prototype, keeps its call boundary. Both programs are compared with
//! Node for semantics.

use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::Once;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonicalize workspace root")
}

fn target_runtime_dir() -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace_root().join("target"));
    if cfg!(windows) {
        target.join("x86_64-pc-windows-msvc").join("release")
    } else {
        target.join("release")
    }
}

fn ensure_runtime_archive() {
    static BUILD_RUNTIME: Once = Once::new();
    BUILD_RUNTIME.call_once(|| {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let mut command = Command::new(cargo);
        command.current_dir(workspace_root()).args([
            "build",
            "--release",
            "-p",
            "perry-runtime-static",
            "-p",
            "perry-stdlib-static",
        ]);
        if cfg!(windows) {
            command.arg("--target").arg("x86_64-pc-windows-msvc");
        }
        let build = command.output().expect("build static runtime archives");
        assert!(build.status.success(), "static runtime build failed");
        assert!(
            Command::new("bash")
                .arg(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../scripts/gc_call_effects/sidecars.sh"
                ))
                .args(["--cargo-profile", "release"])
                .status()
                .is_ok_and(|status| status.success()),
            "scripts/gc_call_effects/sidecars.sh failed"
        );
    });
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success(),
        "{label} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

struct Built {
    ir: String,
    perry_stdout: String,
    node_stdout: String,
}

fn build_and_run(file: &str) -> Built {
    ensure_runtime_archive();
    let dir = tempfile::tempdir().expect("tempdir");
    let source = workspace_root()
        .join("tests/parity/language/class")
        .join(file);
    let local = dir.path().join(file);
    std::fs::copy(&source, &local).expect("copy fixture");
    let binary = dir.path().join("fixture.bin");
    let compile = Command::new(perry_bin())
        .current_dir(dir.path())
        .arg("compile")
        .arg(file)
        .arg("-o")
        .arg(&binary)
        .arg("--no-cache")
        .arg("--trace")
        .arg("llvm")
        .env("PERRY_NO_AUTO_OPTIMIZE", "1")
        .env("PERRY_RUNTIME_DIR", target_runtime_dir())
        .output()
        .expect("run perry compile");
    assert_success("perry compile", &compile);
    let run = Command::new(&binary)
        .current_dir(dir.path())
        .output()
        .expect("run fixture");
    assert_success("compiled fixture", &run);
    let node = Command::new("node")
        .current_dir(dir.path())
        .arg("--experimental-strip-types")
        .arg(file)
        .output()
        .expect("run Node oracle");
    assert_success("Node oracle", &node);
    let stem = file.trim_end_matches(".ts").replace('.', "_");
    let ir = std::fs::read_to_string(dir.path().join(format!(".perry-trace/llvm/{stem}_ts.ll")))
        .or_else(|_| {
            std::fs::read_to_string(dir.path().join(format!(".perry-trace/llvm/{stem}.ll")))
        })
        .expect("read LLVM IR");
    Built {
        ir,
        perry_stdout: String::from_utf8(run.stdout).expect("utf8"),
        node_stdout: String::from_utf8(node.stdout).expect("utf8"),
    }
}

/// Whether an inlined call that can record frames names its inline chain on
/// this host (`closed_targets::inline_frames_supported`): a 64-bit ELF or
/// Mach-O target, unless `PERRY_INLINE_FRAMES=0` turns it off.
fn inline_chains() -> bool {
    cfg!(all(
        target_pointer_width = "64",
        any(target_os = "linux", target_os = "macos"),
        any(target_arch = "x86_64", target_arch = "aarch64")
    )) && std::env::var("PERRY_INLINE_FRAMES").as_deref() != Ok("0")
}

/// The definition line of the module's public body of `Class.method`.
fn definition<'a>(ir: &'a str, class: &str, method: &str) -> &'a str {
    let needle = format!("__{class}__{method}(double %this_arg");
    ir.lines()
        .find(|line| line.starts_with("define ") && line.contains(&needle))
        .unwrap_or_else(|| panic!("no definition of {class}.{method} in the IR"))
}

#[test]
fn facts_closed_targets_enter_the_early_inliner() {
    let built = build_and_run("language/class/cls5-closed-target-inline.ts");
    assert_eq!(built.perry_stdout, built.node_stdout);
    // The closed site calls `scaled`'s signature entry, the body it inlines.
    let line = definition(&built.ir, "Shape", "scaled$sig");
    assert!(
        line.contains(" alwaysinline "),
        "Shape.scaled is the facts-closed target of a proven site and must join the early inliner:\n{line}"
    );
    // `describe` allocates its string and `where` builds an Error, so an
    // error below them records their frames. Such a closed target joins the
    // early inliner only where the inlined call names its inline chain;
    // elsewhere it keeps its call.
    for method in ["describe", "where"] {
        let line = definition(&built.ir, "Shape", method);
        assert_eq!(
            line.contains(" alwaysinline "),
            inline_chains(),
            "Shape.{method} records frames: it joins the early inliner exactly where inline chains name them:\n{line}"
        );
    }
    // Either way the frame stays observable: the stack of the Error built in
    // `where` names `where`, then its caller `traced`, as in Node.
    assert!(
        built.perry_stdout.contains("\ntrue/true;true/true;\n"),
        "the stack must name the closed target and its caller:\n{}",
        built.perry_stdout
    );
    // Overrides the loops never reach stay out of line.
    for (class, method) in [("Circle", "area"), ("Rect", "area")] {
        let line = definition(&built.ir, class, method);
        assert!(
            !line.contains(" alwaysinline "),
            "{class}.{method} is no closed target of a direct site:\n{line}"
        );
    }
}

#[test]
fn an_unproven_site_admits_nothing_and_mutation_stays_correct() {
    let built = build_and_run("language/class/cls5-closed-target-mutation.ts");
    assert_eq!(built.perry_stdout, built.node_stdout);
    // The program rewrites `twice` and `show` on the prototype, shadows `show`
    // on an instance and adds subclasses late: no site of theirs is proven.
    for (class, method) in [
        ("Base", "twice"),
        ("Base", "show"),
        ("B", "twice"),
        ("C", "show"),
    ] {
        let line = definition(&built.ir, class, method);
        assert!(
            !line.contains(" alwaysinline "),
            "{class}.{method}: no proof, no early inline:\n{line}"
        );
    }
    // No `describe` is ever written, so the facts close the last loop's
    // site over `Shape.describe` and `Tagged.describe`: the proof, not the
    // name, admits them (where inline chains name their frames).
    for (class, method) in [("Shape", "describe"), ("Tagged", "describe")] {
        let line = definition(&built.ir, class, method);
        assert_eq!(
            line.contains(" alwaysinline "),
            inline_chains(),
            "{class}.{method}: a proven closed target joins the early inliner exactly where inline chains name its frames:\n{line}"
        );
    }
}
