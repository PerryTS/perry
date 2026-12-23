// An exported class or function declaration is a mutable binding (ECMA-262
// 15.7.15, 13.15.2), and an import reads the exporter's binding, not a copy
// (16.2.1.6.3 ResolveExport, 9.1.1.5.1 GetBindingValue). So a module that
// assigns its own exported declaration changes what every importer reads:
// through `export class` / `export function`, `export { X as Y }`, re-export
// chains, `export *`, the namespace, a named default declaration and
// `export { X as default }`. `export default <expr>` exports a copy.
import { Ev, Ot, fn, lt, swap, peek } from "./fixtures/live_declaration_exports/decl.ts";
import * as decl from "./fixtures/live_declaration_exports/decl.ts";
import { Base, Mid, Top, Ot as NOt, func, swap as nswap } from "./fixtures/live_declaration_exports/top.ts";
import * as top from "./fixtures/live_declaration_exports/top.ts";
import D1, { swap as s1 } from "./fixtures/live_declaration_exports/d1.ts";
import D2, { swap as s2, cur as c2 } from "./fixtures/live_declaration_exports/d2.ts";
import d3, { swap as s3 } from "./fixtures/live_declaration_exports/d3.ts";
import d4, { v as v4, swap as s4 } from "./fixtures/live_declaration_exports/d4.ts";
import D5, { swap as s5 } from "./fixtures/live_declaration_exports/d5.ts";
import * as n1 from "./fixtures/live_declaration_exports/d1.ts";
import * as n2 from "./fixtures/live_declaration_exports/d2.ts";
import * as n3 from "./fixtures/live_declaration_exports/d3.ts";
import { again } from "./fixtures/live_declaration_exports/d3_mid.ts";
import { A, seeB, both as bothA } from "./fixtures/live_declaration_exports/cyc_a.ts";
import { B, seeA, both as bothB } from "./fixtures/live_declaration_exports/cyc_b.ts";
import { Ev as TEv, Ot as TOt, fn as tfn, first, made } from "./fixtures/live_declaration_exports/toplevel.ts";
import { mk, sub } from "./fixtures/live_declaration_exports/typed_user.ts";
import { swap as tswap } from "./fixtures/live_declaration_exports/typed.ts";
import { run } from "./fixtures/live_declaration_exports/heritage_user.ts";

const any = (v: unknown): any => v;

// export class / export function / export let, written later by a function.
const show = (t: string) =>
  console.log("decl", t, new Ev().who(), any(Ev) === Ot, fn(), lt, new decl.Ev().who(), decl.fn(), decl.lt, peek(), typeof Ev, Ev.name);
show("before");
const o1 = new Ev();
swap();
show("after");
class Kid extends Ev {}
const k = new Kid();
console.log("decl kid", k.who(), Object.getPrototypeOf(Kid) === Ot, k instanceof Ot, k instanceof Ev, o1 instanceof Ev, o1.who());

// export { X as Y }, a re-export chain and export *.
const shown = (t: string) =>
  console.log("named", t, new Base().who(), new Mid().who(), new Top().who(), func(), new top.Base().who(), new top.Top().who(), top.func(), any(Base) === NOt, Mid === Top);
shown("before");
nswap();
shown("after");
class TopKid extends Top {}
console.log("named kid", new TopKid().who(), Object.getPrototypeOf(TopKid) === NOt);

// Default exports.
const showd = (t: string) =>
  console.log("default", t, new D1().who(), new D2().who(), c2(), d3(), n3.default(), again(), d4, v4, new D5().who(), new n1.default().who(), new n2.default().who());
showd("before");
s1(); s2(); s3(); s4(); s5();
showd("after");
class K1 extends D1 {}
class K2 extends D2 {}
class K5 extends D5 {}
console.log("default kid", new K1().who(), new K2().who(), new K5().who());

// An import cycle.
console.log("cycle", new A().who(), new B().who(), seeA(), seeB());
console.log("cycle", bothA(), bothB());
console.log("cycle", new A().who(), new B().who(), seeA(), seeB());

// Written while the module evaluates; the class's own methods still name the
// class through its inner binding (15.7.14).
console.log("toplevel", new TEv().who(), any(TEv) === TOt, first.who(), first.self() === TEv, first.self().name, first instanceof TEv, made(), tfn(), tfn.length);

// Two modules away, typed.
console.log("typed", mk(), sub());
tswap();
console.log("typed", mk(), sub());

// A heritage that names the import is evaluated when the class is defined.
console.log("heritage", run());
