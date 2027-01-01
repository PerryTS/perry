//! The integer clone of [`super::int_lane_loop`], read from the emitted IR of
//!
//! ```ts
//! function f(a: any, b: number) {
//!   let e = 7, d = 0;
//!   for (let c = 0; c < b; c++) { e ^= a.charCodeAt(c); d = 1048576 * e; e = 65535 & d; }
//!   return e;
//! }
//! ```
//!
//! `d` passes 2^32, so an ASCII string has a copy too.

use perry_hir::types::Type;
use perry_hir::{BinaryOp, CompareOp, Expr, Function, Module, Param, Stmt, UpdateOp};

use crate::{CompileOptions, compile_module};

const A: u32 = 1;
const B: u32 = 2;
const C: u32 = 3;
const D: u32 = 4;
const E: u32 = 5;
const F: u32 = 6;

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

fn number(id: u32, name: &str, value: i64) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Number,
        mutable: true,
        init: Some(Expr::Integer(value)),
    }
}

fn set(id: u32, op: BinaryOp, left: Expr, right: Expr) -> Stmt {
    Stmt::Expr(Expr::LocalSet(
        id,
        Box::new(Expr::Binary {
            byte_offset: 0,
            op,
            left: Box::new(left),
            right: Box::new(right),
        }),
    ))
}

/// `a.charCodeAt(c)`
fn char_code() -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            object: Box::new(Expr::LocalGet(A)),
            property: "charCodeAt".to_string(),
            byte_offset: 0,
            byte_end: 0,
        }),
        args: vec![Expr::LocalGet(C)],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }
}

/// `before` is run in front of the loop, whose bound is `bound`.
fn module_ir(receiver: Type, before: Vec<Stmt>, bound: Expr, charcodes: bool) -> String {
    nested_ir(receiver, before, bound, charcodes, 0)
}

/// [`module_ir`] with the loop inside `depth` loops that run `b` times.
fn nested_ir(
    receiver: Type,
    before: Vec<Stmt>,
    bound: Expr,
    charcodes: bool,
    depth: u32,
) -> String {
    let code = if charcodes {
        char_code()
    } else {
        Expr::LocalGet(C)
    };
    let hash = vec![
        set(E, BinaryOp::BitXor, Expr::LocalGet(E), code),
        set(D, BinaryOp::Mul, Expr::Integer(1 << 20), Expr::LocalGet(E)),
        set(E, BinaryOp::BitAnd, Expr::Integer(65535), Expr::LocalGet(D)),
    ];
    loop_ir(receiver, before, bound, hash, depth)
}

/// The module whose innermost loop runs `hash`.
fn loop_ir(receiver: Type, before: Vec<Stmt>, bound: Expr, hash: Vec<Stmt>, depth: u32) -> String {
    let mut body = vec![number(E, "e", 7), number(D, "d", 0)];
    body.extend(before);
    let mut module = Module::new("int_lane_loop");
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![
            Expr::String("abc".to_string()),
            // A fraction keeps the bound of the outer loops a double.
            match depth {
                0 => Expr::Integer(3),
                _ => Expr::Number(2.5),
            },
        ],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }));
    module.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "f".to_string(),
        type_params: Vec::new(),
        params: vec![param(A, "a", receiver), param(B, "b", Type::Number)],
        return_type: Type::Any,
        body: {
            body.push(Stmt::For {
                init: Some(Box::new(number(C, "c", 0))),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(C)),
                    right: Box::new(bound),
                }),
                update: Some(Expr::Update {
                    id: C,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                body: hash,
            });
            for id in F..F + depth {
                let inner = body.pop().expect("a loop");
                body.push(Stmt::For {
                    init: Some(Box::new(number(id, "r", 0))),
                    condition: Some(Expr::Compare {
                        byte_offset: 0,
                        op: CompareOp::Lt,
                        left: Box::new(Expr::LocalGet(id)),
                        right: Box::new(Expr::LocalGet(B)),
                    }),
                    update: Some(Expr::Update {
                        id,
                        op: UpdateOp::Increment,
                        prefix: false,
                    }),
                    body: vec![inner],
                });
            }
            body.push(Stmt::Return(Some(Expr::LocalGet(E)), 0));
            body
        },
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    let opts = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        ..Default::default()
    };
    let ir = compile_module(&module, opts).expect("module compiles");
    String::from_utf8(ir).expect("LLVM IR is UTF-8")
}

/// The clone's blocks for an ASCII string.
fn clone_blocks(ir: &str) -> String {
    blocks(ir, &["cond", "body"])
}

/// The blocks whose label starts with `for.int_lane.` and one of `names`.
fn blocks(ir: &str, names: &[&str]) -> String {
    let mut inside = false;
    let mut out = String::new();
    for line in ir.lines() {
        if !line.starts_with(' ') && line.contains(':') {
            inside = names
                .iter()
                .any(|name| line.starts_with(&format!("for.int_lane.{name}")));
        }
        if inside {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

#[test]
fn the_clone_is_integer_code_without_a_call() {
    let ir = module_ir(Type::Any, Vec::new(), Expr::LocalGet(B), true);
    let clone = clone_blocks(&ir);
    assert!(clone.contains("mul i64"), "premise: the clone\n{ir}");
    for unwanted in [" call ", " double", "@"] {
        assert!(
            !clone.contains(unwanted),
            "the clone holds {unwanted:?}\n{clone}"
        );
    }
    // A string that is not ASCII is read inline. The one call, for an index
    // out of order and a surrogate pair, allocates nothing.
    let unit = blocks(&ir, &["unit."]);
    let decoder = "call i64 @js_string_utf16_unit_from_place(";
    assert!(unit.contains(decoder), "{unit}");
    // The empty `asm` is the reload of the string's address from its slot.
    let calls = unit.lines().filter(|line| line.contains(" call "));
    for call in calls {
        assert!(
            call.contains(decoder) || call.contains("asm \"\""),
            "{call}\n{unit}"
        );
    }
    // The ordinary loop is still there for every other value.
    assert!(ir.contains("for.int_lane.slow"), "{ir}");
    // Its read of an unproven receiver ends in the checked entry, or in the
    // body of that entry where the prototype was tested before.
    assert!(
        ["m", "b"]
            .iter()
            .any(|kind| ir.contains(&format!("call double @js_string_{kind}_charCodeAt1("))),
        "{ir}"
    );
}

fn length_of_a() -> Expr {
    Expr::PropertyGet {
        object: Box::new(Expr::LocalGet(A)),
        property: "length".to_string(),
        byte_offset: 0,
        byte_end: 0,
    }
}

/// The ordinary loop of `e = (e + a.charCodeAt(c)) | 0` is vectorized for an
/// ASCII string. The copy is only for other strings.
#[test]
fn an_int32_loop_leaves_an_ascii_string_to_the_ordinary_loop() {
    let sum = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(Expr::LocalGet(E)),
        right: Box::new(char_code()),
    };
    let body = vec![set(E, BinaryOp::BitOr, sum, Expr::Integer(0))];
    let ir = loop_ir(Type::Any, Vec::new(), length_of_a(), body, 0);
    assert!(!blocks(&ir, &["unit."]).is_empty(), "premise: a copy\n{ir}");
    assert_eq!(clone_blocks(&ir), "", "{ir}");
    assert!(
        ir.lines().any(|line| {
            line.contains(", label %for.int_lane.slow")
                && line.contains(", label %for.int_lane.not_ascii")
        }),
        "{ir}"
    );
}

/// `a += "xyz"` in front of the loop appends in place while nothing else holds
/// the string. A read that marked it held would copy it at every append.
#[test]
fn the_entry_test_does_not_mark_the_string_held() {
    let append = set(
        A,
        BinaryOp::Add,
        Expr::LocalGet(A),
        Expr::String("xyz".to_string()),
    );
    let ir = module_ir(Type::String, vec![append], length_of_a(), true);
    assert!(ir.contains("for.int_lane.cond"), "premise: the clone\n{ir}");
    assert!(ir.contains("js_string_append"), "premise: an append\n{ir}");
    assert!(
        !ir.contains("call void @js_string_addref_if_heap_string("),
        "{ir}"
    );
}

/// A loop that only takes the length of a value of no known type gets no copy.
#[test]
fn a_length_alone_does_not_make_a_string_loop() {
    let ir = module_ir(Type::Any, Vec::new(), length_of_a(), false);
    assert!(!ir.contains("for.int_lane"), "{ir}");
}

/// The string that bounds the loop is tested before any number: a short
/// string is no heap string and leaves there.
#[test]
fn a_short_string_leaves_at_the_first_test() {
    let ir = module_ir(Type::Any, Vec::new(), length_of_a(), true);
    let mut seen = 0;
    for function in ir.split("\ndefine ") {
        let Some(clone) = function.find("\nfor.int_lane.preheader") else {
            continue;
        };
        let header = function.find("\nstrrecv.hdr").expect("the string test");
        assert!(!function[..header].contains("fptosi"), "{function}");
        assert!(
            function[clone.min(header)..].contains("fptosi"),
            "{function}"
        );
        seen += 1;
    }
    assert!(seen > 0, "premise: the clone\n{ir}");
}

/// An outer loop with an int32 counter is lowered twice; the copy that rarely
/// runs holds no clone of the loop inside.
#[test]
fn a_nested_loop_gets_one_clone() {
    let ir = nested_ir(Type::Any, Vec::new(), length_of_a(), true, 2);
    let labels = |function: &str, name: &str| {
        let lines = function.lines().filter(|line| line.starts_with(name));
        lines.count()
    };
    let mut seen = 0;
    for function in ir.split("\ndefine ") {
        if labels(function, "for.iv.slow.preheader") > 0 {
            seen += 1;
            assert_eq!(labels(function, "for.int_lane.preheader"), 1, "{function}");
        }
    }
    assert!(seen > 0, "premise: an outer loop in two copies\n{ir}");
}

/// Each read of a string that is not ASCII has its own place. In front of the
/// loop all are set to the place of its first index, which is found once.
#[test]
fn each_read_starts_where_the_loop_begins() {
    let twice = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(char_code()),
        right: Box::new(char_code()),
    };
    let body = vec![set(E, BinaryOp::BitAnd, twice, Expr::Integer(65535))];
    let ir = loop_ir(Type::Any, Vec::new(), length_of_a(), body, 0);
    let unit = blocks(&ir, &["unit."]);
    let reads = unit.matches("@js_string_utf16_unit_from_place(").count();
    assert!(reads >= 2 && reads % 2 == 0, "{reads}\n{ir}");
    let walk = blocks(&ir, &["start.walk"]);
    let walks = walk.matches("@js_string_utf16_unit_from_place(").count();
    assert_eq!(2 * walks, reads, "{ir}");
    let front = blocks(&ir, &["start.done"]);
    assert_eq!(front.matches("store i64 ").count(), 2 * reads, "{ir}");
}

/// A loop that makes no turn walks nowhere: the start is compared with what ends
/// the loop, which can be far below the length of the string.
#[test]
fn only_a_loop_that_runs_looks_for_its_start() {
    let body = vec![set(E, BinaryOp::BitAnd, char_code(), Expr::Integer(65535))];
    let ir = loop_ir(Type::Any, Vec::new(), Expr::Integer(5), body, 0);
    let mut seen = 0;
    for block in ir.split("\n\n") {
        if block.contains("label %for.int_lane.start.walk") {
            let guards = block.lines().filter(|l| l.contains("icmp slt i64 "));
            assert!(guards.clone().count() == 1, "{block}");
            assert!(guards.clone().all(|l| l.ends_with(", 5")), "{block}");
            seen += 1;
        }
    }
    assert!(seen > 0, "premise: a loop with a start to find\n{ir}");
}
