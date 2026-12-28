//! R-ATOMICS-INLINE / -I32 / -REGION: which instruction each `Atomics`
//! element operation on a declared integer typed array becomes, what guards
//! it, and that every off switch restores the runtime call alone.

use perry_hir::types::Type;
use perry_hir::{BinaryOp, CompareOp, Expr, Function, Module, Param, Stmt, UpdateOp};

const VIEW: u32 = 1;
const KEY: u32 = 2;
const A: u32 = 3;
const B: u32 = 4;
const I: u32 = 5;
const SUM: u32 = 6;
const PLAIN: u32 = 7;

const NUMBER_KINDS: [(&str, &str, u32); 6] = [
    ("Int8Array", "i8", 1),
    ("Uint8Array", "i8", 1),
    ("Int16Array", "i16", 2),
    ("Uint16Array", "i16", 2),
    ("Int32Array", "i32", 4),
    ("Uint32Array", "i32", 4),
];
const KINDS: [(&str, &str, u32); 8] = [
    NUMBER_KINDS[0],
    NUMBER_KINDS[1],
    NUMBER_KINDS[2],
    NUMBER_KINDS[3],
    NUMBER_KINDS[4],
    NUMBER_KINDS[5],
    ("BigInt64Array", "i64", 8),
    ("BigUint64Array", "i64", 8),
];
const OPS: [(&str, usize, &str); 9] = [
    ("load", 0, "load atomic"),
    ("store", 1, "store atomic"),
    ("add", 1, "atomicrmw add"),
    ("sub", 1, "atomicrmw sub"),
    ("and", 1, "atomicrmw and"),
    ("or", 1, "atomicrmw or"),
    ("xor", 1, "atomicrmw xor"),
    ("exchange", 1, "atomicrmw xchg"),
    ("compareExchange", 2, "cmpxchg"),
];

fn get(id: u32) -> Expr {
    Expr::LocalGet(id)
}

fn atomics(op: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            byte_offset: 0,
            object: Box::new(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: 0,
                object: Box::new(Expr::GlobalGet(0)),
                property: "Atomics".into(),
            }),
            property: op.into(),
        }),
        args,
        type_args: vec![],
        byte_offset: 0,
        callee_text: None,
    }
}

fn bin(op: BinaryOp, l: Expr, r: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op,
        left: Box::new(l),
        right: Box::new(r),
    }
}

fn element(id: u32, index: Expr) -> Expr {
    Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(get(id)),
        index: Box::new(index),
    }
}

/// `function f(view: <kind>, key, a, b, plain: <kind>) { <body> }`.
fn compile(kind: &str, body: Vec<Stmt>) -> String {
    let param = |id, name: &str, ty| Param {
        byte_offset: 0,
        id,
        name: name.into(),
        ty,
        default: None,
        decorators: vec![],
        is_rest: false,
        optional: false,
        arguments_object: None,
    };
    let mut module = Module::new("atomics_inline_contract");
    module.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "f".into(),
        type_params: vec![],
        params: vec![
            param(VIEW, "view", Type::Named(kind.into())),
            param(KEY, "key", Type::Any),
            param(A, "a", Type::Any),
            param(B, "b", Type::Any),
            param(PLAIN, "plain", Type::Named(kind.into())),
        ],
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    let options = crate::CompileOptions {
        emit_ir_only: true,
        ..Default::default()
    };
    String::from_utf8(crate::compile_module(&module, options).unwrap()).unwrap()
}

fn one(kind: &str, op: &str, operands: usize) -> String {
    let args = [VIEW, KEY, A, B][..2 + operands].iter().map(|id| get(*id));
    compile(
        kind,
        vec![Stmt::Return(Some(atomics(op, args.collect())), 0)],
    )
}

/// `let sum = 0; for (let i = 0; i < 100; i++) sum = <value>; return sum`.
fn summed(kind: &str, value: Expr) -> String {
    let let_ = |id, name: &str| Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.into(),
        ty: Type::Number,
        mutable: true,
        init: Some(Expr::Integer(0)),
    };
    compile(
        kind,
        vec![
            let_(SUM, "sum"),
            Stmt::For {
                init: Some(Box::new(let_(I, "i"))),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(get(I)),
                    right: Box::new(Expr::Integer(100)),
                }),
                update: Some(Expr::Update {
                    id: I,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                body: vec![Stmt::Expr(Expr::LocalSet(SUM, Box::new(value)))],
            },
            Stmt::Return(Some(get(SUM)), 0),
        ],
    )
}

fn masked() -> Expr {
    bin(BinaryOp::BitAnd, get(I), Expr::Integer(63))
}

fn load_masked() -> Expr {
    atomics("load", vec![get(VIEW), masked()])
}

/// The block labelled `prefix...` of `ir`.
fn block<'a>(ir: &'a str, prefix: &str) -> &'a str {
    let start = ir
        .find(&format!("\n{prefix}"))
        .unwrap_or_else(|| panic!("no {prefix} block:\n{ir}"));
    let body = &ir[start + 1..];
    let end = body.find("\n\n").unwrap_or(body.len());
    &body[..end]
}

/// The one line of `text` that holds a `seq_cst` element instruction.
fn seq_cst(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .filter(|l| l.contains(" seq_cst"))
        .collect()
}

#[test]
fn every_operation_and_width_is_one_seq_cst_instruction_behind_the_checks() {
    for (kind, ty, align) in KINDS {
        for (op, operands, instruction) in OPS {
            let ir = one(kind, op, operands);
            let fast = block(&ir, "atomics.inline.");
            let lines = seq_cst(fast);
            assert_eq!(lines.len(), 1, "{kind} {op}: one access:\n{fast}");
            let line = lines[0];
            assert!(line.contains(instruction), "{kind} {op}: {line}");
            assert!(
                line.contains(&format!("{ty} ")) || line.contains(&format!("{ty},")),
                "{kind} {op}: {line}"
            );
            assert!(
                line.contains(&format!("align {align}")),
                "{kind} {op}: natural alignment: {line}"
            );
            if op == "compareExchange" {
                assert!(line.contains("seq_cst seq_cst"), "{line}");
                assert!(fast.contains("extractvalue"), "{fast}");
            }
            // Bounds, integral index, and above one byte the address.
            let before = &ir[..ir.find("\natomics.inline.").unwrap()];
            assert!(before.contains("icmp ult i32"), "{kind} {op}: bounds");
            assert!(before.contains("fcmp oeq double"), "{kind} {op}: index");
            if align > 1 {
                let low = format!(", {}", align - 1);
                assert!(
                    before
                        .lines()
                        .any(|l| l.contains("and i64") && l.ends_with(&low)),
                    "{kind} {op}: alignment test"
                );
            }
            // Every operand is admitted before the access: a Number below
            // 2^63 in magnitude, or a BigInt.
            let tests = if ty == "i64" {
                before
                    .lines()
                    .filter(|l| {
                        l.contains("icmp eq i64") && l.ends_with(crate::nanbox::BIGINT_TAG_I64)
                    })
                    .count()
            } else {
                before.lines().filter(|l| l.ends_with(", 1086")).count()
            };
            assert_eq!(tests, operands, "{kind} {op}: operand tests");
            // Every miss keeps the runtime entry.
            let slow = block(&ir, "atomics.slow.");
            let entry = match op {
                "compareExchange" => "@js_atomics_compare_exchange".to_string(),
                _ => format!("@js_atomics_{op}"),
            };
            assert!(slow.contains(&entry), "{kind} {op}: {slow}");
        }
    }
}

/// ValidateIntegerTypedArray rejects the clamped and float kinds, so those
/// declarations keep the runtime call, which throws the TypeError.
#[test]
fn kinds_atomics_rejects_have_no_inline_arm() {
    for kind in [
        "Uint8ClampedArray",
        "Float32Array",
        "Float64Array",
        "DataView",
    ] {
        let ir = one(kind, "add", 1);
        assert!(!ir.contains("\natomics.inline."), "{kind}");
        assert!(ir.contains("@js_atomics_add"), "{kind}");
    }
}

#[test]
fn the_off_switch_keeps_every_operation_on_the_runtime() {
    // SAFETY: each test runs in its own process (`panic-abort-tests`).
    unsafe { std::env::set_var("PERRY_ATOMICS_INLINE", "0") };
    for (op, operands, _) in OPS {
        let ir = one("Int32Array", op, operands);
        assert!(!ir.contains("\natomics.inline."), "{op}:\n{ir}");
        assert!(ir.contains("@js_atomics_"), "{op}");
    }
    let ir = summed("Uint32Array", bin(BinaryOp::Add, get(SUM), load_masked()));
    assert!(!ir.contains("\nindexed.owner.fast."), "no region:\n{ir}");
}

/// `sum = sum + Atomics.load(view, i & 63)`: the region proves the receiver
/// and the window once, and its loop is the `seq_cst` load. Atomic lanes are
/// the same instruction for shared and private storage: one copy.
#[test]
fn a_loop_of_atomic_loads_is_one_region_copy() {
    for (kind, ty, align) in NUMBER_KINDS {
        let ir = summed(kind, bin(BinaryOp::Add, get(SUM), load_masked()));
        let fast = block(&ir, "indexed.owner.fast.");
        let want = format!("load atomic {ty}, ptr ");
        assert!(fast.contains(&want), "{kind}:\n{fast}");
        assert!(fast.contains(&format!("seq_cst, align {align}")), "{fast}");
        assert!(!fast.contains("call "), "{kind}: call-free:\n{fast}");
        assert!(!ir.contains("\nindexed.owner.shared."), "{kind}: one copy");
    }
    // The BigInt kinds return BigInts: not a numeric region.
    let ir = summed("BigInt64Array", load_masked());
    assert!(!ir.contains("\nindexed.owner.fast."));
}

/// `sum + Atomics.load(view, i & 63) + plain[i & 63]`: the plain read may
/// meet shared storage, so the loop has a second copy whose plain lanes are
/// `unordered`; the atomic lane is `seq_cst` in both.
#[test]
fn an_atomic_load_keeps_its_order_in_both_region_copies() {
    let value = bin(
        BinaryOp::Add,
        bin(BinaryOp::Add, get(SUM), load_masked()),
        element(PLAIN, masked()),
    );
    let ir = summed("Uint32Array", value);
    let fast = block(&ir, "indexed.owner.fast.");
    let shared = block(&ir, "indexed.owner.shared.");
    for copy in [fast, shared] {
        assert_eq!(seq_cst(copy).len(), 1, "{copy}");
    }
    let count = |text: &str, what: &str| text.matches(what).count();
    assert_eq!(count(fast, " unordered"), 0, "{fast}");
    assert_eq!(count(shared, " unordered, align 4"), 1, "{shared}");
}

#[test]
fn the_region_off_switch_keeps_atomic_loads_out_of_the_region() {
    // SAFETY: each test runs in its own process (`panic-abort-tests`).
    unsafe { std::env::set_var("PERRY_ATOMICS_REGION", "0") };
    let ir = summed("Uint32Array", bin(BinaryOp::Add, get(SUM), load_masked()));
    assert!(!ir.contains("\nindexed.owner.fast."), "{ir}");
    assert!(ir.contains("\natomics.inline."), "the per-call arm stays");
}

/// `sum = sum ^ Atomics.load(view, key)`: the lane is the ToInt32 operand, no
/// trip through a double; the runtime arm coerces its value, and throws for
/// the BigInt a mis-declared receiver returns.
fn xor_loop() -> String {
    let load = atomics("load", vec![get(VIEW), get(KEY)]);
    summed("Int32Array", bin(BinaryOp::BitXor, get(SUM), load))
}

#[test]
fn an_atomic_load_is_a_32_bit_leaf_of_a_toint32_operator() {
    let ir = xor_loop();
    let fast = block(&ir, "atomics.inline.");
    assert!(!fast.contains("sitofp"), "{fast}");
    let done = block(&ir, "atomics.done.");
    assert!(done.contains("phi i32"), "{done}");
}

#[test]
fn the_i32_leaf_off_switch_returns_the_number() {
    // SAFETY: each test runs in its own process (`panic-abort-tests`).
    unsafe { std::env::set_var("PERRY_ATOMICS_I32", "0") };
    let ir = xor_loop();
    assert!(block(&ir, "atomics.done.").contains("phi double"), "{ir}");
}
