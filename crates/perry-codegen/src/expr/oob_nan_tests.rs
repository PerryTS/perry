//! R-OOB-NAN (`expr::oob_nan`), checked on the emitted IR.
//!
//! What must hold:
//! 1. `h[i] + g[j]` and `h[i] + 1` over typed-array parameters of every
//!    integer kind lower to one `fadd` on the hot arms: the reads are in number
//!    form (NaN out of bounds), no `js_number_coerce` anywhere, and the generic
//!    add helper only on the arm a cold read selects when it was no Number;
//! 2. `h[i] < g[j]` is one ordered `fcmp`, the relational helper only on that
//!    same cold selection, and no generic relational sequence;
//! 3. a consumer that is no ToNumber consumer (`h[i] + ""`) is untouched.
use crate::compile_module;
use perry_hir::types::Type;
use perry_hir::{BinaryOp, CompareOp, Expr, Function, Module, ModuleInitKind, Param, Stmt};

const INT_KINDS: [&str; 7] = [
    "Int8Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "Int16Array",
    "Uint16Array",
    "Int32Array",
    "Uint32Array",
];

fn param(id: u32, name: &str, ty: Type) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

fn function(id: u32, name: &str, params: Vec<Param>, body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id,
        name: name.to_string(),
        type_params: Vec::new(),
        params,
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }
}

fn read(object: u32, index: u32) -> Expr {
    Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(Expr::LocalGet(object)),
        index: Box::new(Expr::LocalGet(index)),
    }
}

fn add(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        op: BinaryOp::Add,
        left: Box::new(left),
        right: Box::new(right),
        byte_offset: 0,
    }
}

/// `f(h: kind_h, g: kind_g, i: number, j: number) { return <expr> }`.
fn module(kind_h: &str, kind_g: &str, expr: Expr) -> Module {
    let mut m = Module::new("oob_nan.ts");
    m.functions = vec![function(
        10,
        "f",
        vec![
            param(1, "h", Type::Named(kind_h.to_string())),
            param(2, "g", Type::Named(kind_g.to_string())),
            param(3, "i", Type::Number),
            param(4, "j", Type::Number),
        ],
        vec![Stmt::Return(Some(expr), 0)],
    )];
    m.init_kind = ModuleInitKind::Eager;
    m
}

fn ir(module: &Module) -> String {
    String::from_utf8(
        compile_module(module, super::class_field_barrier_tests::ir_opts())
            .expect("module compiles"),
    )
    .expect("LLVM IR should be UTF-8")
}

/// The largest definition of `f` (the one carrying the lowered statements).
fn body(ir: &str) -> &str {
    ir.split("\ndefine")
        .filter(|f| {
            f.lines().next().is_some_and(|head| {
                head.contains("@perry_fn_") && (head.contains("__f(") || head.contains("__f$"))
            })
        })
        .max_by_key(|f| f.len())
        .unwrap_or_else(|| panic!("no function f in IR:\n{ir}"))
}

/// The text of the basic block whose label starts with `label`.
fn block<'a>(f: &'a str, label: &str) -> &'a str {
    let start = f
        .find(&format!("\n{label}"))
        .unwrap_or_else(|| panic!("no block {label}:\n{f}"));
    let rest = &f[start + 1..];
    let end = rest[1..].find("\n\n").map_or(rest.len(), |e| e + 1);
    &rest[..end]
}

fn assert_number_form(f: &str, what: &str, helper: &str) {
    assert!(
        f.contains("oobnan.fast"),
        "{what}: no number-form consumer:\n{f}"
    );
    assert!(
        !f.contains("@js_number_coerce("),
        "{what}: a coercion call is left (it dirties hoisted proofs):\n{f}"
    );
    assert!(
        f.contains("0x7FF8000000000000"),
        "{what}: no NaN out-of-bounds arm:\n{f}"
    );
    let generic = block(f, "oobnan.generic");
    assert!(
        generic.contains(helper),
        "{what}: the exotic arm must keep the generic helper {helper}:\n{generic}"
    );
    assert_eq!(
        f.matches(helper).count(),
        generic.matches(helper).count(),
        "{what}: {helper} outside the exotic arm:\n{f}"
    );
}

#[test]
fn element_sum_of_every_integer_kind_is_one_fadd() {
    for kind in INT_KINDS {
        let text = ir(&module(kind, "Int32Array", add(read(1, 3), read(2, 4))));
        let f = body(&text);
        assert_number_form(
            f,
            &format!("{kind} h[i] + g[j]"),
            "@js_dynamic_string_or_number_add(",
        );
        assert!(
            block(f, "oobnan.fast").contains("fadd double"),
            "{kind}: no fadd:\n{f}"
        );

        let text = ir(&module(kind, kind, add(read(1, 3), Expr::Integer(1))));
        let f = body(&text);
        assert_number_form(
            f,
            &format!("{kind} h[i] + 1"),
            "@js_dynamic_string_or_number_add(",
        );
    }
}

fn less_than() -> Expr {
    Expr::Compare {
        byte_offset: 0,
        op: CompareOp::Lt,
        left: Box::new(read(1, 3)),
        right: Box::new(read(2, 4)),
    }
}

fn assert_one_ordered_fcmp(f: &str) {
    assert_number_form(f, "h[i] < g[j]", "@js_rel_lt(");
    assert!(
        block(f, "oobnan.fast").contains("fcmp olt"),
        "no ordered fcmp:\n{f}"
    );
    assert!(
        !f.contains("relnum."),
        "the generic relational sequence is still emitted:\n{f}"
    );
    assert!(
        !f.contains("dyncmp."),
        "the generic dynamic compare is still emitted:\n{f}"
    );
}

#[test]
fn element_compare_is_one_ordered_fcmp() {
    // A float kind on either side keeps the Number compare.
    let text = ir(&module("Uint8Array", "Float64Array", less_than()));
    let f = body(&text);
    assert_one_ordered_fcmp(f);
    assert!(
        !f.contains("tael.icmp."),
        "a float kind compares as a Number:\n{f}"
    );
}

/// Two integer kinds compare as integers when both reads hit (R-INT-CMP-U8).
/// A miss of either read takes the dynamic compare, in the slow arm only: the
/// number form is not emitted, both reads give `undefined` there, and the
/// relational helper is called at one site, for operands that are no two
/// Numbers.
#[test]
fn a_miss_of_an_integer_compare_is_the_dynamic_compare() {
    for (h, g) in [("Uint8Array", "Uint32Array"), ("Int8Array", "Uint8Array")] {
        let text = ir(&module(h, g, less_than()));
        let f = body(&text);
        assert!(
            f.contains("icmp slt i64"),
            "{h}/{g}: the hit is no integer compare:\n{f}"
        );
        assert!(!f.contains("oobnan."), "{h}/{g}:\n{f}");
        assert!(
            !f.contains("@js_number_coerce("),
            "{h}/{g}: undefined must not be coerced:\n{f}"
        );
        assert_eq!(
            f.matches("[ 0x7FFC000000000001, %ta.read.oob").count(),
            2,
            "{h}/{g}: a missing element is undefined:\n{f}"
        );
        assert_eq!(f.matches("@js_rel_lt(").count(), 1, "{h}/{g}:\n{f}");
        assert!(
            block(f, "dyncmp.coerce").contains("@js_rel_lt("),
            "{h}/{g}:\n{f}"
        );
        // The hit reaches the single result without the slow arm.
        let done = block(f, "tael.icmp.done");
        assert!(
            done.contains("phi i1") && done.contains("%ta.read.load"),
            "{h}/{g}: one result:\n{done}"
        );
    }
}

#[test]
fn string_concat_of_an_element_is_untouched() {
    let text = ir(&module(
        "Uint8Array",
        "Uint8Array",
        add(read(1, 3), Expr::String(String::new())),
    ));
    let f = body(&text);
    assert!(
        !f.contains("oobnan."),
        "h[i] + \"\" must keep undefined:\n{f}"
    );
}

/// R-COLD-ARM on the typed-array read and the guarded add: the arms that
/// call a helper are cold arms. Their calls say `cold` at the site and every
/// branch choosing between a hot arm and a cold arm weighs the latter 1 : 2000.
#[test]
fn the_helper_arms_of_a_read_and_an_add_are_cold() {
    if !crate::module::cold_paths_enabled() {
        return;
    }
    let m = module("Uint8Array", "Int32Array", add(read(1, 3), read(2, 4)));
    for target in crate::testing::NATIVE_TARGETS {
        let mut opts = super::class_field_barrier_tests::ir_opts();
        opts.target = Some(target.to_string());
        let text = String::from_utf8(compile_module(&m, opts).unwrap()).unwrap();
        assert_cold_arms(body(&text));
    }
}

fn assert_cold_arms(f: &str) {
    let mut arms = std::collections::BTreeSet::new();
    for stem in [
        "ta.read.any_kind",
        "guarded_add.dynamic",
        "tael.get.slow",
        "ta.read.slow",
    ] {
        for (at, _) in f.match_indices(&format!("\n{stem}.")) {
            let label = f[at + 1..].split(':').next().unwrap();
            let arm = block(f, label);
            let calls: Vec<&str> = arm
                .lines()
                .filter(|l| l.contains("call ") && !l.contains("@llvm."))
                .collect();
            assert!(!calls.is_empty(), "{label} makes no call:\n{arm}");
            for call in calls {
                assert!(call.contains(") cold"), "{label}: {call}");
            }
            arms.insert(label);
        }
    }
    assert!(arms.len() >= 2, "no cold arm found:\n{f}");
    let mut weighted = 0;
    for br in f.lines().filter(|l| l.contains("br i1")) {
        let mut targets = br
            .split("label %")
            .skip(1)
            .map(|s| s.split(',').next().unwrap().trim());
        let first = targets.next().unwrap();
        let second = targets.next().unwrap();
        if first.starts_with("stack_guard.overflow.") {
            continue;
        }
        let cold = |label| arms.contains(crate::testing::past_stack_guard(f, label).as_str());
        match (cold(first), cold(second)) {
            (false, false) => continue,
            (true, true) => {
                assert!(!br.contains("!prof"), "both successors are cold: {br}");
                continue;
            }
            (true, false) => assert!(br.ends_with("i32 1, i32 2000}"), "{br}"),
            (false, true) => assert!(br.ends_with("i32 2000, i32 1}"), "{br}"),
        }
        weighted += 1;
    }
    assert!(weighted > 0, "no hot/cold branch found:\n{f}");
}
