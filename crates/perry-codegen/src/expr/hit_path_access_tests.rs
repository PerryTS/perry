//! Emission pins for the hit-path audit's array, typed-array and class-field
//! access changes. Each test names the removed out-of-line work and the
//! fallback that must remain; the behavioural half of each change is a
//! `tests/parity/language/` case compared against node.

use super::class_field_barrier_tests::block_body;
use crate::testing::root_slots::function_slice;
use crate::{CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{Class, ClassField, Expr, Function, Module, Param, Stmt};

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

fn function(params: Vec<Param>, body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id: 1,
        name: "probe".into(),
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

/// The public entry plus every clone of `probe` — a typed parameter may route
/// the body through a specialized clone or the erased `$generic` fallback.
fn probe_ir(module: &Module) -> String {
    let ir = String::from_utf8(
        compile_module(
            module,
            CompileOptions {
                emit_ir_only: true,
                is_entry_module: false,
                ..CompileOptions::default()
            },
        )
        .expect("compile access probe"),
    )
    .unwrap();
    let prefix = format!("perry_fn_{}__probe", module.name.replace('.', "_"));
    let mut body = String::new();
    for line in ir.lines() {
        if line.starts_with("define ") && line.contains(&format!("@{prefix}")) {
            let name_start = line.find('@').unwrap() + 1;
            let name_end = line[name_start..].find('(').unwrap() + name_start;
            body.push_str(function_slice(&ir, &line[name_start..name_end]));
            body.push('\n');
        }
    }
    assert!(!body.is_empty(), "no probe function in:\n{ir}");
    body
}

fn module(name: &str, params: Vec<Param>, body: Vec<Stmt>) -> Module {
    let mut m = Module::new(name);
    m.functions.push(function(params, body));
    m
}

fn named(name: &str) -> Type {
    Type::Named(name.to_string())
}

/// `probe(a: Float64Array) { return a.length }` shares the Array record
/// lowering (`is_array_expr` admits the typed-array annotations): one live
/// plain-Array header word is the inline shape check, and every other
/// receiver, a typed array included, takes the shared generic property helper
/// so an own `length` or a prototype edit is honoured. There is no inline
/// typed-array arm (and so nothing a metadata edit could stale).
#[test]
fn declared_typed_array_length_reads_the_header_inline() {
    let ir = probe_ir(&module(
        "ta_length",
        vec![param(1, named("Float64Array"))],
        vec![Stmt::Return(
            Some(Expr::PropertyGet {
                byte_end: 0,
                object: Box::new(Expr::LocalGet(1)),
                property: "length".into(),
                byte_offset: 0,
            }),
            0,
        )],
    ));
    let fast =
        block_body(&ir, "plen.fast").unwrap_or_else(|| panic!("no inline length arm:\n{ir}"));
    assert!(
        ir.contains("load i16") && ir.contains("33023"),
        "one live Array header word is the inline shape check:\n{ir}"
    );
    assert!(
        fast.contains("load i32") && !fast.contains("call "),
        "the live Array arm loads the length word with no call:\n{fast}"
    );
    assert!(
        ir.contains("call double @js_value_length_property_f64(")
            && !ir.contains("plen.typed_array")
            && !ir.contains("plen.byte_header"),
        "a typed array takes the semantic helper, not an inline arm:\n{ir}"
    );
}

/// `probe(a: number[], k: number, v: number) { a[k] = v }` — an index with no
/// static range proof — takes the guarded in-bounds store for a canonical
/// element index and calls the exact key helper only on a guard miss.
#[test]
fn unproven_numeric_index_store_has_an_inline_element_tier() {
    let ir = probe_ir(&module(
        "array_runtime_key",
        vec![
            param(1, Type::Array(Box::new(Type::Number))),
            param(2, Type::Number),
            param(3, Type::Number),
        ],
        vec![Stmt::Expr(Expr::IndexSet {
            object: Box::new(Expr::LocalGet(1)),
            index: Box::new(Expr::LocalGet(2)),
            value: Box::new(Expr::LocalGet(3)),
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })],
    ));
    assert!(
        ir.contains("idxset.runtime_key.fast"),
        "the canonical element index must reach the inline store:\n{ir}"
    );
    let slow = block_body(&ir, "idxset.runtime_key.slow")
        .unwrap_or_else(|| panic!("no helper arm:\n{ir}"));
    assert!(
        slow.contains("@js_typed_feedback_array_set_index_or_string("),
        "a declined key must still reach the exact helper:\n{slow}"
    );
}

/// A declared typed array with an unproven index takes a kind-specific inline
/// load; only declined receivers/keys reach the boxed dynamic getter.
#[test]
fn declared_typed_array_unproven_index_access_is_inline() {
    let get = probe_ir(&module(
        "ta_dynamic_get",
        vec![param(1, named("Float64Array")), param(2, Type::Number)],
        vec![Stmt::Return(
            Some(Expr::IndexGet {
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
                object: Box::new(Expr::LocalGet(1)),
                index: Box::new(Expr::LocalGet(2)),
            }),
            0,
        )],
    ));
    assert!(
        get.contains("ta.read.load")
            && get.contains("bytes.store")
            && get.contains("@js_dyn_index_get("),
        "declared typed-array read must use the inline arm:\n{get}"
    );
    let hot = super::class_field_barrier_tests::block_body(&get, "ta.read.load.").unwrap();
    assert!(
        hot.contains("load atomic i64") && !hot.contains("call double"),
        "in-bounds reads must load the lane without dispatch: {hot}"
    );
    let set = probe_ir(&module(
        "ta_dynamic_set",
        vec![
            param(1, named("Float64Array")),
            param(2, Type::Number),
            param(3, Type::Number),
        ],
        vec![Stmt::Expr(Expr::IndexSet {
            object: Box::new(Expr::LocalGet(1)),
            index: Box::new(Expr::LocalGet(2)),
            value: Box::new(Expr::LocalGet(3)),
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })],
    ));
    // The erased `$generic` clone keeps the runtime dispatcher: it has no
    // typed-array receiver to route. What must change is the guarded body.
    assert!(
        set.contains("tav.set.fast"),
        "declared typed-array store must use the inline arm:\n{set}"
    );
}

/// `probe(a: Float64Array, i, v) { a[i] = v; return a[i] }`: views must not
/// reshape an owner's resolution. The owner arm is one branch to the store
/// join, the join has exactly two arms (owner and view), and a bagged view
/// finds its owner inside the view block (a `select` of the bag's fixed
/// `BYTES_VIEW_BAG_OWNER` slot), with no block, join or phi operand of its own
/// in the loop body an owner runs.
#[test]
fn owner_element_store_join_has_no_bag_arm() {
    fn labels<'a>(ir: &'a str, prefix: &str) -> Vec<&'a str> {
        ir.lines()
            .filter(|l| l.starts_with(prefix) && l.ends_with(':'))
            .map(|l| l.trim_end_matches(':'))
            .collect()
    }
    let ir = probe_ir(&module(
        "ta_owner_store_join",
        vec![
            param(1, named("Float64Array")),
            param(2, Type::Number),
            param(3, Type::Number),
        ],
        vec![
            Stmt::Expr(Expr::IndexSet {
                object: Box::new(Expr::LocalGet(1)),
                index: Box::new(Expr::LocalGet(2)),
                value: Box::new(Expr::LocalGet(3)),
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Return(
                Some(Expr::IndexGet {
                    element_offset: 0,
                    byte_offset: 0,
                    byte_end: 0,
                    object: Box::new(Expr::LocalGet(1)),
                    index: Box::new(Expr::LocalGet(2)),
                }),
                0,
            ),
        ],
    ));
    let stores = labels(&ir, "bytes.store.");
    let views = labels(&ir, "bytes.view.owner.");
    assert!(
        stores.len() >= 2 && views.len() == stores.len() && ir.contains("tav.set.fast"),
        "the owner store and read must resolve inline, each with its view arm:\n{ir}"
    );
    assert!(
        !ir.lines().any(|l| l.starts_with("bytes.view.bag")),
        "a bagged view has no block of its own:\n{ir}"
    );
    for label in stores {
        let body = block_body(&ir, label).expect("the store join exists");
        let phis: Vec<&str> = body.lines().filter(|l| l.contains(" = phi ")).collect();
        assert_eq!(phis.len(), 3, "owner, word and offset join once:\n{body}");
        for phi in phis {
            assert!(
                phi.matches("[ ").count() == 2
                    && phi.contains("%bytes.owner.")
                    && phi.contains("%bytes.view.owner."),
                "the store join takes the owner and view arms only: {phi}"
            );
        }
    }
    for label in labels(&ir, "bytes.owner.") {
        let body = block_body(&ir, label).unwrap();
        let insts: Vec<&str> = body.lines().filter(|l| !l.trim().is_empty()).collect();
        assert!(
            insts.len() == 1 && insts[0].trim_start().starts_with("br label %bytes.store."),
            "the owner arm is one branch to the store join:\n{body}"
        );
    }
    for label in views {
        let body = block_body(&ir, label).unwrap();
        let last = body.lines().last().unwrap().trim_start();
        assert!(
            body.contains(&format!(", {}", crate::runtime_abi::BYTES_VIEW_BAG_OWNER))
                && body.contains("select i1")
                && last.starts_with("br i1")
                && last.contains("%bytes.store."),
            "the view block reads a bag's owner slot in line and admits to the join:\n{body}"
        );
    }
}

/// The inline typed-array store admits only plain doubles (anything NaN-boxed
/// needs the runtime's ToNumber), and its integer kinds use the exact modular
/// ToInt32 — the unwrapped conversion is poison for |v| >= 2^63.
#[test]
fn inline_typed_array_store_rejects_boxed_values_and_wraps_exactly() {
    let ir = probe_ir(&module(
        "ta_erased_set",
        vec![
            param(1, Type::Any),
            param(2, Type::Any),
            param(3, Type::Any),
        ],
        vec![Stmt::Expr(Expr::IndexSet {
            object: Box::new(Expr::LocalGet(1)),
            index: Box::new(Expr::LocalGet(2)),
            value: Box::new(Expr::LocalGet(3)),
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })],
    ));
    assert!(
        ir.lines()
            .any(|line| line.contains("icmp ule i64") && line.contains("9221401712017801215")),
        "the entry guard must reject NaN-boxed values:\n{ir}"
    );
    let store = block_body(&ir, "tav.set.store").unwrap_or_else(|| panic!("no store block:\n{ir}"));
    assert!(
        !store.contains("fptosi"),
        "integer kinds must not use the |v| < 2^63-only conversion:\n{store}"
    );
}

/// `probe(a: number, b: number) { return [a, b, 3] }` — plain doubles are
/// stored raw under a header that already carries the raw-f64 flag; the noted
/// path and the marking walk remain only for a NaN-boxed element.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn plain_double_array_literal_skips_notes_and_marking() {
    let ir = probe_ir(&module(
        "numeric_literal",
        vec![param(1, Type::Number), param(2, Type::Number)],
        vec![Stmt::Return(
            Some(Expr::Array(
                vec![Expr::LocalGet(1), Expr::LocalGet(2), Expr::Number(3.0)],
                None,
            )),
            0,
        )],
    ));
    let plain = block_body(&ir, "arrlit.plain_numbers")
        .unwrap_or_else(|| panic!("no plain-number arm:\n{ir}"));
    // `call i64 asm ""` is the RS4GC root-reload launder, not a runtime call.
    assert!(
        !plain
            .lines()
            .any(|line| line.contains("call ") && !line.contains("asm \"\"")),
        "the plain arm stores raw with no runtime calls:\n{plain}"
    );
    let noted = block_body(&ir, "arrlit.noted").unwrap_or_else(|| panic!("no noted arm:\n{ir}"));
    assert!(
        noted.contains("@js_gc_note_slot_layout(")
            && !noted.contains("@js_array_mark_numeric_f64_layout("),
        "the noted arm initializes metadata without running a collecting normalizer:\n{noted}"
    );
    let normalize = block_body(&ir, "arrlit.normalize")
        .unwrap_or_else(|| panic!("boxed elements must keep a normalizer arm:\n{ir}"));
    assert!(normalize.contains("@js_array_mark_numeric_f64_layout("));
}

/// A literal past the inline limit: elements that are doubles by construction
/// need no marking call, the raw-f64 bit is set beside the stores. One element
/// that is a number only by its declaration keeps the call.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn proven_long_number_literal_sets_the_layout_bit_without_marking() {
    let literal = |first: Expr| {
        let mut elements = vec![first];
        elements.extend((1..18).map(|i| Expr::Number(f64::from(i) + 0.5)));
        probe_ir(&module(
            "long_numeric_literal",
            vec![param(1, Type::Number)],
            vec![Stmt::Return(Some(Expr::Array(elements, None)), 0)],
        ))
    };
    let call = "call i32 @js_array_mark_numeric_f64_layout(";
    let flag = format!(", {}", perry_abi::GC_ARRAY_RAW_F64_LAYOUT);
    let sets_flag = |ir: &str| {
        ir.lines()
            .any(|line| line.contains("= or i16 ") && line.trim_end().ends_with(&flag))
    };

    let proven = literal(Expr::NumberCoerce(Box::new(Expr::LocalGet(1))));
    assert!(proven.contains("@js_array_alloc_literal("), "{proven}");
    assert!(!proven.contains(call), "{proven}");
    assert!(sets_flag(&proven), "{proven}");

    let declared = literal(Expr::LocalGet(1));
    assert!(declared.contains("@js_array_alloc_literal("), "{declared}");
    assert!(declared.contains(call), "{declared}");
    assert!(!sets_flag(&declared), "{declared}");
}

fn point_class() -> Class {
    Class {
        id: 101,
        name: "Point".to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: vec![ClassField {
            byte_offset: 0,
            origin: perry_hir::ClassFieldOrigin::Definition,
            name: "x".to_string(),
            key_expr: None,
            ty: Type::Number,
            init: None,
            is_private: false,
            is_readonly: false,
            decorators: Vec::new(),
        }],
        constructor: None,
        methods: Vec::new(),
        getters: Vec::new(),
        setters: Vec::new(),
        static_accessor_names: Vec::new(),
        static_accessor_fn_ids: Vec::new(),
        computed_members: Vec::new(),
        static_fields: Vec::new(),
        static_methods: Vec::new(),
        decorators: Vec::new(),
        is_exported: false,
        aliases: Vec::new(),
        is_nested: false,
        decl_stmt: None,
        alloc_width_hint: 0,
        specialized_from: None,
    }
}

/// `probe(p: Point) { return p.x }` (a raw-f64 field) — a class-field read is
/// the shape site (#12483): one ShapeId compare (here the class's own, which
/// every `Point` keeps), then the slot. No class guard, so no (class id, ShapeId) identity load, no
/// class ShapeId expectation, no `_reserved` half-word.
///
/// Neither the retired `@PERRY_CLASS_FIELD_INLINE_GUARD_DISABLED` latch nor
/// the poisonable `@perry_class_guard_shape_*` twin that replaced it may come
/// back (S6).
#[test]
fn class_field_read_is_the_shape_site_read() {
    let mut m = module(
        "class_field_fused",
        vec![param(1, named("Point"))],
        vec![Stmt::Return(
            Some(Expr::PropertyGet {
                byte_end: 0,
                object: Box::new(Expr::LocalGet(1)),
                property: "x".into(),
                byte_offset: 0,
            }),
            0,
        )],
    );
    // `x = 0`: born on an `F64` lane, so the read is raw.
    let mut point = point_class();
    point.fields[0].init = Some(Expr::Number(0.0));
    m.classes = vec![point];
    let ir = probe_ir(&m);
    assert!(
        block_body(&ir, "class_field_inline.deref").is_none(),
        "a class-field read must not emit a class guard:\n{ir}"
    );
    // `Point` keeps its birth ShapeId and has no subclass, so the site
    // compares against that id instead of a learned word.
    let token = block_body(&ir, "pget.class.token")
        .unwrap_or_else(|| panic!("no shape compare block:\n{ir}"));
    assert!(
        token.contains("icmp eq i32") && !token.contains("load i16"),
        "the hit is ONE ShapeId compare, no intact half-word:\n{token}"
    );
    assert!(
        !ir.contains("@PERRY_CLASS_FIELD_INLINE_GUARD_DISABLED")
            && !ir.contains("perry_class_guard_shape_"),
        "neither the per-access latch nor a poisonable expectation may come back:\n{ir}"
    );
}

/// `const u: K = ["12"]` with the literal's elements in locals: `u`'s own slot
/// is never written, so no declaration-selected read may test it as an array.
#[test]
fn an_annotated_array_literal_is_read_from_its_element_slots() {
    for class in ["Int32Array", "Uint8Array", "Float64Array"] {
        for op in [perry_hir::BinaryOp::BitXor, perry_hir::BinaryOp::Sub] {
            let ir = probe_ir(&module(
                "ta_literal",
                vec![param(1, Type::Any)],
                vec![
                    Stmt::Let {
                        lexical: true,
                        byte_offset: 0,
                        id: 2,
                        name: "u".into(),
                        ty: named(class),
                        mutable: false,
                        init: Some(Expr::Array(vec![Expr::String("12".into())], None)),
                    },
                    Stmt::Return(
                        Some(Expr::Binary {
                            byte_offset: 0,
                            op,
                            left: Box::new(Expr::LocalGet(1)),
                            right: Box::new(Expr::IndexGet {
                                object: Box::new(Expr::LocalGet(2)),
                                index: Box::new(Expr::Integer(0)),
                                element_offset: 0,
                                byte_offset: 0,
                                byte_end: 0,
                            }),
                        }),
                        0,
                    ),
                ],
            ));
            assert!(
                !ir.contains("cta.get") && !ir.contains("bytes.header"),
                "{class} {op:?} reads an array through the unwritten slot:\n{ir}"
            );
        }
    }
}
