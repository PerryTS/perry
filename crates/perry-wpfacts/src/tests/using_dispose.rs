//! `using` / `await using` disposal (ECMA-262 DisposeResources, Dispose:
//! Call(method, V)): the runtime calls the resource's `[Symbol.dispose]`
//! (`await using`: `[Symbol.asyncDispose]`, else `[Symbol.dispose]`) with
//! `this` = the resource. HIR writes the call as `x.__perry_dispose__()`;
//! the model reaches the symbol-keyed method from it.

use super::*;

fn classes_at(pf: &ProgramFacts, key: &str) -> Vec<String> {
    let v: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
    assert_eq!(v.len(), 1, "site {key} in\n{}", pf.dump_text());
    let mut c: Vec<String> = objects_of(&v[0].receivers)
        .iter()
        .filter(|r| r.contains(':'))
        .map(|r| r.rsplit(':').next().unwrap().to_string())
        .collect();
    c.sort();
    c
}

#[test]
fn sync_dispose_runs_the_literal_method_with_this_the_resource() {
    let pf = facts(
        r#"
        class A { a = 1; }
        const r: any = { seen: undefined as any, [Symbol.dispose]() { this.seen = new A(); } };
        (() => { using x = r; })();
        console.log(r.seen.a);
        "#,
    );
    assert_eq!(classes_at(&pf, "a"), ["A"], "{}", pf.dump_text());
}

#[test]
fn sync_dispose_runs_the_class_method() {
    let pf = facts(
        r#"
        class A { a = 1; }
        class R { seen: any = undefined; [Symbol.dispose]() { this.seen = new A(); } }
        const r = new R();
        (() => { using x = r; })();
        console.log(r.seen.a);
        "#,
    );
    assert_eq!(classes_at(&pf, "a"), ["A"], "{}", pf.dump_text());
}

#[test]
fn await_using_runs_async_dispose_and_falls_back_to_dispose() {
    let pf = facts(
        r#"
        class A { a = 1; }
        class B { b = 2; }
        const p: any = { seen: undefined as any, async [Symbol.asyncDispose]() { this.seen = new A(); } };
        const q: any = { seen: undefined as any, [Symbol.dispose]() { this.seen = new B(); } };
        (async () => { await using x = p; await using y = q; })().then(() => {
            console.log(p.seen.a, q.seen.b);
        });
        "#,
    );
    assert_eq!(classes_at(&pf, "a"), ["A"], "{}", pf.dump_text());
    assert_eq!(classes_at(&pf, "b"), ["B"], "{}", pf.dump_text());
}
