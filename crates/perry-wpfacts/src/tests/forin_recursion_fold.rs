//! Rule NESTED-SITE-RUN: a callee already on its call's chain of sites folds
//! onto the site of its occurrence there. A for-in body's run for one key
//! is a closure run: it stands at its maker's site, so the maker's run at
//! that site is on the chain. A recursion through the body (vscode-textmate
//! `utils.ts` `cloneObj`: `for (let key in obj) r[key] = doClone(obj[key])`)
//! folds onto the maker's site; before, every level made a new site, a new
//! run and new body runs, and the solve never finished. The bounds below are
//! the test's; the solver has none.
use super::*;

fn facts(src: &str) -> ProgramFacts {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        max_work: Some(20_000_000),
        ..FactsConfig::default()
    };
    crate::compute(&[("t.ts".to_string(), &hir)], &cfg)
}

fn finishes_small(src: &str) {
    let pf = facts(src);
    assert!(!pf.stats.aborted, "the solve finishes: {:?}", pf.stats);
    assert!(
        pf.stats.nodes < 5_000,
        "nodes {}: {:?}",
        pf.stats.nodes,
        pf.stats
    );
}

const CLONE: &str = r#"
function doClone(x: any): any {
	if (typeof x === "object") return cloneObj(x);
	return x;
}
function cloneObj(o: any): any {
	let r: any = {};
	for (let k in o) r[k] = doClone(o[k]);
	return r;
}
"#;

#[test]
fn a_recursion_through_a_for_in_body_folds_onto_the_makers_site() {
    finishes_small(&format!(
        "{CLONE}const o: any = {{ a: 1 }}; o.b = o; const cb = (r: any) => console.log(doClone(r).x); cb(o);\n"
    ));
}

#[test]
fn a_recursion_through_a_for_in_body_under_a_promise_callback_folds() {
    finishes_small(&format!(
        "{CLONE}Promise.resolve(JSON.parse(process.argv[2])).then((r: any) => console.log(doClone(r).x));\n"
    ));
}

/// Every read of `key` sees one program object and no ⊤.
fn exact(pf: &ProgramFacts, key: &str) {
    let v: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
    assert!(!v.is_empty(), "site {key} in\n{}", pf.dump_text());
    for s in v {
        let objs = s
            .receivers
            .iter()
            .filter(|r| r.starts_with("t.ts:"))
            .count();
        assert!(
            !s.top && objs == 1,
            "{key}: {:?} top={}\n{}",
            s.receivers,
            s.top,
            pf.dump_text()
        );
    }
}

/// No recursion: the call in the for-in body keeps a run of its own, apart
/// from the same function's run at another site, so neither site's argument
/// reaches the other's result.
#[test]
fn a_for_in_body_call_without_recursion_keeps_its_own_run() {
    let pf = facts(
        r#"
class A { aa = 1; } class B { bb = 1; }
function wrap(x: any) { return { v: x }; }
function each(o: any) { const out: any = {}; for (const k in o) out[k] = wrap(o[k]); return out; }
const p: any = each({ a: new A() });
const q: any = wrap(new B());
console.log(p.a.v.aa, q.v.bb);
"#,
    );
    assert!(!pf.stats.aborted, "the solve finishes: {:?}", pf.stats);
    exact(&pf, "aa");
    exact(&pf, "bb");
}
