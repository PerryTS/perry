import { EventEmitter } from "node:events";
import { Fault, List, Plain, Table, Written, ks } from "./fixtures/native-parents.ts";

// The order of fields-follow-a-written-super.ts where the class is a value, is
// imported, or extends an expression.
const t = (label: string, f: () => any) => {
  try { console.log(label, String(f())); } catch (e: any) { console.log(label, "THROW", e.name, e.message); }
};
class A extends EventEmitter { n = 1; o = [this.n, this.constructor.name]; k = ks(this); }
class B extends A { b = this.o.length; }
class C extends B { constructor() { super(); this.on("z", () => {}); } c = this.b; }
class D extends C { d = this.k.length; }
class S extends B { constructor(...a: any[]) { super(...(a as [])); } s = ks(this); }
const all: any[] = [A, B, C, D, S];
for (const K of all) t(K.name, () => { const o = new K(); return [ks(o), o.o, o.k, o.b, o.c, o.d, o.s].join(" | "); });
t("Reflect.construct", () => { const o: any = Reflect.construct(C, []); return [ks(o), o.o, o.k]; });
t("another new.target", () => { const o: any = Reflect.construct(C, [], S); return [ks(o), o.o, o.k, o instanceof S]; });

const mix = <T extends new (...a: any[]) => any>(X: T) => class extends X { mx = ks(this); my = [this.mx.length]; };
class M1 extends mix(EventEmitter) { m1 = this.my.length; constructor() { super(); } }
class M2 extends mix(A) { constructor() { super(); } m2 = this.n; }
class M3 extends mix(M1) { m3 = 1; }
t("a mixin of the emitter", () => { const o = new M1(); return [ks(o), o.mx]; });
t("a mixin of a subclass", () => { const o: any = new M2(); return [ks(o), o.mx, o.k]; });
t("a mixin of a mixin", () => { const o: any = new M3(); return [ks(o), o.mx]; });

class I1 extends Plain { constructor() { super(); } i = this.n; }
class I2 extends Plain { i = this.o.q; }
class I3 extends I2 { constructor() { super(); } j = this.i; }
class I4 extends Written { constructor() { super(); } j = ks(this); }
t("imported", () => { const o = new Plain(); return [ks(o), o.k, o.h]; });
t("imported, written", () => { const o: any = new Written(); return [ks(o), o.k, o.p, o.body]; });
t("below an import", () => { const o = new I1(); return [ks(o), o.k, o.i]; });
t("two below an import", () => { const o = new I3(); return [ks(o), o.k, o.i, o.j]; });
t("below a written import", () => { const o = new I4(); return [ks(o), o.k, o.p, o.j]; });
class T1 extends Table { constructor(x: any) { super(x); } j = this.n; }
class L1 extends List { constructor(x: any) { super(x); } j = this.n; }
class F1 extends Fault { constructor(x: any) { super(x); } j = this.n; }
t("Map", () => { const o = new T1([[1, 1]]); return [o.n, o.j]; });
t("Array", () => { const o = new L1(3); return [o.n, o.j, o.length]; });
t("Error", () => { const o = new F1("m"); return [o.n, o.j, ks(o)]; });
