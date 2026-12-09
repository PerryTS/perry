//! Rule R-LAZY-DST (LAZYDST1, NODES1 note §5): a helper destination that no
//! value can reach yet is not made up front. A declared call's unpassed
//! callback result (`returned(N)`) is made when an operand names it; a
//! declared accessor call whose declaration neither returns nor names
//! `result` shares the one constant source of no value; an ordinary
//! [[Set]]'s chain value and throw nodes are made when a Proxy is met on
//! the chain. Workbench census at the precise stop: 0.78M `cb-ret`, 1.38M
//! `recv-call-ret` and 0.77M `chain-set-*` nodes that never took an edge.
//! `PERRY_FACTS_LAZYDST=0` (`lazydst_off`) makes them up front again: the
//! count tests go red, the facts stay the same.

use crate::model::Model;

const T_DOM: &str = include_str!("host_surface/t-dom.json");

/// `t-dom.json` with two members on `EventTarget.prototype`: an `onpong`
/// accessor whose setter calls its handler and returns nothing it declares
/// (no `returns`, no `result`), and a `ping(cb)` method that calls its
/// argument (no call runs when the argument is not passed).
fn provider() -> &'static str {
    let at = T_DOM
        .find(r#"{"key":"addEventListener""#)
        .expect("addEventListener member");
    let extra = r#"{"key":"onpong","kind":"accessor","attributes":6,"get":{"entry":{"operation":"kGet_onpong"},"effects":[{"returns":{"prim":["null"]}}],"throws":[]},"set":{"entry":{"operation":"kSet_onpong"},"args":[{"idl":"any"}],"effects":[{"calls":{"callee":{"root":{"arg":0}},"this":{"slot":{"root":"this"}},"args":[]}}],"throws":[]}},{"key":"ping","kind":"method","attributes":7,"length":1,"entry":{"operation":"kOp_ping"},"args":[{"name":"cb","idl":"any"}],"effects":[{"calls":{"callee":{"root":{"arg":0}},"this":{"slot":{"root":"this"}},"args":[]}}],"throws":[]},"#;
    Box::leak(format!("{}{extra}{}", &T_DOM[..at], &T_DOM[at..]).into_boxed_str())
}

fn host() -> crate::host::table::Installed {
    let host =
        crate::host::load(&[("t-dom.json", provider())], "macos").expect("the test provider loads");
    crate::host::table::install(Some(host))
}

fn solved(src: &str, off: bool) -> Model {
    let _h = host();
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 50_000_000;
    // The switch the build reads (`PERRY_FACTS_LAZYDST=0`) turns it off here too.
    g.m.lazydst_off = off || std::env::var("PERRY_FACTS_LAZYDST").is_ok_and(|v| v == "0");
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.work_exceeded(), "the solve finishes");
    g.m
}

/// `n` elements, each with its own `onpong` setter run (one member call per
/// (element token, key)) and its own `ping()` run without a callback, and a
/// store into an ordinary object per element.
fn program(n: usize) -> String {
    let mut s = String::from(
        "const doc: any = globalThis.document;
         const seen: any[] = [];
         function mk(tag: string, ...rest: any[]): any {
           const e = doc.createElement(tag);
           e.onpong = function (this: any) { seen.push(this); };
           e.ping();
           const box: any = { tag };
           box.el = e;
           return box;
         }\n",
    );
    for i in 0..n {
        s.push_str(&format!("console.log(mk(\"p\", {i}));\n"));
    }
    s.push_str("console.log(seen.length);\n");
    s
}

fn count(m: &Model, label: &str) -> usize {
    (0..m.nodes.len()).filter(|&n| m.labels[n] == label).count()
}

/// Each of the `n` `onpong` setter runs makes no result node and each `ping()`
/// run no `returned(0)` node: against the switch off, at least `n` fewer of
/// each (the called handler's own `cb-ret` and the fixture's other declared
/// results are there either way).
#[test]
fn unreached_results_make_no_node() {
    let n = 12;
    let on = solved(&program(n), false);
    let off = solved(&program(n), true);
    let (r_on, r_off) = (count(&on, "recv-call-ret"), count(&off, "recv-call-ret"));
    assert!(
        r_on + n <= r_off,
        "a setter declaring no result shares the no-value source: {r_on} on, {r_off} off"
    );
    let (c_on, c_off) = (count(&on, "cb-ret"), count(&off, "cb-ret"));
    assert!(
        c_on + n <= c_off,
        "an unpassed callback's result no operand names is not made: {c_on} on, {c_off} off"
    );
    assert_eq!(count(&on, "no-value"), 1, "one no-value source");
}

#[test]
fn stores_without_a_proxy_make_no_chain_set_nodes() {
    let m = solved(&program(4), false);
    assert_eq!(
        count(&m, "chain-set-value") + count(&m, "chain-set-throw"),
        0,
        "no Proxy on any chain"
    );
    assert!(!m.chain_set_nodes.is_empty(), "the stores were seen");
}

#[test]
fn sabotage_lazydst_makes_the_helpers_up_front() {
    let n = 12;
    let m = solved(&program(n), true);
    assert!(
        count(&m, "recv-call-ret") >= n,
        "a result node per setter call ({n})"
    );
    assert!(count(&m, "cb-ret") >= n, "a cb-ret node per ping run ({n})");
    assert!(
        count(&m, "chain-set-value") >= 1,
        "chain store nodes up front"
    );
}

/// Facts of a program with unread declared results, unpassed callbacks,
/// ordinary stores and a Proxy with a `set` trap on a receiver's chain
/// (its stores wait, then reach the trap), rule on or off: the stats line,
/// the sabotage line and the capped `roots` census set aside, lines sorted.
fn facts_lines(off: bool) -> (Vec<String>, usize) {
    let src = r#"
        const doc: any = globalThis.document;
        const seen: any[] = [];
        class P { v: number; constructor(v: number) { this.v = v; } }
        function mk(i: number): any {
          const e = doc.createElement("p");
          e.onpong = function (this: any) { seen.push(this); };
          e.ping();
          const box: any = { i };
          box.el = e;
          return box;
        }
        const trapped: any[] = [];
        const proto = new Proxy({}, { set(t: any, k: any, v: any, r: any) { trapped.push(v, r); return true; } });
        const o: any = Object.create(proto);
        o.x = new P(1);
        const q: any = Object.create(proto);
        q.y = mk(2);
        console.log(mk(1), seen.length, trapped.length, o.x, q.y);
    "#;
    let _h = host();
    let cfg = crate::FactsConfig {
        sabotage: off.then(|| "lazydst".to_string()),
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

/// The facts are the same with the rule on and off: a node no value reaches
/// adds nothing. The rule on makes fewer nodes.
#[test]
fn facts_are_unchanged_by_lazy_destinations() {
    let (on, on_nodes) = facts_lines(false);
    let (off, off_nodes) = facts_lines(true);
    assert!(on.len() > 10, "the dump has facts:\n{}", on.join("\n"));
    assert_eq!(on, off, "R-LAZY-DST changes no fact");
    assert!(
        on_nodes < off_nodes,
        "lazy destinations: {on_nodes} nodes on, {off_nodes} off"
    );
}

/// The value stored through a receiver whose chain holds a Proxy reaches the
/// `set` trap with the rule on: the chain store nodes are made when the
/// Proxy is met and the waiting stores flow in.
#[test]
fn a_store_reaches_the_proxy_set_trap() {
    let m = solved(
        r#"
        class P { v: number; constructor(v: number) { this.v = v; } }
        const got: any[] = [];
        const proto = new Proxy({}, { set(t: any, k: any, v: any, r: any) { got.push(v); return true; } });
        const o: any = Object.create(proto);
        o.x = new P(1);
        console.log(got.length);
        "#,
        false,
    );
    let made: Vec<usize> = (0..m.nodes.len())
        .filter(|&n| m.labels[n] == "chain-set-value")
        .collect();
    assert!(!made.is_empty(), "made at the Proxy");
    assert!(
        made.iter().any(|&v| !m.nodes[v].pts.is_empty()),
        "the waiting store's value reaches the chain store's value node"
    );
}
