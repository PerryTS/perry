//! `--opt-report` (#6952) end-to-end tests for the `Ptr<Shape>` collector.
//!
//! Split out of `ptr_shape.rs` to stay under the 2000-line CI gate; declared
//! there with `#[path]` so it remains a child module and can reach the
//! collector's private items through `use super::*`.

//! End-to-end tests for the `--opt-report` instrumentation (#6952).
//!
//! These run the real collector over hand-built HIR and assert BOTH
//! halves of the contract:
//!
//! 1. the report names the right value with the right rule, and
//! 2. **the collector's returned facts are unchanged** — the recording
//!    must be observational. Assertion (2) is what stops a future edit
//!    from "fixing" a report line by changing the proof.

use super::*;
use crate::opt_report::{test_support::Session, Outcome, Position};
use perry_hir::types::Type;
use perry_hir::{Class, ClassField, Expr, Stmt};

fn field(name: &str) -> ClassField {
    ClassField {
        byte_offset: 0,
        origin: perry_hir::ClassFieldOrigin::Definition,
        name: name.to_string(),
        key_expr: None,
        ty: Type::Number,
        init: None,
        is_private: false,
        is_readonly: false,
        decorators: Vec::new(),
    }
}

fn class_with_fields(name: &str, fields: &[&str]) -> Class {
    Class {
        id: 0,
        name: name.to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: fields.iter().map(|f| field(f)).collect(),
        constructor: None,
        methods: Vec::new(),
        getters: Vec::new(),
        setters: Vec::new(),
        static_fields: Vec::new(),
        static_methods: Vec::new(),
        computed_members: Vec::new(),
        decorators: Vec::new(),
        is_exported: false,
        aliases: Vec::new(),
        is_nested: false,
        decl_stmt: None,
        alloc_width_hint: 0,
        specialized_from: None,
        static_accessor_names: Vec::new(),
        static_accessor_fn_ids: Vec::new(),
    }
}

fn new_c() -> Expr {
    Expr::New {
        byte_end: 0,
        class_name: "C".to_string(),
        args: Vec::new(),
        type_args: Vec::new(),
        byte_offset: 0,
        cap_args_appended: 0,
    }
}

fn let_c(id: u32, name: &str) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Any,
        mutable: false,
        init: Some(new_c()),
    }
}

/// `o.x = 1` — a declared-field store, which rule 2 permits.
fn store_x(id: u32) -> Stmt {
    Stmt::Expr(Expr::PropertySet {
        object: Box::new(Expr::LocalGet(id)),
        property: "x".to_string(),
        value: Box::new(Expr::Number(1.0)),
        byte_offset: 0,
        byte_end: 0,
    })
}

/// A barrier-free fact set. `ModuleDispatchFacts::default()` is
/// deliberately fail-safe (every barrier ON), so using it here would make
/// every test in this module vacuously assert the rule-5 kill.
fn clean_dispatch() -> ModuleDispatchFacts {
    super::super::collect_module_dispatch_facts(&perry_hir::Module::new("clean"))
}

fn run(stmts: &[Stmt], classes: &HashMap<String, &Class>) -> HashMap<u32, PtrShapeLocal> {
    collect_shape_proven_ptr_locals(
        stmts,
        &HashSet::new(),
        &HashMap::new(),
        classes,
        &clean_dispatch(),
        &HashSet::new(),
        &crate::collectors::ptr_shape_elements::ElementShapeFacts::default(),
    )
}

/// A contained local is promoted AND reported as a win; an escaping one
/// is denied AND reported with rule 2 naming the return position.
///
/// #7034 §4 narrowed what "the return position" means: a BARE `return o` is
/// now exempt (`ptr_shape.rs` rule 2, and
/// `ptr_shape_returns_tests::returned_local_is_promoted`). The escaping local
/// here therefore returns the object through a CONDITIONAL, which is what the
/// rule still denies and still reports as a return escape.
#[test]
fn contained_local_wins_and_returned_local_is_denied_with_its_rule() {
    let c = class_with_fields("C", &["x"]);
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);

    let stmts = vec![
        let_c(1, "contained"),
        store_x(1),
        let_c(2, "escaped"),
        store_x(2),
        Stmt::Return(
            Some(Expr::Conditional {
                byte_offset: 0,
                condition: Box::new(Expr::Bool(true)),
                then_expr: Box::new(Expr::LocalGet(2)),
                else_expr: Box::new(Expr::Undefined),
            }),
            0,
        ),
    ];

    let session = Session::start();
    let facts = run(&stmts, &classes);
    let entries = session.entries();

    // (2) The proof itself is unchanged by the instrumentation.
    assert!(
        facts.contains_key(&1),
        "the contained local must still be promoted"
    );
    assert!(
        !facts.contains_key(&2),
        "the returned local must still be denied"
    );

    // (1) And the report says so, with the rule.
    let win = entries
        .iter()
        .find(|e| e.name == "contained")
        .expect("the promoted local must appear in the report");
    assert_eq!(win.outcome, Outcome::Selected);
    assert_eq!(win.rep, "Ptr<Shape>");
    assert_eq!(win.position, Position::Local);

    let miss = entries
        .iter()
        .find(|e| e.name == "escaped")
        .expect("the denied local must appear in the report");
    assert_eq!(miss.outcome, Outcome::Denied);
    assert_eq!(miss.rep, "Boxed");
    assert_eq!(miss.rule.as_deref(), Some("rule 2 (containment)"));
    assert!(
        miss.reason.as_deref().unwrap_or("").contains("returned"),
        "the reason must name the RETURN escape, not a generic one: {:?}",
        miss.reason
    );
}

/// The escape kind must be discriminated, not collapsed into one bucket.
/// A closure capture and a call argument are different fixes.
#[test]
fn escape_kinds_are_discriminated() {
    let c = class_with_fields("C", &["x"]);
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);

    let captured = vec![
        let_c(1, "captured"),
        Stmt::Expr(Expr::Closure {
            type_params: Vec::new(),
            byte_offset: 0,
            func_id: 99,
            params: Vec::new(),
            return_type: Type::Any,
            body: vec![store_x(1)],
            captures: vec![1],
            mutable_captures: Vec::new(),
            captures_this: false,
            captures_new_target: false,
            construct_only: false,
            enclosing_class: None,
            is_arrow: true,
            is_async: false,
            is_generator: false,
            is_strict: false,
        }),
    ];
    let session = Session::start();
    let facts = run(&captured, &classes);
    let entries = session.entries();
    assert!(!facts.contains_key(&1), "a captured local must be denied");
    let e = entries.iter().find(|e| e.name == "captured").unwrap();
    assert!(
        e.reason.as_deref().unwrap_or("").contains("captured"),
        "closure capture must be reported as such: {:?}",
        e.reason
    );
    drop(session);

    let passed = vec![
        let_c(2, "passed"),
        Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::LocalGet(50)),
            args: vec![Expr::LocalGet(2)],
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        }),
    ];
    let session = Session::start();
    let facts = run(&passed, &classes);
    let entries = session.entries();
    assert!(
        !facts.contains_key(&2),
        "a local passed as an argument must be denied"
    );
    let e = entries.iter().find(|e| e.name == "passed").unwrap();
    assert!(
        e.reason
            .as_deref()
            .unwrap_or("")
            .contains("passed as a call argument"),
        "a call-argument escape must be reported as such, not as a bare \
         reference: {:?}",
        e.reason
    );
}

/// Rule 5 kills the whole module. The report must still enumerate what
/// *would* have been considered — otherwise a barrier-carrying module
/// produces a blank report and looks like it has no object code at all.
#[test]
fn module_barrier_still_enumerates_the_candidates_it_killed() {
    let c = class_with_fields("C", &["x"]);
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    let stmts = vec![let_c(1, "victim"), store_x(1)];

    // A module with a §5.2 barrier: `delete o.x` anywhere.
    let mut barrier_module = perry_hir::Module::new("barrier");
    barrier_module.init = vec![Stmt::Expr(Expr::Delete(Box::new(Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(Expr::LocalGet(7)),
        property: "x".to_string(),
        byte_offset: 0,
    })))];
    let dispatch = super::super::collect_module_dispatch_facts(&barrier_module);
    assert!(
        dispatch.has_shape_barrier_sites(),
        "fixture must actually trip the barrier, or this test is vacuous"
    );

    let session = Session::start();
    let facts = collect_shape_proven_ptr_locals(
        &stmts,
        &HashSet::new(),
        &HashMap::new(),
        &classes,
        &dispatch,
        &HashSet::new(),
        &crate::collectors::ptr_shape_elements::ElementShapeFacts::default(),
    );
    let entries = session.entries();

    assert!(facts.is_empty(), "the barrier must still kill promotion");
    let e = entries
        .iter()
        .find(|e| e.name == "victim")
        .expect("the killed candidate must still be named in the report");
    assert_eq!(e.rule.as_deref(), Some("rule 5 (module-wide barrier)"));
}

/// #7112: the provenance scan filters boxed and module-global bindings before
/// the containment walk. They are still real `let o = new C()` shape
/// candidates, so an empty report must not make them look unexamined.
#[test]
fn provenance_prefilters_report_boxed_and_module_global_new_bindings() {
    let c = class_with_fields("C", &["x"]);
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    let stmts = vec![let_c(1, "boxed"), let_c(2, "module_global")];
    let boxed = HashSet::from([1]);
    let module_globals = HashMap::from([(2, "module_global".to_string())]);

    let session = Session::start();
    let facts = collect_shape_proven_ptr_locals(
        &stmts,
        &boxed,
        &module_globals,
        &classes,
        &clean_dispatch(),
        &HashSet::new(),
        &crate::collectors::ptr_shape_elements::ElementShapeFacts::default(),
    );
    let entries = session.entries();

    assert!(facts.is_empty(), "neither filtered binding may be promoted");
    assert_eq!(entries.len(), 2, "each filtered candidate is reported once");
    let boxed_entry = entries
        .iter()
        .find(|e| e.name == "boxed")
        .expect("the boxed candidate must be reported");
    assert_eq!(boxed_entry.outcome, Outcome::Denied);
    assert_eq!(boxed_entry.position, Position::Local);
    assert_eq!(boxed_entry.rule.as_deref(), Some("rule 1 (provenance)"));
    assert_eq!(
        boxed_entry.tier,
        Some(crate::opt_report::Tier::CompilerLimitation)
    );
    assert!(
        boxed_entry
            .reason
            .as_deref()
            .unwrap_or("")
            .contains("boxed"),
        "the denial must name the storage prefilter: {boxed_entry:?}"
    );

    let global_entry = entries
        .iter()
        .find(|e| e.name == "module_global")
        .expect("the module-global candidate must be reported");
    assert_eq!(global_entry.outcome, Outcome::Denied);
    assert_eq!(global_entry.position, Position::Local);
    assert_eq!(global_entry.rule.as_deref(), Some("rule 1 (provenance)"));
    assert_eq!(
        global_entry.tier,
        Some(crate::opt_report::Tier::CompilerLimitation)
    );
    assert!(
        global_entry
            .reason
            .as_deref()
            .unwrap_or("")
            .contains("module-global"),
        "the denial must name the storage prefilter: {global_entry:?}"
    );
}

/// The `.map(x => ({...}))` idiom: an allocation never bound to a local.
/// Rule 1 can never see it, so it must be reported as an allocation site
/// rather than silently omitted.
#[test]
fn unbound_allocation_sites_are_reported() {
    let c = class_with_fields("C", &["x"]);
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    let stmts = vec![Stmt::Return(Some(new_c()), 0)];

    let session = Session::start();
    let facts = run(&stmts, &classes);
    let entries = session.entries();

    assert!(facts.is_empty());
    let e = entries
        .iter()
        .find(|e| e.position == Position::AllocSite)
        .expect("an unbound `new` must be reported as an allocation site");
    assert_eq!(e.rule.as_deref(), Some("rule 1 (provenance)"));
    assert_eq!(e.name, "new C(...)");
    assert!(
        e.detail.as_deref().unwrap_or("").contains("return"),
        "the allocation position must be named: {:?}",
        e.detail
    );
}

/// Nothing is recorded when the report is off — the zero-cost claim.
#[test]
fn nothing_is_recorded_when_the_report_is_off() {
    let c = class_with_fields("C", &["x"]);
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    // A container return, not a bare one: #7034 §4 exempts `return o`, and
    // this test's subject is the report gate, not the proof.
    let stmts = vec![
        let_c(1, "escaped"),
        Stmt::Return(Some(Expr::Array(vec![Expr::LocalGet(1)], None)), 0),
    ];

    // Take the same lock the enabled sessions use — otherwise a
    // concurrently-running enabled test would make this one flaky, since
    // the gate and the sink are both process-global.
    let session = Session::start_disabled();
    assert!(!crate::opt_report::enabled());
    let facts = run(&stmts, &classes);
    assert!(facts.is_empty(), "the returned facts must be unchanged");
    assert!(
        session.entries().is_empty(),
        "the sink must stay empty when the report is off"
    );
}

// ── #7170 R0: what the alloc-site buckets MEAN ─────────────────────────────
//
// Three defects, measured on 197 dependency modules, each of which made a
// scheduler-facing number say something other than what it looked like. The
// tests below are grouped by defect and each one is written so that reverting
// its arm in the compiler takes it — and only it — red.

fn anon_shape(args: Vec<Expr>) -> Expr {
    Expr::New {
        byte_end: 0,
        class_name: "__AnonShape_1f2e".to_string(),
        args,
        type_args: Vec::new(),
        byte_offset: 0,
        cap_args_appended: 0,
    }
}

fn alloc_rows(entries: &[crate::opt_report::Entry]) -> Vec<&crate::opt_report::Entry> {
    entries
        .iter()
        .filter(|e| e.position == Position::AllocSite)
        .collect()
}

/// Defect 2 (#7170 §5.1). A closed-shape object literal lowers to
/// `new __AnonShape_N(v0, …)` whose constructor arguments ARE its property
/// values, so `{a: {b: 1}}` filed its inner literal under
/// `constructor argument` — the label for a genuine `new C(arg)`. On the
/// dependency corpus the two are 24.5% and 2.0% of sites: one bucket was 92%
/// the other thing.
#[test]
fn a_nested_object_literal_is_not_filed_as_a_constructor_argument() {
    let classes = HashMap::new();
    let stmts = vec![Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: 1,
        name: "outer".to_string(),
        ty: Type::Any,
        mutable: false,
        init: Some(anon_shape(vec![anon_shape(Vec::new())])),
    }];

    let session = Session::start();
    let _ = run(&stmts, &classes);
    let entries = session.entries();

    let rows = alloc_rows(&entries);
    assert_eq!(rows.len(), 1, "the inner literal is the only unbound site");
    assert_eq!(
        rows[0].alloc_context.as_deref(),
        Some("object literal property value"),
        "a property value of an anonymous shape is not a constructor argument"
    );
}

/// The other direction: a genuine `new C(arg)` argument must KEEP the
/// `constructor argument` bucket. Without this the split is satisfiable by a
/// rule that simply renames everything.
#[test]
fn a_real_constructor_argument_keeps_its_own_bucket() {
    let c = class_with_fields("C", &["x"]);
    let boxc = class_with_fields("Box", &["v"]);
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    classes.insert("Box".to_string(), &boxc);
    let stmts = vec![Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: 1,
        name: "b".to_string(),
        ty: Type::Any,
        mutable: false,
        init: Some(Expr::New {
            byte_end: 0,
            class_name: "Box".to_string(),
            args: vec![new_c()],
            type_args: Vec::new(),
            byte_offset: 0,
            cap_args_appended: 0,
        }),
    }];

    let session = Session::start();
    let _ = run(&stmts, &classes);
    let entries = session.entries();

    let rows = alloc_rows(&entries);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].alloc_context.as_deref(),
        Some("constructor argument"),
        "`new Box(new C())` really is a constructor argument"
    );
}

/// Defect 3 (#7170 §5.2). `deny_alloc_site` fires unconditionally at the top
/// of the collector, before any seeding, so a `return new C(...)` in a
/// function that ALREADY carries a return-shape fact (#7107) was counted as a
/// rule-1 miss. It is not one: the class reaches every
/// `const r = producer(...)` call site.
#[test]
fn a_return_in_a_return_shape_producer_is_reported_as_served() {
    let c = class_with_fields("C", &["x"]);
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    let stmts = vec![Stmt::Return(Some(new_c()), 0)];

    let session = Session::start();
    let _guard = crate::opt_report::enter_function_region("mk", true);
    let _ = run(&stmts, &classes);
    drop(_guard);
    let entries = session.entries();

    let rows = alloc_rows(&entries);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].rule.as_deref(),
        Some("rule 1 (provenance) — already served by return-shape"),
        "a served return must leave the rule-1 bucket, not merely annotate it"
    );
    assert_eq!(rows[0].tier, Some(crate::opt_report::Tier::Served));
}

/// #7170 R2 extends the same report correction to instance-method producers.
/// A served allocation must not reappear in the rule-1 wall merely because
/// codegen labels its region `method` rather than `function`.
#[test]
fn a_return_in_a_method_shape_producer_is_reported_as_served() {
    let c = class_with_fields("C", &["x"]);
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    let stmts = vec![Stmt::Return(Some(new_c()), 0)];

    let session = Session::start();
    let guard = crate::opt_report::enter_method_region("Factory.make", true);
    let _ = run(&stmts, &classes);
    drop(guard);
    let entries = session.entries();

    let rows = alloc_rows(&entries);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].rule.as_deref(),
        Some("rule 1 (provenance) — already served by return-shape")
    );
    assert_eq!(rows[0].tier, Some(crate::opt_report::Tier::Served));
    assert_eq!(rows[0].region, crate::opt_report::RegionKind::Method);
}

/// The same site in a function WITHOUT a return-shape fact stays an ordinary
/// rule-1 denial. This is the anti-vacuity half: a classifier that answers
/// "served" unconditionally passes the test above and fails this one.
#[test]
fn a_return_in_a_plain_function_is_still_a_rule_1_denial() {
    let c = class_with_fields("C", &["x"]);
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    let stmts = vec![Stmt::Return(Some(new_c()), 0)];

    let session = Session::start();
    let _guard = crate::opt_report::enter_function_region("mk", false);
    let _ = run(&stmts, &classes);
    drop(_guard);
    let entries = session.entries();

    let rows = alloc_rows(&entries);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].rule.as_deref(), Some("rule 1 (provenance)"));
    assert_eq!(
        rows[0].tier,
        Some(crate::opt_report::Tier::CompilerLimitation)
    );
}

/// A closure region **without** a return-shape fact is an ordinary rule-1
/// denial — the closure half of `a_return_in_a_plain_function_…`.
///
/// R0 asserted the stronger statement (*no* closure is ever served) and that
/// was the honest measurement then: `collect_return_shape_functions` issued
/// facts only for `hir.functions` entries and the caller-side seed only fired
/// on a bare `Expr::FuncRef` callee, which a closure call never is. #7170 R1
/// makes both halves reach a closure, so the surviving assertion is the one
/// that still bites: servedness keys on the FACT, never on the syntax of the
/// returns. A classifier that read the return shape alone would mark this
/// whole population — 91.6% of dependency-JS allocation sites (#7170 §2) —
/// served and delete the wall it is supposed to measure.
#[test]
fn a_closure_region_without_the_fact_is_still_a_rule_1_denial() {
    let c = class_with_fields("C", &["x"]);
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    let stmts = vec![Stmt::Return(Some(new_c()), 0)];

    let session = Session::start();
    let _guard = crate::opt_report::enter_closure("mk", 7, false);
    let _ = run(&stmts, &classes);
    drop(_guard);
    let entries = session.entries();

    let rows = alloc_rows(&entries);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].rule.as_deref(),
        Some("rule 1 (provenance)"),
        "servedness must come from the fact, not from the return's syntax"
    );
    assert_eq!(
        rows[0].tier,
        Some(crate::opt_report::Tier::CompilerLimitation)
    );
}

/// #7170 R1: a closure region **with** a return-shape fact reports its return
/// site as served, exactly as a function region does.
///
/// This is what stops `codegen/closure.rs` reverting to R0's hard-coded
/// `false`: with the flag pinned off, every CommonJS module's producer sites
/// go back into the rule-1 bucket schedulers read, while the compiler is in
/// fact serving them. Paired with the test above, the two directions cannot
/// both be satisfied by a constant.
#[test]
fn a_closure_region_with_the_fact_reports_a_served_return() {
    let c = class_with_fields("C", &["x"]);
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    let stmts = vec![Stmt::Return(Some(new_c()), 0)];

    let session = Session::start();
    let _guard = crate::opt_report::enter_closure("mk", 7, true);
    let _ = run(&stmts, &classes);
    drop(_guard);
    let entries = session.entries();

    let rows = alloc_rows(&entries);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].rule.as_deref(),
        Some("rule 1 (provenance) — already served by return-shape"),
    );
    assert_eq!(rows[0].tier, Some(crate::opt_report::Tier::Served));
}

/// Only the RETURN position is served, across both nesting shapes a `return`
/// can put an allocation in: a constructor argument of the returned `new`, and
/// an argument of a returned *call*.
///
/// Both are in the body. The doc used to cite `return f(...)` while the body
/// built only `return new C(new C())` — a different code path, since the
/// `Expr::New` arm overrides the context and the `Expr::Call` arm is what
/// handles the other.
#[test]
fn only_the_return_position_is_marked_served() {
    let c = class_with_fields("C", &["x"]);
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    // `return new C(new C())` — outer is the return, inner is an argument.
    let stmts = vec![Stmt::Return(
        Some(Expr::New {
            byte_end: 0,
            class_name: "C".to_string(),
            args: vec![new_c()],
            type_args: Vec::new(),
            byte_offset: 0,
            cap_args_appended: 0,
        }),
        0,
    )];

    let session = Session::start();
    let _guard = crate::opt_report::enter_function_region("mk", true);
    let _ = run(&stmts, &classes);
    drop(_guard);
    let entries = session.entries();

    let rows = alloc_rows(&entries);
    assert_eq!(rows.len(), 2, "outer return plus inner argument");
    let served: Vec<_> = rows
        .iter()
        .filter(|e| e.tier == Some(crate::opt_report::Tier::Served))
        .collect();
    assert_eq!(served.len(), 1, "exactly the return position is served");
    assert_eq!(served[0].alloc_context.as_deref(), Some("return"));

    // `return f(new C())` — the allocation is a CALL ARGUMENT. Nothing here is
    // a return position, so nothing is served even in a producer region.
    //
    // Reuses the SAME `session`: `Session::start` takes a process-global,
    // non-reentrant lock, so opening a second one while the first is alive
    // deadlocks. `entries()` has already drained the sink, so the second phase
    // starts clean.
    let called = vec![Stmt::Return(
        Some(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(9)),
            args: vec![new_c()],
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        }),
        0,
    )];

    let _guard = crate::opt_report::enter_function_region("mk", true);
    let _ = run(&called, &classes);
    drop(_guard);
    let entries = session.entries();

    let rows = alloc_rows(&entries);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].alloc_context.as_deref(), Some("call argument"));
    assert_ne!(rows[0].tier, Some(crate::opt_report::Tier::Served));
}

/// Defect 1 (PR #7171 §3). Every anonymous literal renders as
/// `object literal { ... }` and carries `byte_offset: 0`, so
/// `(module, function, name, position, analysis, outcome, rule)` was the same
/// tuple for every unbound literal in a function and all but one vanished.
/// PR #7171 measured the consequence directly: suppressing 379 scaffolding
/// rows REVEALED 62 real user rows the dedup had been hiding.
#[test]
fn two_unbound_literals_in_one_function_are_two_rows() {
    let classes = HashMap::new();
    let stmts = vec![
        Stmt::Expr(anon_shape(Vec::new())),
        Stmt::Expr(anon_shape(Vec::new())),
    ];

    let session = Session::start();
    let _ = run(&stmts, &classes);
    let entries = session.entries();

    let rows = alloc_rows(&entries);
    assert_eq!(
        rows.len(),
        2,
        "two syntactic allocations are two rows, not one: {rows:#?}"
    );
    let mut ordinals: Vec<_> = rows.iter().filter_map(|e| e.alloc_ordinal).collect();
    ordinals.sort_unstable();
    assert_eq!(ordinals, vec![0, 1]);
}

/// ...and the de-duplication that motivated the key still works: a function
/// lowered twice (a boxed entry plus a typed clone) walks the same body and
/// produces the same ordinals, so its rows still collapse — and the count of
/// what collapsed is reported rather than left implicit.
#[test]
fn a_region_lowered_twice_still_collapses_and_says_how_much() {
    let classes = HashMap::new();
    let stmts = vec![
        Stmt::Expr(anon_shape(Vec::new())),
        Stmt::Expr(anon_shape(Vec::new())),
    ];

    let session = Session::start();
    let _guard = crate::opt_report::enter_function_region("twice", false);
    let _ = run(&stmts, &classes);
    let _ = run(&stmts, &classes);
    drop(_guard);
    let entries = session.entries();

    assert_eq!(
        alloc_rows(&entries).len(),
        2,
        "the second lowering collapses"
    );
    assert_eq!(
        crate::opt_report::masked_by_dedup(),
        2,
        "and the report says how many rows it folded away"
    );
}

// ── #7176 review, Major 1: `return` is a POSITION, not "anywhere under a
//    returned expression" ─────────────────────────────────────────────────
//
// `RETURN` is set once, at `Stmt::Return(Some(e))`, and `scan_expr` propagates
// `ctx` unchanged through its fallback arm — only `New`, `Call` arguments and
// `Array` override it. So every allocation nested inside a returned expression inherits
// the `return` label and, in a region flagged as a return-shape producer, `Tier::Served`
// with it.
//
// The return-shape fact covers the function's direct RETURN VALUE, plus (#7170 R2) fresh,
// agreeing conditional and logical result allocations. It still says nothing about a
// conditional's condition, a consumed short-circuit operand, an `await` or a member base
// that happens to sit inside the returned expression.
//
// The classifier keeps the syntactic bucket separate from the servedness bit so it can make
// that distinction. These tests force the producer flag on so the
// classifier is tested on its own terms rather than passing only because a
// different producer-side guard happens to reject the region.

fn ternary(a: Expr, b: Expr) -> Expr {
    Expr::Conditional {
        byte_offset: 0,
        condition: Box::new(Expr::Bool(true)),
        then_expr: Box::new(a),
        else_expr: Box::new(b),
    }
}

/// Run with the region flagged as a return-shape producer, which is the only
/// state in which the served classification can fire at all.
fn run_as_producer(
    stmts: &[Stmt],
    classes: &HashMap<String, &Class>,
) -> Vec<crate::opt_report::Entry> {
    let session = Session::start();
    let guard = crate::opt_report::enter_function_region("mk", true);
    let _ = run(stmts, classes);
    drop(guard);
    session.entries()
}

fn c_classes() -> Class {
    class_with_fields("C", &["x"])
}

/// `return cond ? new C() : new C()` — the arms retain their honest syntactic
/// bucket, but R2 now consumes both allocations to issue the producer fact.
#[test]
fn a_conditional_result_arm_is_reported_as_served_by_return_shape() {
    let c = c_classes();
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    let stmts = vec![Stmt::Return(Some(ternary(new_c(), new_c())), 0)];

    let entries = run_as_producer(&stmts, &classes);
    let rows = alloc_rows(&entries);
    assert_eq!(rows.len(), 2);
    for e in &rows {
        assert_ne!(
            e.alloc_context.as_deref(),
            Some("return"),
            "a conditional arm is not the returned value"
        );
        assert_eq!(
            e.tier,
            Some(crate::opt_report::Tier::Served),
            "R2 consumes each fresh conditional result arm"
        );
    }
}

/// The condition is evaluated but is not one of the values returned. Keep its
/// allocation unserved while both result arms are served; otherwise the R2
/// walker has merely reintroduced R0's "every nested operand is a return"
/// defect under a new boolean.
#[test]
fn a_conditional_condition_is_not_a_return_shape_source() {
    let c = c_classes();
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    let stmts = vec![Stmt::Return(
        Some(Expr::Conditional {
            byte_offset: 0,
            condition: Box::new(new_c()),
            then_expr: Box::new(new_c()),
            else_expr: Box::new(new_c()),
        }),
        0,
    )];

    let entries = run_as_producer(&stmts, &classes);
    let rows = alloc_rows(&entries);
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows.iter()
            .filter(|e| e.tier == Some(crate::opt_report::Tier::Served))
            .count(),
        2,
        "only the two result arms feed the return-shape fact"
    );
    assert_eq!(
        rows.iter()
            .filter(|e| e.tier != Some(crate::opt_report::Tier::Served))
            .count(),
        1,
        "the conditional's allocation-valued condition stays unserved"
    );
}

/// `return true && new C()` — the right operand is the only value this
/// expression can return, so the logical-return proof consumes it. It keeps
/// the honest operand-position label rather than masquerading as a bare
/// return.
#[test]
fn a_logical_result_operand_is_reported_as_served_by_return_shape() {
    let c = c_classes();
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    let stmts = vec![Stmt::Return(
        Some(Expr::Logical {
            byte_offset: 0,
            op: perry_hir::LogicalOp::And,
            left: Box::new(Expr::Bool(true)),
            right: Box::new(new_c()),
        }),
        0,
    )];

    let entries = run_as_producer(&stmts, &classes);
    let rows = alloc_rows(&entries);
    assert_eq!(rows.len(), 1);
    assert_ne!(rows[0].alloc_context.as_deref(), Some("return"));
    assert_eq!(rows[0].tier, Some(crate::opt_report::Tier::Served));
}

/// A fresh left operand is always truthy. In `new C() || new D()` it is the
/// returned value and the right allocation is consumed by short-circuiting.
/// Marking both served would put a structurally unreachable site back into the
/// population R0 corrected.
#[test]
fn a_consumed_logical_operand_is_not_a_return_shape_source() {
    let c = c_classes();
    let d = class_with_fields("D", &["x"]);
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    classes.insert("D".to_string(), &d);
    let new_d = Expr::New {
        byte_end: 0,
        class_name: "D".to_string(),
        args: Vec::new(),
        type_args: Vec::new(),
        byte_offset: 0,
        cap_args_appended: 0,
    };
    let stmts = vec![Stmt::Return(
        Some(Expr::Logical {
            byte_offset: 0,
            op: perry_hir::LogicalOp::Or,
            left: Box::new(new_c()),
            right: Box::new(new_d),
        }),
        0,
    )];

    let entries = run_as_producer(&stmts, &classes);
    let rows = alloc_rows(&entries);
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows.iter()
            .filter(|e| e.tier == Some(crate::opt_report::Tier::Served))
            .count(),
        1,
        "only the allocation that can become the logical result is served"
    );
    let served = rows
        .iter()
        .find(|e| e.tier == Some(crate::opt_report::Tier::Served))
        .expect("one served allocation");
    assert!(served.name.contains("C"));
}

/// `return await new C()` — the awaited operand is not the returned value
/// either; the promise's resolution is.
#[test]
fn an_awaited_operand_under_a_return_is_not_a_return_position() {
    let c = c_classes();
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    let stmts = vec![Stmt::Return(Some(Expr::Await(Box::new(new_c()), 0)), 0)];

    let entries = run_as_producer(&stmts, &classes);
    let rows = alloc_rows(&entries);
    assert_eq!(rows.len(), 1);
    assert_ne!(rows[0].alloc_context.as_deref(), Some("return"));
    assert_ne!(rows[0].tier, Some(crate::opt_report::Tier::Served));
}

/// `return new C().x` — the allocation is a member-access BASE. What is
/// returned is a field of it, which is not even an object.
#[test]
fn a_member_base_under_a_return_is_not_a_return_position() {
    let c = c_classes();
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    let stmts = vec![Stmt::Return(
        Some(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(new_c()),
            property: "x".to_string(),
            byte_offset: 0,
        }),
        0,
    )];

    let entries = run_as_producer(&stmts, &classes);
    let rows = alloc_rows(&entries);
    assert_eq!(rows.len(), 1);
    assert_ne!(rows[0].alloc_context.as_deref(), Some("return"));
    assert_ne!(rows[0].tier, Some(crate::opt_report::Tier::Served));
}

/// The anti-vacuity half: a BARE `return new C()` — the one shape the
/// return-shape fact actually covers — must still be `return` and still be
/// served. Without this, "never mark anything served" passes all four above.
#[test]
fn a_bare_return_is_still_a_return_position_and_still_served() {
    let c = c_classes();
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    let stmts = vec![Stmt::Return(Some(new_c()), 0)];

    let entries = run_as_producer(&stmts, &classes);
    let rows = alloc_rows(&entries);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].alloc_context.as_deref(), Some("return"));
    assert_eq!(rows[0].tier, Some(crate::opt_report::Tier::Served));
}

/// #10793. A `Ptr<Shape>` proof that no property access can ever spend must say
/// so, and the recorder must NOT fire for a proof that has one.
///
/// This is the pair, not the positive alone. The check it answers —
/// `repsel_census.check_unconsumed_is_explained` — is satisfied by ANY named
/// mechanism, so a recorder that fired on every selected local would turn the
/// census permanently green while naming a reason that is false for most of
/// them. The second half is what makes the first half worth anything.
///
/// `return <local>` is the shape that gets a local past rule 2 with no access
/// site at all (#7034 §4 exempts a bare return), which is the corpus shape too:
/// `buildRows`'s `row` in `benchmarks/app-patterns/kernels/batch.ts` survives
/// on a contained `rows.push(row)` and never reads a field.
#[test]
fn a_selected_promotion_with_no_access_site_names_its_mechanism() {
    let c = class_with_fields("C", &["x"]);
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);

    // Proven, and nothing in the body reads or writes a field of it.
    let session = Session::start();
    let facts = run(
        &[let_c(1, "idle"), Stmt::Return(Some(Expr::LocalGet(1)), 0)],
        &classes,
    );
    let entries = session.entries();
    drop(session);

    assert!(
        facts.contains_key(&1),
        "the recording must be observational: the local is still promoted"
    );
    assert!(
        entries
            .iter()
            .any(|e| e.name == "idle" && e.outcome == Outcome::Selected),
        "the win must still be counted, or there is no wasted promotion to explain"
    );
    let dropped = entries
        .iter()
        .find(|e| e.name == "idle" && e.outcome == Outcome::Unconsumed)
        .expect("a promotion with no access site must name a mechanism");
    assert_eq!(dropped.rule.as_deref(), Some("no_access_site"));
    assert_eq!(dropped.analysis, crate::opt_report::Analysis::PtrShape);
    assert_eq!(dropped.local_id, Some(1));
    assert!(
        dropped
            .reason
            .as_deref()
            .unwrap_or("")
            .contains("never itself the object of a property access"),
        "the reason must state the mechanism, not a neighbouring one: {:?}",
        dropped.reason
    );

    // The discriminating half: one declared-field store is enough, and the
    // recorder must stay silent.
    let session = Session::start();
    let facts = run(
        &[
            let_c(2, "used"),
            store_x(2),
            Stmt::Return(Some(Expr::LocalGet(2)), 0),
        ],
        &classes,
    );
    let entries = session.entries();
    drop(session);

    assert!(
        facts.contains_key(&2),
        "the accessed local is still promoted"
    );
    assert!(
        entries
            .iter()
            .any(|e| e.name == "used" && e.outcome == Outcome::Selected),
        "…and still counted as a win"
    );
    assert!(
        !entries
            .iter()
            .any(|e| e.name == "used" && e.outcome == Outcome::Unconsumed),
        "a local with an access site must NOT be reported as having none: {:?}",
        entries
            .iter()
            .filter(|e| e.name == "used")
            .map(|e| (e.outcome, e.rule.clone()))
            .collect::<Vec<_>>()
    );
}

/// `--emit-types` (#7685): a promoted local carries the TypeScript type its
/// proof names: the class, the record literal's object type, or nothing for
/// a `{}` builder seed.
#[test]
fn a_promoted_local_names_its_typescript_type() {
    let c = class_with_fields("C", &["x"]);
    let mut record = class_with_fields("__AnonShape_1f2e", &["x", "label-2"]);
    record.fields[1].ty = Type::String;
    let seed = class_with_fields("__AnonShape_0000", &[]);
    let mut classes = HashMap::new();
    classes.insert("C".to_string(), &c);
    classes.insert(record.name.clone(), &record);
    classes.insert(seed.name.clone(), &seed);
    let let_new = |id: u32, name: &str, class_name: &str, args: Vec<Expr>| Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Any,
        mutable: false,
        init: Some(Expr::New {
            byte_end: 0,
            class_name: class_name.to_string(),
            args,
            type_args: Vec::new(),
            byte_offset: 0,
            cap_args_appended: 0,
        }),
    };
    let read = |id: u32| {
        Stmt::Expr(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::LocalGet(id)),
            property: "x".to_string(),
            byte_offset: 0,
        })
    };
    let stmts = vec![
        let_c(1, "point"),
        store_x(1),
        let_new(
            2,
            "row",
            "__AnonShape_1f2e",
            vec![Expr::Number(1.0), Expr::String("a".into())],
        ),
        read(2),
        let_new(3, "bag", "__AnonShape_0000", Vec::new()),
    ];
    let session = Session::start();
    let facts = run(&stmts, &classes);
    let entries = session.entries();
    let ts = |name: &str| {
        entries
            .iter()
            .find(|e| e.name == name && e.outcome == Outcome::Selected)
            .map(|e| e.ts.clone())
    };
    assert!(facts.contains_key(&1) && facts.contains_key(&2));
    assert_eq!(ts("point"), Some(Some("C".to_string())));
    let row = ts("row")
        .expect("the record local must be promoted")
        .unwrap();
    assert!(
        row == "{ x: number; \"label-2\": any; }" || row == "{ x: any; \"label-2\": any; }",
        "{row}"
    );
    assert_eq!(ts("bag").flatten(), None);
}

/// Keys TypeScript cannot spell bare (`x²`) are quoted in the record type.
#[test]
fn a_record_key_outside_ascii_identifiers_is_quoted() {
    let record = class_with_fields("__AnonShape_2b3c", &["x²", "y"]);
    assert_eq!(
        crate::opt_report::shape_ts_type(&record, &HashSet::new(), false).as_deref(),
        Some("{ \"x²\": any; y: any; }")
    );
}
