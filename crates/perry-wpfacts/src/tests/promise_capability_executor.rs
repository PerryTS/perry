//! `then`, `catch` and `finally` construct a program species with
//! NewPromiseCapability (ECMA-262 27.2.1.5): `new C(executor)`, where the
//! executor is a runtime function whose closure is the capability. Called
//! with `(resolve, reject)` it keeps them; a second call throws a TypeError.
//! The reaction jobs then call what it kept: resolve with the value the
//! derived promise is resolved with, reject with the rejection reason. The
//! executor is that known function (`builtins::capability_executor`), not
//! an unknown value: the functions it is given are called with those values
//! and do not escape.

use super::*;

fn proven(v: &Verdict) -> bool {
    !matches!(v, Verdict::No(_))
}

fn program(body: &str) -> String {
    format!(
        r#"
        class Sym {{ sv: number; constructor(sv: number) {{ this.sv = sv; }} }}
        function g(o: any) {{ return o.sv; }}
        const s = new Sym(1);
        {body}
        "#
    )
}

/// The verdict of the one `sv` read (in `g`).
fn sv(body: &str) -> Verdict {
    site(&facts(&program(body)), "sv").verdict.clone()
}

/// The fixture. node: prints `1`. `then` constructs `C` with the
/// capability's executor; `C` calls it with its own resolve and reject;
/// the reaction resolves the capability with the handler's result `s`.
#[test]
fn the_species_resolve_gets_the_handler_result() {
    let v = sv(r#"
        class C { constructor(ex: any) { ex((x: any) => { console.log(g(x)); }, (e: any) => {}); } }
        (C as any)[Symbol.species] = C;
        const p: any = Promise.resolve(0);
        p.constructor = C;
        p.then(() => s);
    "#);
    assert!(proven(&v), "{v:?}");
}

/// node: prints `1`. `catch` of a fulfilled promise passes its value
/// through: the species' resolve gets `s`.
#[test]
fn the_species_resolve_gets_the_passed_through_value() {
    let v = sv(r#"
        class C { constructor(ex: any) { ex((x: any) => { console.log(g(x)); }, (e: any) => {}); } }
        (C as any)[Symbol.species] = C;
        const p: any = Promise.resolve(s);
        p.constructor = C;
        p.catch(() => s);
    "#);
    assert!(proven(&v), "{v:?}");
}

/// Control (stores the executor). node: prints `1`. The constructor keeps
/// the executor in a field and calls it from there. The call through the
/// field reaches a function only the runtime has: that call site stays
/// unproven (codegen has no body to call).
#[test]
fn a_stored_executor_is_the_same_function() {
    let pf = facts(&program(
        r#"
        class C {
            ex: any;
            constructor(ex: any) { this.ex = ex; this.ex((x: any) => { console.log(g(x)); }, () => {}); }
        }
        (C as any)[Symbol.species] = C;
        const p: any = Promise.resolve(0);
        p.constructor = C;
        p.then(() => s);
    "#,
    ));
    let v = &site(&pf, "sv").verdict;
    assert!(proven(v), "{v:?}");
    let call = pf
        .sites
        .iter()
        .find(|s| s.key == "ex" && s.is_call)
        .unwrap_or_else(|| panic!("call site .ex in\n{}", pf.dump_text()));
    assert!(!proven(&call.verdict), "{:?}", call.verdict);
}

/// Control (calls it twice). node: prints `1`, then `undefined`: the second
/// call throws a TypeError (the capability already holds a resolve), which
/// the constructor catches. The catch holds the runtime's error object, so
/// `caught` is not only `s`.
#[test]
fn a_second_call_throws_into_the_catch() {
    let v = sv(r#"
        let caught: any = s;
        class C {
            constructor(ex: any) {
                ex(() => {}, () => {});
                try { ex(() => {}, () => {}); } catch (e) { caught = e; }
            }
        }
        (C as any)[Symbol.species] = C;
        const p: any = Promise.resolve(0);
        p.constructor = C;
        p.then(() => s);
        console.log(g(caught));
    "#);
    assert!(!proven(&v), "{v:?}");
}

/// Control (never calls it). node: prints `undefined`: the capability has
/// no resolve, so `then` throws a TypeError after the construct.
#[test]
fn an_executor_never_called_makes_then_throw() {
    let v = sv(r#"
        let caught: any = s;
        class C { constructor(ex: any) {} }
        (C as any)[Symbol.species] = C;
        const p: any = Promise.resolve(0);
        p.constructor = C;
        try { p.then(() => s); } catch (e) { caught = e; }
        console.log(g(caught));
    "#);
    assert!(!proven(&v), "{v:?}");
}

/// Control: an executor handed to unknown code. Unknown code may call it
/// with its own functions, which the reaction then gives `s`: `s` escapes.
#[test]
fn an_escaped_executor_hands_out_the_settled_value() {
    let v = sv(r#"
        declare function external(x?: unknown): any;
        class C { constructor(ex: any) { external(ex); } }
        (C as any)[Symbol.species] = C;
        const p: any = Promise.resolve(0);
        p.constructor = C;
        p.then(() => s);
        console.log(g(s));
    "#);
    assert!(!proven(&v), "{v:?}");
}

/// node: prints `res undefined`, then `rej TypeError`. `finally` invokes
/// the receiver's `then` with thenFinally (27.2.5.3): its capability is
/// resolved with Invoke(PromiseResolve(C, onFinally()), "then", [valueThunk])
/// (`then_finally`). PromiseResolve constructs `C` with an executor whose
/// capability is resolved with `undefined`; a `C` has no `then`, so the
/// derived promise is rejected. The resolve gets no unknown value: only the
/// receiver's value `s` (a handler that is no function passes it on) and
/// `undefined`.
#[test]
fn a_finally_capability_is_resolved_with_the_species_then_result() {
    let v = sv(r#"
        class C { constructor(ex: any) { ex((x: any) => { console.log(g(x)); }, (e: any) => {}); } }
        (C as any)[Symbol.species] = C;
        const p: any = Promise.resolve(s);
        p.constructor = C;
        p.finally(() => {});
    "#);
    assert!(proven(&v), "{v:?}");
}

/// node: prints `1`. A subclass of Promise is its own species: `finally`
/// constructs it, PromiseResolve(C, 5) constructs it again, and `then` on
/// that calls valueThunk, which returns the receiver's value `s`.
/// `C.resolve(s)` returns the `C` instance, which is not modeled as a
/// promise, so `finally` on it reads an unknown receiver: TOP, not `s`.
#[test]
fn a_finally_on_a_promise_subclass_passes_the_value_through() {
    let v = sv(r#"
        class C extends Promise<any> {}
        const p: any = C.resolve(s);
        p.finally(() => 5).then((x: any) => console.log(g(x)));
    "#);
    assert!(proven(&v) || format!("{v:?}").contains("(TOP)"), "{v:?}");
}

/// node: prints `2`. thenFinally (27.2.5.3.1) returns what `then` of
/// PromiseResolve(C, onFinally()) returns: `C`'s own `then`, called on the
/// promise `new C(executor)` made, returns `other`, and the derived
/// promise's capability is resolved with it. The resolve sees `s` (the
/// value passed through) and `other`, and no unknown value.
#[test]
fn a_finally_capability_gets_what_the_species_then_returns() {
    let pf = facts(&program(
        r#"
        const other = { sv: 2 };
        class C {
            constructor(ex: any) { ex((x: any) => { if (x) console.log(g(x)); }, (e: any) => {}); }
            then(a: any, b: any) { return other; }
        }
        (C as any)[Symbol.species] = C;
        const p: any = Promise.resolve(s);
        p.constructor = C;
        p.finally(() => {});
    "#,
    ));
    let st = site(&pf, "sv");
    assert!(
        !st.top && st.receivers.len() == 2,
        "{:?}\n{}",
        st.receivers,
        pf.dump_text()
    );
}

/// A combinator called on another constructor `C` runs `C.resolve` with
/// `this` = `C` for each item (27.2.4.1.2 step 8.h) and calls `then` on what
/// it returns. node: prints `1` for each.
#[test]
fn a_combinator_runs_the_constructors_own_resolve() {
    for name in ["all", "allSettled", "race", "any"] {
        for (list, resolve, then) in [
            ("[s]", "g(v)", ""),
            ("new Set([s])", "g(v)", ""),
            ("[1]", "0", "g(this)"),
        ] {
            let v = sv(&format!(
                r#"
                class C {{
                    static k = s;
                    constructor(ex: any) {{ ex(() => {{}}, () => {{}}); }}
                    static resolve(v: any) {{
                        console.log({resolve});
                        return {{ sv: 1, then(f: any) {{ console.log({then}); }} }};
                    }}
                }}
                (Promise as any).{name}.call(C, {list});
            "#
            ));
            assert!(!matches!(v, Verdict::Dead), "{name} {list}: {v:?}");
        }
    }
}

/// The function that `all` and `allSettled` hand to that `then` stores what it
/// gets, a thenable included (27.2.4.1.3). node: prints `1` for each.
#[test]
fn an_element_function_stores_a_thenable_as_it_is() {
    for (name, value) in [("all", "r[0]"), ("allSettled", "r[0].value")] {
        for list in ["[0]", "new Set([0])"] {
            let v = sv(&format!(
                r#"
                const odd = {{ sv: 1, then() {{}} }};
                class C {{
                    constructor(ex: any) {{ ex((r: any) => {{ console.log(g({value})); }}, () => {{}}); }}
                    static resolve(v: any) {{ return {{ then(f: any) {{ f(odd); }} }}; }}
                }}
                (Promise as any).{name}.call(C, {list});
            "#
            ));
            assert!(!matches!(v, Verdict::Dead), "{name} {list}: {v:?}");
        }
    }
}

/// `Promise.resolve` returns a native promise as it is, so `all` calls the
/// `then` that promise has of its own. node: prints `1` for each.
#[test]
fn a_native_promises_own_then_stores_a_thenable() {
    for (name, value) in [("all", "r[0]"), ("allSettled", "r[0].value")] {
        for list in ["[p]", "new Set([p])"] {
            let v = sv(&format!(
                r#"
                const odd = {{ sv: 1, then() {{}} }};
                const p: any = Promise.resolve(0);
                p.then = (f: any) => {{ f(odd); }};
                Promise.{name}({list}).then((r: any) => {{ console.log(g({value})); }});
            "#
            ));
            assert!(!matches!(v, Verdict::Dead), "{name} {list}: {v:?}");
        }
    }
}

/// A combinator reads `C.resolve` once, for an empty list as well (27.2.4.1
/// step 5). node: prints `1` for each.
#[test]
fn an_empty_list_reads_the_constructors_resolve() {
    for name in ["all", "allSettled", "race", "any"] {
        let v = sv(&format!(
            r#"
            class C {{
                constructor(ex: any) {{ ex(() => {{}}, () => {{}}); }}
                static get resolve() {{ console.log(g(s)); return (v: any) => v; }}
            }}
            (Promise as any).{name}.call(C, []);
        "#
        ));
        assert!(!matches!(v, Verdict::Dead), "{name}: {v:?}");
    }
}
