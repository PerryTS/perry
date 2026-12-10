//! #11142: a per-evaluation class declaration's own name inside its body is
//! that evaluation's class object, not the shared template `ClassRef`.
//!
//! `class RC { #s; static make() { return attachConfig(RC) } }` declared in a
//! function takes the per-evaluation `ClassExprFresh` path, so the outer `RC`
//! is a fresh heap class object. Its body used to read `ClassRef("RC")`, and a
//! subclass built from that in a static factory (redis's
//! `RedisClient.factory`) pinned the template as its parent: `instanceof RC`
//! and `#s in` were then false for the caller's `RC`.

use crate::ir::{Class, Module};

fn lower(source: &str) -> Module {
    let module = perry_parser::parse_typescript(source, "self-binding.ts").expect("source parses");
    crate::lower::lower_module(&module, "self-binding", "self-binding.ts").expect("source lowers")
}

fn class<'a>(hir: &'a Module, name: &str) -> &'a Class {
    hir.classes
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("class `{name}` must be lowered: {:?}", hir.classes))
}

fn static_method_body(hir: &Module, class_name: &str, method: &str) -> String {
    let body = &class(hir, class_name)
        .static_methods
        .iter()
        .find(|m| m.name == method)
        .unwrap_or_else(|| panic!("static `{method}` must be lowered"))
        .body;
    format!("{body:?}")
}

fn factory_body(hir: &Module) -> String {
    let body = &hir
        .functions
        .iter()
        .find(|f| f.name == "factory")
        .expect("`factory` must be lowered")
        .body;
    format!("{body:?}")
}

#[test]
fn private_class_decl_self_reference_reads_its_evaluation() {
    let hir = lower(
        r#"
            function attach(Base: any) { return class extends Base {}; }
            export function factory(tag: string) {
                class RC {
                    #s = tag;
                    static make() { return new (attach(RC))(); }
                    static create() { return new RC(); }
                    static is(o: any) { return o instanceof RC; }
                }
                return RC;
            }
        "#,
    );
    let make = static_method_body(&hir, "RC", "make");
    assert!(
        !make.contains("ClassRef(\"RC\")"),
        "the self-reference passed to a factory must not be the template: {make}"
    );
    let create = static_method_body(&hir, "RC", "create");
    assert!(
        create.contains("NewDynamic"),
        "`new RC()` in the body must construct this evaluation: {create}"
    );
    let is = static_method_body(&hir, "RC", "is");
    assert!(
        is.contains("ty_expr: Some("),
        "`instanceof RC` in the body must test against this evaluation: {is}"
    );
    let factory = factory_body(&hir);
    assert!(
        factory.contains("evaluation_owner: Some("),
        "the fresh class object must initialize the self-binding: {factory}"
    );
}

#[test]
fn run_once_class_decl_keeps_its_class_ref() {
    // No private elements and no heritage, in a body that runs once: the
    // declaration keeps the shared template path, so a self-reference stays
    // the cheap `ClassRef` and does not become a capture that could move the
    // class onto the fresh path.
    let hir = lower(
        r#"
            function factory() {
                class Plain {
                    static make() { return new Plain(); }
                    static self() { return Plain; }
                }
                return Plain;
            }
            export const made = factory();
        "#,
    );
    let self_body = static_method_body(&hir, "Plain", "self");
    assert!(
        self_body.contains("ClassRef(\"Plain\")"),
        "a run-once declaration keeps its ClassRef: {self_body}"
    );
    let factory = factory_body(&hir);
    assert!(
        !factory.contains("ClassExprFresh"),
        "a run-once declaration must stay off the fresh path: {factory}"
    );
}

#[test]
fn repeatable_class_decl_shares_its_first_evaluation() {
    // #11759 (c′): the same declaration in a function that may run more than
    // once. Its first evaluation is the shared class and its later ones are
    // fresh; its members read their own evaluation, and `new Plain()` through
    // it takes the static construction while it holds the first evaluation.
    let hir = lower(
        r#"
            export function factory() {
                class Plain {
                    static make() { return new Plain(); }
                    static self() { return Plain; }
                }
                return Plain;
            }
        "#,
    );
    let factory = factory_body(&hir);
    assert!(
        factory.contains("ClassExprFresh") && factory.contains("shared_first_evaluation: Some("),
        "later evaluations are fresh, the first is shared: {factory}"
    );
    let self_body = static_method_body(&hir, "Plain", "self");
    assert!(
        !self_body.contains("ClassRef(\"Plain\")"),
        "a member reads its own evaluation, not the template: {self_body}"
    );
    let make = static_method_body(&hir, "Plain", "make");
    assert!(
        make.contains("ClassIsFirstEvaluation")
            && make.contains("class_name: \"Plain\"")
            && make.contains("NewDynamic"),
        "`new Plain()` is static for the first evaluation, by value after: {make}"
    );
}

fn constructor_body(hir: &Module, class_name: &str) -> String {
    let ctor = class(hir, class_name)
        .constructor
        .as_ref()
        .unwrap_or_else(|| panic!("`{class_name}` must have a constructor"));
    format!("{:?}", ctor.body)
}

#[test]
fn repeatable_computed_key_class_decl_reads_its_evaluation() {
    // #13965: undici's `HeadersList` inside the CommonJS factory, which is
    // not provably run once. The capture of `cmp` and the computed key make
    // the declaration a fresh class object; its constructor's `instanceof`
    // must test against that evaluation, not the template.
    let hir = lower(
        r#"
            export function factory() {
                function cmp(a: any, b: any) { return 1; }
                class L {
                    self: boolean;
                    constructor(init?: any) { this.self = init instanceof L; }
                    [Symbol.iterator]() { return 1; }
                    sorted() { return [].sort(cmp); }
                }
                return L;
            }
        "#,
    );
    let factory = factory_body(&hir);
    assert!(
        factory.contains("ClassExprFresh"),
        "the declaration must be a fresh class object: {factory}"
    );
    let ctor = constructor_body(&hir, "L");
    assert!(
        ctor.contains("InstanceOf")
            && !ctor.contains("ty_expr: None")
            && !ctor.contains("ty_expr: Some(ClassRef(\"L\"))"),
        "`instanceof L` in the constructor must test this evaluation: {ctor}"
    );
}

#[test]
fn repeatable_computed_key_class_without_captures_reads_its_evaluation() {
    let hir = lower(
        r#"
            export function factory() {
                class K {
                    [Symbol.iterator]() { return 1; }
                    static self() { return K; }
                }
                return K;
            }
        "#,
    );
    let self_body = static_method_body(&hir, "K", "self");
    assert!(
        !self_body.contains("ClassRef(\"K\")"),
        "a member reads its own evaluation, not the template: {self_body}"
    );
}

#[test]
fn run_once_computed_key_class_decl_keeps_its_class_ref() {
    let hir = lower(
        r#"
            const made = (function () {
                class K {
                    [Symbol.iterator]() { return 1; }
                    static self() { return K; }
                }
                return K;
            })();
            export { made };
        "#,
    );
    let self_body = static_method_body(&hir, "K", "self");
    assert!(
        self_body.contains("ClassRef(\"K\")"),
        "a run-once declaration keeps its ClassRef: {self_body}"
    );
}

#[test]
fn renamed_repeatable_class_constructs_its_lexical_evaluation() {
    let hir = lower(
        r#"
            class C {}
            for (let i = 0; i < 3; i++) {
                class C {}
                new C();
            }
        "#,
    );
    let init = format!("{:?}", hir.init);
    assert!(
        init.contains("ClassExprFresh") && init.contains("shared_first_evaluation: Some("),
        "the loop class must have multiple evaluations: {init}"
    );
    assert!(
        init.contains("ClassIsFirstEvaluation") && init.contains("NewDynamic"),
        "a renamed class constructs through its lexical binding after its first evaluation: {init}"
    );
}

#[test]
fn renamed_fresh_class_constructs_its_lexical_evaluation() {
    let hir = lower(
        r#"
            class C {}
            export function factory(tag: string) {
                class C { #tag = tag; }
                return new C();
            }
        "#,
    );
    let body = factory_body(&hir);
    assert!(
        body.contains("ClassExprFresh"),
        "class must be fresh: {body}"
    );
    assert!(
        body.contains("Return(Some(NewDynamic") && !body.contains("Return(Some(New {"),
        "a renamed private class constructs through its lexical value: {body}"
    );
}

#[test]
fn fresh_class_expression_constructs_its_lexical_evaluation() {
    let hir = lower(
        r#"
            export function factory(tag: string) {
                const C = class { field = tag; static tag = tag; };
                return new C();
            }
        "#,
    );
    let body = factory_body(&hir);
    assert!(
        body.contains("ClassExprFresh"),
        "class must be fresh: {body}"
    );
    assert!(
        body.contains("Return(Some(NewDynamic"),
        "a public class expression constructs through its lexical value: {body}"
    );
}

/// The evaluation's store into its own self-binding (`owner = <class>`) is the
/// binding's initialization, not a write the shared-mutable capture rewrite
/// (#5951) may count. Next's `RenderResult` shape: a repeatable declaration
/// whose static initializer constructs the class, plus a sibling closure that
/// constructs it too (its `new` forwards the captures, so the self-binding is
/// a boxed binding of the factory). Counting the store made the members read
/// the self capture as a one-element cell (`Y[0]`) while codegen stored the
/// class itself into the boxed binding: `new Y` in the static initializer
/// threw "undefined is not a constructor".
#[test]
fn class_decl_self_binding_is_never_a_shared_cell() {
    let hir = lower(
        r#"
            export function factory(tag: string) {
                class Y {
                    static #e = this.EMPTY = new Y(null);
                    static EMPTY: any;
                    response: any;
                    constructor(e: any) { this.response = e; }
                    static fromStatic(e: any) { return new Y(e + tag); }
                }
                function mk(e: any) { return new Y(e); }
                return [Y.EMPTY, mk(tag), Y.fromStatic("s")];
            }
        "#,
    );
    let factory = &hir
        .functions
        .iter()
        .find(|f| f.name == "factory")
        .expect("`factory` must be lowered")
        .body;
    let owners: Vec<&crate::ir::Stmt> = factory
        .iter()
        .filter(|s| {
            matches!(s, crate::ir::Stmt::Let { name, .. }
                if name.starts_with("__perry_class_expr_capture_owner_"))
        })
        .collect();
    assert!(
        !owners.is_empty(),
        "the self-binding owner is declared: {factory:?}"
    );
    for owner in owners {
        assert!(
            !matches!(
                owner,
                crate::ir::Stmt::Let {
                    init: Some(crate::ir::Expr::Array(..)),
                    ..
                }
            ),
            "the self-binding must hold the class, not a cell: {owner:?}"
        );
    }
    let y = class(&hir, "Y");
    for m in &y.static_methods {
        let body = format!("{:?}", m.body);
        assert!(
            !body.contains("IndexGet"),
            "static `{}` reads a capture through a cell: {body}",
            m.name
        );
    }
}

/// A class declared in a `for (let i …)` body that reads `i` clears its
/// self-binding at the top of each iteration. That clear precedes the
/// evaluation's own store, so it must not make the binding a shared-mutable
/// cell: codegen stores the evaluated class into the binding itself, and a
/// cell would receive the class where its box pointer was.
#[test]
fn loop_head_class_self_binding_stays_a_plain_binding() {
    let hir = lower(
        "for (let i = 0; i < 1; i++) { class LR { x = i; static self() { return LR; } } LR; }",
    );
    let owner = hir
        .init
        .iter()
        .find_map(|s| match s {
            crate::ir::Stmt::Let { name, init, .. }
                if name.starts_with("__perry_class_expr_capture_owner_") =>
            {
                init.as_ref()
            }
            _ => None,
        })
        .expect("the class evaluation owner is declared at module level");
    assert!(
        matches!(owner, crate::ir::Expr::Undefined),
        "owner must be a plain binding, got {owner:?}"
    );
}

/// After the loop, the refresh re-reads the expired head `i` from the class
/// the owner still holds. The shared first evaluation has no
/// `__perry_ctor_caps` array, so that read falls back to the class
/// environment slot instead of indexing `undefined`.
#[test]
fn expired_loop_head_capture_falls_back_to_the_class_environment() {
    let hir = lower(
        "for (let i = 0; i < 1; i++) { class LR { x = i; static self() { return LR; } } LR; }",
    );
    let refresh = hir
        .init
        .iter()
        .rev()
        .find_map(|s| match s {
            crate::ir::Stmt::Expr(e @ crate::ir::Expr::RefreshClassExprCaptures { .. }) => {
                Some(format!("{e:?}"))
            }
            _ => None,
        })
        .expect("a refresh follows the loop");
    assert!(refresh.contains("ClassEnvGet"), "{refresh}");
}
