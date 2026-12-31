//! Exact-shape ordinary-argument clone-and-route coverage (#8774).
//!
//! The fast fixture pins compiler output and the public checksum. The semantic
//! fixture drives every guard-failure family against Node, both normally and
//! while the copying collector relocates live objects.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[path = "support/gc_verify.rs"]
mod gc_verify;
#[path = "support/runtime_archive.rs"]
mod runtime_archive;

const GC_ENV_OVERRIDES: &[&str] = &[
    "PERRY_GEN_GC",
    "PERRY_GC_SCAVENGE",
    "PERRY_GC_SCAVENGE_NURSERY_MB",
    "PERRY_GC_MOVING_SAFEPOINT",
    "PERRY_GC_MOVING_LOOP_POLLS",
    "PERRY_GC_FORCE_EVACUATE",
    "PERRY_GC_VERIFY_EVACUATION",
    "PERRY_GC_DIAG",
    "PERRY_CONSERVATIVE_STACK_SCAN",
    "PERRY_WRITE_BARRIERS",
    "PERRY_GC_INCREMENTAL",
    "PERRY_GC_HEAP_LIMIT",
];

fn remove_gc_env_overrides(command: &mut Command) {
    for key in GC_ENV_OVERRIDES {
        command.env_remove(key);
    }
}

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonicalize workspace root")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success(),
        "{label} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn compile(dir: &Path, entry: &str, explain: bool) -> (PathBuf, Output) {
    let output = dir.join(format!("{entry}.bin"));
    let mut command = Command::new(perry_bin());
    command
        .current_dir(dir)
        .arg("compile")
        .arg(entry)
        .arg("-o")
        .arg(&output)
        .arg("--no-cache")
        .arg("--trace")
        .arg("llvm")
        .env("PERRY_NO_AUTO_OPTIMIZE", "1")
        .env("PERRY_RUNTIME_DIR", runtime_archive::runtime_dir());
    if explain {
        command.arg("--opt-report=json").arg("--explain-lowering");
    }
    remove_gc_env_overrides(&mut command);
    // Compile-time half of the precise-root moving-loop-poll route. Set after
    // the override scrub so it survives.
    command
        .env("PERRY_GC_MOVING_LOOP_POLLS", "1")
        .envs(gc_verify::COMPILE_ENV);
    let result = command.output().expect("run perry compile");
    assert_success("perry compile", &result);
    (output, result)
}

fn run(binary: &Path, dir: &Path, moving: bool) -> Output {
    let mut command = Command::new(binary);
    command.current_dir(dir);
    remove_gc_env_overrides(&mut command);
    if moving {
        command
            .env("PERRY_GC_SCAVENGE", "1")
            .env("PERRY_GC_SCAVENGE_NURSERY_MB", "1")
            .env("PERRY_GC_MOVING_LOOP_POLLS", "1")
            .env("PERRY_GC_FORCE_EVACUATE", "1")
            .envs(gc_verify::RUN_ENV)
            .env("PERRY_GC_INCREMENTAL", "0")
            .env("PERRY_CONSERVATIVE_STACK_SCAN", "off");
    }
    let output = command.output().expect("run compiled fixture");
    assert_success("compiled fixture", &output);
    if moving {
        gc_verify::assert_verified(&String::from_utf8_lossy(&output.stderr), "moving GC");
    }
    output
}

fn run_node(dir: &Path, entry: &str) -> Output {
    let output = Command::new("node")
        .current_dir(dir)
        .arg(entry)
        .output()
        .expect("run Node semantic oracle");
    assert_success("Node semantic oracle", &output);
    output
}

fn copy_minor_relocated_objects(stderr: &str) -> u64 {
    stderr
        .lines()
        .filter_map(|line| line.strip_prefix("[gc-copy-minor] ran "))
        .map(|fields| {
            let mut in_place = false;
            let mut copied = 0;
            let mut promoted = 0;
            for field in fields.split_whitespace() {
                let Some((key, value)) = field.split_once('=') else {
                    continue;
                };
                match key {
                    "in_place" => in_place = value == "true",
                    "copied_objects" => copied = value.parse::<u64>().unwrap_or(0),
                    "promoted_objects" => promoted = value.parse::<u64>().unwrap_or(0),
                    _ => {}
                }
            }
            if in_place { 0 } else { copied + promoted }
        })
        .sum()
}

fn function_body<'a>(ir: &'a str, marker: &str) -> &'a str {
    let start = ir
        .match_indices("define ")
        .find(|(index, _)| {
            let end = ir[*index..]
                .find('\n')
                .map(|offset| index + offset)
                .unwrap_or(ir.len());
            ir[*index..end].contains(marker)
        })
        .map(|(index, _)| index)
        .unwrap_or_else(|| panic!("missing function {marker}:\n{ir}"));
    let end = ir[start..]
        .find("\n}")
        .map(|offset| start + offset)
        .expect("function terminator");
    &ir[start..end]
}

fn fixture_dir() -> PathBuf {
    workspace_root().join("tests/fixtures/programs/fixtures/issue_8774_argument_shapes")
}

fn copy_semantic_fixture(dir: &Path) {
    for file in ["package.json", "foreign.ts", "barrel.ts", "main.ts"] {
        std::fs::copy(fixture_dir().join(file), dir.join(file))
            .unwrap_or_else(|error| panic!("copy {file}: {error}"));
    }
}

fn read_native_records(dir: &Path) -> Vec<serde_json::Value> {
    let lowering = dir.join(".perry-trace/lowering");
    let run_dir = std::fs::read_dir(&lowering)
        .expect("read lowering directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.is_dir())
        .expect("lowering run directory");
    let mut records = Vec::new();
    for entry in std::fs::read_dir(run_dir).expect("read lowering run") {
        let path = entry.expect("lowering entry").path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !name.starts_with("perry_native_reps_") || !name.ends_with(".json") {
            continue;
        }
        let artifact: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).expect("read native records"))
                .expect("parse native records");
        records.extend(
            artifact["records"]
                .as_array()
                .expect("native record array")
                .iter()
                .cloned(),
        );
    }
    records
}

#[test]
fn proven_arguments_are_read_in_place_and_moving_gc_safe() {
    let temp = tempfile::tempdir().expect("tempdir");
    std::fs::copy(
        workspace_root().join("tests/parity/language/class/argument-shape-clones.ts"),
        temp.path().join("valid.ts"),
    )
    .expect("copy valid fixture");
    let (binary, compile_output) = compile(temp.path(), "valid.ts", true);

    assert_eq!(run_node(temp.path(), "valid.ts").stdout, b"20000500000\n");
    assert_eq!(run(&binary, temp.path(), false).stdout, b"20000500000\n");
    let moving = run(&binary, temp.path(), true);
    assert_eq!(moving.stdout, b"20000500000\n");
    let diagnostics = String::from_utf8_lossy(&moving.stderr);
    assert!(
        copy_minor_relocated_objects(&diagnostics) > 0,
        "forced-moving arm relocated no object:\n{diagnostics}"
    );

    let compiler_stdout = String::from_utf8_lossy(&compile_output.stdout);
    assert!(
        !compiler_stdout.contains("passed as a call argument"),
        "valid route retained the retired containment denial:\n{compiler_stdout}"
    );

    let ir = std::fs::read_to_string(temp.path().join(".perry-trace/llvm/valid_ts.ll"))
        .expect("read valid LLVM IR");
    let main = function_body(&ir, "@main(");
    for method in ["add", "hash", "clear"] {
        let public = format!("perry_method_valid_ts__Registry__{method}");
        // The facts prove receiver and argument, so the method itself reads
        // the fields in place and the call needs no argument clone.
        let entry = [format!("{public}$sig"), public]
            .into_iter()
            .find(|entry| main.contains(&format!("call double @{entry}(")))
            .unwrap_or_else(|| panic!("the loop must call {method} directly:\n{main}"));
        let body = function_body(&ir, &format!("@{entry}("));
        assert!(
            body.contains("inttoptr i64"),
            "{entry} must use fixed-offset field access:\n{body}"
        );
        assert!(
            !body.contains("@perry_probe_get") && !body.contains("@js_object_get_field"),
            "{entry} looks a field up by its key:\n{body}"
        );
    }
    assert!(
        !main.contains("js_native_call_method") && !main.contains("pshape_arg.fallback"),
        "a proven receiver and argument need no fallback:\n{main}"
    );
}

#[test]
fn guard_failures_match_node_and_unsafe_parameters_stay_generic() {
    let temp = tempfile::tempdir().expect("tempdir");
    copy_semantic_fixture(temp.path());
    let (binary, _) = compile(temp.path(), "main.ts", true);
    let node = run_node(temp.path(), "main.ts");
    let ordinary = run(&binary, temp.path(), false);
    let moving = run(&binary, temp.path(), true);
    assert_eq!(
        ordinary.stdout, node.stdout,
        "ordinary Perry differs from Node"
    );
    assert_eq!(
        moving.stdout, node.stdout,
        "moving-GC Perry differs from Node"
    );

    let ir = std::fs::read_to_string(temp.path().join(".perry-trace/llvm/main_ts.ll"))
        .expect("read semantic LLVM IR");
    for method in ["read", "throws"] {
        assert!(
            ir.contains(&format!("Registry__{method}$pshape_args")),
            "safe declared-field method should get a clone: {method}\n{ir}"
        );
    }
    for method in ["alias", "reassign"] {
        assert!(
            !ir.contains(&format!("Registry__{method}$pshape_args")),
            "aliased/reassigned parameter must stay generic: {method}\n{ir}"
        );
    }
    let clone = "perry_method_main_ts__Registry__read$pshape_args";
    assert!(ir.contains(&format!("call double @{clone}(")));
    let clone_body = function_body(&ir, &format!("@{clone}("));
    // The one argument of `ForeignReader.read` is proven, so its body needs
    // no clone to know the imported layout.
    let foreign_body = function_body(&ir, "@perry_method_main_ts__ForeignReader__read$sig(");
    for body in [clone_body, foreign_body] {
        assert!(
            !body.contains("@perry_probe_get") && !body.contains("@js_object_get_field"),
            "a known argument layout must be read in place:\n{body}"
        );
    }
    assert!(
        read_native_records(temp.path()).iter().any(|record| {
            record["consumer"] == "proven_shape_argument_method_call"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes
                        .iter()
                        .any(|note| note.as_str() == Some(&format!("argument_clone={clone}")))
                })
        }),
        "missing explain-lowering selection of {clone}"
    );
    let alias_clone = "perry_method_main_ts__AliasReader__read$pshape_args";
    let _alias_clone_body = function_body(&ir, &format!("@{alias_clone}("));
    assert!(
        !ir.contains(&format!("call double @{alias_clone}(")),
        "a receiver/argument alias must never enter the argument clone:\n{ir}"
    );
    assert!(
        !ir.contains("pshape_arg.fallback"),
        "all selected semantic-fixture routes originate at fresh contained locals"
    );
}
