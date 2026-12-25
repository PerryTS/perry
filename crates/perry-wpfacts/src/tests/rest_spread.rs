//! Rule R-SPREAD-REST (`solve/rest_spread.rs`): a call whose one spread is
//! its last argument binds the callee's rest array by position (ECMA-262
//! 13.3.8.1 ArgumentListEvaluation, 23.1.5.1 %ArrayIteratorPrototype%.next,
//! 10.2.11 with 8.6.3 BindingRestElement): rest index `j` holds argument
//! position `n + j`. A spread operand without positions (a Set, a generator,
//! an Array whose iteration was replaced) reaches every index; a reader with
//! an index that is not known reads every element.
//! (three.js `VarNode.build( ...params )`: the node at `params[ 1 ]` was
//! read as the builder at `params[ 0 ]`.)

use super::*;

fn whole_with(path: &str, src: &str, sabotage: Option<&str>) -> ProgramFacts {
    let path = path.to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        ..Default::default()
    };
    crate::compute(&[(path.clone(), &hir)], &cfg)
}

const HEAD: &str = "class Cfmt { k = 1; m() { return 2; } }
     class Pval { p = 1; }
";

/// The receivers of the `key` read in module source `body`.
fn recv_with(body: &str, key: &str, sabotage: Option<&str>) -> Vec<String> {
    let pf = whole_with("t.ts", &format!("{HEAD}\n{body}"), sabotage);
    let s = site(&pf, key);
    assert!(!s.top, "{key}: {:?}\n{}", s.receivers, pf.dump_text());
    s.receivers.clone()
}

/// As `recv`, of a read whose receiver may also be a value no name lists.
fn recv_open(body: &str, key: &str) -> Vec<String> {
    let pf = whole_with("t.ts", &format!("{HEAD}\n{body}"), None);
    site(&pf, key).receivers.clone()
}

fn recv(body: &str, key: &str) -> Vec<String> {
    recv_with(body, key, None)
}

fn has(r: &[String], class: &str) -> bool {
    r.iter().any(|n| n.contains(class))
}

/// `d = 0`: a rest array forwarded whole keeps every position.
const FORWARD: &str = "function leaf(...r: any[]): any { return r[0]; }
     function mid(...a: any[]): any { return leaf(...a); }
     console.log(mid(new Cfmt(), new Pval()).q1);";

#[test]
fn a_forwarded_rest_array_keeps_its_positions() {
    let r = recv(FORWARD, "q1");
    assert!(has(&r, "Cfmt") && !has(&r, "Pval"), "{r:?}");
}

/// Negative control `restspread`: the rule off, every argument at an index
/// that is not known.
#[test]
fn sabotage_restspread_joins_the_positions() {
    let r = recv_with(FORWARD, "q1", Some("restspread"));
    assert!(has(&r, "Cfmt") && has(&r, "Pval"), "{r:?}");
}

/// `d < 0`: plain arguments before the spread stand in the rest array at
/// their own index, the spread's values after them.
#[test]
fn plain_arguments_before_the_spread_keep_their_index() {
    let body = |i: u32, key: &str| {
        format!(
            "function leaf(...r: any[]): any {{ return r[{i}]; }}
             function mid(...a: any[]): any {{ return leaf(new Pval(), ...a); }}
             console.log(mid(new Cfmt(), new Pval()).{key});"
        )
    };
    let r = recv(&body(0, "q2"), "q2");
    assert!(has(&r, "Pval") && !has(&r, "Cfmt"), "{r:?}");
    let r = recv(&body(1, "q3"), "q3");
    assert!(has(&r, "Cfmt") && !has(&r, "Pval"), "{r:?}");
    let r = recv(&body(2, "q4"), "q4");
    assert!(has(&r, "Pval") && !has(&r, "Cfmt"), "{r:?}");
}

/// A named parameter before the rest: `d = 0` with `n = 1`.
#[test]
fn a_rest_after_a_named_parameter_keeps_its_positions() {
    let r = recv(
        "function leaf(x: any, ...r: any[]): any { return r[0]; }
         function mid(...a: any[]): any { return leaf(1, ...a); }
         console.log(mid(new Cfmt(), new Pval()).q5);",
        "q5",
    );
    assert!(has(&r, "Cfmt") && !has(&r, "Pval"), "{r:?}");
}

/// The recursive form (three.js `VarNode.build`): a method that forwards
/// its rest array to itself, to another object's method and to its parent's.
#[test]
fn a_recursive_forward_keeps_its_positions() {
    let r = recv(
        "class Base { build(...params: any[]): any { return params[0]; } }
         class V extends Base {
           node: any = null;
           build(...params: any[]): any {
             if (params.length > 5) { return this.build(...params); }
             if (this.node) { return this.node.build(...params); }
             return super.build(...params);
           }
         }
         const v = new V(); v.node = new V();
         console.log(v.build(new Cfmt(), new Pval()).q6);",
        "q6",
    );
    assert!(has(&r, "Cfmt") && !has(&r, "Pval"), "{r:?}");
}

/// Two call sites into one rest array, with different counts of plain
/// arguments: each index holds what either call puts there.
#[test]
fn two_sites_bind_one_rest_array() {
    let body = |i: u32, key: &str| {
        format!(
            "class Qthird {{ t = 3; }}
             function leaf(...r: any[]): any {{ return r[{i}]; }}
             function one(...a: any[]): any {{ return leaf(...a); }}
             function two(...b: any[]): any {{ return leaf(new Pval(), ...b); }}
             const v: any = Date.now() % 2 ? one(new Cfmt(), new Qthird()) : two(new Qthird(), new Cfmt());
             console.log(v.{key});"
        )
    };
    // Index 0: Cfmt (one), Pval (two).
    let r = recv(&body(0, "q7"), "q7");
    assert!(
        has(&r, "Cfmt") && has(&r, "Pval") && !has(&r, "Qthird"),
        "{r:?}"
    );
    // Index 1: Qthird (one: a[1]; two: b[0]).
    let r = recv(&body(1, "q8"), "q8");
    assert!(
        has(&r, "Qthird") && !has(&r, "Cfmt") && !has(&r, "Pval"),
        "{r:?}"
    );
    // Index 2: Cfmt (two: b[1]) only.
    let r = recv(&body(2, "q9"), "q9");
    assert!(
        has(&r, "Cfmt") && !has(&r, "Pval") && !has(&r, "Qthird"),
        "{r:?}"
    );
}

/// `new C(...a)` and `o.m(...a)` bind as a plain call does.
#[test]
fn construct_and_method_spreads_keep_their_positions() {
    let r = recv(
        "class Holder { x: any; constructor(...r: any[]) { this.x = r[1]; } }
         function mk(...a: any[]): any { return new Holder(...a); }
         console.log(mk(new Pval(), new Cfmt()).x.q10);",
        "q10",
    );
    assert!(has(&r, "Cfmt") && !has(&r, "Pval"), "{r:?}");
    let r = recv(
        "class Holder { get(...r: any[]): any { return r[1]; } }
         function via(o: Holder, ...a: any[]): any { return o.get(...a); }
         console.log(via(new Holder(), new Pval(), new Cfmt()).q11);",
        "q11",
    );
    assert!(has(&r, "Cfmt") && !has(&r, "Pval"), "{r:?}");
}

/// A spread operand without positions (a Set) reaches every index: no
/// value is dropped.
const SET: &str = "function leaf(...r: any[]): any { return r[1]; }
     const s = new Set<any>(); s.add(new Pval()); s.add(new Cfmt());
     console.log(leaf(...s).q12);";

#[test]
fn a_set_spread_reaches_every_index() {
    let r = recv(SET, "q12");
    assert!(has(&r, "Cfmt") && has(&r, "Pval"), "{r:?}");
}

/// Negative control `restspread-other`: an index takes no value of an
/// operand without positions, so the Set's values are dropped.
#[test]
fn sabotage_restspread_other_drops_the_set() {
    let r = recv_with(SET, "q12", Some("restspread-other"));
    assert!(!has(&r, "Cfmt") && !has(&r, "Pval"), "{r:?}");
}

/// An Array or a Set at one spread: the Array's positions and the Set's
/// values at every index.
#[test]
fn a_set_beside_an_array_reaches_every_index() {
    let r = recv(
        "class Qthird { t = 3; }
         function leaf(...r: any[]): any { return r[0]; }
         function mid(c: boolean, ...a: any[]): any {
           const s = new Set<any>(); s.add(new Qthird());
           const x: any = c ? a : s;
           return leaf(...x);
         }
         console.log(mid(Date.now() % 2 == 0, new Cfmt(), new Pval()).q13);",
        "q13",
    );
    assert!(
        has(&r, "Cfmt") && has(&r, "Qthird") && !has(&r, "Pval"),
        "{r:?}"
    );
}

/// An Array whose iteration the program replaced yields what its iterator
/// yields, at every index.
#[test]
fn a_replaced_iteration_reaches_every_index() {
    let r = recv_open(
        "function leaf(...r: any[]): any { return r[0]; }
         function mid(...a: any[]): any {
           (a as any)[Symbol.iterator] = function* () { yield new Pval(); yield new Cfmt(); };
           return leaf(...a);
         }
         console.log(mid(new Cfmt(), new Pval()).q14);",
        "q14",
    );
    assert!(has(&r, "Cfmt") && has(&r, "Pval"), "{r:?}");
}

/// A reader with an index that is not known reads every element, also at
/// an index no constant read asked for.
const ANY_INDEX: &str = "function leaf(i: number, ...r: any[]): any { return r[i]; }
     function mid(i: number, ...a: any[]): any { return leaf(i, ...a); }
     console.log(mid(Date.now() % 2, new Cfmt(), new Pval()).q15);";

#[test]
fn an_unknown_index_reads_every_element() {
    let r = recv(ANY_INDEX, "q15");
    assert!(has(&r, "Cfmt") && has(&r, "Pval"), "{r:?}");
}

/// Negative control `restspread-any`: the elements do not take the
/// spread's values, so the reader misses them.
#[test]
fn sabotage_restspread_any_misses_the_elements() {
    let r = recv_with(ANY_INDEX, "q15", Some("restspread-any"));
    assert!(!has(&r, "Cfmt") && !has(&r, "Pval"), "{r:?}");
}

/// An iteration and a second spread of the rest array see every element;
/// a constant read beside them keeps its position.
#[test]
fn an_iteration_beside_a_constant_read_sees_every_element() {
    let body = |ret: &str, key: &str| {
        format!(
            "function leaf(...r: any[]): any {{ let last: any = null; for (const x of r) {{ last = x; }} return {ret}; }}
             function mid(...a: any[]): any {{ return leaf(...a); }}
             console.log(mid(new Cfmt(), new Pval()).{key});"
        )
    };
    let r = recv(&body("last", "q16"), "q16");
    assert!(has(&r, "Cfmt") && has(&r, "Pval"), "{r:?}");
    let r = recv(&body("r[1]", "q17"), "q17");
    assert!(has(&r, "Pval") && !has(&r, "Cfmt"), "{r:?}");
}

/// A source written after its birth has no positions left.
#[test]
fn a_written_source_reaches_every_index() {
    let r = recv(
        "function leaf(...r: any[]): any { return r[0]; }
         function mid(...a: any[]): any { a.push(new Pval()); a.reverse(); return leaf(...a); }
         console.log(mid(new Cfmt()).q18);",
        "q18",
    );
    assert!(has(&r, "Cfmt") && has(&r, "Pval"), "{r:?}");
}

/// The rest array written after its birth reads its elements.
#[test]
fn a_written_rest_array_reads_every_element() {
    let r = recv(
        "function leaf(...r: any[]): any { r.reverse(); return r[0]; }
         function mid(...a: any[]): any { return leaf(...a); }
         console.log(mid(new Cfmt(), new Pval()).q19);",
        "q19",
    );
    assert!(has(&r, "Cfmt") && has(&r, "Pval"), "{r:?}");
}

/// `d > 0` (a forward that moves every element down one index on each
/// round): an element reaches index 0 from any position, and the solve ends.
#[test]
fn a_forward_that_shifts_down_ends_and_holds_every_element() {
    let r = recv(
        "function down(p: any, ...r: any[]): any { if (r.length > 1) { return down(...r); } return r[0]; }
         console.log(down(new Pval(), new Pval(), new Cfmt()).q20);",
        "q20",
    );
    assert!(has(&r, "Cfmt") && has(&r, "Pval"), "{r:?}");
}

/// The forward that moves every element UP one index on each round
/// (`d < 0` in a cycle): index `j` asks for index `j - 1`; the chain ends
/// at index 0.
#[test]
fn a_forward_that_shifts_up_ends() {
    let r = recv(
        "function up(n: number, ...r: any[]): any { if (n > 0) { return up(n - 1, new Pval(), ...r); } return r[2]; }
         console.log(up(Date.now() % 3, new Cfmt()).q21);",
        "q21",
    );
    assert!(has(&r, "Cfmt") && has(&r, "Pval"), "{r:?}");
}

/// Negative control `restspread-swap`: index `j` reads the position after
/// its own.
#[test]
fn sabotage_restspread_swap_reads_the_next_position() {
    let r = recv_with(FORWARD, "q1", Some("restspread-swap"));
    assert!(has(&r, "Pval") && !has(&r, "Cfmt"), "{r:?}");
}
