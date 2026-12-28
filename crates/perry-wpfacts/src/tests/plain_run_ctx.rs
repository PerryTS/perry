//! Rule R-PLAIN-RUN-CTX: the plain-call run of a function with a `this`
//! slot (a nested function declaration or function expression) stands in
//! the lexical context of its function value, as an arrow's run does. What
//! it creates is born in that context: two closures of one declaration are
//! two functions with two environments (ECMA-262 10.2.1.1 step 7, 9.1.2.4),
//! and what a call of each creates is its own (10.4.2.2 ArrayCreate: a new
//! object per call). Without it every such run births at the bare site: one
//! Array for the `params.slice(..)` of every proxy of three.js's
//! `ShaderNodeProxy` (`verifyParamsLimit`), so the stack proxy's
//! `new StackNode(..)` got the arguments of every other proxy.

use super::*;

/// The three.js shape: `nodeProxy(C)` makes a closure that passes its rest
/// array through `verifyParamsLimit`, a nested function of the maker
/// (`VERIFY` is its definition, `CALL` the closure's use of it).
const PROXIES: &str = r#"
let currentStack: any = null;
const setCurrentStack = (s: any) => { currentStack = s; };
const getCurrentStack = () => currentStack;
let _id = 0;
class Node {
  nodeType: any; id: number;
  constructor(nodeType: any = null) { this.nodeType = nodeType; this.id = _id++; }
}
class ConstNode extends Node { value: any; isConstNode: boolean; constructor(v: any) { super("c"); this.value = v; this.isConstNode = true; } }
class AssignNode extends Node { t: any; s: any; constructor(t: any, s: any) { super(); this.t = t; this.s = s; } }
const nodeElement = (...params: any[]) => new AssignNode(params[0], params[1]);
class StackNode extends Node {
  nodes: any[]; parent: any; isStackNode: boolean;
  constructor(parent: any = null) { super("void"); this.nodes = []; this.parent = parent; this.isStackNode = true; }
  addToStack(n: any) { this.nodes.push(n); return this; }
}
(Node.prototype as any).assign = function (this: any, ...params: any[]) {
  if (this.isStackNode !== true) {
    if (currentStack !== null) {
      currentStack.assign(this, ...params);
    }
    return this;
  } else {
    return this.addToStack(nodeElement(...params));
  }
};
const ShaderNodeObject = function (obj: any) {
  const type = typeof obj;
  if (type === "number" || type === "string") return new ConstNode(obj);
  return obj;
};
const nodeObject = (val: any) => ShaderNodeObject(val);
const ShaderNodeProxy: any = function (NodeClass: any) {
  function assignNode(node: any) { return nodeObject(node); }
  let minParams: any, maxParams: any, last: any = null;
  VERIFY
  const fn: any = (...params: any[]) => { return assignNode(new NodeClass(...CALL)); };
  fn.setParameterLength = (...p: any[]) => { if (p.length === 1) minParams = maxParams = p[0]; else if (p.length === 2) [minParams, maxParams] = p; return fn; };
  fn.last = () => last;
  return fn;
};
const nodeProxy = (NodeClass: any) => new ShaderNodeProxy(NodeClass);
const stack = nodeProxy(StackNode).setParameterLength(0, 1);
const float = nodeProxy(ConstNode).setParameterLength(1, 2);
class Builder {
  stack: any; stacks: any[];
  constructor() { this.stack = null; this.stacks = []; }
  addStack() { this.stack = stack(this.stack); const previousStack = getCurrentStack(); this.stacks.push(previousStack); setCurrentStack(this.stack); return this.stack; }
  removeStack() { const lastStack = this.stack; this.stack = lastStack.parent; setCurrentStack(this.stacks.pop()); return lastStack; }
}
const b = new Builder(); b.addStack();
const a: any = float(1); const c: any = float("x");
a.assign(c);
const s = b.removeStack();
console.log(s.nodes.length, minParams_of(stack));
function minParams_of(f: any): any { return f.last(); }
"#;

const PLAIN_CALL: &str = "verifyParamsLimit(params)";

/// The receivers of `currentStack.assign(this, ..)` in `PROXIES`.
fn stack_receivers(verify: &str, call: &str) -> Vec<String> {
    let src = PROXIES.replace("VERIFY", verify).replace("CALL", call);
    let pf = facts(&src);
    assert!(!pf.stats.aborted, "{}", pf.dump_text());
    let mut calls: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "assign" && s.is_call)
        .collect();
    assert_eq!(calls.len(), 2, "{}", pf.dump_text());
    calls.sort_by_key(|s| s.byte_offset);
    calls[0].receivers.clone()
}

fn holds(recv: &[String], class: &str) -> bool {
    recv.iter().any(|r| r.ends_with(&format!(":{class}")))
}

/// `currentStack` holds StackNodes and never what the float proxy's call
/// passed (a ConstNode, a String, a Number).
fn exact(verify: &str, call: &str) {
    let recv = stack_receivers(verify, call);
    assert!(holds(&recv, "StackNode"), "{recv:?}");
    assert!(
        !holds(&recv, "ConstNode")
            && !recv
                .iter()
                .any(|r| r.contains("string") || r.contains("number")),
        "currentStack.assign: {recv:?}"
    );
}

/// The Array `params.slice(..)` creates in the stack proxy's call is not
/// the one it creates in the float proxy's call.
#[test]
fn a_slice_in_a_nested_declaration_is_born_per_closure() {
    exact(
        "function verifyParamsLimit(params: any) { if (maxParams !== undefined && params.length > maxParams) return params.slice(0, maxParams); return params; }",
        PLAIN_CALL,
    );
}

/// No builtin is needed: an Array literal, filled by `push` or at birth.
#[test]
fn a_literal_in_a_nested_declaration_is_born_per_closure() {
    exact(
        "function verifyParamsLimit(params: any) { const r: any[] = []; r.push(params[0]); return r; }",
        PLAIN_CALL,
    );
    exact(
        "function verifyParamsLimit(params: any) { return [params[0]]; }",
        PLAIN_CALL,
    );
}

/// A function expression has a `this` slot too.
#[test]
fn a_function_expression_is_born_per_closure_too() {
    exact(
        "const verifyParamsLimit = function (params: any) { return params.slice(0, 1); };",
        PLAIN_CALL,
    );
}

/// Controls that were exact before: the same bodies as arrows, and the
/// slice in the proxy closure itself.
#[test]
fn an_arrow_in_the_same_place_stays_per_closure() {
    exact(
        "const verifyParamsLimit = (params: any) => { if (maxParams !== undefined && params.length > maxParams) return params.slice(0, maxParams); return params; };",
        PLAIN_CALL,
    );
    exact(
        "const verifyParamsLimit = (params: any) => [params[0]];",
        PLAIN_CALL,
    );
    exact("", "params.slice(0, 1)");
}

/// The birth stored into a variable the closure captures stays that
/// closure's: `last` is one variable per call of the maker.
#[test]
fn a_birth_stored_into_a_captured_variable_stays_per_closure() {
    exact(
        "function verifyParamsLimit(params: any) { last = params.slice(0, 1); return last; }",
        PLAIN_CALL,
    );
}

/// An async declaration: its body's births may stay joined; what each
/// closure made is still there (soundness only).
#[test]
fn an_async_declaration_holds_what_each_closure_made() {
    let pf = facts(
        r#"
class A { a = 1; }
class B { b = "x"; }
const mk: any = function (C: any) {
  async function make(): Promise<any> { return [new C()]; }
  return () => make();
};
const fa = new mk(A); const fb = new mk(B);
const x = (await fa())[0]; const y = (await fb())[0];
console.log(x.a, y.b);
"#,
    );
    assert!(!pf.stats.aborted, "{}", pf.dump_text());
    let read = |k: &str| {
        pf.sites
            .iter()
            .find(|s| s.key == k && !s.is_call)
            .unwrap_or_else(|| panic!("{}", pf.dump_text()))
            .receivers
            .clone()
    };
    assert!(holds(&read("a"), "A"), "{:?}", read("a"));
    assert!(holds(&read("b"), "B"), "{:?}", read("b"));
}

/// A declaration called plainly and as a method: the method call's run is
/// keyed by its receiver as before (`this.v` reads the receiver alone), and
/// the plain call's births are per closure.
#[test]
fn a_declaration_called_as_a_method_keeps_its_receiver_layout() {
    let pf = facts(
        r#"
class K { v = 1; f: any = null; }
class L { w = "x"; f: any = null; }
const mk: any = function (tag: any) {
  function f(this: any, p: any): any { if (this === undefined) return [tag, p]; return this; }
  return f;
};
const fa = new mk(new K()); const fb = new mk(new L());
const k = new K(); k.f = fa;
const l = new L(); l.f = fb;
const x = k.f(1); const y = l.f(2);
const p = fa(1)[0]; const q = fb(2)[0];
console.log(x.v, y.w, p.v, q.w);
"#,
    );
    assert!(!pf.stats.aborted, "{}", pf.dump_text());
    let mut v: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "v" && !s.is_call)
        .collect();
    let mut w: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "w" && !s.is_call)
        .collect();
    v.sort_by_key(|s| s.byte_offset);
    w.sort_by_key(|s| s.byte_offset);
    assert_eq!((v.len(), w.len()), (2, 2), "{}", pf.dump_text());
    for s in &v {
        assert!(
            holds(&s.receivers, "K") && !holds(&s.receivers, "L"),
            "{:?}",
            s.receivers
        );
    }
    for s in &w {
        assert!(
            holds(&s.receivers, "L") && !holds(&s.receivers, "K"),
            "{:?}",
            s.receivers
        );
    }
}

/// The narrowing: a callback with a `this` slot that a METHOD makes is not
/// a method instance of that object, and keeps the run no context keys.
/// Each object it creates is its own receiver: `clone()` runs per receiver
/// and `copy(source)` reads its own class alone (three.js's GLTFLoader:
/// every object the parser's callbacks create is cloned and copied).
#[test]
fn a_callback_made_by_a_method_does_not_stand_for_its_object() {
    let pf = facts(
        r#"
class Base { n = 0; clone(): any { return new (this as any).constructor().copy(this); } copy(s: any): any { this.n = s.n; return this; } }
class A extends Base { a = 1; copy(s: any): any { super.copy(s); this.a = s.a; return this; } }
class B extends Base { b = "x"; copy(s: any): any { super.copy(s); this.b = s.b; return this; } }
class Parser {
  cache: any[] = [];
  each(list: any[], cb: any): any[] { const out: any[] = []; for (const x of list) out.push(cb(x)); return out; }
  ref(o: any): any { return o.clone(); }
  load(): any[] {
    const parser = this;
    const made = this.each([0, 1], function (i: any) { return i === 0 ? new A() : new B(); });
    return this.each(made, function (o: any) { return parser.ref(o); });
  }
}
const r = new Parser().load();
console.log(r.length);
"#,
    );
    assert!(!pf.stats.aborted, "{}", pf.dump_text());
    let read = |k: &str| {
        pf.sites
            .iter()
            .find(|s| s.key == k && !s.is_call)
            .unwrap_or_else(|| panic!("{}", pf.dump_text()))
            .receivers
            .clone()
    };
    assert!(
        holds(&read("a"), "A") && !holds(&read("a"), "B"),
        "{:?}",
        read("a")
    );
    assert!(
        holds(&read("b"), "B") && !holds(&read("b"), "A"),
        "{:?}",
        read("b")
    );
}

/// The solved model of `src`, inside its work bound.
fn solved(src: &str) -> crate::model::Model {
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(super::foreign_code(
        perry_hir::lower_module(ast, "t", "t.ts").unwrap(),
    )));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.past_work_bound(), "the solve ends inside its bound");
    g.m
}

/// The closure tokens of the function named `name`.
fn closure_tokens(m: &crate::model::Model, name: &str) -> usize {
    let f = m
        .funcs
        .iter()
        .position(|f| {
            f.name
                .rsplit(':')
                .next()
                .is_some_and(|n| n.split('#').next() == Some(name))
        })
        .unwrap_or_else(|| panic!("function {name}")) as crate::model::FnIdx;
    m.toks
        .iter()
        .filter(|t| matches!(t, crate::model::TokKind::Func(g, c) if *g == f && *c != crate::model::NO_CTX))
        .count()
}

/// Finiteness, maker of makers: every plain run of the declaration `make`
/// constructs a new maker, whose constructor run makes a new `make`. The
/// run's lay is the lay its closure exists in, no new one: the object the
/// run births at the site of its own maker folds onto that maker
/// (`made_ctx`), so the chain does not grow with the depth of the program's
/// loop.
#[test]
fn a_maker_of_makers_with_declarations_ends() {
    let m = solved(
        r#"
const Maker: any = function (this: any, d: any) {
  function make(): any { return [new Maker(d)]; }
  this.go = (..._: any[]) => make();
};
let w: any = new Maker(0);
for (let i = 0; i < 6; i++) w = w.go()[0];
console.log(typeof w);
"#,
    );
    let n = closure_tokens(&m, "make");
    assert!(n <= 3, "closure tokens of make: {n}");
}

/// Finiteness, recursion: a declaration that calls itself and creates a
/// closure of itself in each call.
#[test]
fn a_declaration_that_makes_a_closure_of_itself_ends() {
    let m = solved(
        r#"
const Maker: any = function (this: any, d: any) {
  function rec(n: any): any { const again = () => rec(n); if (n > 3) return [again, d]; return rec(n + 1); }
  this.go = () => rec(0);
};
const w: any = new Maker("x"); const u: any = new Maker(1);
console.log(w.go()[0]()[1], u.go()[0]()[1]);
"#,
    );
    let n = closure_tokens(&m, "rec");
    assert!(n <= 4, "closure tokens of rec: {n}");
}
