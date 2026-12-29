//! Rule RECURSIVE-BIRTH: a class whose constructor makes objects of the
//! class at `k` sites is born per (site, outermost whole), not per ordering
//! of the sites (about e * k! contexts: decimal.js did not finish its solve).

use crate::model::{Model, NO_CTX, TokKind};
use crate::solve::call_and_construct::{MADE_TOKENS, MADE_WORK};

fn solved(src: &str, work: u64) -> Model {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &hir)], false, false);
    g.m.charge_work(work);
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    g.m
}

/// The birth runs (kind 5) of the program `src`.
fn birth_runs(src: &str) -> usize {
    solved(src, 0)
        .sum
        .inst_key
        .keys()
        .filter(|k| k.0 == 5)
        .count()
}

fn sites(k: usize, new: &str) -> String {
    (0..k)
        .map(|i| new.replace('#', &i.to_string()))
        .collect::<String>()
}

#[test]
fn a_constructor_that_makes_its_own_class_births_per_site() {
    for k in [3, 6, 10] {
        let parts = sites(k, " this.k# = new D(#, n - 1);");
        let class = format!(
            "class D {{ [k: string]: any; constructor(v: number, n: number) {{ \
             this.v = v; if (n > 0) {{{parts} }} }} }}\n"
        );
        assert_eq!(birth_runs(&format!("{class}new D(1, 2);")), k + 1, "{k}");
        assert_eq!(
            birth_runs(&format!("{class}new D(1, 2); new D(2, 2);")),
            2 * (k + 1),
            "{k}, two wholes"
        );
    }
}

/// The parts made partly by a method the constructor calls, partly by the
/// constructor: the same chain.
#[test]
fn a_recursion_through_a_method_births_per_site() {
    let own = sites(4, " this.k# = new D(#, n - 1);");
    let more = sites(4, " this.m# = new D(#, n - 1);");
    let runs = birth_runs(&format!(
        "class D {{ [k: string]: any; constructor(v: number, n: number) {{ this.v = v; \
         if (n > 0) {{{own} this.fill(n); }} }}\n fill(n: number) {{{more} }} }}\n\
         new D(1, 2);"
    ));
    assert!(runs <= 32, "{runs}");
}

/// Methods that make their class through a function value no static call
/// names (decimal.js `divide`), and call the next method on the result.
#[test]
fn a_recursion_through_plain_functions_births_per_site() {
    let runs = |k: usize| {
        let methods = sites(
            k,
            " m#(n: number): any { return n <= 0 ? this : h#(this, n); }",
        );
        let helpers: String = (0..k)
            .map(|i| {
                let calls: String = (0..k)
                    .filter(|j| *j != i)
                    .map(|j| format!(" r = r.m{j}(n - 1);"))
                    .collect();
                format!(
                    "var h{i} = (function () {{ return function (x: any, n: number) {{ \
                     let r: any = new D(x.v + {i});{calls} return r; }}; }})();\n"
                )
            })
            .collect();
        birth_runs(&format!(
            "class D {{ v: any; constructor(v: any) {{ this.v = v; }}{methods} }}\n{helpers}\
             console.log(new D(1).m0(1).v);"
        ))
    };
    for k in [4, 8] {
        let n = runs(k);
        assert!(n <= k * k + k, "{k} methods: {n}");
    }
}

/// A part of another class stays per whole.
#[test]
fn parts_of_two_wholes_stay_apart() {
    let src = "class P { v: any; constructor(v: any) { this.v = v; } }\n\
        class W { p: P; constructor(v: any) { this.p = new P(v); } }\n\
        const a = new W(1), b = new W('x'); console.log(a.p.v, b.p.v);";
    assert_eq!(birth_runs(src), 4);
}

/// The program of 100 wholes with one part each, solved after `work` units: the
/// tokens of the parts, the values they hold, and the work at the end.
fn parts_of_a_hundred_wholes(work: u64) -> (usize, usize, u64) {
    let news = sites(100, " new W({ n#: 1 });");
    let m = solved(
        &format!(
            "class P {{ v: any; constructor(v: any) {{ this.v = v; }} }}\n\
             class W {{ p: P; constructor(v: any) {{ this.p = new P(v); }} }}\n{news}"
        ),
        work,
    );
    let v = m.atom_index["v"];
    let mut held: Vec<u32> = Vec::new();
    let mut toks = 0;
    for t in 0..m.toks.len() as u32 {
        if let TokKind::Obj(tm, c) = m.toks[t as usize]
            && c != NO_CTX
            && m.tmpls[tm as usize].display.ends_with('P')
        {
            toks += 1;
            held.extend(m.nodes[m.fields[&(t, v)] as usize].pts.to_sorted());
        }
    }
    held.sort_unstable();
    held.dedup();
    (toks, held.len(), m.work.get())
}

/// In a large solve a part keeps one token per whole up to `MADE_TOKENS`; the parts
/// of the wholes after that share the token of their birth site. No value is lost.
#[test]
fn in_a_large_solve_the_parts_of_many_wholes_share_a_token() {
    let (toks, held, _) = parts_of_a_hundred_wholes(0);
    assert_eq!((toks, held), (100, 100));
    let (toks, held, _) = parts_of_a_hundred_wholes(MADE_WORK);
    assert_eq!((toks, held), (MADE_TOKENS + 1, 100));
}

/// The bound that starts in the middle of a solve leaves the tokens there are,
/// and the parts after it lose no value.
#[test]
fn a_bound_that_starts_in_the_middle_of_a_solve_loses_no_value() {
    let (_, _, whole) = parts_of_a_hundred_wholes(0);
    let mut between = 0;
    for tenth in 1..10 {
        let (toks, held, _) = parts_of_a_hundred_wholes(MADE_WORK - whole * tenth / 10);
        assert_eq!(held, 100, "{tenth} tenths before the bound");
        between += usize::from(toks > MADE_TOKENS + 1 && toks < 100);
    }
    assert!(between > 0, "no run met the bound between two parts");
}

/// A rest array holds the arguments of its run, so each site keeps its own in a
/// large solve too.
#[test]
fn in_a_large_solve_rest_arrays_stay_apart() {
    let rests = |work: u64| {
        let calls: String = (0..100)
            .map(|i| format!("const r{i} = f({{ n{i}: 1 }}); console.log(r{i}.length);\n"))
            .collect();
        let m = solved(
            &format!("function f(...xs: any[]): any {{ return xs; }}\n{calls}"),
            work,
        );
        let rest = |t: &TokKind| matches!(t, TokKind::Obj(tm, c) if *c != NO_CTX && m.rest_param_tmpls.contains(tm));
        (0..m.toks.len()).filter(|&t| rest(&m.toks[t])).count()
    };
    let apart = rests(0);
    assert!(apart >= 100, "{apart}");
    assert_eq!(rests(MADE_WORK), apart);
}
