//! Class definition evaluation on the web target (`emit/expr/class_eval.rs`).

use super::run_web_source;

#[test]
fn a_class_evaluation_installs_its_computed_members() {
    assert_eq!(
        run_web_source(
            r#"
function make(tag: string) {
  const log: string[] = [];
  class K {
    [(log.push("m"), "m")]() { return "m:" + tag; }
    get [(log.push("g"), "g")]() { return "g:" + tag; }
    set [(log.push("s"), "s")](v: string) { log.push("set:" + v); }
    static [(log.push("sm"), "sm")]() { return "sm:" + tag; }
    static get [(log.push("sg"), "sg")]() { return "sg:" + tag; }
  }
  const o: any = new K();
  o.s = tag;
  console.log(log.join(","), o.m(), o.g, (K as any).sm(), (K as any).sg);
  return K;
}
make("a");
make("b");
"#
        ),
        "m,g,s,sm,sg,set:a m:a g:a sm:a sg:a\nm,g,s,sm,sg,set:b m:b g:b sm:b sg:b"
    );
}

#[test]
fn a_class_evaluation_runs_its_static_initializers_in_order_on_fresh_statics() {
    assert_eq!(
        run_web_source(
            r#"
function make(v: number) {
  const log: string[] = [];
  class K {
    static a = (log.push("a"), v);
    static { log.push("block:" + this.a); }
    static b = (log.push("b"), (this as any).a + 1);
    static [(log.push("key"), "c")] = (log.push("c"), v * 10);
  }
  console.log(log.join(","), (K as any).a, (K as any).b, (K as any).c);
  return K;
}
const k1: any = make(1);
const k2: any = make(2);
console.log(k1 === k2, k1.a, k2.a, k1.c, k2.c);
"#
        ),
        "key,a,block:1,b,c 1 2 10\nkey,a,block:2,b,c 2 3 20\nfalse 1 2 10 20"
    );
}

#[test]
fn a_computed_field_key_is_evaluated_once_per_class_evaluation() {
    assert_eq!(
        run_web_source(
            r#"
function make(p: string) {
  let count = 0;
  const key = "f" + p;
  class K { [(count++, key)] = p; }
  new K(); new K();
  const o: any = new K();
  return [count, o[key], Object.prototype.hasOwnProperty.call(o, key)].join(" ");
}
console.log(make("x"), "|", make("y"));
"#
        ),
        "1 x true | 1 y true"
    );
}

#[test]
fn a_computed_key_reads_the_evaluations_captured_locals() {
    assert_eq!(
        run_web_source(
            r#"
function make(p: string) {
  const k = "m" + p.length;
  class K {
    [k]() { return p; }
    static [k + "s"]() { return p + "s"; }
    get [k + "g"]() { return p + "g"; }
  }
  const o: any = new K();
  return [o.m1(), (K as any).m1s(), o.m1g].join(",");
}
console.log(make("a"), make("b"));
"#
        ),
        "a,as,ag b,bs,bg"
    );
}

#[test]
fn a_class_declared_once_runs_its_member_keys_and_static_block() {
    assert_eq!(
        run_web_source(
            r#"
function f() { let n = 0; class K { [(n++, "m")]() {} } return n; }
function g() { let got = 0; class K { static x = 5; static { got = this.x; } } return got; }
let n = 0;
class A { static x = (n++, 7); static { console.log("block", this.x, n); } }
console.log(f(), g(), n, A.x);
"#
        ),
        "block 7 1\n1 5 1 7"
    );
}

#[test]
fn a_static_block_runs_in_its_evaluations_environment() {
    assert_eq!(
        run_web_source(
            r#"
function make(tag: string) {
  const seen: string[] = [];
  const read = () => { class K { static { seen.push(tag + ":" + (this as any).name); } } return K; };
  read(); read();
  return seen.join(",");
}
console.log(make("a"), make("b"));
"#
        ),
        "a:K,a:K b:K,b:K"
    );
}

#[test]
fn a_computed_static_method_gets_closure_arguments_as_closures() {
    assert_eq!(
        run_web_source(
            r#"
function make(key: string) {
  class K { static [key](cb: (n: number) => number) { return [1, 2].map(cb).join(","); } }
  return K;
}
const C: any = make("run");
console.log(C.run((n: number) => n * 2));
"#
        ),
        "2,4"
    );
}

#[test]
fn a_declared_static_field_shadows_the_class_values_own_properties() {
    assert_eq!(
        run_web_source(
            r#"
class K { static name = "custom"; }
const C: any = K;
console.log(C.name);
"#
        ),
        "custom"
    );
}

// A class declared in a function body extends the parent its heritage evaluated to in
// that same call: its class value inherits that evaluation's statics, its prototype that
// evaluation's prototype, `super` reads them, and `instanceof` tells the evaluations
// apart. Covers the `class_fresh` and `class_eval_begin` paths and a heritage that is a
// call. Expected output is Node's.
#[test]
fn a_class_in_a_function_extends_the_parent_of_the_same_call() {
    assert_eq!(
        run_web_source(
            r#"
function family(): any[] {
  class P { static m() { return "P.m"; } k() { return "P.k"; } }
  class C extends P { static m() { return "C>" + super.m(); } k() { return "C>" + super.k(); } }
  return [P, C];
}
const f1 = family(), f2 = family();
const P1 = f1[0], C1 = f1[1], P2 = f2[0], C2 = f2[1];
P2.m = () => "P2.m";
P2.prototype.k = () => "P2.k";
P2.x = 5;
console.log([C1.m(), C2.m(), new C1().k(), new C2().k(), C2.x, String(C1.x)].join(" "));
console.log([Object.getPrototypeOf(C2) === P2, Object.getPrototypeOf(C2.prototype) === P2.prototype, new C2() instanceof P2, new C2() instanceof P1, new C1() instanceof P1].join(" "));
function withStatic(): any[] {
  class P { static tag = "p"; static m() { return "P.m:" + this.tag; } }
  class C extends P { static tag2 = "c"; static m() { return "C>" + super.m(); } }
  return [P, C];
}
const s1 = withStatic(), s2 = withStatic();
s2[0].m = function (this: any) { return "S2:" + this.tag2; };
console.log([s1[1].m(), s2[1].m(), Object.getPrototypeOf(s2[1]) === s2[0], new s2[1]() instanceof s1[0]].join(" "));
let picks = 0;
class Base { hi() { return "base"; } }
class Other extends Base { hi() { return "other"; } }
function pick(b: any) { picks++; return b; }
function sub(b: any): any { class D extends pick(b) { who() { return "D>" + super.hi(); } } return D; }
const D1 = sub(Base), D2 = sub(Other);
console.log([picks, new D1().who(), new D2().who(), Object.getPrototypeOf(D2) === Other, new D2() instanceof Other, new D1() instanceof Other].join(" "));
"#
        ),
        "C>P.m C>P2.m C>P.k C>P2.k 5 undefined\ntrue true true false true\nC>P.m:p C>S2:c true false\n2 D>base D>other true true false"
    );
}

// `instanceof` gives one answer whichever way it is asked: a compiled `instanceof` on the
// declared class or on it as a value, and its own `[Symbol.hasInstance]`, for an instance
// of an evaluation whose parent is that class or another evaluation of the same class.
// An Error subclass declared in a function is an Error of its own evaluation only, and a
// replaced `Error[Symbol.hasInstance]` is the whole answer. Expected output is Node's.
#[test]
fn instanceof_agrees_for_an_evaluation_with_a_class_value_parent() {
    assert_eq!(
        run_web_source(
            r#"
class Base { hi() { return "base"; } }
function sub(b: any): any { class D extends b { who() { return "D>" + super.hi(); } } return D; }
const D: any = sub(Base);
const d = new D();
const K: any = Base;
console.log([d.who(), d instanceof Base, d instanceof K, (Base as any)[Symbol.hasInstance](d), [d].filter((x) => x instanceof K).length].join(" "));
function mk(): any { class E extends Error { constructor(m: string) { super(m); this.name = "E"; } } return E; }
const E1 = mk(), E2 = mk();
const e = new E1("x");
console.log([e instanceof E1, e instanceof E2, e instanceof Error, String(e), Object.prototype.toString.call(e)].join(" "));
const D2: any = sub(D), D3: any = sub(Base);
const d2 = new D2();
console.log([d2 instanceof D, d2 instanceof D2, d2 instanceof D3, d2 instanceof Base, d2.who()].join(" "));
const EE: any = Error;
Object.defineProperty(Error, Symbol.hasInstance, { value: Number.isInteger, configurable: true });
console.log([e instanceof EE, (3 as any) instanceof EE].join(" "));
"#
        ),
        "D>base true true true 1\ntrue false true E: x [object Error]\ntrue true false true D>base\nfalse true"
    );
}

// A method a subclass inherits runs in the evaluation of the class that declares it: its
// captures and its `super` are that evaluation's, not the first one's. Expected output is
// Node's.
#[test]
fn an_inherited_method_runs_in_its_home_evaluation() {
    assert_eq!(
        run_web_source(
            r#"
function factory(tag: string) {
  class A { k() { return "A" + tag; } }
  class P extends A { k() { return "P" + tag + super.k(); } }
  class C extends P {}
  return { A, C };
}
const f1 = factory("1"), f2 = factory("2");
const c1: any = new f1.C(), c2: any = new f2.C();
console.log(c1.k(), c2.k());
(f2.A.prototype as any).k = function () { return "replaced"; };
console.log(c1.k(), c2.k());
"#
        ),
        "P1A1 P2A2\nP1A1 P2replaced"
    );
}
