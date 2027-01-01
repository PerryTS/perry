//! #7837 — a declared `string` is not a proof that the value is a string, so
//! it may not pick the `+` OPERATOR.
//!
//! `is_definitely_string_expr`'s `LocalGet` arm trusts `let s: string`, and
//! Perry does not enforce annotations at runtime (CLAUDE.md, Known
//! Limitations). `const s: string = (42 as any); s + 7` therefore selected the
//! one-sided concat lowering and printed `"427"` where Node prints `49`.
//!
//! The one-sided arm is the one that cannot be repaired inside the runtime:
//! codegen unboxes the string operand to a `StringHeader*` before the call, so
//! `js_string_concat_value` never sees a tag to test. The fix hands it the
//! NaN-box instead (`js_string_add_value` / `js_value_add_string`), which is
//! why these tests assert on WHICH helper is emitted.
//!
//! Every test comes in a pair: the lie must be guarded, and the neighbouring
//! shape that carries a real proof must NOT be — a fix that routed everything
//! through the dynamic helper would pass the first half and fail the second,
//! and would have cost `"item_" + i` its fused single-allocation concat.

use crate::{CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{BinaryOp, Expr, Function, Module, ModuleInitKind, Param, Stmt};

fn ir_opts() -> CompileOptions {
    CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        ..Default::default()
    }
}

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

fn probe_fn(params: Vec<Param>, body: Expr) -> Function {
    probe_fn_with_body(params, vec![Stmt::Return(Some(body), 0)])
}

fn probe_fn_with_body(params: Vec<Param>, body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params,
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: true,
        captures: Vec::new(),
        decorators: Vec::new(),
    }
}

fn module_with(function: Function) -> Module {
    Module {
        native_class_image: None,
        native_module_facts: None,
        native_mode: None,
        browser_code_type: None,
        native_script_completion_local: None,
        native_function_sources: std::collections::HashMap::new(),
        native_function_kinds: std::collections::HashMap::new(),
        byte_offset: 0,
        name: "declared_string_add.ts".to_string(),
        imports: Vec::new(),
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        type_exports: Vec::new(),
        type_augmentations: Vec::new(),
        imported_globals: Vec::new(),
        exports: Vec::new(),
        classes: Vec::new(),
        interfaces: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: vec![function],
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        init_is_strict: false,
        init: Vec::new(),
        classic_for_lexical_bindings: std::collections::HashSet::new(),
        module_lexical_ids: Default::default(),
        exported_native_instances: Vec::new(),
        exported_func_return_native_instances: Vec::new(),
        exported_objects: Vec::new(),
        exported_functions: Vec::new(),
        widgets: Vec::new(),
        tools: Vec::new(),
        uses_fetch: false,
        uses_webassembly: false,
        extern_funcs: Vec::new(),
        init_was_unrolled: false,
        has_top_level_await: false,
        async_init_function: None,
        init_kind: ModuleInitKind::Eager,
        async_step_closures: std::collections::HashSet::new(),
        closure_display_names: std::collections::HashMap::new(),
        class_display_names: std::collections::HashMap::new(),
        non_constructor_funcs: Default::default(),
        closure_source_text: std::collections::HashMap::new(),
        class_source_text: std::collections::HashMap::new(),
        async_generator_funcs: std::collections::HashSet::new(),
        local_source_spans: std::collections::HashMap::new(),
        gen_param_prologue_len: std::collections::HashMap::new(),
        class_family_syntax: None,
    }
}

fn ir(params: Vec<Param>, body: Expr) -> String {
    let module = module_with(probe_fn(params, body));
    function_ir(module)
}

fn function_ir(module: Module) -> String {
    let ir = module_ir(module);
    // An ordinary typed parameter may now produce a public guard wrapper plus
    // proof-bearing and generic clones (#8079). This suite's subject remains
    // the annotation-distrusting body, so inspect the generic clone when one
    // exists instead of letting the validated clone satisfy a negative check.
    let generic = "perry_fn_declared_string_add_ts__probe$generic";
    let public = "perry_fn_declared_string_add_ts__probe";
    let symbol = if ir.contains(&format!("@{generic}(")) {
        generic
    } else {
        public
    };
    let marker = format!("@{symbol}(");
    let start = ir
        .match_indices("define ")
        .find_map(|(index, _)| {
            let line_end = ir[index..].find('\n').map(|offset| index + offset)?;
            ir[index..line_end].contains(&marker).then_some(index)
        })
        .expect("probe body");
    let end = ir[start..]
        .find("\n}\n")
        .map(|offset| start + offset + 3)
        .unwrap_or(ir.len());
    ir[start..end].to_string()
}

fn module_ir(module: Module) -> String {
    String::from_utf8(compile_module(&module, ir_opts()).unwrap()).expect("LLVM IR is UTF-8")
}

fn add(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn str_param() -> Param {
    param(1, "s", Type::String)
}

// ---------------------------------------------------------------- one-sided

#[test]
fn declared_string_on_the_left_is_guarded() {
    // `function probe(s: string) { return s + 7; }`
    let ir = ir(vec![str_param()], add(Expr::LocalGet(1), Expr::Number(7.0)));
    assert!(
        ir.contains("call double @js_string_add_value("),
        "a declared-only `string` operand must hand the NaN-box to the \
         tag-dispatching helper, or `s + 7` on a slot holding 42 prints \
         \"427\" instead of 49:\n{ir}"
    );
    assert!(
        !ir.contains("call i64 @js_string_concat_value("),
        "...and must NOT also emit the pre-unboxed fused concat, whose \
         `StringHeader*` argument is exactly what loses the tag:\n{ir}"
    );
}

#[test]
fn declared_string_on_the_right_is_guarded() {
    // `function probe(s: string) { return 7 + s; }`
    let ir = ir(vec![str_param()], add(Expr::Number(7.0), Expr::LocalGet(1)));
    assert!(
        ir.contains("call double @js_value_add_string("),
        "the mirrored operand order needs the mirrored guard:\n{ir}"
    );
    assert!(
        !ir.contains("call i64 @js_value_concat_string("),
        "the pre-unboxed fused concat must not survive alongside it:\n{ir}"
    );
}

#[test]
fn a_string_literal_operand_keeps_the_fused_concat() {
    // `function probe(n: number) { return "item_" + n; }` — the hot
    // `"prefix" + i` shape. A literal IS a proof about the bits, so `+` is
    // concat whatever `n` holds and there is nothing to test at runtime.
    let ir = ir(
        vec![param(1, "n", Type::Number)],
        add(Expr::String("item_".to_string()), Expr::LocalGet(1)),
    );
    assert!(
        ir.contains("call double @js_string_concat_value_box(")
            || ir.contains("call double @js_string_concat_lit_value_box("),
        "a proven string must keep the fused concat (the `_box` twin, which \
         returns SSO for short results) — the guard is for claims, not for \
         proofs:\n{ir}"
    );
    assert!(
        !ir.contains("call double @js_string_add_value("),
        "and must pay no tag test at all:\n{ir}"
    );
}

#[test]
fn a_coerced_operand_keeps_the_fused_concat() {
    // `String(x) + n` — `String(x)` always produces a string (heap, or SSO
    // for a short number since #10762), so this is a proof exactly like a
    // literal.
    let ir = ir(
        vec![param(1, "n", Type::Number)],
        add(
            Expr::StringCoerce(Box::new(Expr::LocalGet(1))),
            Expr::LocalGet(1),
        ),
    );
    assert!(
        ir.contains("call double @js_string_concat_value_box(")
            && !ir.contains("call double @js_string_add_value("),
        "`String(x)` constructs a string; it is not an annotation:\n{ir}"
    );
}

#[test]
fn a_string_method_on_a_proven_receiver_keeps_the_fused_concat() {
    // `"ab".toUpperCase() + n`. The method-name arm is a proof only because
    // the RECEIVER is one — see the next test for why that matters.
    let ir = ir(
        vec![param(1, "n", Type::Number)],
        add(
            Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    object: Box::new(Expr::String("ab".to_string())),
                    property: "toUpperCase".to_string(),
                    byte_offset: 0,
                }),
                args: Vec::new(),
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            },
            Expr::LocalGet(1),
        ),
    );
    assert!(
        !ir.contains("call double @js_string_add_value("),
        "a string method on a string literal returns a string:\n{ir}"
    );
}

#[test]
fn a_string_method_name_on_an_unproven_receiver_is_guarded() {
    // `is_definitely_string_expr` matches `.slice(…)` on the METHOD NAME with
    // no look at the receiver, so `arr.slice(0) + 7` claimed a string and
    // printed "" — the array operand was decoded as an empty string. The name
    // is a guess about the receiver's type, which is the same kind of evidence
    // as an annotation.
    let ir = ir(
        vec![param(1, "a", Type::Any)],
        add(
            Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    object: Box::new(Expr::LocalGet(1)),
                    property: "slice".to_string(),
                    byte_offset: 0,
                }),
                args: vec![Expr::Number(0.0)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            },
            Expr::Number(7.0),
        ),
    );
    assert!(
        ir.contains("call double @js_string_add_value("),
        "`Array.prototype.slice` returns an array; the name proves nothing \
         about the receiver:\n{ir}"
    );
}

// -------------------------------------------------------------- chain fold

/// The N-way fold's runtime entry: the generic chain, or the literal-operand
/// entry that carries literals as constant data (JST slice 3).
fn has_nway_fold(ir: &str) -> bool {
    ir.contains("call i64 @js_string_concat_chain(")
        || ir.contains("call i64 @js_string_concat_parts")
}

#[test]
fn a_chain_whose_head_pair_is_all_declared_does_not_fold() {
    // `s + t + "x"`. `js_string_concat_chain` formats EVERY part as a string,
    // so it reproduces the source tree only when `s + t` really concatenates.
    // With both holding numbers Node answers "141x"; the fold answers
    // "4299x".
    let ir = ir(
        vec![str_param(), param(2, "t", Type::String)],
        add(
            add(Expr::LocalGet(1), Expr::LocalGet(2)),
            Expr::String("x".to_string()),
        ),
    );
    assert!(
        !ir.contains("call i64 @js_string_concat_chain(")
            && !ir.contains("call i64 @js_string_concat_parts"),
        "the head pair carries no proof, so the N-way fold is unsound \
         here:\n{ir}"
    );
}

#[test]
fn a_chain_led_by_a_literal_still_folds() {
    // `"x" + s + t`. The first node concatenates whatever `s` holds, so its
    // result is a string and every later `+` concatenates too — the fold is
    // exact, and this is the CSV / log-line shape it exists for.
    let ir = ir(
        vec![str_param(), param(2, "t", Type::String)],
        add(
            add(Expr::String("x".to_string()), Expr::LocalGet(1)),
            Expr::LocalGet(2),
        ),
    );
    assert!(
        has_nway_fold(&ir),
        "a proven string in the head pair keeps the N-way fold:\n{ir}"
    );
}

#[test]
fn a_chain_whose_second_part_is_proven_still_folds() {
    // `s + "," + t` — the proof may sit on either side of the first node.
    let ir = ir(
        vec![str_param(), param(2, "t", Type::String)],
        add(
            add(Expr::LocalGet(1), Expr::String(",".to_string())),
            Expr::LocalGet(2),
        ),
    );
    assert!(
        has_nway_fold(&ir),
        "`s + \",\" + t` concatenates at every node whatever `s` holds:\n{ir}"
    );
}

#[test]
fn a_self_append_chain_fuses_the_accumulator_and_suffix() {
    // `s = s + "[" + name + "]"` is the #8394 accumulator shape. Folding
    // all four parts into `js_string_concat_chain` copies the growing `s`
    // prefix on every iteration. Building a three-part suffix first still
    // creates short-lived garbage; the append-chain lowering must hand all
    // four parts to one helper whose unique-owner path grows geometrically.
    let value = add(
        add(
            add(Expr::LocalGet(1), Expr::String("[".to_string())),
            Expr::LocalGet(2),
        ),
        Expr::String("]".to_string()),
    );
    let module = module_with(probe_fn_with_body(
        vec![str_param(), param(2, "name", Type::String)],
        vec![
            Stmt::While {
                condition: Expr::Bool(false),
                body: vec![Stmt::Expr(Expr::LocalSet(1, Box::new(value)))],
            },
            Stmt::Return(Some(Expr::LocalGet(1)), 0),
        ],
    ));
    let ir = function_ir(module);

    assert!(
        ir.contains("call i64 @js_string_append_chain("),
        "the growing prefix must reach the amortized append path:\n{ir}"
    );
    assert_eq!(
        ir.matches("call i64 @js_string_concat_chain(").count()
            + ir.matches("call i64 @js_string_concat_parts").count(),
        0,
        "the suffix must not be allocated before it is appended:\n{ir}"
    );
}

#[test]
fn a_self_append_chain_converts_each_operand_before_the_next() {
    // `s = s + "[" + a + b`: `s` and then `a` get ToPrimitive and their Symbol
    // check before `b` is lowered, and a literal gets neither.
    let value = add(
        add(
            add(Expr::LocalGet(1), Expr::String("[".to_string())),
            Expr::LocalGet(2),
        ),
        Expr::StringCoerce(Box::new(Expr::LocalGet(3))),
    );
    let module = module_with(probe_fn_with_body(
        vec![
            str_param(),
            param(2, "a", Type::Any),
            param(3, "b", Type::Any),
        ],
        vec![
            Stmt::While {
                condition: Expr::Bool(false),
                body: vec![Stmt::Expr(Expr::LocalSet(1, Box::new(value)))],
            },
            Stmt::Return(Some(Expr::LocalGet(1)), 0),
        ],
    ));
    let ir = function_ir(module);
    let mut order: Vec<(usize, &str)> = [
        "@js_to_primitive_default_for_add(",
        "@js_add_throw_if_symbol(",
        "@js_string_coerce_box(",
        "@js_string_append_chain(",
    ]
    .into_iter()
    .flat_map(|callee| ir.match_indices(callee))
    .collect();
    order.sort_unstable();
    let order: Vec<&str> = order.into_iter().map(|(_, callee)| callee).collect();
    assert_eq!(
        order,
        [
            "@js_to_primitive_default_for_add(",
            "@js_add_throw_if_symbol(",
            "@js_to_primitive_default_for_add(",
            "@js_add_throw_if_symbol(",
            "@js_string_coerce_box(",
            "@js_string_append_chain(",
        ],
        "{ir}"
    );
}

#[test]
fn string_concat_method_fuses_four_arguments_into_one_chain_call() {
    let ir = ir(
        Vec::new(),
        Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::PropertyGet {
                byte_end: 0,
                object: Box::new(Expr::String("head".to_string())),
                property: "concat".to_string(),
                byte_offset: 0,
            }),
            args: ["a", "b", "c", "d"]
                .into_iter()
                .map(|s| Expr::String(s.to_string()))
                .collect(),
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        },
    );

    assert_eq!(
        ir.matches("call i64 @js_string_concat_chain(").count(),
        1,
        "a four-argument String.concat should allocate one chain result:\n{ir}"
    );
    assert_eq!(
        ir.matches("call i64 @js_string_concat(").count(),
        0,
        "the fused String.concat must not retain pairwise concat calls:\n{ir}"
    );
}

#[test]
fn a_self_append_chain_keeps_an_opaque_numeric_head_pair_intact() {
    // `s = s + n + "x"` cannot split after `s`: when a lying string slot and
    // `n` both contain numbers, the head pair is numeric addition before the
    // trailing literal forces concatenation. `flatten_string_add_chain`
    // preserves that pair as one opaque part, so this must not select append.
    let value = add(
        add(Expr::LocalGet(1), Expr::LocalGet(2)),
        Expr::String("x".to_string()),
    );
    let module = module_with(probe_fn_with_body(
        vec![str_param(), param(2, "n", Type::Number)],
        vec![
            Stmt::While {
                condition: Expr::Bool(false),
                body: vec![Stmt::Expr(Expr::LocalSet(1, Box::new(value)))],
            },
            Stmt::Return(Some(Expr::LocalGet(1)), 0),
        ],
    ));
    let ir = function_ir(module);

    assert!(
        !ir.contains("call i64 @js_string_append_chain("),
        "an opaque numeric-capable head pair must remain in source-tree order:\n{ir}"
    );
}

#[test]
fn a_module_global_self_append_uses_the_amortized_path_and_demotes_extractions() {
    const GLOBAL: u32 = 10;
    let value = add(
        add(Expr::LocalGet(GLOBAL), Expr::String("[".to_string())),
        Expr::String("]".to_string()),
    );
    let mut module = module_with(probe_fn_with_body(
        Vec::new(),
        vec![
            Stmt::While {
                condition: Expr::Bool(false),
                body: vec![Stmt::Expr(Expr::LocalSet(GLOBAL, Box::new(value)))],
            },
            Stmt::Return(Some(Expr::LocalGet(GLOBAL)), 0),
        ],
    ));
    module.init.push(Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: GLOBAL,
        name: "module_accumulator".to_string(),
        ty: Type::String,
        mutable: true,
        init: Some(Expr::String(String::new())),
    });
    let ir = function_ir(module);

    assert!(
        ir.contains("call i64 @js_string_append_chain("),
        "a module root is binding storage and can retain the unique string owner across the fused chain:\n{ir}"
    );
    assert!(
        ir.contains("call void @js_string_addref_if_heap_string("),
        "returning the global extracts an alias and must demote it first:\n{ir}"
    );
}

#[test]
fn a_boxed_local_self_append_uses_the_amortized_path() {
    const ACC: u32 = 10;
    const READER: u32 = 11;
    let value = add(Expr::LocalGet(ACC), Expr::String("long-part".to_string()));
    let module = module_with(probe_fn_with_body(
        Vec::new(),
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: ACC,
                name: "accumulator".to_string(),
                ty: Type::String,
                mutable: true,
                init: Some(Expr::String(String::new())),
            },
            // Capturing a local that is also mutated in this scope makes the
            // source binding a shared variable box.
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: READER,
                name: "reader".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Closure {
                    type_params: Vec::new(),
                    byte_offset: 0,
                    func_id: 2,
                    params: Vec::new(),
                    return_type: Type::String,
                    body: vec![Stmt::Return(Some(Expr::LocalGet(ACC)), 0)],
                    captures: vec![ACC],
                    mutable_captures: vec![ACC],
                    captures_this: false,
                    captures_new_target: false,
                    construct_only: false,
                    enclosing_class: None,
                    is_arrow: true,
                    is_async: false,
                    is_generator: false,
                    is_strict: true,
                }),
            },
            Stmt::While {
                condition: Expr::Bool(false),
                body: vec![Stmt::Expr(Expr::LocalSet(ACC, Box::new(value)))],
            },
            Stmt::Return(Some(Expr::LocalGet(ACC)), 0),
        ],
    ));
    let ir = function_ir(module);

    assert!(
        ir.contains("call i64 @js_string_append_known_heap("),
        "a variable box must retain the accumulator owner across iterations:\n{ir}"
    );
    assert!(
        ir.contains("call i64 @js_box_get_bits(") && ir.contains("call void @js_box_set_bits("),
        "the append result must be read from and written back to the box:\n{ir}"
    );
}

#[test]
fn a_boxed_capture_self_append_uses_the_amortized_path() {
    const ACC: u32 = 10;
    const APPENDER: u32 = 11;
    let module = module_with(probe_fn_with_body(
        Vec::new(),
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: ACC,
                name: "accumulator".to_string(),
                ty: Type::String,
                mutable: true,
                init: Some(Expr::String(String::new())),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: APPENDER,
                name: "append".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Closure {
                    type_params: Vec::new(),
                    byte_offset: 0,
                    func_id: 2,
                    params: Vec::new(),
                    return_type: Type::String,
                    body: vec![
                        Stmt::While {
                            condition: Expr::Bool(false),
                            body: vec![Stmt::Expr(Expr::LocalSet(
                                ACC,
                                Box::new(add(
                                    Expr::LocalGet(ACC),
                                    Expr::String("long-part".to_string()),
                                )),
                            ))],
                        },
                        Stmt::Return(Some(Expr::LocalGet(ACC)), 0),
                    ],
                    captures: vec![ACC],
                    mutable_captures: vec![ACC],
                    captures_this: false,
                    captures_new_target: false,
                    construct_only: false,
                    enclosing_class: None,
                    is_arrow: true,
                    is_async: false,
                    is_generator: false,
                    is_strict: true,
                }),
            },
            Stmt::Return(Some(Expr::LocalGet(APPENDER)), 0),
        ],
    ));
    let ir = module_ir(module);

    assert!(
        ir.contains("call i64 @js_string_append_known_heap("),
        "a captured variable box must reach the append helper:\n{ir}"
    );
    assert!(
        ir.contains("call i64 @js_closure_get_capture_bits(")
            && ir.contains("call void @js_box_set_bits("),
        "the captured owner must be dereferenced and written through its box:\n{ir}"
    );

    // Every access of the cell reads the capture slot of the closure again, by
    // the accessor or by the one load the accessor does, and untags its word.
    let header = ir
        .lines()
        .find(|line| {
            line.starts_with("define ")
                && line.contains("@perry_closure_declared_string_add_ts__")
                && line.contains("(i64 %this_closure")
                && !line.contains('$')
        })
        .expect("the closure is defined");
    let body = ir
        .split_once(header)
        .and_then(|(_, rest)| rest.split_once("\n}"))
        .map(|(body, _)| body)
        .expect("the closure body is defined");
    let definition = |register: &str| {
        body.lines()
            .find_map(|line| {
                line.trim()
                    .split_once(" = ")
                    .filter(|(name, _)| *name == register)
            })
            .map(|(_, value)| value)
            .unwrap_or_else(|| panic!("no definition of {register}:\n{ir}"))
    };
    let untag = format!(", {}", crate::nanbox::POINTER_MASK_I64);
    let mut cells = std::collections::HashSet::new();
    for line in body.lines() {
        let Some((_, operands)) = line
            .split_once("@js_box_get_bits(i64 ")
            .or_else(|| line.split_once("@js_box_set_bits(i64 "))
        else {
            continue;
        };
        let cell = operands.split([',', ')']).next().unwrap();
        let word = definition(cell)
            .strip_prefix("and i64 ")
            .and_then(|value| value.strip_suffix(untag.as_str()))
            .expect("a boxed capture must decode its tagged cell before raw access");
        let read = definition(word);
        assert!(
            read.starts_with("call i64 @js_closure_get_capture_bits(")
                || read.strip_prefix("load i64, ptr ").is_some_and(|slot| {
                    definition(slot)
                        .strip_prefix("inttoptr i64 ")
                        .and_then(|value| value.strip_suffix(" to ptr"))
                        .is_some_and(|address| definition(address).starts_with("add i64 "))
                }),
            "the cell must come from the capture slot, not {read}:\n{ir}"
        );
        assert!(cells.insert(cell), "{cell} is used by two accesses:\n{ir}");
    }
    assert_eq!(
        cells.len(),
        3,
        "append load, store, and return must each reload the captured owner:\n{ir}"
    );
}

#[test]
fn a_module_global_numeric_capable_head_pair_does_not_select_append() {
    const GLOBAL: u32 = 10;
    let value = add(
        add(Expr::LocalGet(GLOBAL), Expr::Number(1.0)),
        Expr::String("x".to_string()),
    );
    let mut module = module_with(probe_fn_with_body(
        Vec::new(),
        vec![Stmt::While {
            condition: Expr::Bool(false),
            body: vec![Stmt::Expr(Expr::LocalSet(GLOBAL, Box::new(value)))],
        }],
    ));
    module.init.push(Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: GLOBAL,
        name: "lying_accumulator".to_string(),
        ty: Type::String,
        mutable: true,
        init: Some(Expr::Number(42.0)),
    });
    let ir = function_ir(module);

    assert!(
        !ir.contains("call i64 @js_string_append_known_heap("),
        "the newly eligible storage must not weaken the numeric-head guard:\n{ir}"
    );
}

/// `snapshot = source` over a parameter no self-append writes: the source
/// can never name a sole-owned string, and the store marks nothing (only the
/// compiled read of an append target does).
#[test]
fn an_assignment_alias_takes_no_store_mark() {
    let module = module_with(probe_fn_with_body(
        vec![str_param(), param(2, "snapshot", Type::String)],
        vec![
            Stmt::Expr(Expr::LocalSet(2, Box::new(Expr::LocalGet(1)))),
            Stmt::Return(Some(Expr::Number(0.0)), 0),
        ],
    ));
    let ir = function_ir(module);
    assert!(
        !ir.contains("call void @js_string_addref_if_heap_string("),
        "{ir}"
    );
}

// ------------------------------------------------------- untouched tiers

#[test]
fn two_numeric_operands_are_untouched() {
    // The guard must not leak into arithmetic: `a + b` on two `number`s stays
    // a bare `fadd` with no string helper anywhere near it.
    let ir = ir(
        vec![param(1, "a", Type::Number), param(2, "b", Type::Number)],
        add(Expr::LocalGet(1), Expr::LocalGet(2)),
    );
    assert!(
        !ir.contains("call double @js_string_add_value(")
            && !ir.contains("call double @js_value_add_string("),
        "numeric `+` must not acquire a string guard:\n{ir}"
    );
}

#[test]
fn loop_number_fixed_point_elides_assignment_string_alias_guard() {
    let module = module_with(probe_fn_with_body(
        vec![param(1, "again", Type::Boolean)],
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 10,
                name: "x".into(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Number(0.5)),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 11,
                name: "y".into(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Number(1.5)),
            },
            Stmt::While {
                condition: Expr::LocalGet(1),
                body: vec![
                    Stmt::Expr(Expr::LocalSet(
                        10,
                        Box::new(add(Expr::LocalGet(11), Expr::Number(0.5))),
                    )),
                    Stmt::Expr(Expr::LocalSet(11, Box::new(Expr::LocalGet(10)))),
                ],
            },
            Stmt::Return(Some(Expr::LocalGet(11)), 0),
        ],
    ));
    let ir = function_ir(module);
    assert!(ir.contains("fadd double"), "{ir}");
    assert!(
        !ir.contains("call void @js_string_addref_if_heap_string("),
        "{ir}"
    );
    assert!(!ir.contains(", 9223090561878065152"), "{ir}");
}

// -------------------------------------- JST slice 3: operand checks on live bits

/// Text of every block whose label starts with `prefix`.
fn blocks_named(ir: &str, prefix: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Option<Vec<&str>> = None;
    for line in ir.lines() {
        if let Some(label) = line.strip_suffix(':')
            && !label.starts_with(char::is_whitespace)
        {
            if let Some(done) = current.take() {
                blocks.push(done.join("\n"));
            }
            if label.starts_with(prefix) {
                current = Some(Vec::new());
            }
            continue;
        }
        if let Some(body) = current.as_mut() {
            body.push(line);
        }
    }
    if let Some(done) = current.take() {
        blocks.push(done.join("\n"));
    }
    blocks
}

fn literal_chain(middle: Expr, params: Vec<Param>) -> String {
    ir(
        params,
        add(
            add(Expr::String("item-".to_string()), middle),
            Expr::String(";".to_string()),
        ),
    )
}

#[test]
fn literal_parts_get_no_symbol_check_and_the_value_part_is_tested_inline() {
    // `"item-" + n + ";"` with a declared-only `n`: ToPrimitive and the Symbol
    // check each have exactly one site, for the one value part, and each sits
    // in a block reached only through the inline test of the live bits.
    let ir = literal_chain(Expr::LocalGet(1), vec![param(1, "n", Type::Number)]);
    assert!(ir.contains("call i64 @js_string_concat_parts"), "{ir}");
    assert_eq!(
        ir.matches("call void @js_add_throw_if_symbol(").count(),
        1,
        "only the value part can be a Symbol:\n{ir}"
    );
    assert_eq!(
        ir.matches("call double @js_to_primitive_default_for_add(")
            .count(),
        1,
        "{ir}"
    );
    let prim = blocks_named(&ir, "cat.prim.call");
    let sym = blocks_named(&ir, "cat.sym.call");
    assert_eq!(prim.len(), 1, "{ir}");
    assert_eq!(sym.len(), 1, "{ir}");
    assert!(
        prim[0].contains("@js_to_primitive_default_for_add("),
        "{}",
        prim[0]
    );
    assert!(sym[0].contains("@js_add_throw_if_symbol("), "{}", sym[0]);
    // The test is on the value's own bits: plain number, STRING_TAG, SSO tag.
    assert!(
        ir.contains("9223372036854775807"),
        "plain-number mask missing:\n{ir}"
    );
    assert!(
        ir.contains(", 32767") && ir.contains(", 32761"),
        "string/SSO tag tests missing:\n{ir}"
    );
    // Literals travel as the address of their image-resident text + lengths.
    assert_eq!(
        ir.matches(
            "ptrtoint (ptr getelementptr (i8, ptr getelementptr (i8, ptr @perry_image_literal_"
        )
        .count(),
        2,
        "both literals are passed as constant data:\n{ir}"
    );
    // The literals are still lowered in source position (pool interning order
    // is unchanged), but nothing consumes their handle loads.
    for handle in ir.lines().filter(|l| l.contains(".handle")) {
        let reg = handle.trim().split(" = ").next().unwrap();
        // Whole-register uses only: `%r7` is a prefix of `%r71`.
        let uses = ir
            .match_indices(reg)
            .filter(|(at, _)| {
                !ir[at + reg.len()..]
                    .starts_with(|c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.'))
            })
            .count();
        assert_eq!(
            uses, 1,
            "a literal's handle load must be unused ({reg}):\n{ir}"
        );
    }
}

#[test]
fn an_operand_that_cannot_be_a_symbol_carries_no_check_at_all() {
    // `"a" + n + 5 + "z"`: the integer is non-pointer by construction.
    let ir = ir(
        vec![param(1, "n", Type::Number)],
        add(
            add(
                add(Expr::String("a".to_string()), Expr::LocalGet(1)),
                Expr::Integer(5),
            ),
            Expr::String("z".to_string()),
        ),
    );
    assert!(ir.contains("call i64 @js_string_concat_parts"), "{ir}");
    assert_eq!(
        ir.matches("call void @js_add_throw_if_symbol(").count(),
        1,
        "only `n` needs the check:\n{ir}"
    );
}

#[test]
fn the_symbol_and_conversion_calls_are_never_on_the_straight_line() {
    // Sabotage guard: an unconditional call (the inline test dropped) puts the
    // call outside every `cat.*.call` block.
    let ir = literal_chain(Expr::LocalGet(1), vec![param(1, "n", Type::Any)]);
    let mut in_call_block = false;
    for line in ir.lines() {
        if let Some(label) = line.strip_suffix(':')
            && !label.starts_with(char::is_whitespace)
        {
            in_call_block = label.starts_with("cat.prim.call") || label.starts_with("cat.sym.call");
            continue;
        }
        if line.contains("@js_add_throw_if_symbol(")
            || line.contains("@js_to_primitive_default_for_add(")
        {
            if line.trim_start().starts_with("declare") {
                continue;
            }
            assert!(
                in_call_block,
                "call outside its inline-test arm: {line}\n{ir}"
            );
        }
    }
}
