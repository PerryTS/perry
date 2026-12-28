//! R-ASYNCRES: node:async_hooks `AsyncResource` declares its effects in
//! perry-runtime async_hooks.rs (node lib/async_hooks.js). `new
//! AsyncResource(type, opts)` reads `opts.triggerAsyncId` and
//! `opts.requireManualDestroy` and makes an instance of the canonical
//! prototype, which it hands to every enabled hook's `init`.
//! `runInAsyncScope(fn, thisArg, ...args)` is `ReflectApply(fn, thisArg,
//! args)`: fn's `this` is exactly `thisArg`, its parameters exactly the
//! arguments, and the call returns what fn returns. `asyncId()` and
//! `triggerAsyncId()` give a Number, `emitDestroy()` gives `this`. Every
//! way a program names the constructor runs the declaration (Effect's
//! fiber takes it from `process.getBuiltinModule`). The resource escapes
//! while a hook may see it: a reached `createHook`, or a reached
//! `executionAsyncResource`, which returns the resource inside its scope.
use super::*;
use crate::model::prim;

/// The import line and the constructor expression of each form: a named
/// import, a namespace import's member, a member of the module object
/// `require` returns, a destructured require, `process.getBuiltinModule`
/// (Effect's FiberImpl), the constructor stored in a variable first.
const FORMS: [(&str, &str); 6] = [
    (
        "import { AsyncResource } from \"async_hooks\";",
        "AsyncResource",
    ),
    (
        "import * as ah from \"node:async_hooks\";",
        "ah.AsyncResource",
    ),
    ("const ah = require(\"async_hooks\");", "ah.AsyncResource"),
    (
        "const { AsyncResource } = require(\"node:async_hooks\");",
        "AsyncResource",
    ),
    (
        "const AR: any = (globalThis as any).process.getBuiltinModule(\"node:async_hooks\").AsyncResource;",
        "AR",
    ),
    (
        "const AR: any = require(\"async_hooks\").AsyncResource;",
        "AR",
    ),
];

/// Not ⊤, and every object receiver is of `class` (at least one is). A
/// read may also see `undefined` (a `runInAsyncScope` on a receiver that is
/// no AsyncResource returns it without calling) or the runtime's own Error
/// (the TypeError of a callee that is not callable).
fn only(s: &SiteFacts, class: &str) -> bool {
    let objs: Vec<&String> = s
        .receivers
        .iter()
        .filter(|r| !r.starts_with("primitive:undefined") && r.as_str() != "obj:runtime:Error")
        .collect();
    !s.top && !objs.is_empty() && objs.iter().all(|r| r.ends_with(class))
}

const CALL: &str = r#"
            class T { k = 1; }
            class A { v = 2; }
            class B { w = 3; }
            class R { q = 4; }
            function body(this: any, a: any, b: any) {
                console.log(this.k, a.v, b.w);
                return new R();
            }
            function probe(x: any) { return x.q; }
"#;

/// `runInAsyncScope(fn, thisArg, a, b)` calls fn with `this` = thisArg and
/// parameters a, b, and returns fn's result: nothing is ⊤.
#[test]
fn run_in_async_scope_calls_fn_with_this_and_args() {
    for (import, ctor) in FORMS {
        let pf = facts(&format!(
            r#"
            {import}
            {CALL}
            const r: any = new {ctor}("t");
            console.log(probe(r.runInAsyncScope(body, new T(), new A(), new B())));
        "#
        ));
        for (key, class) in [("k", ":T"), ("v", ":A"), ("w", ":B"), ("q", ":R")] {
            let s = site(&pf, key);
            assert!(only(s, class), "{import} .{key}: {s:?}\n{}", pf.dump_text());
        }
    }
}

/// Effect's FiberImpl.evaluate (internal/effect.js 388-402, rung b04): a
/// method that captures a resource on its instance and runs itself again
/// through `runInAsyncScope(this.evaluate, this, x)`. `this` stays the
/// instance and the parameter the program's object.
#[test]
fn effect_fiber_shape_keeps_this_and_params() {
    let pf = facts(
        r#"
        const AR = (globalThis as any).process?.getBuiltinModule?.("node:async_hooks")?.AsyncResource;
        const capture = () => (AR === undefined ? undefined : new AR("effect/Fiber"));
        class X { v = 1; }
        class Fiber {
            ctx: any = undefined;
            n = 0;
            evaluate(x: any): any {
                if (this.ctx !== undefined) {
                    const c = this.ctx;
                    this.ctx = undefined;
                    return c.runInAsyncScope(this.evaluate, this, x);
                }
                this.n += x.v;
                this.ctx = capture();
                return this.n;
            }
        }
        const f = new Fiber();
        f.evaluate(new X());
        console.log(f.evaluate(new X()));
    "#,
    );
    assert!(only(site(&pf, "v"), ":X"), "{}", pf.dump_text());
    assert!(only(site(&pf, "n"), ":Fiber"), "{}", pf.dump_text());
    assert!(only(site(&pf, "ctx"), ":Fiber"), "{}", pf.dump_text());
}

/// What fn throws, `runInAsyncScope` throws: the catch gets fn's value.
#[test]
fn run_in_async_scope_throws_what_fn_throws() {
    for (import, ctor) in FORMS {
        let pf = facts(&format!(
            r#"
            {import}
            class E {{ m = 1; }}
            const r: any = new {ctor}("t");
            try {{
                r.runInAsyncScope(function () {{ throw new E(); }}, undefined);
            }} catch (e: any) {{
                console.log(e.m);
            }}
        "#
        ));
        let s = site(&pf, "m");
        assert!(only(s, ":E"), "{import}: {s:?}\n{}", pf.dump_text());
    }
}

/// `asyncId()` / `triggerAsyncId()` give a Number (undefined on an object
/// that is no resource); `emitDestroy()` gives the resource back.
#[test]
fn ids_are_numbers_and_emit_destroy_returns_this() {
    let pf = facts(
        r#"
        import { AsyncResource } from "async_hooks";
        function p1(v: any) { return v.q1; }
        function p2(v: any) { return v.q2; }
        class Z { zz = 1; }
        const r: any = new AsyncResource("t", { triggerAsyncId: 1 });
        console.log(p1(r.asyncId()), p2(r.triggerAsyncId()));
        r.z = new Z();
        const d: any = r.emitDestroy();
        console.log(d.z.zz);
    "#,
    );
    for key in ["q1", "q2"] {
        let s = site(&pf, key);
        assert!(
            !s.top
                && s.receiver_values.is_empty()
                && s.receiver_prims & !(prim::NUM | prim::UNDEF) == 0,
            ".{key}: {s:?}\n{}",
            pf.dump_text()
        );
    }
    assert!(only(site(&pf, "zz"), ":Z"), "{}", pf.dump_text());
}

/// An own `runInAsyncScope` the program stores on the resource is the one
/// a later call runs.
#[test]
fn own_run_in_async_scope_store_is_honored() {
    let pf = facts(
        r#"
        import { AsyncResource } from "async_hooks";
        class X { q = 1; }
        function probe(x: any) { return x.q; }
        const r: any = new AsyncResource("t");
        r.runInAsyncScope = function (f: any) { return new X(); };
        console.log(probe(r.runInAsyncScope(function () { return 1; }, undefined)));
    "#,
    );
    let s = site(&pf, "q");
    assert!(
        s.receivers.iter().any(|r| r.ends_with(":X")),
        "{s:?}\n{}",
        pf.dump_text()
    );
}

/// A program that stores onto the resource from code a hook may run: what
/// is read back off the resource is unknown.
fn escapes(pf: &ProgramFacts) {
    let s = site(pf, "z1");
    assert!(s.top, "{s:?}\n{}", pf.dump_text());
}

/// `executionAsyncResource()` inside the scope returns the resource, as
/// an unknown value (the export is undeclared): a store through it reaches
/// the resource, which therefore escapes, in each way the program names the
/// export, before or after the resource is made.
#[test]
fn execution_async_resource_reachable_makes_resources_escape() {
    for (import, get) in [
        (
            "import { AsyncResource, executionAsyncResource } from \"async_hooks\";",
            "executionAsyncResource()",
        ),
        (
            "import { AsyncResource } from \"async_hooks\"; import * as ah from \"node:async_hooks\";",
            "ah.executionAsyncResource()",
        ),
        (
            "const { AsyncResource } = require(\"async_hooks\"); const ah = require(\"async_hooks\");",
            "ah.executionAsyncResource()",
        ),
        (
            "const { AsyncResource, executionAsyncResource } = require(\"node:async_hooks\");",
            "executionAsyncResource()",
        ),
    ] {
        let pf = facts(&format!(
            r#"
            {import}
            const r: any = new AsyncResource("t");
            r.runInAsyncScope(function () {{ const cur: any = {get}; cur.foo = {{ z1: 1 }}; }}, undefined);
            console.log(r.foo.z1);
        "#
        ));
        escapes(&pf);
    }
}

/// A reached `createHook`: the hook's `init` gets each resource made, before
/// or after the hook.
#[test]
fn create_hook_reachable_makes_resources_escape() {
    for order in [true, false] {
        let hook = r#"require("async_hooks").createHook({ init(id: any, type: any, tid: any, res: any) { res.foo = { z1: 1 }; } }).enable();"#;
        let make = r#"const r: any = new (require("async_hooks").AsyncResource)("t"); console.log(r.foo.z1);"#;
        let src = if order {
            format!("{hook}\n{make}")
        } else {
            format!("{make}\n{hook}")
        };
        escapes(&facts(&src));
    }
}

/// Control: without a hook and without `executionAsyncResource`, the store
/// the program makes itself is what the read sees.
#[test]
fn without_hooks_the_resource_stays_known() {
    let pf = facts(
        r#"
        import { AsyncResource } from "async_hooks";
        class F { z1 = 1; }
        const r: any = new AsyncResource("t");
        r.foo = new F();
        console.log(r.foo.z1);
    "#,
    );
    assert!(only(site(&pf, "z1"), ":F"), "{}", pf.dump_text());
}

/// A program class that is only NAMED `AsyncResource` (undici's stub, a
/// local class expression) is an ordinary parent: a subclass instance
/// inherits its methods, so the inherited call resolves to the program
/// method and its result is that method's return value. Before, the parent
/// was taken for node's native class by its name alone (native_extends), so
/// the program class was not the parent and the inherited call was ⊤.
#[test]
fn program_class_named_async_resource_is_an_ordinary_parent() {
    for parent in [
        "class AsyncResource { tag: string; constructor(t: string) { this.tag = t; } make(): any { return new R(); } }",
        "const AsyncResource = class { tag: string; constructor(t: string) { this.tag = t; } make(): any { return new R(); } };",
    ] {
        let pf = facts(&format!(
            r#"
            class R {{ q = 4; }}
            {parent}
            class Handler extends AsyncResource {{ constructor() {{ super("h"); }} }}
            function probe(x: any) {{ return x.q; }}
            const h: any = new Handler();
            console.log(probe(h.make()));
        "#
        ));
        let call = site(&pf, "make");
        assert!(
            only(call, ":Handler"),
            "{parent} .make: {call:?}\n{}",
            pf.dump_text()
        );
        let read = site(&pf, "q");
        assert!(
            only(read, ":R"),
            "{parent} .q: {read:?}\n{}",
            pf.dump_text()
        );
    }
}
