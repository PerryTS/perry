//! Named class-expression naming and nested-class shadowing tests (split out
//! of `lower/tests.rs` to keep it under the 2,000-line cap, #10750).

/// #6679: a NAMED class EXPRESSION's `.name` is its own explicit name
/// (`Named` in `const B = class Named {}`), not the outer binding name. Per
/// spec a named class expression is not an anonymous function definition, so
/// the assignment's NamedEvaluation (`SetFunctionName` from `const B =`) must
/// not clobber the declared name. The module-top-level `const X = class {…}`
/// fast path registers the class under the binding name so `new B()` /
/// `instanceof B` resolve statically, and records a `class_display_names`
/// override to the explicit name for codegen to emit as `.name`. An ANONYMOUS
/// `const A = class {}` takes the inferred binding name and needs no override.
#[test]
fn test_named_class_expression_var_decl_reports_explicit_name() {
    let source = r#"
        const B = class Named {};
        const A = class {};
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");

    let named = hir
        .classes
        .iter()
        .find(|c| c.name == "B")
        .expect("class registered under binding name `B`");
    assert_eq!(
        hir.class_display_names.get(&named.id).map(String::as_str),
        Some("Named"),
        "named class expression must report its explicit name as `.name`"
    );

    let anon = hir
        .classes
        .iter()
        .find(|c| c.name == "A")
        .expect("anonymous class registered under inferred name `A`");
    assert_eq!(
        hir.class_display_names.get(&anon.id),
        None,
        "anonymous class expression uses the inferred binding name, no override"
    );
}

#[test]
fn class_static_block_in_lazy_chunk_is_lowered_at_its_evaluation_site() {
    let source = r#"
        var o82, ba7;
        var init_chunk = __esm({
            "chunk.js"() {
                o82 = (value, name) => value;
                ba7 = class {
                    static { o82(this, "BaseRegExpVisitor"); }
                };
                return ba7;
            }
        });
    "#;
    let parsed =
        perry_parser::parse_typescript(source, "lazy-chunk.ts").expect("lazy chunk parses");
    let hir =
        super::lower_module(&parsed, "lazy-chunk", "lazy-chunk.ts").expect("lazy chunk lowers");
    let class = hir
        .classes
        .iter()
        .find(|class| {
            class
                .static_methods
                .iter()
                .any(|method| method.name == "__perry_static_init_0")
        })
        .expect("class has a synthetic static-block method");
    let fresh_class_at_lazy_site = hir.functions.iter().any(|function| {
        let body = format!("{:?}", function.body);
        body.contains(&format!("ClassExprFresh {{ template: {:?}", class.name))
            && body.contains("static_init_order: [Block(0)]")
    });
    assert!(
        fresh_class_at_lazy_site,
        "the lazy callback must evaluate this class with its static-block plan"
    );
}

#[test]
fn new_class_expression_static_block_stays_at_lazy_evaluation_site() {
    let source = r#"
        var o82, ba7, Ca7;
        var init_chunk = __esm({
            "chunk.js"() {
                o82 = (value, name) => value;
                ba7 = class {};
                Ca7 = new class extends ba7 {
                    static { o82(this, "TerminalRegExpVisitor"); }
                };
                return Ca7;
            }
        });
    "#;
    let parsed =
        perry_parser::parse_typescript(source, "lazy-new-class.ts").expect("lazy class parses");
    let hir = super::lower_module(&parsed, "lazy-new-class", "lazy-new-class.ts")
        .expect("lazy class lowers");
    let target = hir
        .classes
        .iter()
        .find(|class| {
            class.static_methods.iter().any(|method| {
                method.name == "__perry_static_init_0"
                    && format!("{:?}", method.body).contains("TerminalRegExpVisitor")
            })
        })
        .expect("inline class has its static-block method");
    let evaluated_and_constructed_in_callback = hir.functions.iter().any(|function| {
        let body = format!("{:?}", function.body);
        body.contains(&format!("ClassExprFresh {{ template: {:?}", target.name))
            && body.contains("NewDynamic")
            && body.contains("static_init_order: [Block(0)]")
    });
    assert!(
        evaluated_and_constructed_in_callback,
        "`new class` must evaluate its fresh class and static block in the lazy callback"
    );
}

/// #12007: module lexical class-expression bindings share the pre-registered
/// local with their initializer, allowing the module TDZ pass to guard earlier
/// reads. `var` remains outside lexical TDZ rewriting.
#[test]
fn module_lexical_class_expression_binding_is_tdz_checked() {
    let source = r#"
        const readBefore = C;
        const typeofBefore = typeof C;
        const newBefore = new C();
        function early() { return C; }
        early();
        function shadow(C: any) { return C; }
        shadow(1);
        const C = class Named { static own = Named; static outer = C; };
        const Self = class { static outer = Self; };
        function late() { return new C(); }
        var V = class {};
        function readVar() { return V; }
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");

    let c_binding = hir
        .init
        .iter()
        .find_map(|stmt| match stmt {
            crate::ir::Stmt::Let { id, name, .. } if name == "C" => Some(*id),
            _ => None,
        })
        .expect("const C has a module local");
    let init_body = format!("{:#?}", hir.init);
    assert!(
        init_body.matches(crate::tdz_check::TDZ_THROW).count() >= 5,
        "direct read, typeof, new, named-expression outer read, and anonymous self-read must each remain in the TDZ: {init_body}"
    );
    let early = hir
        .functions
        .iter()
        .find(|function| function.name == "early")
        .expect("early function lowers");
    let early_body = format!("{:#?}", early.body);
    assert!(
        early_body.contains(crate::tdz_check::TDZ_CHECK),
        "an earlier reachable function read of C must be TDZ guarded: {early_body}"
    );
    assert!(
        early_body.contains(&format!(
            "LocalGet(\n                                {c_binding},"
        )),
        "the earlier read must use the same local as the class-expression binding: {early_body}"
    );
    let shadow = hir
        .functions
        .iter()
        .find(|function| function.name == "shadow")
        .expect("shadowing function lowers");
    let shadow_body = format!("{:#?}", shadow.body);
    assert!(
        !shadow_body.contains(crate::tdz_check::TDZ_CHECK),
        "a parameter with the same name must shadow the module binding: {shadow_body}"
    );

    let named = hir
        .classes
        .iter()
        .find(|class| class.name == "C")
        .expect("class C lowers");
    assert_eq!(
        hir.class_display_names.get(&named.id).map(String::as_str),
        Some("Named"),
        "adding the outer lexical slot must preserve the named expression's display name"
    );

    let late = hir
        .functions
        .iter()
        .find(|function| function.name == "late")
        .expect("late function lowers");
    let late_body = format!("{:#?}", late.body);
    assert!(
        late_body.contains("New {") && late_body.contains("class_name: \"C\""),
        "post-declaration construction must retain the static class path: {late_body}"
    );

    let read_var = hir
        .functions
        .iter()
        .find(|function| function.name == "readVar")
        .expect("readVar function lowers");
    let var_body = format!("{:#?}", read_var.body);
    assert!(
        !var_body.contains(crate::tdz_check::TDZ_CHECK),
        "var class-expression bindings remain outside module lexical TDZ rewriting: {var_body}"
    );
}

/// #8040: a `class A` declared inside a nested factory, referenced by `new A()`
/// from one of its OWN method bodies, while a same-named binding (`var A`)
/// exists in an enclosing scope.
///
/// `expr_new.rs` snapshotted `ctx.lookup_local("A")` unconditionally and, when
/// it hit, rerouted the construct to `NewDynamic { callee: LocalGet(<outer
/// slot>) }`. A method compiles to its own function, so that slot index names
/// an unrelated (undefined) local there and the construct threw `TypeError:
/// undefined is not a constructor` at runtime. The bare-ident read arm already
/// resolved the same name to the class via `forward_class_shadows_local`; this
/// makes `new` agree.
///
/// Next 16's webpack chunk for the bundled `@opentelemetry/api` is exactly this
/// shape — `var …,i,…` in the module IIFE and `class i { static getInstance(){
/// return this._instance || (this._instance = new i), this._instance } }` in an
/// inner factory — so `context.active()` was unreachable at request time.
#[test]
fn nested_class_shadowing_outer_var_constructs_the_class_not_the_local() {
    let source = r#"
        var A: any;
        const g = () => {
            class A {
                static mk(): any {
                    return new A();
                }
                m(): string {
                    return "ok";
                }
            }
            return A;
        };
        const out: any = g().mk().m();
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");

    // The class shares its name with the `var`, so it has a name of its own.
    let class = hir
        .classes
        .iter()
        .find(|c| c.name.starts_with("A$"))
        .expect("class A is lowered");
    let mk = class
        .static_methods
        .iter()
        .find(|m| m.name == "mk")
        .expect("static method mk is lowered");
    let body = format!("{:#?}", mk.body);

    assert!(
        constructs_only_through_own_evaluation(&mk.body, &class.name),
        "`new A()` inside A's own method must not construct through an \
         enclosing-scope local slot: {body}"
    );
    assert!(
        body.contains(&format!("class_name: {:?}", class.name)),
        "`new A()` inside A's own method must construct class A: {body}"
    );
}

/// A named class expression in a function is a fresh evaluation (#11298), so
/// self-construction goes through the lexical self binding (that evaluation),
/// not a static `New` of the shared template with the self cell appended as a
/// capture argument: the template's instances do not inherit from the
/// evaluated class's prototype (`instanceof c` was false for them).
#[test]
fn named_class_expr_self_new_constructs_through_its_evaluation() {
    let source = r#"
        const make = () => class c {
            static create(): any { return new c(); }
            constructor() { if (c === null) throw new Error("unreachable"); }
        };
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");
    let create = hir
        .classes
        .iter()
        .find(|class| class.name.starts_with("c__class_expr_"))
        .expect("named class expression is lowered")
        .static_methods
        .iter()
        .find(|method| method.name == "create")
        .expect("static create method is lowered");
    let body = format!("{:#?}", create.body);

    assert!(
        body.contains("NewDynamic {") && !body.contains("New {"),
        "`new c()` must construct the evaluated class through its self binding: {body}"
    );
}

/// A private update wraps its receiver twice: once for the read and once for
/// the write. Both guards must preserve the named class expression's lexical
/// self binding, including when that binding is captured by a nested arrow.
#[test]
fn named_class_expr_static_private_update_in_arrow_keeps_lexical_brand_owner() {
    let source = r#"
        const make = () => class c {
            static #v = 0;
            static f() { return (() => { c.#v++; return c.#v; })(); }
        };
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");
    let method = hir
        .classes
        .iter()
        .find(|class| class.name.starts_with("c__class_expr_"))
        .expect("named class expression is lowered")
        .static_methods
        .iter()
        .find(|method| method.name == "f")
        .expect("static f method is lowered");
    let body = format!("{:#?}", method.body);

    assert_eq!(
        body.matches("receiver_is_brand_owner: true").count(),
        3,
        "the update's read/write guards and the following read must identify the lexical class owner: {body}"
    );
    assert!(
        !body.contains("receiver_is_brand_owner: false"),
        "both guards around the private update must retain the lexical class owner: {body}"
    );
}

/// A named class expression whose outer binding has a different name uses a
/// synthetic registry key. `typeof` must still resolve the source-level inner
/// name through the class body's lexical binding rather than an optional
/// global lookup.
#[test]
fn typeof_named_class_expr_inner_binding_uses_the_current_class() {
    let source = r#"
        var B = class l {
            static selfType(): string { return typeof l; }
        };
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");
    let method = hir
        .classes
        .iter()
        .flat_map(|class| &class.static_methods)
        .find(|method| method.name == "selfType")
        .expect("static selfType method is lowered");
    let body = format!("{:#?}", method.body);

    assert!(
        body.contains("ClassRef") && !body.contains("js_global_get_optional"),
        "the class's inner name must resolve to its synthetic ClassRef: {body}"
    );
}

/// A sibling class declaration is already a known lexical binding while an
/// earlier class method is lowered, even though its registry entry is emitted
/// later. The unresolved-constructor guard must preserve that forward binding.
/// `new Child()` where `Child` is declared after the class: the constructor is
/// read from the cell the class holds, not named statically.
fn constructs_through_a_cell(body: &[crate::Stmt]) -> bool {
    let text: String = format!("{body:?}").split_whitespace().collect();
    text.contains("NewDynamic{callee:")
        && text.contains("IndexGet{")
        && !text.contains("New{class_name:")
}

#[test]
fn nested_method_constructs_forward_declared_sibling_class_through_its_binding() {
    let source = r#"
        function make() {
            class Base {
                makeChild(): any {
                    return new Child();
                }
            }
            class Child extends Base {}
            return Base;
        }
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");
    let make_child = hir
        .classes
        .iter()
        .find(|class| class.name == "Base")
        .expect("Base class is lowered")
        .methods
        .iter()
        .find(|method| method.name == "makeChild")
        .expect("makeChild method is lowered");

    assert!(
        constructs_through_a_cell(&make_child.body),
        "the later sibling is constructed through its binding: {:#?}",
        make_child.body
    );
}

/// Forward-declaration bookkeeping uses source identifiers, while a sibling
/// class may use a collision-safe registration name. Constructor resolution
/// must compare the source identifier before rejecting the forward binding.
#[test]
fn nested_method_constructs_collision_renamed_forward_sibling_class_through_its_binding() {
    let source = r#"
        function first() {
            class Child {}
            return Child;
        }
        function make() {
            class Base {
                makeChild(): any {
                    return new Child();
                }
            }
            class Child extends Base {}
            return Base;
        }
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");
    let make_child = hir
        .classes
        .iter()
        .find(|class| class.name == "Base")
        .expect("Base class is lowered")
        .methods
        .iter()
        .find(|method| method.name == "makeChild")
        .expect("makeChild method is lowered");

    assert!(
        constructs_through_a_cell(&make_child.body),
        "the later sibling is constructed through its binding: {:#?}",
        make_child.body
    );
}

/// A collision-safe registration key is compiler-internal; the evaluated
/// class declaration must still bind and read through its source-level name.
#[test]
fn fresh_class_declaration_collision_keeps_lexical_binding() {
    let source = r#"
        function first() {
            class C { #x = 1; }
            return C;
        }
        function second() {
            class C { #x = 2; static missing; }
            const value = C.missing;
            return C;
        }
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");
    let second = hir
        .functions
        .iter()
        .find(|function| function.name == "second")
        .expect("second function lowers");
    let (binding_id, template) = second
        .body
        .iter()
        .find_map(|stmt| match stmt {
            crate::Stmt::Let {
                id,
                name,
                init: Some(crate::Expr::ClassExprFresh { template, .. }),
                ..
            } if name == "C" => Some((*id, template.as_str())),
            _ => None,
        })
        .expect("fresh class is bound under source name");
    assert_ne!(template, "C", "second template should be collision-renamed");
    assert!(second.body.iter().any(|stmt| {
        matches!(stmt, crate::Stmt::Return(Some(crate::Expr::LocalGet(id)), _) if *id == binding_id)
    }));
    assert!(second.body.iter().any(|stmt| {
        matches!(
            stmt,
            crate::Stmt::Let {
                name,
                init: Some(crate::Expr::PropertyGet { object, property, .. }),
                ..
            } if name == "value"
                && property == "missing"
                && matches!(object.as_ref(), crate::Expr::LocalGet(id) if *id == binding_id)
        )
    }));
}

/// A fresh class's end-of-body capture refresh must preserve the whole
/// one-element shared-mutable cell, matching the initial `ClassExprFresh`
/// snapshot. Refreshing with `cell[0]` stores the scalar value, while lifted
/// members still read the constructor capture as `capture[0]`.
#[test]
fn fresh_class_holds_the_shared_capture_cell_and_is_not_refreshed() {
    let source = r#"
        const exported = (() => {
            let dep;
            dep = { default: "ok" };
            const holder = {};
            holder.default = class {
                read() { return dep.default; }
            };
            return holder.default;
        })();
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");
    let compact: String = format!("{:#?}", hir.init)
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();

    assert!(
        compact.contains("captured_args:[LocalGet("),
        "the class holds the cell itself, not the value in it: {compact}"
    );
    assert!(
        !compact.contains("RefreshClassExprCaptures{"),
        "a class that holds the cell needs no refresh: {compact}"
    );
}

/// A mutable lexical classic-for binding captured by a class uses the shared
/// one-element cell representation.  The backedge must copy its current value
/// into a fresh cell before the update, matching CreatePerIterationEnvironment:
/// instances from completed iterations retain their own capture cell, while a
/// `var` head continues to share one binding for the whole loop.
#[test]
fn classic_for_class_capture_freshens_lexical_cell_before_update() {
    let source = r#"
        const lexical = [];
        for (let i = 0; i < 3; i++) {
            class Lexical { value() { return i; } }
            lexical.push(new Lexical());
        }

        const shared = [];
        for (var i = 0; i < 3; i++) {
            class Shared { value() { return i; } }
            shared.push(new Shared());
        }
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");
    let loops: Vec<_> = hir
        .init
        .iter()
        .filter_map(|stmt| match stmt {
            crate::Stmt::For { init, update, .. } => Some((init, update)),
            _ => None,
        })
        .collect();
    assert_eq!(loops.len(), 2, "fixture lowers to lexical and var loops");

    let lexical_id = match loops[0].0.as_deref() {
        Some(crate::Stmt::Let {
            id,
            init: Some(crate::Expr::Array(items, _)),
            ..
        }) if items.len() == 1 => *id,
        other => panic!("lexical head must lower to one shared capture cell: {other:#?}"),
    };
    assert!(matches!(
        loops[0].1,
        Some(crate::Expr::Sequence(items))
            if matches!(
                items.as_slice(),
                [
                    crate::Expr::LocalSet(set_id, fresh),
                    crate::Expr::IndexUpdate { object, .. },
                ] if *set_id == lexical_id
                    && matches!(
                        fresh.as_ref(),
                        crate::Expr::Array(values, _)
                            if matches!(
                                values.as_slice(),
                                [crate::Expr::IndexGet { object, .. }]
                                    if matches!(object.as_ref(), crate::Expr::LocalGet(id) if *id == lexical_id)
                            )
                    )
                    && matches!(object.as_ref(), crate::Expr::LocalGet(id) if *id == lexical_id)
            )
    ));

    assert!(
        loops[1].0.is_none(),
        "var head is hoisted outside For::init"
    );
    // The `var` head binds the script's one `i` (its VarDeclaredNames), the
    // binding every `Shared` instance reads: the update writes it in place,
    // with no fresh per-iteration copy as in the lexical loop above.
    assert!(
        matches!(loops[1].1, Some(crate::Expr::Update { id, .. }) if *id != lexical_id),
        "var head update writes the one shared binding: {:?}",
        loops[1].1
    );
}

/// Companion (the case the depth rule must NOT break): a module-scope `class e`
/// and a factory-local `let e` holding a different constructor. JS says the
/// nearer local wins, so `new e()` inside the factory must still construct the
/// LOCAL's value — mysql2's bundled chunk shape, where taking the class instead
/// silently ran the wrong constructor.
#[test]
fn factory_local_still_shadows_module_scope_class_in_new() {
    let source = r#"
        class e {
            tag(): string { return "class-e"; }
        }
        function make(): any {
            const e: any = function () { return undefined; };
            return new e();
        }
        const keep: any = e;
        const out: any = make();
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");

    let make = hir
        .functions
        .iter()
        .find(|f| f.name == "make")
        .expect("function make is lowered");
    let body = format!("{:#?}", make.body);

    assert!(
        body.contains("NewDynamic"),
        "a factory-local binding must keep shadowing a module-scope class of \
         the same name for `new`: {body}"
    );
}

/// #8040, the shape the minified `@opentelemetry/api` bundle actually has: a
/// file with MANY same-named single-letter classes over one outer `var i`.
///
/// The collision rename accidentally immunised every duplicate — `i$0`, `i$1`,
/// … match no local, so `lookup_local` missed and the reroute never fired for
/// them. Only the FIRST `class i`, the one that keeps the bare name, was
/// broken. That asymmetry is why the bundle's `trace` API worked while its
/// `context` and `propagation` APIs did not, and why a symptom that looks like
/// "prototype methods are missing" moves when unrelated code is added to the
/// file. All three must construct their own class.
#[test]
fn first_of_several_same_named_nested_classes_constructs_itself() {
    let source = r#"
        function t(n: string, f: () => any): void {
            try { console.log(n + ": " + String(f())); } catch (e) { console.log(String(e)); }
        }
        var i: any;
        const f1 = () => {
            class i {
                static mk(): any { return new i(); }
                m(): string { return "one"; }
            }
            return i;
        };
        const f2 = () => {
            class i {
                static mk(): any { return new i(); }
                m(): string { return "two"; }
            }
            return i;
        };
        const f3 = () => {
            class i {
                static mk(): any { return new i(); }
                m(): string { return "three"; }
            }
            return i;
        };
        t("f1", () => f1().mk().m());
        t("f2", () => f2().mk().m());
        t("f3", () => f3().mk().m());
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");

    // Each `class i` has a name of its own; the first is lowered first.
    let first = hir
        .classes
        .iter()
        .find(|c| c.name.starts_with("i$"))
        .expect("the first class i is lowered");
    let mk = first
        .static_methods
        .iter()
        .find(|m| m.name == "mk")
        .expect("static method mk is lowered");
    let body = format!("{:#?}", mk.body);

    assert!(
        constructs_only_through_own_evaluation(&mk.body, &first.name),
        "`new i()` inside i's own method must not construct through the \
         enclosing binding's slot: {body}"
    );
    assert!(
        body.contains(&format!("class_name: {:?}", first.name)),
        "`new i()` inside i's own method must construct class i: {body}"
    );
}

/// Over-trigger guard: a binding declared in the METHOD's own scope still wins.
/// `m() { const C = Other; return new C(); }` constructs `Other`, not the
/// enclosing class — `lookup_local_in_current_scope` is what keeps that true.
#[test]
fn method_local_shadowing_the_class_name_still_wins_in_new() {
    let source = r#"
        class Other {
            tag(): string { return "other"; }
        }
        const g = () => {
            class C {
                static mk(): any {
                    const C: any = Other;
                    return new C();
                }
            }
            return C;
        };
        const out: any = g().mk();
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");

    let mk = hir
        .classes
        .iter()
        .find(|c| c.name == "C")
        .expect("class C is lowered")
        .static_methods
        .iter()
        .find(|m| m.name == "mk")
        .expect("static method mk is lowered");
    let body = format!("{:#?}", mk.body);

    assert!(
        body.contains("NewDynamic"),
        "a method-scope local named after the class must still win for `new`: {body}"
    );
}

/// Every by-value `new` in `body` constructs class `class_name`'s own
/// evaluation (#11759 (c′): a declaration that may be evaluated more than
/// once constructs its first evaluation statically and a later one through
/// the evaluation its member reads from the class environment), never an
/// enclosing scope's binding of the same name.
fn constructs_only_through_own_evaluation(body: &[crate::ir::Stmt], class_name: &str) -> bool {
    use crate::ir::{Expr, Stmt};
    // Locals the body binds to its class environment.
    let own: Vec<crate::types::LocalId> = body
        .iter()
        .filter_map(|stmt| match stmt {
            Stmt::Let {
                id,
                init: Some(Expr::ClassEnvGet { class_name: c, .. }),
                ..
            } if c == class_name => Some(*id),
            _ => None,
        })
        .collect();
    let reads_own = |e: &Expr| match e {
        Expr::LocalGet(id) => own.contains(id),
        Expr::IndexGet { object, .. } => {
            matches!(object.as_ref(), Expr::LocalGet(id) if own.contains(id))
        }
        Expr::ClassEnvGet { class_name: c, .. } => c == class_name,
        _ => false,
    };
    let mut ok = true;
    fn visit(e: &Expr, check: &mut dyn FnMut(&Expr)) {
        check(e);
        crate::walker::walk_expr_children(e, &mut |c| visit(c, check));
    }
    for stmt in body {
        crate::walker::stmt_any_expr(stmt, &mut |e| {
            visit(e, &mut |x| {
                if let Expr::NewDynamic { callee, .. } = x {
                    if !reads_own(callee) {
                        ok = false;
                    }
                }
            });
            false
        });
    }
    ok
}

#[test]
fn class_expression_forward_reads_use_the_lexical_tdz() {
    let ast =
        perry_parser::parse_typescript("new C(); typeof C; const C = class {};", "tdz.ts").unwrap();
    let hir = super::lower_module(&ast, "tdz", "tdz.ts").unwrap();
    let early = format!("{:?}", &hir.init[..2]);
    assert!(early.contains(crate::tdz_check::TDZ_THROW), "{early}");
    assert!(
        !early.contains("New { class_name"),
        "construction must read the lexical value: {early}"
    );
}

/// The home of `super[key]` follows the member it stands in: the class in a
/// static block, its prototype in a field or constructor, also where the class
/// is in a static method of another one.
#[test]
fn a_computed_super_key_has_the_home_of_its_own_member() {
    let lower = |src: &str| {
        let ast = perry_parser::parse_typescript(src, "home.ts").unwrap();
        let hir = super::lower_module(&ast, "home", "home.ts").unwrap();
        format!("{hir:?}")
    };
    // Per call: is the home a prototype, and not the class?
    let homes = |text: &str| {
        text.split("ObjectSuperMethodCall { ")
            .skip(1)
            .map(|call| {
                let home = call.split_once("home: ").unwrap().1;
                let home = home.split_once(", key: ").unwrap().0;
                home.contains("is_static: false")
            })
            .collect::<Vec<_>>()
    };
    let block = lower(
        "const k: any = 'm'; class B {}\n\
         class C extends B { static { super[k](); } static f = super[k](); }",
    );
    let block_homes = homes(&block);
    assert!(block_homes.len() >= 2, "{block}");
    assert!(!block_homes.contains(&true), "{block}");
    let nested = lower(
        "const k: any = 'm'; class B {}\n\
         class O { static s() { class C extends B {\n\
           f = super[k](); #p = super[k](); constructor() { super(); super[k](); }\n\
         } return C; } }",
    );
    let nested_homes = homes(&nested);
    assert!(nested_homes.len() >= 3, "{nested}");
    assert!(!nested_homes.contains(&false), "{nested}");
}

/// A private method or accessor binds its own home, so that neither its
/// `super` nor that of its arrows is the one of a member around the class.
#[test]
fn a_private_member_has_its_own_super_home() {
    let private = |is_static: &str| {
        format!(
            "{is_static} #m() {{ return super.x; }}\n\
             {is_static} get #g() {{ return () => super.x; }}\n\
             {is_static} set #g(v) {{ super.x(v); }}\n\
             {is_static} all() {{ this.#g = this.#g; return this.#m(); }}"
        )
    };
    for (is_static, flag) in [("", "false"), ("static", "true")] {
        let src = format!(
            "class B {{}} class O extends B {{ m() {{ super.x;\n\
             class C extends B {{ {} }} return C; }} }}",
            private(is_static)
        );
        let ast = perry_parser::parse_typescript(&src, "home.ts").unwrap();
        let hir = super::lower_module(&ast, "home", "home.ts").unwrap();
        let text = format!("{hir:?}");
        // One home for `O.m`, and one for each private member.
        let own = format!("is_static: {flag} }}");
        let count = text
            .split("ClassMethodHome { ")
            .skip(1)
            .filter(|home| {
                home.split_once('}')
                    .is_some_and(|(h, _)| format!("{h}}}").ends_with(&own))
            })
            .count();
        assert!(count >= 3 + usize::from(flag == "false"), "{src}\n{text}");
        assert!(!text.contains("SuperPropertyGet { property"), "{text}");
    }
}

#[test]
fn class_super_home_is_a_lexical_binding_captured_by_arrows() {
    let ast = perry_parser::parse_typescript("class B {} class C extends B { m() { return () => super.x; } static m() { return super.x; } }", "home.ts").unwrap();
    let hir = super::lower_module(&ast, "home", "home.ts").unwrap();
    let class = hir.classes.iter().find(|c| c.name == "C").unwrap();
    for method in class.methods.iter().chain(&class.static_methods) {
        let text = format!("{:?}", method.body);
        assert!(text.contains("ClassMethodHome"), "{text}");
        assert!(text.contains("ObjectSuperPropertyGet"), "{text}");
        assert!(!text.contains("SuperPropertyGet { property"), "{text}");
    }
}
