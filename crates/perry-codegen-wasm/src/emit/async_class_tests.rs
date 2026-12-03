//! Classes used inside an async body on the web target, which is emitted as JavaScript.

use super::run_web_source;

// An async body reads, writes and calls a class's statics (an async static included), uses
// the class as a value, and evaluates class expressions and a class declaration: one with
// captures, a static field and a static block. Expected output is Node's.
#[test]
fn async_body_uses_statics_class_values_and_class_expressions() {
    assert_eq!(
        run_web_source(
            r#"
class P {
  static f = 4;
  static s(x: number) { return "S" + x + this.f; }
  static async as(x: number) { await 0; return "AS" + x; }
  v = 7;
}
async function statics(): Promise<string> {
  await 0;
  const a = P.s(1);
  P.f = 5;
  const C: any = P;
  return [a, P.f, P.s(2), await P.as(3), typeof P, new C().v, C === P].join(" ");
}
async function expressions(): Promise<string> {
  await 0;
  let n = 2;
  const K = class { x() { return 3; } };
  const L = class Named { static z = 9; static w = 0; static { Named.w = this.z + 1; } y() { return n; } };
  n = 5;
  class Q { toString() { return "Q!"; } }
  return [new K().x(), L.z, L.w, new L().y(), String(new Q())].join(" ");
}
statics()
  .then((v) => console.log(v), (e) => console.log("threw " + e.message))
  .then(() => expressions())
  .then((v) => console.log(v), (e) => console.log("threw " + e.message));
"#
        ),
        "S14 5 S25 AS3 function 7 true\n3 9 10 5 Q!"
    );
}

// An async body installs a class's computed methods and accessors, instance and static,
// for a class declaration and a class expression. Expected output is Node's.
#[test]
fn async_body_installs_computed_methods_and_accessors() {
    assert_eq!(
        run_web_source(
            r#"
async function decl(k: string) {
  await null;
  class D { [k]() { return "D." + k; } get [k + "G"]() { return "DG"; } static [k + "S"]() { return "DS"; } }
  const d: any = new D();
  return [d[k](), d[k + "G"], (D as any)[k + "S"]()].join(" ");
}
async function expr(k: string) {
  await null;
  const C = class { [k]() { return "C." + k; } get [k + "G"]() { return "CG"; } set [k + "G"](v: any) { console.log("set", v); } };
  const c: any = new C();
  c[k + "G"] = 1;
  return [c[k](), c[k + "G"]].join(" ");
}
decl("m").then((v) => console.log(v), (e) => console.log("threw", e.message))
  .then(() => expr("n")).then((v) => console.log(v), (e) => console.log("threw", e.message));
"#
        ),
        "D.m DG DS\nset 1\nC.n CG"
    );
}

// Evaluations of one class, and of two classes, suspended at `await`s in their computed
// keys and resumed in another order: each defines its own class, keys, computed members
// and statics. Expected output is Node's.
#[test]
fn async_class_evaluations_suspended_in_computed_keys_define_their_own_classes() {
    assert_eq!(
        run_web_source(
            r#"
function sleep(ms: number): Promise<void> {
  return new Promise((r) => setTimeout(r, ms));
}
async function later(v: string, ms: number): Promise<string> {
  await sleep(ms);
  return v;
}
async function make(tag: string, ms1: number, ms2: number) {
  const C = class Named {
    static [await later("a" + tag, ms1)] = 1;
    static [await later("b" + tag, ms2)]() { return "s" + tag; }
    [await later("m" + tag, 1)]() { return "m" + tag; }
    static who = tag;
    static self() { return Named; }
  };
  return C;
}
async function makeX(ms: number) {
  return class { static [await later("kx", ms)] = "x"; static who = "X"; m() { return "X"; } };
}
async function makeY(ms: number) {
  return class { static [await later("ky", ms)] = "y"; static who = "Y"; m() { return "Y"; } };
}
function show(C: any, tag: string) {
  const own = Object.getOwnPropertyNames(C).filter((k) => !["length", "name", "prototype"].includes(k));
  return [own.sort().join(","), C.who, C.self() === C, C["b" + tag](), new C()["m" + tag]()].join(" ");
}
async function main() {
  const pa = make("A", 5, 30);
  const pb = make("B", 15, 5);
  const A: any = await pa;
  const B: any = await pb;
  console.log(show(A, "A"));
  console.log(show(B, "B"));
  const px = makeX(5);
  const py = makeY(25);
  const X: any = await px;
  const Y: any = await py;
  console.log(Object.keys(X).join(","), X.who, new X().m(), Object.keys(Y).join(","), Y.who, new Y().m());
}
main().catch((e) => console.log("threw", e.message));
"#
        ),
        "aA,bA,self,who A true sA mA\naB,bB,self,who B true sB mB\nkx,who X X ky,who Y Y"
    );
}
