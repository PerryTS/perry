//! Rule R-ENV-RUN (`summary/build.rs` `plan`): a captured variable of a
//! closure maker belongs to one call of the maker (ECMA-262 10.2.1.1 step 7,
//! 9.1.2.4: one environment record per call), whatever initializes it and
//! whichever closure writes it. The closures of one call share it.

use super::*;

const HEAD: &str = "declare function ext(x?: any): any;
     class Aa { q = 1; }
     class Bb { q = 'b'; }
     class Cc { q = null; }
";

/// The receivers of the read `.q` in `body`, and whether it may be unknown.
fn recv_with(body: &str, sabotage: Option<&str>) -> (Vec<String>, bool) {
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        ..Default::default()
    };
    let pf = facts_with(&format!("{HEAD}\n{body}"), cfg);
    let s = site(&pf, "q");
    (s.receivers.clone(), s.top)
}

fn sees(r: &(Vec<String>, bool), what: &str) -> bool {
    r.1 || r.0.iter().any(|n| n.contains(what))
}

/// `body` reads `.q` of exactly the classes `on` of Aa, Bb and Cc.
#[track_caller]
fn exact(body: &str, on: &[&str]) {
    let r = recv_with(body, None);
    for c in ["Aa", "Bb", "Cc"] {
        assert_eq!(sees(&r, c), on.contains(&c), "{c} in {body}: {r:?}");
    }
}

/// `body` reads `.q` of at least the classes `on`.
#[track_caller]
fn holds(body: &str, on: &[&str]) {
    let r = recv_with(body, None);
    for c in on {
        assert!(sees(&r, c), "{c} in {body}: {r:?}");
    }
}

/// Two runs of the maker `mk`; the closure of the first is given an Aa, that
/// of the second a Bb, and the first is read.
fn two(mk: &str) -> String {
    format!("{mk}\nconst a = mk(), b = mk(); a(new Aa()); b(new Bb()); a().q;")
}

const CELL: &str = "(v?: any): any => { if (v !== undefined) c = v; return c; }";

#[test]
fn a_cell_only_a_closure_writes_belongs_to_one_run() {
    for init in ["", " = null", " = undefined", " = 0", " = ''"] {
        exact(
            &two(&format!(
                "function mk(): any {{ let c: any{init}; return {CELL}; }}"
            )),
            &["Aa"],
        );
        // No parameter and no `this`: the variable alone gives the maker runs.
        exact(
            &two(&format!(
                "const mk = (): any => {{ let c: any{init}; return {CELL}; }};"
            )),
            &["Aa"],
        );
    }
    exact(
        &two(&format!(
            "function mk(): any {{ var c: any; const f = {CELL}; return f; }}"
        )),
        &["Aa"],
    );
}

#[test]
fn without_the_rule_the_runs_share_the_cell() {
    let r = recv_with(
        &two(&format!(
            "function mk(): any {{ let c: any; return {CELL}; }}"
        )),
        Some("envrun"),
    );
    assert!(sees(&r, "Aa") && sees(&r, "Bb"), "{r:?}");
}

/// The setter hangs on the returned closure: both see the cell of their run.
#[test]
fn closures_of_one_run_meet_in_one_cell() {
    let mk = "function mk(): any { let c: any; const f: any = () => c;
         f.set = (v: any) => { c = v; return f; }; return f; }";
    exact(
        &format!("{mk} const a = mk(), b = mk(); a.set(new Aa()); b.set(new Bb()); a().q;"),
        &["Aa"],
    );
    exact(
        &format!("{mk} const a = mk().set(new Aa()), b = mk().set(new Bb()); b().q;"),
        &["Bb"],
    );
    holds(
        &format!("{mk} const a = mk(); a.set(new Aa()); a.set(new Bb()); a().q;"),
        &["Aa", "Bb"],
    );
    holds(
        &format!("{mk} const a = mk(); [new Aa(), new Bb()].forEach(a.set); a().q;"),
        &["Aa", "Bb"],
    );
    // A run writes the cell of another run through its closure.
    holds(
        "function mk(peer?: any): any { let c: any; const f: any = () => c;
           f.set = (v: any) => { c = v; }; if (peer) peer.set(new Bb()); return f; }
         const a = mk(); a.set(new Aa()); const b = mk(a); a().q;",
        &["Aa", "Bb"],
    );
}

/// The writer leaves the maker by another way than its result.
#[test]
fn a_writer_stored_elsewhere_writes_the_same_cell() {
    for (store, call) in [
        ("g = w;", "g"),
        ("o.w = w;", "o.w"),
        ("l.push(w);", "l[0]"),
        ("m.set('w', w);", "m.get('w')"),
        ("K.w = w;", "K.w"),
        ("g = w.bind(null);", "g"),
        ("g = { w };", "g.w"),
        ("g = (v: any) => w(v);", "g"),
    ] {
        holds(
            &format!(
                "let g: any; const o: any = {{}}; const l: any[] = [];
                 const m = new Map<string, any>(); class K {{ static w: any; }}
                 function mk(): any {{ let c: any; const w = (v: any) => {{ c = v; }};
                   {store} return () => c; }}
                 const a = mk(); {call}(new Aa()); a().q;"
            ),
            &["Aa"],
        );
    }
    // A caller the program does not name.
    holds(
        "function mk(): any { let c: any; ext((v: any) => { c = v; }); return () => c; }
         const a = mk(); a().q;",
        &["Aa", "Bb", "Cc"],
    );
    holds(
        &format!(
            "function mk(): any {{ let c: any; return {CELL}; }}
             const a = mk(); ext(a); a().q;"
        ),
        &["Aa", "Bb", "Cc"],
    );
}

#[test]
fn every_way_to_call_the_writer_reaches_the_cell() {
    let mk = format!("function mk(): any {{ let c: any; return {CELL}; }} const a = mk();");
    for call in [
        "a.call(null, new Aa());",
        "a.apply(null, [new Aa()]);",
        "a.bind(null, new Aa())();",
        "Reflect.apply(a, null, [new Aa()]);",
        "[new Aa()].map(a);",
        "a(...[new Aa()]);",
        "Promise.resolve(new Aa()).then(a);",
        "const h = (f: any) => f(new Aa()); h(a);",
        "const p: any = new Proxy(a, {}); p(new Aa());",
    ] {
        holds(&format!("{mk} {call} a().q;"), &["Aa"]);
    }
}

#[test]
fn every_way_to_run_the_maker_keeps_its_writes() {
    let mk = format!("function mk(this: any, x?: any): any {{ let c: any; return {CELL}; }}");
    for run in [
        "mk.call(null)",
        "mk.apply(null, [])",
        "mk.bind(null)()",
        "Reflect.apply(mk, null, [])",
        "new (mk as any)()",
        "Reflect.construct(mk, [])",
        "[1, 2].map(mk)[0]",
        "Array.from([1], mk)[0]",
        "[1, 2].map(() => mk())[1]",
        "({ mk }).mk()",
        "(ext() ? mk : mk)()",
        "ext(mk)",
    ] {
        holds(
            &format!("{mk} const a: any = {run}; a(new Aa()); a().q;"),
            &["Aa"],
        );
    }
    // One site, many runs.
    holds(
        &format!(
            "{mk} const l: any[] = []; for (let i = 0; i < 2; i++) l.push(mk());
             l[0](new Aa()); l[1](new Bb()); l[ext()]().q;"
        ),
        &["Aa", "Bb"],
    );
}

#[test]
fn a_maker_in_a_maker_shares_the_outer_cell() {
    let mk = format!("function mk(): any {{ let c: any; return () => {CELL}; }}");
    holds(
        &format!("{mk} const m = mk(); m()(new Aa()); m()().q;"),
        &["Aa"],
    );
    holds(
        &format!("{mk} const m = mk(), x = m(), y = m(); x(new Aa()); y(new Bb()); x().q;"),
        &["Aa", "Bb"],
    );
    exact(
        &format!("{mk} const x = mk()(), y = mk()(); x(new Aa()); y(new Bb()); x().q;"),
        &["Aa"],
    );
    // The inner maker writes the outer cell; its own cell is per inner run.
    holds(
        "function mk(): any { let c: any; const f: any = () => c;
           f.sub = () => { let d: any; return (v: any) => { c = d; d = v; }; }; return f; }
         const a = mk(); const s = a.sub(); s(new Aa()); s(new Bb()); a().q;",
        &["Aa"],
    );
}

#[test]
fn a_cell_of_an_enclosing_frame_stays_shared() {
    holds(
        &two(&format!(
            "let c: any; function mk(): any {{ let own: any; return {CELL}; }}"
        )),
        &["Aa", "Bb"],
    );
    holds(
        &format!(
            "function out(): any {{ let c: any; const mk = () => {CELL};
               const a = mk(), b = mk(); a(new Aa()); b(new Bb()); return a(); }}
             out().q;"
        ),
        &["Aa", "Bb"],
    );
}

#[test]
fn generators_async_functions_and_classes_over_the_cell() {
    holds(
        "function mk(): any { let c: any; const f: any = () => c;
           f.g = function* (v: any) { yield 1; c = v; }; return f; }
         const a = mk(); for (const _ of a.g(new Aa())) ; a().q;",
        &["Aa"],
    );
    holds(
        "function mk(): any { let c: any; const f: any = () => c;
           f.g = async (v: any) => { await 0; c = v; }; return f; }
         const a = mk(); a.g(new Aa()).then(() => a().q);",
        &["Aa"],
    );
    holds(
        &format!(
            "function* mk(): any {{ let c: any; yield {CELL}; }}
             const a = mk().next().value; a(new Aa()); a().q;"
        ),
        &["Aa"],
    );
    holds(
        &format!(
            "async function mk(): Promise<any> {{ let c: any; return {CELL}; }}
             mk().then((a: any) => {{ a(new Aa()); a().q; }});"
        ),
        &["Aa"],
    );
    holds(
        "function mk(): any { let c: any; const f: any = () => c;
           class W { set(v: any) { c = v; } } f.w = new W(); return f; }
         const a = mk(), b = mk(); a.w.set(new Aa()); b.w.set(new Bb()); a().q;",
        &["Aa"],
    );
    holds(
        "function mk(): any { let c: any; const f: any = () => c;
           f.W = class { static s = 1; constructor(v: any) { c = v; } }; return f; }
         const a = mk(); new a.W(new Aa()); a().q;",
        &["Aa"],
    );
    holds(
        "function mk(): any { let c: any; const f: any = () => c;
           Object.defineProperty(f, 'v', { set(v: any) { c = v; } }); return f; }
         const a = mk(); a.v = new Aa(); a().q;",
        &["Aa"],
    );
}

/// An await resumes the step of its own run (27.7.5.3 Await steps 3-5): what
/// the body reads and writes after it is that run's.
#[test]
fn a_body_resumed_after_an_await_keeps_its_run() {
    for f in [
        "async function* s(x: any): any { await null; yield x; }",
        "async function* s(x: any): any { let c: any; await null; c = x; await 1; yield c; }",
        "async function* s(x: any): any { yield 1; yield await x; }",
        "async function* t(x: any): any { await 0; yield x; }
         async function* s(x: any): any { await null; yield* t(x); }",
    ] {
        holds(
            &format!(
                "{f} (async () => {{ for await (const m of s(new Aa())) m.q;
                   for await (const m of s(new Bb())) m; }})();"
            ),
            &["Aa"],
        );
    }
    holds(
        "async function s(x: any): Promise<any> { let c: any; await null; c = x; await 1; return c; }
         (async () => { await s(new Bb()); (await s(new Aa())).q; })();",
        &["Aa"],
    );
    holds(
        "function mk(): any { let c: any;
           return async (v?: any) => { await 0; if (v) c = v; await 0; return c; }; }
         (async () => { const a = mk(), b = mk(); await a(new Aa()); await b(new Bb());
           (await a()).q; })();",
        &["Aa"],
    );
}

#[test]
fn a_closure_that_returns_itself() {
    for g in [
        "function g(v?: any): any { if (v === undefined) return c; c = v; return g; } return g;",
        "return function g(v?: any): any { if (v === undefined) return c; c = v; return g; };",
        "const g: any = (v?: any) => { if (v === undefined) return c; c = v; return g; }; return g;",
        "return function (v?: any): any { if (v === undefined) return c; c = v; return arguments.callee; };",
        "return function g(v?: any, n = 0): any { if (n) return g(v, n - 1); c = v; return () => c; };",
    ] {
        holds(
            &format!(
                "function mk(): any {{ let c: any; {g} }} mk()(new Bb()); mk()(new Aa())().q;"
            ),
            &["Aa"],
        );
    }
}

#[test]
fn a_recursive_maker_keeps_its_writes() {
    holds(
        &format!(
            "let g: any; function mk(n: number): any {{ let c: any; const f = {CELL};
               if (n === 0) g = f; else mk(n - 1); return f; }}
             mk(2); g(new Aa()); g().q;"
        ),
        &["Aa"],
    );
    holds(
        &format!(
            "function mk(n: number, up?: any): any {{ let c: any; const f = {CELL};
               if (up) up(new Aa()); if (n > 0) mk(n - 1, f); return f; }}
             mk(2)().q;"
        ),
        &["Aa"],
    );
}

#[test]
fn the_maker_writes_after_the_closure_is_born() {
    holds(
        "function mk(k: any): any { let c: any; const f = () => c;
           if (k) c = new Aa(); else c = new Bb(); return f; }
         mk(ext())().q;",
        &["Aa", "Bb"],
    );
    holds(
        "function mk(): any { let c: any = null; const f = () => c; h(); return f;
           function h() { c = new Aa(); } }
         mk()().q;",
        &["Aa"],
    );
    holds(
        "function mk(): any { let c: any; const f = () => c; ({ c } = { c: new Aa() }); return f; }
         mk()().q;",
        &["Aa"],
    );
    holds(
        "function mk(): any { let c: any; const f = () => c;
           try { throw new Aa(); } catch (e) { c = e; } return f; }
         mk()().q;",
        &["Aa"],
    );
}

#[test]
fn a_variable_of_a_loop() {
    // One `var` for all iterations.
    holds(
        &format!(
            "function mk(): any {{ const fs: any[] = []; var c: any;
               for (var i = 0; i < 2; i++) fs.push({CELL}); return (k: number) => fs[k]; }}
             const a = mk(); a(0)(new Aa()); a(1)().q;"
        ),
        &["Aa"],
    );
    // One `let` per iteration (14.7.4.4): the closures of one iteration meet.
    holds(
        &format!(
            "function mk(): any {{ let f: any;
               for (let c: any = null, i = 0; i < 2; i++) f = {CELL}; return f; }}
             const a = mk(); a(new Aa()); a().q;"
        ),
        &["Aa"],
    );
    holds(
        &format!(
            "function mk(): any {{ for (const k of [1, 2]) {{ let c: any; if (k === 2) return {CELL}; }} }}
             const a = mk(); a(new Aa()); a().q;"
        ),
        &["Aa"],
    );
}

/// More runs than the solver gives a run of their own: the runs past the
/// share are one, and no write is lost.
#[test]
fn runs_past_the_share_keep_every_write() {
    let mut s = format!("function mk(): any {{ let c: any; return {CELL}; }}\n");
    for i in 0..300 {
        s.push_str(&format!(
            "function h{i}(): any {{ const a = mk(), b = mk(), d = mk(), e = mk(), f = mk();
               a(new Aa()); b(new Aa()); d(new Aa()); e(new Aa()); f(new Bb()); return f; }}\n"
        ));
    }
    let all: Vec<String> = (0..300).map(|i| format!("h{i}()")).collect();
    s.push_str(&format!("const l = [{}]; h299()().q;", all.join(", ")));
    holds(&s, &["Bb"]);
}
