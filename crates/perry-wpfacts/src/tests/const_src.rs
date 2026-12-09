//! Rule R-CONST-SRC (NODES1 note, owner 2026-12-07): a builtin model's
//! operand that denotes one fixed value (a born token, a promise, a realm
//! namespace or native fn, a primitive kind set) is that value's one
//! program-wide source node, not a new node per model run, as a string
//! literal's `STRLIT` is. Workbench: 8.77M `native-fresh` nodes over 0.50M
//! tokens at the precise stop, one per run of feather-dom's `on*` setters.
//! `PERRY_FACTS_CONSTSRC=0` (`constsrc_off`) restores a node per run: the
//! sharing and assert tests go red.

use crate::model::{Model, TokKind, NO_CTX};

const T_DOM: &str = include_str!("host_surface/t-dom.json");

/// `t-dom.json` with an `onping` accessor on `EventTarget.prototype` whose
/// setter calls its handler with a fresh MouseEvent (the R-FRESH-ROOT
/// fixture: an `on*` handler setter, HTML 8.1.8.1, reduced).
fn provider() -> &'static str {
    let at = T_DOM
        .find(r#"{"key":"addEventListener""#)
        .expect("addEventListener member");
    let onping = r#"{"key":"onping","kind":"accessor","attributes":6,"get":{"entry":{"operation":"kGet_onping"},"effects":[{"returns":{"prim":["null"]}}],"throws":[]},"set":{"entry":{"operation":"kSet_onping"},"args":[{"idl":"any"}],"effects":[{"calls":{"callee":{"root":{"arg":0}},"this":{"slot":{"root":"this"}},"args":[{"fresh":{"proto":"MouseEvent.prototype"}}]}},{"returns":{"prim":["undefined"]}}],"throws":[]}},"#;
    Box::leak(format!("{}{onping}{}", &T_DOM[..at], &T_DOM[at..]).into_boxed_str())
}

fn solved(src: &str, off: bool) -> Model {
    let host =
        crate::host::load(&[("t-dom.json", provider())], "macos").expect("the test provider loads");
    let _h = crate::host::table::install(Some(host));
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 50_000_000;
    // The switch the build reads (`PERRY_FACTS_CONSTSRC=0`) turns it off here too.
    g.m.constsrc_off = off || std::env::var("PERRY_FACTS_CONSTSRC").is_ok_and(|v| v == "0");
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.work_exceeded(), "the solve finishes");
    g.m
}

/// `n` elements, each with its own `onping` handler setter run (one member
/// call per (element token, key)); every run passes the MouseEvent born at
/// the one program site (R-FRESH-ROOT).
fn program(n: usize) -> String {
    let mut s = String::from(
        "const doc: any = globalThis.document;
         const seen: any[] = [];
         function mk(tag: string, ...rest: any[]): any {
           const e = doc.createElement(tag);
           e.onping = (ev: any) => { seen.push(ev); };
           return e;
         }\n",
    );
    for i in 0..n {
        s.push_str(&format!("console.log(mk(\"p\", {i}));\n"));
    }
    s.push_str("console.log(seen.length, [3, 1, 2].indexOf(2), Array.from([1, 2], (x: number) => x + 1));\n");
    s
}

/// The most `native-fresh` nodes that hold one MouseEvent token, and how
/// many such tokens there are.
fn fresh_nodes_per_event(m: &Model) -> (usize, usize) {
    let mut most = 0;
    let mut events = 0;
    for t in 0..m.toks.len() {
        let TokKind::Obj(tm, c) = m.toks[t] else {
            continue;
        };
        if c == NO_CTX
            || !m.tmpls[tm as usize]
                .display
                .contains("MouseEvent.prototype")
        {
            continue;
        }
        events += 1;
        let holders = (0..m.nodes.len())
            .filter(|&n| m.labels[n] == "native-fresh" && m.nodes[n].pts.contains_tok(t as u32))
            .count();
        most = most.max(holders);
    }
    (most, events)
}

#[test]
fn a_born_token_is_one_source_node_across_runs() {
    let n = 12;
    let m = solved(&program(n), false);
    let (most, events) = fresh_nodes_per_event(&m);
    assert!(events >= 1, "the setter passes a MouseEvent");
    assert_eq!(
        most, 1,
        "one native-fresh source node per MouseEvent token over {n} setter runs"
    );
    let num = (0..m.nodes.len()).filter(|&n| m.labels[n] == "num").count();
    assert!(num <= 1, "one `num` source node per primitive mask: {num}");
}

#[test]
fn sabotage_constsrc_makes_a_node_per_run() {
    let n = 12;
    let (most, _) = fresh_nodes_per_event(&solved(&program(n), true));
    assert!(
        most >= n,
        "sabotaged: a native-fresh node per setter run ({n}): {most}"
    );
}

/// Facts of a program whose builtin calls take constant operands (fresh
/// arrays and iterator results, promises, primitive kinds), rule on or off:
/// the stats line (node count, timings), the sabotage line and the capped
/// `roots` census (which of the tied one-object roots it lists follows hash
/// order) set aside, and the lines sorted.
fn facts_lines(off: bool) -> (Vec<String>, usize) {
    let src = r#"
        class P { v: number; constructor(v: number) { this.v = v; } }
        const ps: P[] = [new P(1), new P(2)];
        async function g(p: P): Promise<number> { return p.v; }
        const es = Object.entries({ a: 1, b: 2 });
        const r = ps[Symbol.iterator]().next();
        const m = new Map<string, P>();
        m.set("a", ps[0]);
        const xs = Array.from(ps, (p: P) => p.v + ps.indexOf(p));
        Promise.all(ps.map(g)).then((v) => console.log(v.length, es.length, r.done, xs[0], m.get("a")!.v));
    "#;
    let cfg = crate::FactsConfig {
        sabotage: off.then(|| "constsrc".to_string()),
        ..Default::default()
    };
    let dump = super::facts_with(src, cfg).dump_text();
    let stats = dump
        .lines()
        .find(|l| l.starts_with("# stats "))
        .expect("a stats line");
    let nodes = stats
        .split_whitespace()
        .find_map(|w| w.strip_prefix("nodes="))
        .and_then(|n| n.parse().ok())
        .expect("a node count");
    let mut lines: Vec<String> = dump
        .lines()
        .filter(|l| {
            !["# stats ", "# sabotage ", "# roots "]
                .iter()
                .any(|p| l.starts_with(p))
        })
        .map(str::to_string)
        .collect();
    lines.sort();
    (lines, nodes)
}

/// The facts are the same with the rule on and off: sharing a node that
/// holds one value and takes no in-edge merges nothing. The rule on makes
/// fewer nodes.
#[test]
fn facts_are_unchanged_by_the_shared_source() {
    let (on, on_nodes) = facts_lines(false);
    let (off, off_nodes) = facts_lines(true);
    assert!(on.len() > 10, "the dump has facts:\n{}", on.join("\n"));
    assert_eq!(on, off, "R-CONST-SRC changes no fact");
    assert!(
        on_nodes < off_nodes,
        "shared source nodes: {on_nodes} nodes on, {off_nodes} off"
    );
}

/// The checked builds refuse an in-edge into a constant source node; with
/// the rule off the node is an ordinary one and takes the edge.
#[test]
#[should_panic(expected = "R-CONST-SRC: an edge into constant source node")]
fn an_edge_into_a_constant_source_is_refused() {
    let mut m = solved("console.log(1);", false);
    let t = m.tok(TokKind::ObjectProto);
    let src = m.tok_src(t, "native-fresh");
    assert_eq!(
        m.tok_src(t, "native-fresh"),
        src,
        "one source node per token"
    );
    let other = m.node_l("other");
    m.edge(other, src);
}

#[test]
#[should_panic(expected = "R-CONST-SRC: a value added into constant source node")]
fn a_value_added_into_a_constant_source_is_refused() {
    let mut m = solved("console.log(1);", false);
    let src = m.prim_src(crate::model::prim::NUM, "num");
    m.add_prim(src, crate::model::prim::STR);
}
