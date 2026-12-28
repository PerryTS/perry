//! Proof installation must dominate call lowering; special owners use runtime reads.
use crate::{CompileOptions, compile_module};
use perry_hir::{CompareOp, Expr, Function, Module, Param, Stmt, UpdateOp, types::Type};

fn param(id: u32, ty: Type) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: format!("p{id}"),
        ty,
        default: None,
        decorators: vec![],
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

fn function(body: Vec<Stmt>, params: Vec<Param>) -> Function {
    Function {
        byte_offset: 0,
        id: 1,
        name: "witness".into(),
        type_params: vec![],
        params,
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
    }
}

fn ir(module: Module) -> String {
    String::from_utf8(
        compile_module(
            &module,
            CompileOptions {
                emit_ir_only: true,
                ..Default::default()
            },
        )
        .unwrap(),
    )
    .unwrap()
}

fn call_callback() -> Stmt {
    Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::LocalGet(2)),
        args: vec![],
        type_args: vec![],
        byte_offset: 0,
        callee_text: None,
    })
}

fn loop_body(body: Vec<Stmt>) -> Stmt {
    Stmt::For {
        init: None,
        condition: Some(Expr::Compare {
            byte_offset: 0,
            op: CompareOp::Lt,
            left: Box::new(Expr::LocalGet(3)),
            right: Box::new(Expr::Integer(4)),
        }),
        update: Some(Expr::Update {
            id: 3,
            op: UpdateOp::Increment,
            prefix: false,
        }),
        body,
    }
}

#[test]
fn unregistered_writes_and_intrinsics_resolve_per_access() {
    crate::temp_root_coverage::under_both_lowerings(|mode| {
        for intrinsic in [false, true] {
            for local in [false, true] {
                let access = if intrinsic {
                    Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::PropertyGet {
                            byte_end: 0,
                            object: Box::new(Expr::LocalGet(1)),
                            property: "readUInt32LE".into(),
                            byte_offset: 0,
                        }),
                        args: vec![Expr::Integer(0)],
                        type_args: vec![],
                        byte_offset: 0,
                        callee_text: None,
                    }
                } else {
                    Expr::Uint8ArraySet {
                        element_offset: 0,
                        array: Box::new(Expr::LocalGet(1)),
                        index: Box::new(Expr::Integer(0)),
                        value: Box::new(Expr::Integer(19)),
                    }
                };
                let class = if intrinsic { "Buffer" } else { "Uint8Array" };
                let mut body = vec![];
                if local {
                    body.push(Stmt::Let {
                        lexical: false,
                        byte_offset: 0,
                        id: 1,
                        name: "view".into(),
                        ty: Type::Named(class.into()),
                        mutable: false,
                        init: Some(if intrinsic {
                            Expr::BufferFromArrayBuffer {
                                data: Box::new(Expr::LocalGet(4)),
                                byte_offset: Box::new(Expr::Integer(16)),
                                length: None,
                            }
                        } else {
                            Expr::TypedArrayNew {
                                kind: perry_hir::TYPED_ARRAY_KIND_UINT8,
                                arg: Some(Box::new(Expr::LocalGet(4))),
                            }
                        }),
                    });
                }
                body.extend([call_callback(), Stmt::Expr(access)]);
                let mut params = vec![param(2, Type::Any), param(3, Type::Number)];
                params.push(if local {
                    param(4, Type::Named("ArrayBuffer".into()))
                } else {
                    param(1, Type::Named(class.into()))
                });
                let mut module = Module::new("unregistered.ts");
                module.functions.push(function(body, params));
                let text = ir(module);
                let arm = if intrinsic {
                    text.contains("bytes.numeric.load")
                        || (local
                            && (text.contains("call double @js_method_site_miss")
                                || text.contains("load i32, ptr ")))
                } else {
                    text.contains("u8c.set.store")
                };
                assert!(
                    arm,
                    "{mode}/{intrinsic}/{local}: access arm must be exercised: {text}"
                );
                if intrinsic && !local {
                    // The existing Buffer parameter pre-pass registers before
                    // calls even without indexed reads. Preserve that safe proof.
                    let marker = text
                        .lines()
                        .find(|l| l.contains("; bytes.hoist.roots "))
                        .unwrap();
                    let state = marker
                        .split("state=")
                        .nth(1)
                        .unwrap()
                        .split_whitespace()
                        .next()
                        .unwrap();
                    let dirty = format!("store i8 0, ptr %{state}");
                    let lines: Vec<_> = text.lines().map(str::trim).collect();
                    assert!(
                        lines.iter().enumerate().any(|(i, line)| {
                            (line.contains("call double %")
                                || line.contains("call double @js_closure_call0"))
                                && lines[..i]
                                    .iter()
                                    .rev()
                                    .take_while(|l| l.starts_with("store i8 0, ptr "))
                                    .any(|l| *l == dirty)
                        }),
                        "pre-registered Buffer proof must be dirtied before callback"
                    );
                } else {
                    assert!(
                        !text.contains("; bytes.hoist.roots "),
                        "{mode}/{intrinsic}/{local}: unregistered accesses must resolve per access"
                    );
                    assert!(!text.contains("bytes.access.ready"));
                }
            }
        }
    });
}

#[test]
fn loop_writes_register_before_local_initializers_and_callbacks() {
    crate::temp_root_coverage::under_both_lowerings(|mode| {
        for local in [false, true] {
            let write = Stmt::Expr(Expr::Uint8ArraySet {
                element_offset: 0,
                array: Box::new(Expr::LocalGet(1)),
                index: Box::new(Expr::Integer(0)),
                value: Box::new(Expr::Integer(19)),
            });
            let mut loop_stmts = vec![];
            if local {
                loop_stmts.push(Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 1,
                    name: "view".into(),
                    ty: Type::Named("Uint8Array".into()),
                    mutable: false,
                    init: Some(Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::LocalGet(2)),
                        args: vec![],
                        type_args: vec![],
                        byte_offset: 0,
                        callee_text: None,
                    }),
                });
            }
            loop_stmts.extend([call_callback(), write]);
            let mut params = vec![param(2, Type::Any), param(3, Type::Number)];
            if !local {
                params.push(param(1, Type::Named("Uint8Array".into())));
            }
            let mut module = Module::new("registered_writes.ts");
            module
                .functions
                .push(function(vec![loop_body(loop_stmts)], params));
            let text = ir(module);
            let marker = text
                .lines()
                .find(|l| l.contains("; bytes.hoist.roots "))
                .unwrap_or_else(|| {
                    panic!("{mode}/{local}: loop writes must register in the pre-pass")
                });
            let state = marker
                .split("state=")
                .nth(1)
                .unwrap()
                .split_whitespace()
                .next()
                .unwrap();
            let dirty = format!("store i8 0, ptr %{state}");
            let lines: Vec<_> = text.lines().map(str::trim).collect();
            let callbacks: Vec<_> = lines
                .iter()
                .enumerate()
                .filter(|(_, l)| {
                    l.contains("call double %") || l.contains("call double @js_closure_call0")
                })
                .collect();
            assert!(!callbacks.is_empty(), "callback lowering must be exercised");
            for (i, _) in callbacks {
                assert!(
                    lines[..i]
                        .iter()
                        .rev()
                        .take_while(|l| l.starts_with("store i8 0, ptr "))
                        .any(|l| *l == dirty),
                    "{mode}/{local}: proof must be registered before every callback, including the initializer"
                );
            }
            assert!(text.contains("bytes.access.ready"));
        }
    });
}

// Follow the owner-brand rejection into the admission branch. Checking only
// the comparisons would stay green if the result stopped guarding the load.
/// `shared_refused`: the owner test refuses SharedArrayBuffer owners as well
/// as native arenas (`PERRY_SAB_VIEWS=0`); otherwise native arenas alone.
fn assert_special_owner_misses(text: &str, shared_refused: bool) {
    // Labels are unique per function only: look at the reader alone.
    let start = text
        .find("\ndefine double @perry_fn_special_owner_ts__read_special(")
        .expect("the reader");
    let text = &text[start..];
    let text = &text[..text.find("\n}").expect("the reader's end")];
    let lines: Vec<_> = text.lines().map(str::trim).collect();
    let result = |line: &str| line.split(" = ").next().unwrap().to_string();
    let owner_test = |brand: &str| {
        lines
            .iter()
            .find(|line| line.contains(" = icmp eq i64 ") && line.ends_with(&format!(", {brand}")))
    };
    let tested = |line: &str| line.split("icmp eq i64 ").nth(1).unwrap().to_string();
    let arena = owner_test("18").expect("native owner test");
    let special = if shared_refused {
        let shared = owner_test("15").expect("shared owner test");
        assert_eq!(
            tested(shared).split(',').next(),
            tested(arena).split(',').next()
        );
        lines
            .iter()
            .find(|line| line.ends_with(&format!("or i1 {}, {}", result(shared), result(arena))))
            .expect("special owner union")
    } else {
        arena
    };
    let regular = lines
        .iter()
        .find(|line| line.ends_with(&format!("icmp eq i1 {}, false", result(special))))
        .expect("regular owner test");
    let admitted = lines
        .iter()
        .find(|line| {
            line.contains(" = and i1 ") && line.ends_with(&format!(", {}", result(regular)))
        })
        .expect("special owners must guard admission");
    // The runtime arm can re-enter JS, so the body's stack check may sit in
    // front of it (`stack_guard::move_check_to_call_sites`), and a refused
    // owner first meets the other-kind dispatch, whose arms are both runtime
    // calls: follow those blocks to an arm.
    let reaches_slow = |label: &str| {
        let mut work = vec![label.to_string()];
        let mut seen = std::collections::HashSet::new();
        while let Some(l) = work.pop() {
            if l.starts_with("ta.read.slow") || l.starts_with("ta.read.any_kind") {
                return true;
            }
            let routing = ["stack_guard.", "ta.read.other_kind", "bytes.any."];
            if !routing.iter().any(|p| l.starts_with(p)) || !seen.insert(l.clone()) {
                continue;
            }
            let start = format!("{l}:");
            let body = lines
                .iter()
                .skip_while(|line| **line != start)
                .skip(1)
                .take_while(|line| !line.ends_with(':'));
            for line in body {
                for part in line.split("label %").skip(1) {
                    work.push(part.split([',', ' ']).next().unwrap().to_string());
                }
            }
        }
        false
    };
    assert!(
        lines.iter().any(|line| {
            line.starts_with(&format!("br i1 {},", result(admitted)))
                && line
                    .split("label %")
                    .skip(1)
                    .any(|part| reaches_slow(part.split([',', ' ']).next().unwrap()))
        }),
        "special owner must reach runtime arm: {text}"
    );
    assert!(text.contains("call double @js_dyn_index_get"));
}

#[test]
fn shared_and_native_byte_views_take_the_runtime_arm() {
    check_special_owner_readers(false);
}

/// Negative control: with `PERRY_SAB_VIEWS=0` the owner test refuses shared
/// owners too, and no byte is read `unordered`.
#[test]
fn sab_views_off_switch_refuses_shared_byte_views() {
    // SAFETY: each test runs in its own process (`panic-abort-tests`).
    unsafe { std::env::set_var("PERRY_SAB_VIEWS", "0") };
    check_special_owner_readers(true);
}

/// A reader that may meet a SharedArrayBuffer view reads its bytes
/// `unordered` (R-SAB-VIEW); a native arena always takes the runtime arm.
fn check_special_owner_readers(shared_refused: bool) {
    crate::temp_root_coverage::under_both_lowerings(|_| {
        for storage in ["sab-u8", "sab-buffer", "native"] {
            let native = storage == "native";
            let buffer = storage == "sab-buffer";
            let mut module = Module::new("special_owner.ts");
            let owner = if native {
                Expr::NativeArenaAlloc(Box::new(Expr::Integer(64)))
            } else {
                Expr::New {
                    byte_end: 0,
                    class_name: "SharedArrayBuffer".into(),
                    args: vec![Expr::Integer(64)],
                    type_args: vec![],
                    byte_offset: 0,
                    cap_args_appended: 0,
                }
            };
            let view = if native {
                Expr::NativeArenaView {
                    owner: Box::new(Expr::LocalGet(4)),
                    kind: perry_hir::TYPED_ARRAY_KIND_UINT8,
                    byte_offset: Box::new(Expr::Integer(16)),
                    length: Box::new(Expr::Integer(16)),
                }
            } else if buffer {
                Expr::BufferFromArrayBuffer {
                    data: Box::new(Expr::LocalGet(4)),
                    byte_offset: Box::new(Expr::Integer(16)),
                    length: None,
                }
            } else {
                Expr::TypedArrayNew {
                    kind: perry_hir::TYPED_ARRAY_KIND_UINT8,
                    arg: Some(Box::new(Expr::LocalGet(4))),
                }
            };
            module.functions.push(function(
                vec![
                    Stmt::Let {
                        lexical: false,
                        byte_offset: 0,
                        id: 4,
                        name: "owner".into(),
                        ty: Type::Any,
                        mutable: false,
                        init: Some(owner),
                    },
                    Stmt::Let {
                        lexical: false,
                        byte_offset: 0,
                        id: 1,
                        name: "view".into(),
                        ty: Type::Named(if buffer { "Buffer" } else { "Uint8Array" }.into()),
                        mutable: false,
                        init: Some(view),
                    },
                    Stmt::Return(
                        Some(Expr::Call {
                            byte_end: 0,
                            callee: Box::new(Expr::FuncRef(2)),
                            args: vec![Expr::LocalGet(1), Expr::LocalGet(3)],
                            type_args: vec![],
                            byte_offset: 0,
                            callee_text: None,
                        }),
                        0,
                    ),
                ],
                vec![param(3, Type::Any)],
            ));
            // Pass the constructed view to an ordinary byte reader. It has no
            // tracked construction descriptor and exercises the plain resolver.
            let mut reader = function(
                vec![Stmt::Return(
                    Some(Expr::IndexGet {
                        element_offset: 0,
                        byte_offset: 0,
                        byte_end: 0,
                        object: Box::new(Expr::LocalGet(1)),
                        index: Box::new(Expr::LocalGet(3)),
                    }),
                    0,
                )],
                vec![
                    param(
                        1,
                        Type::Named(if buffer { "Buffer" } else { "Uint8Array" }.into()),
                    ),
                    param(3, Type::Any),
                ],
            );
            reader.id = 2;
            reader.name = "read_special".into();
            module.functions.push(reader);
            let text = ir(module);
            assert!(
                text.lines()
                    .any(|line| !line.trim_start().starts_with("declare")
                        && line.contains(if native {
                            "@js_native_arena_view"
                        } else {
                            "@js_shared_array_buffer_new"
                        })),
                "actual {storage} construction must be exercised: {text}"
            );
            assert_special_owner_misses(&text, shared_refused);
            let unordered = text
                .lines()
                .any(|l| l.contains("load atomic i8, ptr") && l.contains(" unordered, align 1"));
            assert_eq!(unordered, !shared_refused, "{storage}: {text}");
        }
    });
}

#[test]
fn reassigned_module_table_cannot_get_a_fixed_receiver() {
    let mut module = Module::new("reassigned.ts");
    module.init.push(Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: 1,
        name: "table".into(),
        ty: Type::Named("Uint8Array".into()),
        mutable: true,
        init: Some(Expr::Uint8ArrayNew(Some(Box::new(Expr::Integer(8))))),
    });
    module.functions.push(function(
        vec![loop_body(vec![
            call_callback(),
            Stmt::Expr(Expr::IndexGet {
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
                object: Box::new(Expr::LocalGet(1)),
                index: Box::new(Expr::LocalGet(3)),
            }),
        ])],
        vec![param(2, Type::Any), param(3, Type::Number)],
    ));
    let mut replace = function(
        vec![Stmt::Expr(Expr::LocalSet(
            1,
            Box::new(Expr::Uint8ArrayNew(Some(Box::new(Expr::Integer(16))))),
        ))],
        vec![],
    );
    replace.id = 2;
    replace.name = "replace".into();
    module.functions.push(replace);
    let text = ir(module);
    assert!(
        !text.contains("; bytes.hoist.roots "),
        "reassigned table must re-resolve"
    );
}

#[test]
fn lazy_shared_and_reassigned_negative_controls_turn_red() {
    for (sabotage, witness, message) in [
        (
            "lazy_install",
            "unregistered_writes_and_intrinsics_resolve_per_access",
            "unregistered accesses",
        ),
        (
            "shared_admit",
            "shared_and_native_byte_views_take_the_runtime_arm",
            "special owners must guard admission",
        ),
        (
            "reassigned_admit",
            "reassigned_module_table_cannot_get_a_fixed_receiver",
            "reassigned table must re-resolve",
        ),
    ] {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                &format!("expr::byte_prepass_tests::{witness}"),
                "--nocapture",
            ])
            .env("PERRY_B4_SABOTAGE", sabotage)
            .output()
            .unwrap();
        let output = format!(
            "{}{}",
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr)
        );
        assert!(output.contains("running 1 test"));
        assert!(
            !child.status.success() && output.contains(message),
            "{sabotage}: wrong failure: {output}"
        );
    }
}

#[path = "byte_proof_call_edge_tests.rs"]
mod call_edge;
