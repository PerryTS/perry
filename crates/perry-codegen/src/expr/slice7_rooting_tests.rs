//! Rooting and evaluation-order coverage for the three `expr/` modules slice 7
//! of the Layer 1 migration (#7615) repaired.
//!
//! # What is asserted, and why it cannot pass vacuously
//!
//! **Ordering, never slot counts.** A count lets one operand's rooting pay for
//! another's assertion; the property that IS the bug is that the register a
//! consuming call reads must be defined BELOW the allocation it has to survive,
//! which can only happen if the value was rooted above the window and re-read
//! below it. Every test first asserts, by callee name, that the arm under test
//! was reached at all — a shape measured over a lowering that never ran is
//! CLAUDE.md hazard 4 wearing the subject's name.
//!
//! **Raw pointers get their own tests.** Half of what this slice fixed is
//! #7280 taxonomy (a) — a value stripped to a bare heap pointer ABOVE a
//! collection point. `root_reload` structurally cannot repair those, so the
//! assertion is on the `and i64 …, POINTER_MASK` (or the
//! `js_jsvalue_to_string_coerce` call) rather than on the boxed operand.
//!
//! **The zero-cost arm is a test too.** A single-operand `Reflect.ownKeys` and
//! a no-options `execSync` cannot collect between their operand and the call,
//! so `operand_protection` must route them to `Reuse` and emit no temp-root
//! traffic at all. Without that pin a future "root everything" change would tax
//! every call site and nothing would notice.

use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module as HirModule, Stmt};

/// Compile a one-function module and return its LLVM IR.
fn compile_body(name: &str, body: Vec<Stmt>) -> String {
    let mut hir = HirModule::new(name);
    hir.functions.push(Function {
        byte_offset: 0,
        id: 0,
        name: "build".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    let opts = crate::CompileOptions {
        emit_ir_only: true,
        ..Default::default()
    };
    let bytes = crate::compile_module(&hir, opts).expect("test module compiles");
    String::from_utf8(bytes).expect("LLVM IR is UTF-8")
}

/// A heap value whose lowering allocates, so the window it sits in collects.
pub(super) fn allocating(tag: &str) -> Expr {
    Expr::Object(vec![(tag.to_string(), Expr::Number(1.0))])
}

/// Line index of a **call** to `callee`, or `None`.
///
/// Excluding `declare` is load-bearing rather than tidy: the module carries a
/// `declare` for the helper whether or not anything calls it, so a liveness
/// check that accepted it would be satisfied by a lowering that never ran.
fn call_line(ir: &str, callee: &str) -> Option<usize> {
    let needle = format!("@{callee}(");
    ir.lines()
        .position(|l| l.contains(&needle) && !l.trim_start().starts_with("declare"))
}

pub(super) fn require_call_line(ir: &str, callee: &str) -> usize {
    call_line(ir, callee).unwrap_or_else(|| panic!("no call to {callee} in:\n{ir}"))
}

/// The `n`-th SSA operand of the call to `callee`, whatever its type.
fn call_operand(ir: &str, callee: &str, n: usize) -> String {
    let idx = require_call_line(ir, callee);
    let line = ir.lines().nth(idx).expect("line index came from this IR");
    let args = line
        .rsplit_once('(')
        .unwrap_or_else(|| panic!("{callee} call has no argument list: {line}"))
        .1;
    args.split(',')
        .nth(n)
        .unwrap_or_else(|| panic!("{callee} has no operand {n}: {line}"))
        .trim()
        .rsplit(' ')
        .next()
        .expect("an operand is a type followed by a register")
        .trim_end_matches(')')
        .to_string()
}

/// Line index at which `reg` is defined, or `None` for a literal / constant.
fn definition_line(ir: &str, reg: &str) -> Option<usize> {
    let prefix = format!("{reg} = ");
    ir.lines().position(|l| l.trim_start().starts_with(&prefix))
}

fn require_definition_line(ir: &str, reg: &str) -> usize {
    definition_line(ir, reg).unwrap_or_else(|| panic!("no definition for {reg} in:\n{ir}"))
}

/// Line index of the LAST object allocation emitted before `before`.
fn last_alloc_before(ir: &str, before: usize) -> usize {
    ir.lines()
        .enumerate()
        .take(before)
        .filter(|(_, l)| l.contains("@js_object_alloc"))
        .map(|(i, _)| i)
        .last()
        .unwrap_or_else(|| panic!("no object allocation above line {before} in:\n{ir}"))
}

/// Line index of the last object allocation anywhere in the module.
fn last_alloc(ir: &str) -> usize {
    last_alloc_before(ir, ir.lines().count())
}

/// Temp-root traffic, excluding the `declare` lines that name the helpers
/// whether or not anything calls them.
pub(super) fn temp_root_calls(ir: &str) -> usize {
    ir.lines()
        .filter(|l| !l.trim_start().starts_with("declare"))
        .filter(|l| l.contains("js_gc_temp_root"))
        .count()
}

/// Assert that the register `callee` reads as operand `n` is defined below the
/// last allocation above the call — i.e. that the value was re-read after the
/// window rather than carried across it.
pub(super) fn assert_operand_survives_the_window(ir: &str, callee: &str, n: usize, what: &str) {
    let call = require_call_line(ir, callee);
    let reg = call_operand(ir, callee, n);
    let def = require_definition_line(ir, &reg);
    let alloc = last_alloc_before(ir, call);
    assert!(
        def > alloc,
        "{what}: {callee} reads {reg}, defined at line {def}, ABOVE the allocation at line \
         {alloc}. That is the unrooted window — an evacuating minor there relocates the value \
         and the helper dereferences from-space. It must be rooted above the window and \
         re-read below it.\n{ir}"
    );
}

// ---------------------------------------------------------------------------
// expr/child_proc.rs
// ---------------------------------------------------------------------------

/// The raw command pointer is stripped out of `cmd_box` BELOW the options lowering, never
/// above it: taxonomy (a), unrepairable by any re-read.
#[test]
fn exec_sync_strips_its_command_pointer_below_the_options_operand() {
    let ir = compile_body(
        "exec_sync_window",
        vec![Stmt::Expr(Expr::ChildProcessExecSync {
            command: Box::new(Expr::String("ls".to_string())),
            options: Some(Box::new(allocating("opts"))),
        })],
    );
    assert_operand_survives_the_window(
        &ir,
        "js_child_process_exec_sync",
        0,
        "execSync's command is a heap string and `options` is arbitrary user code",
    );
}

/// The zero-cost counterpart: with no options nothing follows the command, so
/// `operand_protection` must answer `Reuse` and emit nothing.
#[test]
fn exec_sync_without_options_emits_no_rooting_traffic() {
    let ir = compile_body(
        "exec_sync_cold",
        vec![Stmt::Expr(Expr::ChildProcessExecSync {
            command: Box::new(Expr::String("ls".to_string())),
            options: None,
        })],
    );
    require_call_line(&ir, "js_child_process_exec_sync");
    assert_eq!(
        temp_root_calls(&ir),
        0,
        "a no-options execSync cannot collect between its operand and the call, so \
         operand_protection must route it to Reuse\n{ir}"
    );
}

/// Evaluation order: node evaluates a call's whole argument list before the
/// callee is entered, so `spawnSync(badFile, sideEffect())` runs the side
/// effect and only then throws. Perry validated `command` between the two
/// lowerings.
#[test]
fn spawn_sync_validates_below_the_whole_argument_list() {
    let ir = compile_body(
        "spawn_sync_order",
        vec![Stmt::Expr(Expr::ChildProcessSpawnSync {
            command: Box::new(Expr::String("ls".to_string())),
            args: Some(Box::new(allocating("args"))),
            options: Some(Box::new(allocating("opts"))),
        })],
    );
    let validate = require_call_line(&ir, "js_child_process_validate_command");
    let last_operand = last_alloc(&ir);
    assert!(
        validate > last_operand,
        "js_child_process_validate_command is emitted at line {validate}, ABOVE the last \
         argument's allocation at line {last_operand}. A throw there skips evaluation of the \
         later arguments, which JS performs before the callee is entered.\n{ir}"
    );
}

/// `fork` coerced the module path to a RAW `StringHeader*` and then held it
/// across `args`' and `options`' lowering — #7453's shape at a second site.
#[test]
fn fork_coerces_its_module_path_below_every_other_operand() {
    let ir = compile_body(
        "fork_window",
        vec![Stmt::Expr(Expr::ChildProcessFork {
            module: Box::new(Expr::String("./w.js".to_string())),
            args: Some(Box::new(allocating("args"))),
            options: Some(Box::new(allocating("opts"))),
        })],
    );
    let coerce = require_call_line(&ir, "js_jsvalue_to_string_coerce");
    let last_operand = last_alloc(&ir);
    assert!(
        coerce > last_operand,
        "fork's `js_jsvalue_to_string_coerce` runs at line {coerce}, ABOVE the last operand's \
         allocation at line {last_operand}. Its result is a raw string pointer; carrying one \
         across a lowering is taxonomy (a) and no re-read can repair it.\n{ir}"
    );
}

/// Every raw `i64` operand of a `child_process` entry is the result of
/// `js_ffi_arg_ptr` (or, for `fork`'s module path, of its string coercion):
/// only the command/file string is raw (spawnBackground has none):
/// never a bare `and i64 …, POINTER_MASK` of the value. A short command such as
/// `"echo"` lowers to its inline (SSO) value, whose low bits are its bytes, not
/// an address; `execFileSync("echo")` masked it and the runtime read the bytes
/// as a `StringHeader*` (segfault). Each variant is lowered with a short
/// command, a short log path and short strings in every other slot, so a strip
/// that is right only for objects is caught whatever slot it sits in.
#[test]
fn every_child_process_raw_operand_comes_from_the_ffi_strip() {
    let s = |t: &str| Box::new(Expr::String(t.to_string()));
    let cases: Vec<(&str, Expr)> = vec![
        (
            "js_child_process_exec_sync",
            Expr::ChildProcessExecSync {
                command: s("echo"),
                options: Some(s("o")),
            },
        ),
        (
            "js_child_process_exec",
            Expr::ChildProcessExec {
                command: s("echo"),
                options: Some(s("o")),
                callback: None,
            },
        ),
        (
            "js_child_process_exec_file",
            Expr::ChildProcessExecFile {
                file: s("echo"),
                args: Some(s("a")),
                options: Some(s("o")),
                callback: None,
            },
        ),
        (
            "js_child_process_exec_file_sync",
            Expr::ChildProcessExecFileSync {
                file: s("echo"),
                args: Some(s("a")),
                options: Some(s("o")),
            },
        ),
        (
            "js_child_process_spawn_sync",
            Expr::ChildProcessSpawnSync {
                command: s("echo"),
                args: Some(s("a")),
                options: Some(s("o")),
            },
        ),
        (
            "js_child_process_spawn_streams",
            Expr::ChildProcessSpawn {
                command: s("echo"),
                args: Some(s("a")),
                options: Some(s("o")),
            },
        ),
        (
            "js_child_process_fork",
            Expr::ChildProcessFork {
                module: s("w.js"),
                args: Some(s("a")),
                options: Some(s("o")),
            },
        ),
        (
            "js_child_process_spawn_background",
            Expr::ChildProcessSpawnBackground {
                command: s("echo"),
                args: Some(s("a")),
                log_file: s("l.log"),
                env_json: None,
            },
        ),
    ];
    for (callee, expr) in cases {
        let ir = compile_body(callee, vec![Stmt::Expr(expr)]);
        let idx = require_call_line(&ir, callee);
        let line = ir.lines().nth(idx).expect("line index came from this IR");
        let args = line
            .rsplit_once('(')
            .expect("a call has an argument list")
            .1;
        let args = args.trim_end_matches(')');
        let mut raw = 0;
        for operand in args.split(", ") {
            let (ty, reg) = operand.trim().split_once(' ').expect("type and value");
            if ty != "i64" || reg == "0" {
                continue;
            }
            raw += 1;
            let def = require_definition_line(&ir, reg);
            let text = ir.lines().nth(def).expect("definition line");
            assert!(
                text.contains("@js_ffi_arg_ptr(") || text.contains("@js_jsvalue_to_string_coerce("),
                "{callee} reads raw operand {reg} from `{}`: a raw operand of a child_process \
                 entry must come from js_ffi_arg_ptr, which copies an inline string into a \
                 scratch header instead of masking its bytes into an address.\n{ir}",
                text.trim()
            );
        }
        let expect_raw = callee != "js_child_process_spawn_background";
        assert_eq!(raw > 0, expect_raw, "{callee}: raw operands: {raw}: {line}");
    }
}

/// The `args` and `options` operands reach every `child_process` entry as
/// values (`double`), never as a strip: the runtime boxes and roots the option
/// bag across its getters, and a stripped inline string (`execSync("echo a",
/// "utf8")`) is a `js_ffi_arg_ptr` scratch header, which a precise root would
/// name as a GC pointer.
#[test]
fn child_process_args_and_options_reach_the_runtime_as_values() {
    let s = |t: &str| Box::new(Expr::String(t.to_string()));
    // (callee, expr, operand indexes that must be values)
    let cases: Vec<(&str, Expr, &[usize])> = vec![
        (
            "js_child_process_exec_sync",
            Expr::ChildProcessExecSync {
                command: s("echo a"),
                options: Some(s("utf8")),
            },
            &[1],
        ),
        (
            "js_child_process_spawn_sync",
            Expr::ChildProcessSpawnSync {
                command: s("echo"),
                args: Some(s("ab")),
                options: Some(s("utf8")),
            },
            &[1, 2],
        ),
        (
            "js_child_process_spawn_streams",
            Expr::ChildProcessSpawn {
                command: s("echo"),
                args: Some(s("ab")),
                options: Some(s("utf8")),
            },
            &[1, 2],
        ),
        (
            "js_child_process_fork",
            Expr::ChildProcessFork {
                module: s("w.js"),
                args: Some(s("ab")),
                options: Some(s("utf8")),
            },
            &[1, 2],
        ),
        (
            "js_child_process_spawn_background",
            Expr::ChildProcessSpawnBackground {
                command: s("echo"),
                args: Some(s("ab")),
                log_file: s("l.log"),
                env_json: None,
            },
            &[0, 1, 2],
        ),
    ];
    for (callee, expr, values) in cases {
        let ir = compile_body(callee, vec![Stmt::Expr(expr)]);
        let idx = require_call_line(&ir, callee);
        let line = ir.lines().nth(idx).expect("line index came from this IR");
        let operands: Vec<&str> = line
            .rsplit_once('(')
            .expect("argument list")
            .1
            .trim_end_matches(')')
            .split(", ")
            .collect();
        for &n in values {
            let ty = operands[n].trim().split(' ').next().expect("type");
            assert_eq!(ty, "double", "{callee} operand {n} must be a value: {line}");
            let reg = call_operand(&ir, callee, n);
            if let Some(def) = definition_line(&ir, &reg) {
                let text = ir.lines().nth(def).expect("definition line");
                assert!(
                    !text.contains("@js_ffi_arg_ptr("),
                    "{callee} operand {n} is a strip: `{}`\n{ir}",
                    text.trim()
                );
            }
        }
    }
}

/// `spawnBackground(cmd, args, logFile)` hands the runtime every operand as a
/// value, in the runtime's order `(cmd: f64, args: f64, logFile: f64,
/// envJson: f64)`. It passed the stripped command where the args array belongs
/// and re-tagged a masked log path as a heap string, which a short path
/// (`"l.log"`) turned into a wild pointer.
#[test]
fn spawn_background_passes_values_in_the_runtime_order() {
    let ir = compile_body(
        "spawn_background_order",
        vec![Stmt::Expr(Expr::ChildProcessSpawnBackground {
            command: Box::new(Expr::String("echo".to_string())),
            args: Some(Box::new(Expr::Array(
                vec![Expr::String("hi".to_string())],
                None,
            ))),
            log_file: Box::new(Expr::String("l.log".to_string())),
            env_json: None,
        })],
    );
    let idx = require_call_line(&ir, "js_child_process_spawn_background");
    let line = ir.lines().nth(idx).expect("line index came from this IR");
    let args = line.rsplit_once('(').expect("argument list").1;
    let types: Vec<&str> = args
        .split(", ")
        .map(|o| o.trim().split(' ').next().expect("type"))
        .collect();
    assert_eq!(types, ["double", "double", "double", "double"], "{line}");
    assert_ne!(
        call_operand(&ir, "js_child_process_spawn_background", 0),
        call_operand(&ir, "js_child_process_spawn_background", 1),
        "the args operand must be the array, not the command: {line}\n{ir}"
    );
}

// ---------------------------------------------------------------------------
// expr/proxy_reflect.rs
// ---------------------------------------------------------------------------

/// The canonical two-operand window: `target` live across `key`'s lowering.
#[test]
fn reflect_has_roots_its_target_across_the_key_operand() {
    let ir = compile_body(
        "reflect_has_window",
        vec![Stmt::Expr(Expr::ReflectHas {
            target: Box::new(allocating("t")),
            key: Box::new(allocating("k")),
        })],
    );
    assert_operand_survives_the_window(
        &ir,
        "js_reflect_has",
        0,
        "Reflect.has's target is live across the key's lowering",
    );
}

/// The zero-cost counterpart for the same family.
#[test]
fn reflect_own_keys_emits_no_rooting_traffic() {
    let ir = compile_body(
        "reflect_own_keys_cold",
        vec![Stmt::Expr(Expr::ReflectOwnKeys(Box::new(allocating("t"))))],
    );
    require_call_line(&ir, "js_reflect_own_keys");
    assert_eq!(
        temp_root_calls(&ir),
        0,
        "a single-operand Reflect helper has no window at all\n{ir}"
    );
}

/// Four operands, so `target` is live across three lowerings.
#[test]
fn reflect_set_roots_its_target_across_three_later_operands() {
    let ir = compile_body(
        "reflect_set_window",
        vec![Stmt::Expr(Expr::ReflectSet {
            target: Box::new(allocating("t")),
            key: Box::new(allocating("k")),
            value: Box::new(allocating("v")),
            receiver: Some(Box::new(allocating("r"))),
        })],
    );
    assert_operand_survives_the_window(
        &ir,
        "js_reflect_set",
        0,
        "Reflect.set's target is live across key, value and receiver",
    );
}

/// The `reflect-metadata` family shared one body and therefore one window.
#[test]
fn reflect_define_metadata_roots_its_key_across_the_later_operands() {
    let ir = compile_body(
        "define_metadata_window",
        vec![Stmt::Expr(Expr::ReflectDefineMetadata {
            key: Box::new(allocating("k")),
            value: Box::new(allocating("v")),
            target: Box::new(allocating("t")),
            property_key: Some(Box::new(allocating("p"))),
        })],
    );
    assert_operand_survives_the_window(
        &ir,
        "js_reflect_define_metadata",
        0,
        "Reflect.defineMetadata's key is live across value, target and propertyKey",
    );
}

/// `Proxy.apply` held the proxy in a bare register across `js_array_alloc` and
/// every argument's lowering, while the array itself was the #7154 accumulator.
#[test]
fn proxy_apply_rereads_its_receiver_below_the_argument_array() {
    let ir = compile_body(
        "proxy_apply_window",
        vec![Stmt::Expr(Expr::ProxyApply {
            proxy: Box::new(allocating("p")),
            args: vec![allocating("a"), allocating("b")],
        })],
    );
    let call = require_call_line(&ir, "js_proxy_apply");
    let proxy = call_operand(&ir, "js_proxy_apply", 0);
    let proxy_def = require_definition_line(&ir, &proxy);
    let last_push = ir
        .lines()
        .enumerate()
        .take(call)
        .filter(|(_, l)| l.contains("@js_array_push_f64"))
        .map(|(i, _)| i)
        .last()
        .unwrap_or_else(|| panic!("no argument push above the trap call in:\n{ir}"));
    assert!(
        proxy_def > last_push,
        "js_proxy_apply reads {proxy}, defined at line {proxy_def}, ABOVE the last argument \
         push at line {last_push}. Every push allocates, so the receiver must be re-read \
         below them.\n{ir}"
    );
}

/// The argument array is the accumulator: each push must READ it from the
/// rooted slot rather than from the previous push's return register, because
/// an unrelated collection during the NEXT argument's lowering moves it.
#[test]
fn proxy_apply_pushes_read_the_array_from_its_slot() {
    let ir = compile_body(
        "proxy_apply_accumulator",
        vec![Stmt::Expr(Expr::ProxyApply {
            proxy: Box::new(allocating("p")),
            args: vec![allocating("a"), allocating("b")],
        })],
    );
    require_call_line(&ir, "js_array_alloc");
    let pushes: Vec<usize> = ir
        .lines()
        .enumerate()
        .filter(|(_, l)| l.contains("@js_array_push_f64") && !l.trim_start().starts_with("declare"))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(pushes.len(), 2, "expected one push per argument\n{ir}");

    // The array register the SECOND push reads must be defined below the
    // second argument's own allocation. Pre-fix it was the FIRST push's return
    // register, threaded across that lowering — the accumulator held the only
    // reference to argument `a` while argument `b` was evaluated.
    let second_line = ir.lines().nth(pushes[1]).expect("push line exists");
    let array_reg = second_line
        .rsplit_once('(')
        .expect("push has an argument list")
        .1
        .split(',')
        .next()
        .expect("push takes the array first")
        .trim()
        .rsplit(' ')
        .next()
        .expect("an operand is a type followed by a register")
        .to_string();
    let array_def = require_definition_line(&ir, &array_reg);
    let b_alloc = last_alloc_before(&ir, pushes[1]);
    assert!(
        array_def > b_alloc,
        "the second push reads {array_reg}, defined at line {array_def}, ABOVE the second \
         argument's allocation at line {b_alloc}. The accumulator held the ONLY reference to \
         everything pushed so far while that argument was lowered, and every push allocates — \
         it must be re-read from its rooted slot between pushes (#7154).\n{ir}"
    );
}

/// `process.env[computed] = value` stripped the COERCED key to a raw
/// `StringHeader*` above the value's lowering. Taxonomy (a) on a value with no
/// other root at all: `js_to_property_key` returns a fresh string.
#[test]
fn process_env_computed_key_strips_below_the_value() {
    let ir = compile_body(
        "process_env_computed",
        vec![Stmt::Expr(Expr::PutValueSet {
            target: Box::new(Expr::ProcessEnv),
            key: Box::new(allocating("k")),
            value: Box::new(allocating("v")),
            receiver: Box::new(Expr::ProcessEnv),
            strict: true,
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })],
    );
    require_call_line(&ir, "js_to_property_key");
    assert_operand_survives_the_window(
        &ir,
        "js_setenv",
        0,
        "process.env's coerced key is a fresh heap string with no other root",
    );
}

/// The literal-key branch needs no slot — its handle global is a registered
/// root — but the LOAD has to sit below the value's lowering, because
/// evacuation rewrites that global (#7114).
#[test]
fn process_env_literal_key_loads_below_the_value() {
    let ir = compile_body(
        "process_env_literal",
        vec![Stmt::Expr(Expr::PutValueSet {
            target: Box::new(Expr::ProcessEnv),
            key: Box::new(Expr::String("PATH".to_string())),
            value: Box::new(allocating("v")),
            receiver: Box::new(Expr::ProcessEnv),
            strict: true,
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })],
    );
    assert_operand_survives_the_window(
        &ir,
        "js_setenv",
        0,
        "the key handle global is one evacuation rewrites, so the load must follow the window",
    );
    assert_eq!(
        temp_root_calls(&ir),
        0,
        "a string-literal key takes `Reload`, not `Root`: no runtime call should be emitted\n{ir}"
    );
}

// ---------------------------------------------------------------------------
// expr/fs_await.rs
// ---------------------------------------------------------------------------

fn await_body(n: usize) -> Vec<Stmt> {
    (0..n)
        .map(|i| Stmt::Expr(Expr::Await(Box::new(allocating(&format!("p{i}"))), 0)))
        .collect()
}

/// The await loop's temp root was pushed and never released, so N awaits in one
/// function held N slots to the end of the function — and in the FFI-fallback
/// lowering pushed N runtime entries per EXECUTION with no truncate.
///
/// Asserted as slot REUSE rather than by matching push/truncate text, because
/// reuse is the property the release buys in both lowerings: a released slot
/// returns to the pool, so three awaits cost exactly what one does.
#[test]
fn sequential_awaits_reuse_one_rooted_slot() {
    let one = compile_body("await_one", await_body(1));
    let three = compile_body("await_three", await_body(3));

    // Liveness: the arm under test must actually have run in both, and the
    // three-await module must really contain three of them. Without this a
    // pair of modules that both lowered nothing would compare equal.
    require_call_line(&one, "js_await_any_promise");
    assert_eq!(
        call_count(&one, "js_await_any_promise"),
        1,
        "expected exactly one await lowering\n{one}"
    );
    assert_eq!(
        call_count(&three, "js_await_any_promise"),
        3,
        "expected exactly three await lowerings\n{three}"
    );

    let one_slots = temp_root_slot_width(&one);
    let three_slots = temp_root_slot_width(&three);
    assert_eq!(
        one_slots, three_slots,
        "one await reserves {one_slots} rooted slot(s) and three reserve {three_slots}. The \
         await scope is not being released, so each await consumes a fresh slot instead of \
         reusing the pool — over-retention on every path, and in the FFI-fallback lowering an \
         unbounded runtime push per execution (#7462's shape).\n{three}"
    );
}

/// How many rooted slots the function reserves.
///
/// All three lowerings are covered, because which one runs is a build-time
/// property (`native_stack_roots_enabled`, `shadow_frame_requested`) and a
/// measure that only worked under one of them would silently stop measuring:
///
///  * **statepoint / RS4GC** (what this build uses): every pooled slot is an
///    entry alloca the retype pass rewrote to `alloca ptr addrspace(1)`;
///  * **shadow frame**: the width is `js_shadow_frame_enter`'s argument;
///  * **FFI fallback**: one `js_gc_temp_root_push` per acquisition.
fn temp_root_slot_width(ir: &str) -> usize {
    let gc_allocas = ir
        .lines()
        .filter(|l| l.contains("alloca ptr addrspace(1)"))
        .count();
    if gc_allocas > 0 {
        return gc_allocas;
    }
    if let Some(line) = ir
        .lines()
        .find(|l| l.contains("@js_shadow_frame_enter(") && !l.trim_start().starts_with("declare"))
    {
        let width = line
            .trim_end()
            .trim_end_matches(')')
            .rsplit(' ')
            .next()
            .and_then(|n| n.parse::<usize>().ok());
        if let Some(width) = width {
            return width;
        }
    }
    ir.lines()
        .filter(|l| !l.trim_start().starts_with("declare"))
        .filter(|l| l.contains("@js_gc_temp_root_push("))
        .count()
}

/// How many non-`declare` calls to `callee` the module emits.
fn call_count(ir: &str, callee: &str) -> usize {
    let needle = format!("@{callee}(");
    ir.lines()
        .filter(|l| !l.trim_start().starts_with("declare"))
        .filter(|l| l.contains(&needle))
        .count()
}

/// `p.apply(receiver, list)` on a Proxy is an ordinary member call: the
/// `get` trap answers `apply` and that value is called with `this = p`
/// (ECMA-262 13.3.6.1), so the site goes through `js_native_call_method`
/// by name, never a shortcut that skips the trap. The proxy is live across
/// both argument lowerings and the first argument across the second; the
/// argument buffer is a plain alloca, not a root, so the receiver operand and
/// every value stored into the buffer must be re-read below the last
/// allocation.
#[test]
fn proxy_function_apply_reads_apply_through_the_get_trap_with_rooted_operands() {
    let ir = compile_body(
        "proxy_function_apply",
        vec![Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::ProxyGet {
                proxy: Box::new(allocating("p")),
                key: Box::new(Expr::String("apply".to_string())),
            }),
            args: vec![allocating("receiver"), allocating("array_like")],
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        })],
    );
    let call = require_call_line(&ir, "js_native_call_method");
    assert_eq!(
        call_count(&ir, "js_native_call_method"),
        1,
        "one by-name member call, whose Proxy arm runs the get trap\n{ir}"
    );
    for skipped in ["js_function_apply_proxy", "js_proxy_apply"] {
        assert!(
            call_line(&ir, skipped).is_none(),
            "`p.apply(..)` must not call {skipped}: that skips the get trap\n{ir}"
        );
    }
    assert_eq!(
        call_operand(&ir, "js_native_call_method", 4),
        "2",
        "both arguments reach the member call\n{ir}"
    );
    assert_operand_survives_the_window(
        &ir,
        "js_native_call_method",
        0,
        "the proxy is live across both argument lowerings",
    );
    let alloc = last_alloc_before(&ir, call);
    let stored: Vec<String> = ir
        .lines()
        .enumerate()
        .skip(alloc + 1)
        .take(call - alloc - 1)
        .filter_map(|(_, l)| l.trim_start().strip_prefix("store double "))
        .map(|rest| {
            rest.split(',')
                .next()
                .expect("a store has a value")
                .trim()
                .to_string()
        })
        .collect();
    assert_eq!(
        stored.len(),
        2,
        "both arguments are stored into the buffer below the last allocation\n{ir}"
    );
    for reg in &stored {
        let def = require_definition_line(&ir, reg);
        assert!(
            def > alloc,
            "argument {reg} stored into the buffer is defined at line {def}, ABOVE the \
             allocation at line {alloc}: carried across the window instead of re-read\n{ir}"
        );
    }
}

// ---------------------------------------------------------------------------
// expr/static_field_meta.rs — RefreshClassExprCaptures
// ---------------------------------------------------------------------------

/// A class expression's capture refresh builds its capture array with one
/// push per capture. The array is live across every capture's lowering, and a
/// capture can collect, so each push must read the array from its root, not
/// from the `js_array_alloc` register (gc-root-dominance --stale-registers
/// flagged `source=alloc -> sink=js_array_push_f64` on #11609).
#[test]
fn class_expr_capture_refresh_rereads_its_capture_array_below_each_capture() {
    let ir = compile_body(
        "refresh_class_expr_captures",
        vec![Stmt::Expr(Expr::RefreshClassExprCaptures {
            byte_offset: 0,
            class_value: Box::new(Expr::Undefined),
            captures: vec![allocating("first"), allocating("second")],
            template: "Holder".into(),
            env_class: None,
        })],
    );
    require_call_line(&ir, "js_array_alloc");
    assert_operand_survives_the_window(
        &ir,
        "js_array_push_f64",
        0,
        "the capture array pushed after the first capture",
    );
    let pushes: Vec<usize> = ir
        .lines()
        .enumerate()
        .filter(|(_, l)| {
            l.contains("@js_array_push_f64(") && !l.trim_start().starts_with("declare")
        })
        .map(|(i, _)| i)
        .collect();
    assert_eq!(pushes.len(), 2, "one push per capture:\n{ir}");
    let last = *pushes.last().unwrap();
    let line = ir.lines().nth(last).unwrap();
    let reg = line
        .split("@js_array_push_f64(i64 ")
        .nth(1)
        .and_then(|rest| rest.split(',').next())
        .unwrap_or_else(|| panic!("unexpected push shape: {line}"))
        .to_string();
    let def = require_definition_line(&ir, &reg);
    let alloc = last_alloc_before(&ir, last);
    assert!(
        def > alloc,
        "the second push reads {reg} (line {def}) from above the second capture's allocation \
         (line {alloc}):\n{ir}"
    );
}

fn capture_refresh(name: &str, captures: Vec<Expr>) -> String {
    compile_body(
        name,
        vec![Stmt::Expr(Expr::RefreshClassExprCaptures {
            byte_offset: 0,
            class_value: Box::new(Expr::Undefined),
            captures,
            template: "Holder".into(),
            env_class: None,
        })],
    )
}

/// The capture array is ONE accumulator: however many captures collect, the
/// refresh holds one rooted slot, republished by each push. A slot per push
/// grew tsc's module-scope closure (hundreds of refreshes of ~75 captures
/// each) by ~370k blocks and made its compile 3-4x slower.
#[test]
fn class_expr_capture_refresh_roots_one_slot_for_any_capture_count() {
    let one = capture_refresh("refresh_one", vec![allocating("a")]);
    let three = capture_refresh(
        "refresh_three",
        vec![allocating("a"), allocating("b"), allocating("c")],
    );
    assert_eq!(call_count(&one, "js_array_push_f64"), 1, "{one}");
    assert_eq!(call_count(&three, "js_array_push_f64"), 3, "{three}");
    assert_eq!(
        temp_root_slot_width(&one),
        temp_root_slot_width(&three),
        "three collecting captures must reuse the one capture-array slot:\n{three}"
    );
}

/// Captures that cannot collect leave no collection point between the
/// allocation and the array's fill, so the refresh emits no root at all (the
/// same slot width as a refresh with no captures) and no safepoint per
/// capture: the values are staged and stored by ONE non-allocating
/// `js_array_fill_values`, not one `js_array_push_f64` each.
#[test]
fn class_expr_capture_refresh_over_inert_captures_emits_no_root() {
    let none = capture_refresh("refresh_none", vec![]);
    let inert = capture_refresh(
        "refresh_inert",
        vec![Expr::Number(1.0), Expr::Number(2.0), Expr::Undefined],
    );
    assert_eq!(call_count(&inert, "js_array_push_f64"), 0, "{inert}");
    assert_eq!(call_count(&inert, "js_array_fill_values"), 1, "{inert}");
    assert_eq!(call_count(&none, "js_array_fill_values"), 0, "{none}");
    assert_eq!(
        temp_root_slot_width(&inert),
        temp_root_slot_width(&none),
        "inert captures cannot collect, so the capture array needs no slot:\n{inert}"
    );
}
