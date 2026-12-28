// super() called from an arrow function binds the `this` of the constructor
// around it, and of every arrow function in it, to what the parent returned.
import { Give as Imported } from "./fixtures/super_ctor_effects.ts";
const T = (name: string, f: () => any) => {
  try { console.log(name, ...[].concat(f())); } catch (e: any) { console.log(name, "throws", e?.name); }
};
class Local { constructor(o?: any) { return o; } }
class Plain { base = 1; who() { return "plain"; } get tag() { return this.base; } }

class A1 extends Local { late: any; constructor(o: any) { const f = () => super(o); f(); this.late = 1; } }
class A2 extends Imported { late: any; constructor(o: any) { const f = () => super(o); f(); this.late = 1; } }
class A3 extends Local { constructor(o: any) { const f = () => { super(o); }; f(); } }
class A4 extends Imported { constructor(o: any) { const f = () => { super(o); }; f(); } }
class A5 extends Local { own = 5; constructor(o: any) { const f = () => super(o); f(); } }
class A6 extends Imported { own = 5; constructor(o: any) { const f = () => { super(o); }; f(); } }
for (const [n, C] of Object.entries({ A1, A2, A3, A4, A5, A6 }) as any) {
  T(n + " returned", () => { const o: any = { id: n }; const c = new C(o); return [c === o, JSON.stringify(c)]; });
  T(n + " instance", () => { const c = new C(undefined); return [c instanceof C, JSON.stringify(c)]; });
}
T("direct new", () => { const o: any = {}; return [new A1(o) === o, new A2(o) === o, new A3(o) === o, new A4(o) === o, JSON.stringify(o)]; });

class N1 extends Local { constructor(o: any) { const f = () => { const g = () => super(o); g(); (this as any).inF = 1; }; f(); (this as any).inC = 1; } }
T("nested arrow", () => { const o: any = {}; return [new N1(o) === o, JSON.stringify(o)]; });
class N2 extends Local { read: any; constructor(o: any) { const read = () => this; const f = () => super(o); f(); this.read = read; } }
T("arrow made before", () => { const o: any = {}; new N2(o); return o.read() === o; });
class N3 extends Local { constructor(o: any, after: any) { const f = () => super(o); f(); after.read = () => this; after.same = this === f0(this); } }
const f0 = (x: any) => x;
T("arrow made after", () => { const o: any = {}, a: any = {}; new N3(o, a); return [a.read() === o, a.same]; });

class E1 extends Local { constructor(o: any) { const f = () => super(o); (this as any).x = 1; f(); } }
T("this before", () => new E1({}));
class E2 extends Local { constructor(o: any) { const f = () => super(o); const r = () => (this as any).x; r(); f(); } }
T("arrow this before", () => new E2({}));
class E3 extends Local { constructor(o: any) { const f = () => super(o); } }
T("never called", () => new E3({}));
class E4 extends Local { constructor(o: any) { const f = () => super(o); f(); f(); } }
T("twice", () => new E4({}));
class E5 extends Imported { same: any; error: any; constructor(p: any, q: any) { const f = (v: any) => super(v); f(p); const t = this; let error = "none"; try { f(q); } catch (e: any) { error = e.name; } this.same = this === t; this.error = error; } }
T("twice caught", () => { const p: any = {}, q: any = {}; return [new E5(p, q) === (p as any), JSON.stringify(p), JSON.stringify(q)]; });
let ran = 0;
class E6 extends Local { own = ++ran; constructor(o: any, out: any) { const f = () => super(o); f(); out.f = f; } }
T("after the end", () => { const out: any = {}; const c = new E6(undefined, out); try { out.f(); return "no error"; } catch (e: any) { return [e.name, c.own, ran]; } });
class E7 extends Local { constructor(o: any, out: any) { super(o); out.f = () => super(o); } }
T("after a direct super", () => { const out: any = {}; new E7({}, out); try { out.f(); return "no error"; } catch (e: any) { return e.name; } });
class E8 extends Local { constructor(o: any, out: any) { out.f = () => { super(o); return this; }; return out; } }
T("first super after the end", () => { const out: any = {}, o: any = {}; const c = new E8(o, out); const first = out.f() === o; try { out.f(); return [first, "no error"]; } catch (e: any) { return [c === out, first, e.name]; } });
class E9 extends Local { constructor(o: any) { const f = () => { super(o); super(o); }; f(); } }
T("twice in one arrow", () => new E9({}));

class D1 extends Local { constructor(o: any, f = () => super(o)) { f(); (this as any).late = 1; } }
T("default parameter", () => { const o: any = {}; return [new D1(o) === o, JSON.stringify(o)]; });
class D2 extends Local { constructor(o: any, v = (() => super(o))()) { (this as any).v = v === this; } }
T("called in a default", () => { const o: any = {}; return [new D2(o) === o, JSON.stringify(o)]; });
class F1 extends Local { constructor(o: any, log: any[]) { const f = () => super(o); try { f(); log.push(this === o); } catch { log.push("caught"); } finally { log.push(this === o); } } }
T("try finally", () => { const o: any = {}, log: any[] = []; return [new F1(o, log) === o, log.join()]; });
class F2 extends Local { constructor(o: any) { const f = () => { try { super(o); return; } finally { (this as any).fin = 1; } }; f(); return; } }
T("super in try", () => { const o: any = {}; return [new F2(o) === o, JSON.stringify(o)]; });
class R1 extends Local { constructor(o: any, r: any) { const f = () => super(o); f(); if (r) return r; } }
T("own return", () => { const o: any = {}, r: any = {}; return [new R1(o, r) === r, new R1(o, 0) === o]; });
class S1 extends Local { constructor(...o: any[]) { const f = () => super(...(o as [any])); f(); (this as any).late = 1; } }
class S2 extends Imported { constructor(...o: any[]) { const f = () => { super(...(o as [any])); }; f(); (this as any).late = 1; } }
class S3 extends Local { constructor(...o: any[]) { super(...(o as [any])); (this as any).late = 1; } }
T("spread, no arrow", () => { const o: any = {}; return [new S3(o) === o, JSON.stringify(o)]; });
T("spread", () => { const o: any = {}, p: any = {}; return [new S1(o) === o, new S2(p) === p, JSON.stringify([o, p])]; });

class C1 extends A1 { sub = 1; constructor(o: any) { super(o); (this as any).c = 1; } }
class C2 extends A2 { sub = 1; constructor(o: any) { const f = () => super(o); f(); (this as any).c = 1; } }
class C3 extends A1 { sub = 3; }
class C4 extends C2 { last = 4; }
T("derived of derived", () => [C1, C2, C3, C4].map((C: any) => { const o: any = {}; return (new C(o) === o) + JSON.stringify(o); }));
T("derived instance", () => [C1, C2, C3, C4].map((C: any) => { const c = new C(); return (c instanceof C) + JSON.stringify(c); }));

class P1 extends Plain { #p = 1; constructor() { const f = () => super(); f(); this.#p++; (this as any).seen = [this.#p, this.who(), super.who(), super.tag].join(); } who() { return "own"; } }
T("private and super members", () => (new P1() as any).seen);
class P2 extends Local { #p: any = 7; constructor(o: any) { const f = () => super(o); f(); this.#p = 8; } static read(o: any) { return #p in o && o.#p; } }
T("private on returned", () => { const o: any = {}; new P2(o); return P2.read(o); });
class P3 extends Local { constructor(o: any) { const f = () => super(o); f(); (this as any).own = super.hasOwnProperty("mark"); } }
T("super member receiver", () => { const o: any = { mark: 1 }; new P3(o); return o.own; });
class P4 extends Local { constructor(o: any) { const f = () => super(o); f(); // @ts-ignore
 super.put = 4; } }
T("super member store", () => { const o: any = {}; new P4(o); return o.put; });

class M1 extends Map<any, any> { n = 1; constructor() { const f = () => { super([[1, 2]]); }; f(); this.set(3, 4); } }
class M2 extends Array<any> { n = 1; constructor() { const f = () => { super(1, 2, 3); }; f(); this.push(4); } }
class M3 extends Error { n = 1; constructor() { const f = () => { super("told"); }; f(); this.name = "M3"; } }
class M4 extends Set<any> { constructor() { const f = () => { super([1]); (this as any).k = this.size; }; f(); this.add(2); } }
class M5 extends Promise<any> { k = 1; constructor(x: any) { const f = () => { super(x); }; f(); (this as any).z = 2; } }
class M6 extends Array<any> { constructor(...a: any[]) { const f = () => { super(...a); (this as any).k = this.length; }; f(); this.push(9); } }
class M7 extends Uint8Array { constructor() { const f = () => { super(3); (this as any)[0] = 7; }; f(); this[1] = 8; } }
class M8 extends Map<any, any> { constructor() { const f = () => super([[1, 2]]); f(); this.set(3, 4); } }
T("Map", () => { const m: any = new M1(); return [m.size, m.get(1), m.get(3), m.n, m instanceof M1]; });
T("Map expression", () => { const m: any = new M8(); return [m.size, m.get(1), m.get(3), m instanceof M8]; });
T("Array", () => { const m: any = new M2(); return [m.length, m.join(), m.n, m instanceof M2, Array.isArray(m)]; });
T("Array spread", () => { const m: any = new M6(5, 6); return [m.length, m.join(), m.k]; });
T("Error", () => { const m: any = new M3(); return [m.message, m.name, m.n, m instanceof Error, String(m)]; });
T("Set", () => { const m: any = new M4(); return [m.size, m.k, [...m].join()]; });
T("Uint8Array", () => { const m: any = new M7(); return [m.length, m.join()]; });
class M10 extends Map<any, any> { #p = 1; constructor() { const f = () => { super(); this.#p++; }; f(); this.#p++; } get p() { return this.#p; } }
T("private in a native subclass", () => new M10().p);
class V1 extends Local { constructor(o: any, r: any) { const f = () => super(o); try { return; } finally { if (r) f(); } } }
T("super in finally of a return", () => { const o: any = {}; return new V1(o, 1) === o; });
T("no super in finally of a return", () => new V1({}, 0));
class V2 extends Local { x = 1; constructor(o: any) { const f = () => super(o); if (o) { f(); return; } f(); } }
T("early return", () => { const o: any = {}; return [new V2(o) === o, o.x, new V2(0).x]; });
function local(tag: any) { return class extends Local { constructor(o: any) { const f = () => { super(o); }; f(); (this as any).tag = tag; } read() { return tag; } }; }
T("class of a function", () => { const o: any = {}; const C: any = local("t"); return [new C(o) === o, o.tag, new C().read()]; });
class V3 extends Local { constructor(o: any) { const fs: any[] = []; fs.push(() => super(o)); for (const f of fs) f(); (this as any).n = [1, 2].map((v) => (this === o ? v : -v)).join(); } }
T("called from a list", () => { const o: any = {}; return [new V3(o) === o, o.n]; });
class G1 extends Local { a = { n: 1 }; constructor(n: number) { const f = () => { super({ n, pad: [n, `p${n}`] }); (this as any).b = [n]; }; f(); (this as any).c = `c${n}`; } }
T("many, while allocating", () => { let sum = 0; for (let i = 0; i < 300; i++) { const made: any = new G1(i); sum += made.n + made.b[0] + made.a.n + made.c.length + made.pad[1].length; } return sum; });
// `this` is bound before the field initializers run (ECMA-262 13.3.7.1).
const boom = (): any => { throw new Error("boom"); };
class I1 extends Plain { x: any = boom(); constructor(out: any) { const f = () => { super(); }; try { f(); } catch (e: any) { out.caught = e.message; } out.own = this.base; const read = () => this.base; out.arrow = read(); try { f(); } catch (e: any) { out.again = e.name; } } }
class I2 extends Local { x: any = boom(); constructor(o: any, out: any) { const f = () => super(o); const read = () => this === o; try { super(o); } catch (e: any) { out.caught = e.message; } out.arrow = read(); try { f(); } catch (e: any) { out.again = e.name; } } }
T("throwing field, arrow super", () => { const out: any = {}; new I1(out); return JSON.stringify(out); });
T("throwing field, own super", () => { const o: any = {}, out: any = {}; return [new I2(o, out) === o, JSON.stringify(out)]; });
class B1 extends Map<any, any> { constructor(out: any) { const f = () => { super(); }; f(); out.f = f; } }
T("Map twice", () => { const out: any = {}; new B1(out); try { out.f(); return "no error"; } catch (e: any) { return e.name; } });
class Y1 extends Local { constructor(o: any) { return (async () => { await 0; super(o); (this as any).late = 1; return this; })() as any; } }
class Y2 extends Local { constructor(o: any) { const f = async () => { super(o); await 0; (this as any).later = 1; }; const p = f(); (this as any).now = this === o; (this as any).p = p; } }
class Y3 extends Local { constructor(o: any) { const f = async () => { super(o); }; f(); (this as any).now = 1; } }
(async () => {
  const p: any = new M5((r: any) => r(5));
  T("Promise", () => [p instanceof M5, p.k, p.z]);
  console.log("Promise value", await p);
  const o: any = {}; const y = await (new Y1(o) as any);
  console.log("async arrow, late super", y === o, JSON.stringify(o));
  const q: any = {}; const c: any = new Y2(q); await q.p; delete q.p;
  console.log("async arrow", c === q, JSON.stringify(q));
  const r: any = {}; console.log("async arrow, no await", new Y3(r) === r, JSON.stringify(r));
})().catch((e) => console.log("async throws", e?.name));
