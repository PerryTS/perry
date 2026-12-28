// super(...) to a constructor of another module is a Construct: new.target, an
// object it returns, classes in between, and arguments that survive a collection.
import { NT, NT0, Ret, Give, other, RestDef, ArgsRest, NoCtorBase, Fwd, Many, Err2, Err3, Err4, ErrPlain, Mp } from "./fixtures/super_ctor_effects.ts";
import { ImplicitMid, ImplicitNT, ExplicitMid, FwdMid } from "./fixtures/super_ctor_middle.ts";
const log = (n: string, ...v: any[]) => console.log(n, ...v.map((x) => JSON.stringify(x) ?? "undefined"));
const T = (n: string, f: () => any[]) => { try { log(n, ...f()); } catch (e: any) { console.log(n, "throws", e?.name, String(e?.message).slice(0, 60)); } };
class a1 extends NT { constructor() { super(1, 2); } }
class a2 extends NT0 { constructor() { super("!"); } }
class a3 extends Ret { w = 2; constructor() { super(1); (this as any).z = 3; } }
class a4 extends Ret { w = 2; constructor() { super(); (this as any).z = 3; } }
class a5 extends RestDef { constructor() { super(undefined, 1); } }
class a6 extends RestDef { constructor() { super(); } }
class a7 extends ArgsRest { constructor() { super(1, 2, 3); } }
class a8 extends NoCtorBase { constructor() { super(1, 2, 3); } }
class a9 extends Fwd { constructor() { super(1, 2, 3); } }
class b1 extends Many { constructor() { super(1, 2); } }
class b2 extends Many { constructor() { super(1, 2, undefined, 4, 5); } }
class b3 extends Err2 { constructor() { super("msg", 1, 2); } }
class b4 extends Mp { constructor() { super(["a", 1], ["b", 2]); } }
class b5 extends ImplicitMid { constructor() { super(1, 2, 3); } }
class b6 extends ImplicitNT { constructor() { super(1, 2, 3); } }
class b7 extends ExplicitMid { constructor() { super(); } }
class b8 extends FwdMid { constructor() { super(1, 2, 3); } }
class b9 extends RestDef { }
class c1 extends b9 { constructor() { super(1, 2, 3); } }
class c2 extends RestDef { constructor() { let o: any = []; for (let i = 0; i < 3; i++) o.push({ i }); super(o[0], o[1], { deep: o }); } }
T("newtarget rest", () => [new a1().t]);
T("newtarget", () => [new a2().t]);
T("return object", () => [new a3(), other, new a3() === other]);
T("return this", () => [new a4(), new a4() instanceof Ret]);
T("default+rest", () => [new a5(), new a6()]);
T("arguments+rest", () => [new a7().n]);
T("noctor base", () => [new a8(), new a9()]);
T("many", () => [new b1().r, new b2().r]);
T("error", () => { const e = new b3(); return [e.message, e.extra, e instanceof Error, e.name]; });
T("map", () => { const m = new b4(); return [m.size, m.cnt, m.get("b")]; });
T("mid implicit", () => [new b5(), new b6().t]);
T("mid explicit", () => [new b7(), new b8()]);
T("local implicit", () => [new c1(), new b9(1, 2)]);
T("reflect", () => [Reflect.construct(b9, [1, 2, 3]), Reflect.construct(ImplicitMid, [4, 5]), Reflect.construct(a1, [], b9 as any).t]);
T("objects", () => [new c2()]);
let kept: any[] = []; for (let i = 0; i < 30000; i++) { const o = new c2(); if (i % 3000 === 0) kept.push(o); } T("gc", () => [kept.map((o) => o.r[1].deep.length + o.a.i + o.r[0].i)]);
class d1 extends Ret { w = 2; }
class d2 extends d1 { v2 = 4; }
class d3 extends d1 { constructor() { super(1); (this as any).late = 5; } }
T("implicit return object", () => [new d1(1) === other, new d1() instanceof d1, new d2(1) === other, new d3() === other, other]);
class e1 extends Err3 { constructor() { super("X", "why"); } }
class e2 extends Err4 { own = 2; constructor() { super("Y", "how"); } }
class e3 extends ErrPlain { constructor() { super("plain"); } }
class e4 extends e1 {}
T("error parents", () => [new e1(), new e2(), new e3(), new e4()].map((e: any) => [e.message, e.code, e.name, e.more, e.own, e instanceof Error, typeof e.stack, Object.keys(e).join()]));
class f1 extends Give { late: any; constructor(o: any) { const f = () => super(o); f(); this.late = 1; } }
// The call must not throw. That the returned object also becomes `this` of the
// constructor around the arrow function is a separate fault, for local parents too.
T("returned object, arrow super does not throw", () => [typeof new f1({ id: "o" })]);
class f2 extends Give { same: any; error: any; constructor(p: any, q: any) { super(p); const bound = this; let error = "none"; try { super(q); } catch (e: any) { error = e.name; } this.same = this === bound; this.error = error; } }
T("second super", () => { const p: any = { id: "p" }, q: any = { id: "q" }; const made: any = new f2(p, q); return [made === p, p.same, p.error, q]; });
