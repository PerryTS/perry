//! R-TA-SITE (`typed_element::site_kind`): an element site whose receiver
//! the facts prove an owner of one kind (wpfacts `ta_elements`) takes the
//! inline arm with no owner test, whatever the receiver's annotation, and
//! leaves through the one shared runtime exit. Checked on the emitted IR of
//! the two reducer shapes of the design note: (i) a binding typed `K | null`,
//! (c) a class field `h.f[i]`; each against the same module without the fact.
use super::{body, field, function, get, holder, param};
use crate::codegen::{ElisionFacts, ProgramFactsView};
use crate::compile_module;
use perry_hir::types::Type;
use perry_hir::{Expr, Module, ModuleInitKind, Stmt};

const KINDS: [(&str, u8); 9] = [
    ("Int8Array", 0),
    ("Uint8Array", 1),
    ("Int16Array", 2),
    ("Uint16Array", 3),
    ("Int32Array", 4),
    ("Uint32Array", 5),
    ("Float32Array", 6),
    ("Float64Array", 7),
    ("Uint8ClampedArray", 8),
];

const STORE_SITE: u32 = 11;
const READ_SITE: u32 = 13;

fn ir(module: &Module, kind: Option<u8>) -> String {
    let mut elision = ElisionFacts::default();
    if let Some(kind) = kind {
        elision.ta_elements.insert(STORE_SITE, kind);
        elision.ta_elements.insert(READ_SITE, kind);
    }
    let mut opts = crate::expr::class_field_barrier_tests::ir_opts();
    opts.program_facts = ProgramFactsView {
        elision: std::sync::Arc::new(elision),
        ..Default::default()
    };
    String::from_utf8(compile_module(module, opts).expect("module compiles"))
        .expect("LLVM IR should be UTF-8")
}

/// `rw(b, j, v) { b[j] = v; return b[j] }`, receiver expression `recv`.
fn rw_module(name: &str, params: Vec<perry_hir::Param>, recv: Expr) -> Module {
    let mut m = Module::new(name);
    m.functions = vec![function(
        10,
        "rw",
        params,
        vec![
            Stmt::Expr(Expr::PutValueSet {
                target: Box::new(recv.clone()),
                key: Box::new(Expr::LocalGet(2)),
                value: Box::new(Expr::LocalGet(3)),
                receiver: Box::new(recv.clone()),
                strict: true,
                element_offset: STORE_SITE,
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Return(
                Some(Expr::IndexGet {
                    element_offset: READ_SITE,
                    byte_offset: 0,
                    byte_end: 0,
                    object: Box::new(recv),
                    index: Box::new(Expr::LocalGet(2)),
                }),
                0,
            ),
        ],
    )];
    m.init_kind = ModuleInitKind::Eager;
    m
}

/// Shape (i): `b: K | null`.
fn union_module(kind: &str) -> Module {
    let ty = Type::Union(vec![Type::Named(kind.to_string()), Type::Null]);
    rw_module(
        "ta_site_union.ts",
        vec![
            param(1, "b", ty),
            param(2, "j", Type::Number),
            param(3, "v", Type::Number),
        ],
        Expr::LocalGet(1),
    )
}

/// Shape (c): `h.f` with `f: K` declared on `Holder`.
fn field_module(kind: &str) -> Module {
    let mut m = rw_module(
        "ta_site_field.ts",
        vec![
            param(1, "h", Type::Named("Holder".to_string())),
            param(2, "j", Type::Number),
            param(3, "v", Type::Number),
        ],
        get(1, "f"),
    );
    m.classes = vec![holder(vec![field("f", Type::Named(kind.to_string()))])];
    m
}

fn assert_owner_arm(f: &str, what: &str) {
    assert!(
        f.contains("tael.set.store"),
        "{what}: no inline store:\n{f}"
    );
    assert!(f.contains("tael.get.load"), "{what}: no inline read:\n{f}");
    assert!(
        f.contains("call double @js_dyn_index_set_strict(")
            && f.contains("call double @js_dyn_index_get("),
        "{what}: the arm lost its shared runtime exit"
    );
    for generic in [
        "@js_put_value_set_dynamic(",
        "@perry_probe_get_keyed(",
        "@js_object_get_index_polymorphic(",
        "tav.width",
    ] {
        assert!(!f.contains(generic), "{what}: generic `{generic}` remains");
    }
    // No owner test: the fact proves the kind (no type-byte block, no
    // brand compare).
    assert!(
        !f.contains("tael.header") && !f.contains("tael.owner"),
        "{what}: the owner test is still emitted"
    );
}

/// A binding declared `K` (not nullable). `ta_element_read` owns its reads
/// but has no store arm, so before the store fell to the generic `[[Set]]`
/// even where the facts prove the site (oxipng `filterLine`: `buf[p++] = x`
/// on `const buf = out.buf`). The fact selects the owner arm for the store.
#[test]
fn a_declared_binding_store_takes_the_owner_arm_by_the_fact() {
    for (name, kind) in KINDS {
        let m = rw_module(
            "ta_site_declared.ts",
            vec![
                param(1, "b", Type::Named(name.to_string())),
                param(2, "j", Type::Number),
                param(3, "v", Type::Number),
            ],
            Expr::LocalGet(1),
        );
        let with = ir(&m, Some(kind));
        let f = body(&with, "rw");
        assert!(
            f.contains("tael.set.store"),
            "{name}: no inline store:\n{f}"
        );
        assert!(
            f.contains("call double @js_dyn_index_set_strict("),
            "{name}: the store lost its shared runtime exit"
        );
        for generic in [
            "@js_put_value_set_dynamic(",
            "@js_typed_feedback_object_set_index_polymorphic(",
            "@js_object_set_index_polymorphic(",
        ] {
            assert!(!f.contains(generic), "{name}: generic `{generic}` remains");
        }
        let without = ir(&m, None);
        assert!(
            !body(&without, "rw").contains("tael.set.store"),
            "{name}: without the fact the declaration alone selects no owner arm"
        );
    }
}

#[test]
fn a_nullable_binding_takes_the_owner_arm_by_the_fact() {
    for (name, kind) in KINDS {
        let with = ir(&union_module(name), Some(kind));
        assert_owner_arm(body(&with, "rw"), &format!("{name} | null"));
        let without = ir(&union_module(name), None);
        assert!(
            !body(&without, "rw").contains("tael.set.store"),
            "{name} | null: without the fact the annotation alone selected the arm"
        );
    }
}

#[test]
fn a_field_receiver_drops_its_kind_guard_by_the_fact() {
    for (name, kind) in KINDS {
        let with = ir(&field_module(name), Some(kind));
        assert_owner_arm(body(&with, "rw"), &format!("field {name}"));
        let without = ir(&field_module(name), None);
        assert!(
            body(&without, "rw").contains("tael.header"),
            "field {name}: without the fact the declared arm keeps its owner test"
        );
    }
}

/// The Uint8Clamped store converts inline (ToUint8Clamp, round half to even)
/// and a Float32 store narrows with `fptrunc` (round to nearest even).
#[test]
fn stores_convert_inline_per_kind() {
    let clamped = ir(&union_module("Uint8ClampedArray"), Some(8));
    assert!(body(&clamped, "rw").contains("@llvm.roundeven.f64("));
    let f32 = ir(&union_module("Float32Array"), Some(6));
    assert!(body(&f32, "rw").contains("fptrunc double"));
}

/// The `ta_elements` bit of a site whose receiver may also be `null` or
/// `undefined` (R-TA-SITE-NULLISH, `typed_element::SITE_NULLISH`).
const NULLISH: u8 = 0x80;

/// R-TA-SITE-NULLISH at a `PutValueSet`: a store site whose receiver values
/// are owners of one kind or `null` / `undefined` (canvas2d `blend`: the
/// pixel field starts `null`). Before, the `PutValueSet` router admitted only
/// owner-only sites and the store took `js_put_value_set_dynamic`. It takes
/// the inline arm: the receiver test (a non-pointer leaves through the shared
/// exit, which throws the `[[Set]]` TypeError), no owner test, the store.
#[test]
fn a_nullish_site_store_takes_the_owner_arm_with_the_receiver_test() {
    for (name, kind) in KINDS {
        let with = ir(&union_module(name), Some(kind | NULLISH));
        let f = body(&with, "rw");
        assert!(f.contains("tael.set.store"), "{name}: no inline store:\n{f}");
        assert!(
            f.contains("call double @js_dyn_index_set_strict("),
            "{name}: the store lost its shared runtime exit"
        );
        // The receiver test only: a heap pointer goes on, anything else
        // (null, undefined) to the exit; no type-byte block.
        assert!(
            f.contains("tael.owner") && !f.contains("tael.header"),
            "{name}: expected the receiver test alone:\n{f}"
        );
        assert!(
            !f.contains("@js_put_value_set_dynamic("),
            "{name}: the nullish store still takes the generic [[Set]]"
        );
    }
}

/// `b[j] += 1` (`b[j] = b[j] + 1` as a `PutValueSet`) on a nullish site: the
/// update arm runs the same receiver test; no generic `[[Set]]`.
#[test]
fn a_nullish_site_update_takes_the_update_arm() {
    for (name, kind) in KINDS {
        let mut m = union_module(name);
        let read = Expr::IndexGet {
            element_offset: READ_SITE,
            byte_offset: 0,
            byte_end: 0,
            object: Box::new(Expr::LocalGet(1)),
            index: Box::new(Expr::LocalGet(2)),
        };
        m.functions[0].body = vec![
            Stmt::Expr(Expr::PutValueSet {
                target: Box::new(Expr::LocalGet(1)),
                key: Box::new(Expr::LocalGet(2)),
                value: Box::new(Expr::Binary {
                    op: perry_hir::BinaryOp::Add,
                    left: Box::new(read.clone()),
                    right: Box::new(Expr::Number(1.0)),
                    byte_offset: 0,
                }),
                receiver: Box::new(Expr::LocalGet(1)),
                strict: true,
                element_offset: STORE_SITE,
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Return(Some(read), 0),
        ];
        let with = ir(&m, Some(kind | NULLISH));
        let f = body(&with, "rw");
        assert!(
            f.contains("tael.rmw") || f.contains("tael.set.store"),
            "{name}: no inline update:\n{f}"
        );
        assert!(
            f.contains("tael.owner") && !f.contains("tael.header"),
            "{name}: expected the receiver test alone:\n{f}"
        );
        assert!(
            !f.contains("@js_put_value_set_dynamic("),
            "{name}: the nullish update still takes the generic [[Set]]"
        );
    }
}

/// R-TA-SITE-NULLISH-VIEW: a view site whose receiver may also be `null` or
/// `undefined` (`ta_elements` kind with the nullish bit, the site listed in
/// `ta_view_elements`). The arm runs the receiver test alone (no type-byte
/// test), selects the element base by representation, and keeps the one
/// runtime exit, which a nullish receiver takes.
#[test]
fn a_view_or_nullish_site_tests_the_receiver_and_selects_the_base() {
    for (name, kind) in KINDS {
        let module = union_module(name);
        let compile = |view: bool| {
            let mut elision = ElisionFacts::default();
            elision.ta_elements.insert(STORE_SITE, kind | 0x80);
            elision.ta_elements.insert(READ_SITE, kind | 0x80);
            if view {
                elision.ta_view_elements.insert(STORE_SITE);
                elision.ta_view_elements.insert(READ_SITE);
            }
            let mut opts = crate::expr::class_field_barrier_tests::ir_opts();
            opts.program_facts = ProgramFactsView {
                elision: std::sync::Arc::new(elision),
                ..Default::default()
            };
            String::from_utf8(compile_module(&module, opts).expect("module compiles"))
                .expect("LLVM IR should be UTF-8")
        };
        let with = compile(true);
        let f = body(&with, "rw");
        assert!(
            f.contains("tael.set.store") && f.contains("tael.get.load"),
            "{name}: no inline arm:\n{f}"
        );
        assert!(
            f.contains("call double @js_dyn_index_set_strict(")
                && f.contains("call double @js_dyn_index_get("),
            "{name}: the arm lost its runtime exit"
        );
        assert!(
            f.contains("tael.owner") && !f.contains("tael.header"),
            "{name}: the receiver test alone admits the site:\n{f}"
        );
        assert_eq!(
            f.matches("\ntael.cell.view.").count(),
            2,
            "{name}: each access selects its element base by representation:\n{f}"
        );
        // Control: the same sites without the view listing address the
        // owner's storage directly.
        let owner = compile(false);
        let f = body(&owner, "rw");
        assert!(
            f.contains("tael.owner") && !f.contains("tael.cell.view"),
            "{name}: an owner-or-nullish site selected a view base:\n{f}"
        );
    }
}
