// @ts-nocheck
// A direct reference that stands before the declaration of a `let`, `const`,
// `class` or `using` binding of the same block runs in its dead zone: it throws
// a ReferenceError that names the binding, creates no global, and never reaches
// a same-named outer binding. #17143
const log: string[] = [];
function run(name: string, f: () => any) {
  log.length = 0;
  let out: string;
  try { const v = f(); out = "value " + String(v); } catch (e: any) { out = e.name + ": " + e.message; }
  console.log(name + " | " + out + (log.length ? " | log " + log.join(",") : ""));
}
const L = (x: any, v?: any) => { log.push(String(x)); return v === undefined ? x : v; };
let shadowed: any = "outer";
var gv: any = "gvar";
function outerFn() { return "outerFn"; }

run("read let", () => { const r = y; let y = 2; return r; });
run("read const", () => { const r = y; const y = 2; return r; });
run("store let", () => { y = L(1); let y; return y; });
run("store const", () => { y = L(1); const y = 2; return y; });
run("store expr", () => { let r = (y = L(1)); let y; return r; });
run("compound", () => { y += L(1); let y = 2; return y; });
run("inc", () => { y++; let y = 2; return y; });
run("dec prefix", () => { --y; let y = 2; return y; });
run("and=", () => { y &&= L(1); let y = 2; return y; });
run("or=", () => { y ||= L(1); let y = 2; return y; });
run("??=", () => { y ??= L(1); let y = 2; return y; });
run("typeof", () => { const t = typeof y; let y = 2; return t; });
run("typeof undeclared", () => typeof nowhere);
run("own init", () => { let y = y; return y; });
run("own init nested", () => { let y = L(1) + y; return y; });
run("sibling declarators", () => { let a = b, b = 1; return a; });
run("sibling ok", () => { let a = 1, b = a; return b; });
run("array target", () => { [y] = [L(1)]; let y; return y; });
run("array target value", () => { const r = ([y] = [1]); let y; return r; });
run("object target", () => { ({ y } = { y: L(1) }); let y; return y; });
run("object target renamed", () => { ({ k: y } = { k: 1 }); let y; return y; });
run("rest target", () => { [...y] = [1]; let y; return y; });
run("obj rest target", () => { ({ ...y } = { a: 1 }); let y; return y; });
run("target default read", () => { let a; [a = y] = []; let y = 1; return a; });
run("target default unused", () => { let a; [a = y] = [5]; let y = 1; return a; });
run("target first ok second dead", () => { let o: any = {}; [o.a, y] = [L(7), 1]; let y; return 1; });
run("decl default later name", () => { let { a = b, b } = { b: 2 } as any; return a; });
run("decl default earlier name", () => { let { a, b = a } = { a: 2 } as any; return b; });
run("decl array default later", () => { let [a = b, b] = [] as any; return a; });
run("decl own default", () => { let [a = a] = [] as any; return a; });
run("decl computed key later", () => { let { [k]: a, k } = { k: 1 } as any; return a; });
run("shadow outer let read", () => { const r = shadowed; let shadowed = 1; return r; });
run("shadow outer let store", () => { shadowed = L(3); let shadowed; return 1; });
run("outer untouched", () => shadowed);
run("shadow outer in block", () => { { const r = shadowed; let shadowed = 1; return r; } });
run("before the shadow block", () => { const r = shadowed; { let shadowed = 1; } return r; });
run("shadow local of same fn", () => { let y = 1; { const r = y; let y = 2; return r; } });
run("shadow local store", () => { let y = 1; try { { y = 9; let y = 2; } } catch (e: any) { L(e.message); } return y; });
run("shadow param", () => ((p: any) => { { const r = p; let p = 2; return r; } })(5));
run("shadow var", () => { var v = 1; { v; let v = 2; } return v; });
run("shadow global var", () => { const r = gv; let gv = 1; return r; });
run("shadow fn call", () => { const r = outerFn(); let outerFn = 1; return r; });
run("shadow builtin Array", () => { const r = Array.isArray([]); let Array = 1; return r; });
run("shadow builtin Math", () => { const r = Math.max(1, 2); const Math = 1; return r; });
run("shadow builtin new", () => { const r = new Map(); const Map = 1; return r; });
run("shadow console", () => { console.log("x"); const console = 1; return 1; });
run("shadow undefined-ish", () => { const r = parseInt("3"); const parseInt = 1; return r; });
run("shadow process", () => { const r = process.argv; const process = 1; return 1; });
run("call", () => { y(L(1)); let y = () => 1; return 1; });
run("call optional", () => { y?.(L(1)); let y = () => 1; return 1; });
run("member", () => { const r = y.p; let y = { p: 1 }; return r; });
run("member optional", () => { const r = y?.p; let y = { p: 1 }; return r; });
run("member store", () => { y.p = L(1); let y = { p: 1 }; return 1; });
run("member store computed", () => { y[L("k")] = L(1); let y = {} as any; return 1; });
run("member inc", () => { y.p++; let y = { p: 1 }; return 1; });
run("method", () => { y.push(L(1)); let y: any[] = []; return 1; });
run("method map", () => { y.map(L); let y: any[] = []; return 1; });
run("new", () => { new y(L(1)); let y = class {}; return 1; });
run("delete member", () => { delete y.p; let y = {} as any; return 1; });
run("spread", () => { const r = [...y]; let y = [1]; return r; });
run("spread obj", () => { const r = { ...y }; let y = { a: 1 }; return r; });
run("shorthand", () => { const r = { y }; let y = 1; return r; });
run("template", () => { const r = `${y}`; let y = 1; return r; });
run("tagged", () => { const r = y`a`; let y = () => 1; return r; });
run("in", () => { const r = "a" in y; let y = {}; return r; });
run("instanceof let", () => { const r = ({}) instanceof y; let y = Object; return r; });
run("logical short circuit", () => { const r = false && y; let y = 1; return r; });
run("conditional not taken", () => { const r = true ? 3 : y; let y = 1; return r; });
run("if not taken", () => { if (false as any) y; let y = 1; return y; });
run("if not taken store", () => { if (log.length) y = 5; let y = 1; return y; });
run("throw arg", () => { throw y; let y = 1; });
run("return arg", () => { return y; let y = 1; });
run("class read", () => { const r = C; class C {} return r; });
run("class new", () => { const r = new C(); class C {} return r; });
run("class store", () => { C = L(1) as any; class C {} return 1; });
run("class static", () => { const r = C.s; class C { static s = 1; } return r; });
run("class static call", () => { const r = C.s(); class C { static s() { return 1; } } return r; });
run("class typeof", () => { const r = typeof C; class C {} return r; });
run("class instanceof", () => { const r = ({}) instanceof C; class C {} return r; });
run("class after ok", () => { class C { v = 4; } return new C().v; });
run("class cond early, then ok", () => { if (log.length) new C(); class C { v = 4; } return new C().v; });
run("class cond early, extends ok", () => { if (log.length) new C(); class C { v = 4; } class D extends C { w = 1; } return new D().v; });
run("class cond early, static ok", () => { if (log.length) C.s; class C { static s = 4; } return C.s; });
run("heritage", () => { class A extends B {} class B {} return new A(); });
run("heritage let", () => { class A extends B {} let B = class {}; return new A(); });
run("heritage self", () => { class A extends A {} return new A(); });
run("heritage expr class", () => { const A = class extends B {}; class B {} return new A(); });
run("heritage call", () => { class A extends mix(B) {} const mix = (x: any) => x; class B {} return 1; });
run("computed key method", () => { class A { [k]() { return 1; } } let k = "a"; return 1; });
run("computed key static field", () => { class A { static [k] = 1; } let k = "a"; return 1; });
run("static init", () => { class A { static s = k; } let k = "a"; return A.s; });
run("instance field later ok", () => { class A { s = k; } let k = "a"; return new A().s; });
run("method later class ok", () => { class A { m() { return new B().v; } } class B { v = 6; } return new A().m(); });
run("class shadows outer class", () => { class C { v = 1; } { const r = new C(); class C { v = 2; } return r.v; } });
run("for of head", () => { for (const x of [x]) return x; });
run("for of head shadow", () => { let x = [1]; for (const x of x) return x; });
run("for in head", () => { for (const x in x) return x; });
run("for head own", () => { for (let i = i; i < 1; i++) return i; });
run("for head sibling", () => { for (let i = n, n = 1; i < n; i++) return i; });
run("loop fresh", () => { let n = 0; for (let i = 0; i < 3; i++) { try { x; } catch (e: any) { n++; } let x = i; } return n; });
run("loop fresh store", () => { let n = 0; for (let i = 0; i < 3; i++) { try { x = 5; } catch (e: any) { n++; } let x = i; n += x; } return n; });
run("while fresh", () => { let n = 0, i = 0; while (i++ < 3) { if (i > 1) { try { typeof x; } catch { n++; } } const x = i; } return n; });
run("loop then decl", () => { for (let i = 0; i < 2; i++) { L(i); y = i; } let y; return y; });
run("switch earlier case", () => { switch (0 as any) { case 0: x = 1; break; case 1: let x; } return 1; });
run("switch same case", () => { switch (1 as any) { case 1: const r = x; let x = 2; return r; } });
run("switch later case", () => { switch (1 as any) { case 0: let x = 1; break; case 1: return x; } });
run("switch test", () => { switch (1 as any) { case x: return 1; default: let x = 1; } return 2; });
run("switch discriminant outer", () => { let x = 1; switch (x) { case 1: let x = 2; return x; } });
run("switch shadow", () => { let x = 1; switch (1 as any) { case 1: const r = x; let x = 2; return r; } });
run("switch fallthrough ok", () => { switch (0 as any) { case 0: let x = 1; case 1: return x; } });
run("try catch finally", () => { try { x; let x = 1; } catch (e: any) { L(e.message); y; let y = 1; } finally { L("f"); } });
run("finally early", () => { try { L("t"); } finally { y; } let y = 1; });
run("catch param shadow", () => { try { throw 1; } catch (e) { { const r = e; let e = 2; return r; } } });
run("closure captured before", () => { const f = () => y; let y = 3; return f(); });
run("closure captured early call", () => { const f = () => y; f(); let y = 3; return 1; });
run("closure and direct read", () => { const f = () => y; const r = y; let y = 3; return r; });
run("closure and direct store", () => { const f = () => y; y = L(4); let y = 3; return 1; });
run("closure after", () => { if (log.length) y; let y = 3; const f = () => y; return f(); });
run("closure after class", () => { if (log.length) C; class C { v = 1; } const f = () => new C().v; return f(); });
run("fn decl hoisted", () => { const r = f(); function f() { return 8; } return r; });
run("fn decl body reads later", () => { const r = f(); let y = 1; function f() { return y; } return r; });
run("var hoisted", () => { const r = v; var v = 1; return r; });
run("var store hoisted", () => { v = 5; const r = v; var v; return r; });
run("block fn hoisted", () => { { const r = f(); function f() { return 8; } return r; } });
run("param default earlier ok", () => ((a: any = 1, b: any = a) => b)());
run("fn expr body", function () { const r = y; let y = 2; return r; });
run("fn expr store", function () { y = L(1); let y = 2; return y; });
run("fn expr typeof", function () { const r = typeof y; let y = 2; return r; });
run("fn expr class", function () { const r = new C(); class C {} return r; });
run("bare block", () => { { y; let y = 1; } });
run("labeled block", () => { a: { y; let y = 1; break a; } return 1; });
run("eval order member then dead", () => { const o: any = { get p() { L("get"); return 1; } }; const r = o.p + y; let y = 1; return r; });
run("arg order", () => { L(1); outerFn(L(2), y, L(3)); let y = 1; });
run("rhs throws first", () => { y = (() => { throw new Error("rhs"); })(); let y; });
run("const after let ok const assign", () => { const c = 1; try { (c as any) = 2; } catch (e: any) { return e.name; } });
run("getter obj method", () => ({ m() { const r = y; let y = 1; return r; } }).m());
run("class method body", () => new (class { m() { const r = y; let y = 1; return r; } })().m());
run("ctor body", () => new (class { constructor() { y = 1; let y; } })());
run("static block body", () => { class Q { static { y; let y = 1; } } return 1; });
run("direct eval beside", () => { try { y; } catch { L("dead"); } let y = 2; return y; });
run("using early", () => { u; using u = { [Symbol.dispose]() {} }; });
function* gen() { yield 1; const r = y; let y = 2; yield r; }
run("generator", () => [...gen()]);
function* gen2() { y = yield 1; let y = 2; }
run("generator store", () => { const g = gen2(); g.next(); return g.next(3); });
{ try { mb; let mb = 1; } catch (e: any) { console.log("module block", e.message); } }
{ try { mc = 1; const mc = 1; } catch (e: any) { console.log("module block store", e.message); } }
for (let i = 0; i < 2; i++) { try { ml; } catch (e: any) { console.log("module loop", i, e.message); } let ml = i; }
switch (1 as any) { case 1: try { ms; } catch (e: any) { console.log("module switch", e.message); } let ms = 1; }
console.log("leaked globals", ["y", "x", "mc", "C", "mb"].filter((k) => k in globalThis).join() || "none", shadowed);
async function af() { try { await 0; y = await 1; } catch (e: any) { console.log("async store", e.message); } let y; }
async function ag() { try { const r = y; } catch (e: any) { console.log("async read", e.message); } await 0; let y = 1; console.log("async after", y); }
async function ah() { try { [y] = [await 1]; } catch (e: any) { console.log("async pattern", e.message); } let y; }
af().then(ag).then(ah);
