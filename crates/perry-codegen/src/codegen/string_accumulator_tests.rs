//! Untyped string accumulators (`collectors::string_accumulator_locals`).
//!
//! TypeScript's `createTextWriter` keeps its output in `var output;`, assigns
//! it `""` in `reset()`, and grows it with `output += s` from sibling
//! closures. The binding's declared type is `any`, so before this the
//! declared-`string` gate never selected the in-place append and every
//! `output += s` copied the whole accumulator: on a three-transpile tsc
//! workload that was 6.5 GB of born-tenured large strings and 236 of its 237
//! full collections.
//!
//! The tests come in pairs: an untyped self-append that is given a string
//! literal is selected, a numeric one is not; an ordinary read of the
//! accumulator demotes the unique owner, a `.length` read does not.

use crate::{CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{BinaryOp, Expr, Function, LogicalOp, Module, ModuleInitKind, Stmt};

const ACC: u32 = 10;

fn ir_opts() -> CompileOptions {
    CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        ..Default::default()
    }
}

fn probe(body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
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

/// A module whose init declares the untyped binding `ACC = init` and whose
/// `probe` function runs `body` against it (a module global is a persistent
/// binding, like a closure capture or a box).
fn module(init: Expr, body: Vec<Stmt>) -> Module {
    Module {
        native_class_image: None,
        native_module_facts: None,
        native_mode: None,
        browser_code_type: None,
        native_script_completion_local: None,
        native_function_sources: std::collections::HashMap::new(),
        native_function_kinds: std::collections::HashMap::new(),
        byte_offset: 0,
        name: "string_accumulator.ts".to_string(),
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
        functions: vec![probe(body)],
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        init_is_strict: false,
        init: vec![Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: ACC,
            name: "output".to_string(),
            ty: Type::Any,
            mutable: true,
            init: Some(init),
        }],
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
        mixed_class_locals: std::collections::HashSet::new(),
        gen_param_prologue_len: std::collections::HashMap::new(),
        class_family_syntax: None,
    }
}

fn probe_ir(module: Module) -> String {
    function_ir(module, "probe")
}

fn function_ir(module: Module, name: &str) -> String {
    let ir = String::from_utf8(compile_module(&module, ir_opts()).unwrap()).expect("UTF-8 IR");
    let marker = format!("@perry_fn_string_accumulator_ts__{name}(");
    let start = ir
        .match_indices("define ")
        .find_map(|(index, _)| {
            let line_end = ir[index..].find('\n').map(|offset| index + offset)?;
            ir[index..line_end].contains(&marker).then_some(index)
        })
        .expect("function body");
    let end = ir[start..]
        .find("\n}\n")
        .map(|offset| start + offset + 3)
        .unwrap_or(ir.len());
    ir[start..end].to_string()
}

fn self_append(rhs: Expr) -> Stmt {
    Stmt::Expr(append_expr(rhs))
}

fn append_expr(rhs: Expr) -> Expr {
    Expr::LocalSet(
        ACC,
        Box::new(Expr::Binary {
            byte_offset: 0,
            op: BinaryOp::Add,
            left: Box::new(Expr::LocalGet(ACC)),
            right: Box::new(rhs),
        }),
    )
}

/// `output += "tok"` as an operand whose value is the whole expression's.
fn operand_forms() -> Vec<(&'static str, Expr)> {
    let append = || Box::new(append_expr(Expr::String("tok".to_string())));
    let logical = |op| Expr::Logical {
        op,
        left: Box::new(Expr::MathRandom),
        right: append(),
        byte_offset: 0,
    };
    vec![
        ("&&", logical(LogicalOp::And)),
        ("||", logical(LogicalOp::Or)),
        ("??", logical(LogicalOp::Coalesce)),
        (
            "?:",
            Expr::Conditional {
                condition: Box::new(Expr::MathRandom),
                then_expr: append(),
                else_expr: append(),
                byte_offset: 0,
            },
        ),
        (",", Expr::Sequence(vec![Expr::MathRandom, *append()])),
    ]
}

const APPEND: &str = "call i64 @js_string_append_known_heap(";
const DEMOTE: &str = "call void @js_string_addref_if_heap_string(";

#[test]
fn an_untyped_accumulator_given_a_string_selects_the_in_place_append() {
    let ir = probe_ir(module(
        Expr::String(String::new()),
        vec![
            self_append(Expr::String("tok".to_string())),
            Stmt::Return(None, 0),
        ],
    ));
    assert!(
        ir.contains(APPEND),
        "`output += s` on an untyped string accumulator must reach the amortized append:\n{ir}"
    );
}

#[test]
fn a_short_piece_is_appended_from_its_word() {
    let ir = probe_ir(module(
        Expr::String(String::new()),
        vec![
            self_append(Expr::String("tok".to_string())),
            Stmt::Return(None, 0),
        ],
    ));
    assert!(
        ir.contains("call i64 @js_string_append_short("),
        "making a heap string of each short piece costs more than the append:\n{ir}"
    );
}

#[test]
fn an_untyped_numeric_self_add_is_not_an_accumulator() {
    let ir = probe_ir(module(
        Expr::Number(0.0),
        vec![self_append(Expr::Number(1.0)), Stmt::Return(None, 0)],
    ));
    assert!(
        !ir.contains(APPEND),
        "a self-add never given a string must keep its ordinary `+` lowering:\n{ir}"
    );
}

#[test]
fn an_ordinary_read_of_the_accumulator_demotes_the_unique_owner() {
    let ir = probe_ir(module(
        Expr::String(String::new()),
        vec![
            self_append(Expr::String("tok".to_string())),
            Stmt::Return(Some(Expr::LocalGet(ACC)), 0),
        ],
    ));
    assert!(
        ir.contains(DEMOTE),
        "a read that can alias the accumulator must demote it, or a later in-place \
         append would rewrite the alias:\n{ir}"
    );
}

#[test]
fn a_length_read_of_the_accumulator_does_not_demote() {
    let ir = probe_ir(module(
        Expr::String(String::new()),
        vec![
            self_append(Expr::String("tok".to_string())),
            Stmt::Return(
                Some(Expr::PropertyGet {
                    byte_end: 0,
                    object: Box::new(Expr::LocalGet(ACC)),
                    property: "length".to_string(),
                    byte_offset: 0,
                }),
                0,
            ),
        ],
    ));
    assert!(
        !ir.contains(DEMOTE),
        "`output.length` cannot hand the string anywhere; demoting there makes the \
         next append copy the whole accumulator:\n{ir}"
    );
}

#[test]
fn an_append_whose_value_no_one_reads_keeps_its_owner_in_every_operand_position() {
    let mut forms = operand_forms();
    let nested = Expr::Logical {
        op: LogicalOp::And,
        left: Box::new(Expr::MathRandom),
        right: Box::new(Expr::Sequence(
            forms.iter().map(|(_, form)| form.clone()).collect(),
        )),
        byte_offset: 0,
    };
    forms.push(("nested", nested));
    for (form, expr) in forms {
        let ir = probe_ir(module(
            Expr::String(String::new()),
            vec![Stmt::Expr(expr), Stmt::Return(None, 0)],
        ));
        assert!(ir.contains(APPEND), "`{form}`:\n{ir}");
        assert_eq!(
            ir.matches(DEMOTE).count(),
            0,
            "`{form}` as a statement hands the string to no one; marking it held makes \
             the next append copy the whole accumulator:\n{ir}"
        );
    }
}

#[test]
fn void_reads_no_value_so_its_append_keeps_its_owner_even_when_void_is_used() {
    let append = append_expr(Expr::String("tok".to_string()));
    let ir = probe_ir(module(
        Expr::String(String::new()),
        vec![Stmt::Return(Some(Expr::Void(Box::new(append))), 0)],
    ));
    assert!(ir.contains(APPEND), "{ir}");
    assert_eq!(ir.matches(DEMOTE).count(), 0, "{ir}");
}

#[test]
fn an_append_whose_value_is_read_through_an_operand_marks_the_string_held() {
    for (form, expr) in operand_forms() {
        let ir = probe_ir(module(
            Expr::String(String::new()),
            vec![Stmt::Return(Some(expr), 0)],
        ));
        assert!(
            ir.contains(DEMOTE),
            "returning `{form}` names the accumulator a second time; the next append \
             would rewrite the returned string:\n{ir}"
        );
    }
}

#[test]
fn an_append_inside_the_right_side_does_not_change_the_left_one() {
    const CUT: &str = "call i64 @js_string_slice(";
    let part = |text: &str| Expr::String(text.to_string());
    let ir = |rhs| {
        probe_ir(module(
            Expr::String(String::new()),
            vec![self_append(rhs), Stmt::Return(None, 0)],
        ))
    };
    let grown = ir(append_expr(part("tok")));
    assert!(
        grown.contains(CUT),
        "the inner append grows the string the outer one has already read:\n{grown}"
    );
    let plain = ir(part("tok"));
    assert!(!plain.contains(CUT), "nothing here can grow it:\n{plain}");
}

/// The getter another module reads the exported `output` through.
fn exported_getter_ir(body: Vec<Stmt>) -> String {
    let mut module = module(Expr::String(String::new()), body);
    module.exports.push(perry_hir::Export::Named {
        local: "output".to_string(),
        exported: "output".to_string(),
    });
    module.exported_objects.push("output".to_string());
    function_ir(module, "output")
}

#[test]
fn the_getter_of_an_exported_append_target_marks_the_string_held() {
    let ir = exported_getter_ir(vec![
        self_append(Expr::String("tok".to_string())),
        Stmt::Return(None, 0),
    ]);
    assert!(
        ir.contains(DEMOTE),
        "an importer keeps what the getter returns, so the next append must copy:\n{ir}"
    );
}

#[test]
fn the_getter_of_an_exported_binding_no_append_writes_only_loads_it() {
    let ir = exported_getter_ir(vec![Stmt::Return(None, 0)]);
    assert!(!ir.contains(DEMOTE), "{ir}");
}

/// `probe` returns `value`, read from an import its module appends to.
fn importer_ir(value: impl Fn(Expr) -> Expr) -> String {
    let read = Expr::ExternFuncRef {
        name: "output".to_string(),
        param_types: Vec::new(),
        return_type: Type::Any,
    };
    let module = module(Expr::Undefined, vec![Stmt::Return(Some(value(read)), 0)]);
    let mut opts = ir_opts();
    opts.import_function_prefixes
        .insert("output".to_string(), "writer_ts".to_string());
    opts.imported_vars.insert("output".to_string());
    opts.imported_vars
        .insert(crate::imported_append_key("output"));
    String::from_utf8(compile_module(&module, opts).unwrap()).expect("UTF-8 IR")
}

#[test]
fn an_importer_that_only_measures_or_compares_calls_the_unmarked_getter() {
    let marked = format!("@{}(", crate::symbol_names::function("writer_ts", "output"));
    let unmarked = format!(
        "@{}(",
        crate::symbol_names::unmarked_getter("writer_ts", "output")
    );
    let length = importer_ir(|read| Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(read),
        property: "length".to_string(),
        byte_offset: 0,
    });
    let compared = importer_ir(|read| Expr::Compare {
        byte_offset: 0,
        op: perry_hir::CompareOp::Eq,
        left: Box::new(read),
        right: Box::new(Expr::String("tok".to_string())),
    });
    for ir in [length, compared] {
        assert!(ir.contains(&format!("call double {unmarked}")), "{ir}");
        assert!(!ir.contains(&format!("call double {marked}")), "{ir}");
    }
    let kept = importer_ir(|read| read);
    assert!(kept.contains(&format!("call double {marked}")), "{kept}");
    assert!(!kept.contains(&format!("call double {unmarked}")), "{kept}");
}

/// The reads of one character of `string` at `index`.
fn character_reads(string: &Expr, index: &Expr) -> Vec<Expr> {
    let mut reads: Vec<Expr> = ["charCodeAt", "codePointAt", "charAt", "at"]
        .map(|method| Expr::Call {
            callee: Box::new(Expr::PropertyGet {
                byte_end: 0,
                object: Box::new(string.clone()),
                property: method.to_string(),
                byte_offset: 0,
            }),
            args: vec![index.clone()],
            type_args: Vec::new(),
            byte_offset: 0,
            byte_end: 0,
            callee_text: None,
        })
        .into();
    reads.push(Expr::IndexGet {
        object: Box::new(string.clone()),
        index: Box::new(index.clone()),
        byte_offset: 0,
        byte_end: 0,
        element_offset: 0,
    });
    reads
}

#[test]
fn a_character_read_marks_the_string_only_when_its_index_can_append() {
    let reads = |index: Expr| character_reads(&Expr::LocalGet(ACC), &index);
    let ir = |read| {
        probe_ir(module(
            Expr::String(String::new()),
            vec![
                self_append(Expr::String("tok".to_string())),
                Stmt::Return(Some(read), 0),
            ],
        ))
    };
    let last = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Sub,
        left: Box::new(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::LocalGet(ACC)),
            property: "length".to_string(),
            byte_offset: 0,
        }),
        right: Box::new(Expr::Integer(1)),
    };
    for read in reads(Expr::Integer(3)).into_iter().chain(reads(last)) {
        let ir = ir(read.clone());
        assert!(!ir.contains(DEMOTE), "{read:?}\n{ir}");
    }
    for read in reads(append_expr(Expr::String("tok".to_string()))) {
        let ir = ir(read.clone());
        assert!(ir.contains(DEMOTE), "{read:?}\n{ir}");
    }
}

#[test]
fn an_importer_that_reads_a_character_calls_the_unmarked_getter() {
    let marked = format!(
        "call double @{}(",
        crate::symbol_names::function("writer_ts", "output")
    );
    let optional = |string: Expr, read: Expr| Expr::ScopedTemp {
        id: 90,
        value: Box::new(string),
        body: Box::new(Expr::Conditional {
            condition: Box::new(Expr::Compare {
                byte_offset: 0,
                op: perry_hir::CompareOp::LooseEq,
                left: Box::new(Expr::LocalGet(90)),
                right: Box::new(Expr::Null),
            }),
            then_expr: Box::new(Expr::Undefined),
            else_expr: Box::new(read),
            byte_offset: 0,
        }),
    };
    for kind in 0..10 {
        let ir = |index: Expr| {
            importer_ir(|string| {
                let read = |string: &Expr| character_reads(string, &index).swap_remove(kind % 5);
                if kind < 5 {
                    read(&string)
                } else {
                    optional(string, read(&Expr::LocalGet(90)))
                }
            })
        };
        let quiet = ir(Expr::Integer(3));
        assert!(!quiet.contains(&marked), "{quiet}");
        let unproven = ir(Expr::GlobalGet(0));
        assert!(unproven.contains(&marked), "{unproven}");
    }
}
