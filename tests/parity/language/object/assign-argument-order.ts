// Every argument of Object.assign is evaluated before the first copy.
const k = "a";
{ const o: any = { a: 1 }; Object.assign(o, { a: 7 }, { [k]: o[k] }); console.log(o); }
{ const o: any = {}; Object.assign(o, { a: 7 }, { [k]: o[k] }); console.log(o); }
{ const o: any = { a: 1 }; Object.assign(o, { a: 7 }, { a: o.a }); console.log(o); }
{ const o: any = { a: 1 }; Object.assign(o, { a: 7, b: 2 }, { c: o.a, b: o.b }); console.log(o); }
{ const o: any = { a: 1 }; Object.assign(o, { b: (o.a = 5) }, { c: o.a }, (o.a = 9, { d: o.b })); console.log(o); }
{ const o: any = { a: 1 }; const s: any = { a: 2 }; Object.assign(o, s, { b: (s.a = 3) }); console.log(o); }
{ const o: any = { a: 1 }; const s: any = { a: 2 }; Object.assign(o, { x: s.a }, s, { b: (s.a = 3), y: s.a }); console.log(o); }
{ let o: any = { a: 1 }; const p = o; const r = Object.assign(o, { b: (o = { z: 1 }, 2) }, { c: o.z }); console.log(o, p, r === p); }
{ const o: any = { a: 1 }; const f = () => ({ q: o.a }); Object.assign(o, { a: 7 }, f(), { w: o.a + 1 }); console.log(o); }
{ const o: any = { a: 1 }; try { Object.assign(o, { a: 7 }, { get b(): any { return o.a; } }, { c: (() => { throw new Error("x"); })() }); } catch (e: any) { console.log(e.message); } console.log(o); }
{ const o: any = { a: 1 }; Object.assign(o, { a: 7 }, { get b() { return o.a; } }); console.log(o.b); }
{ const log: string[] = []; const t: any = { set a(v: any) { log.push("set a " + v); }, set b(v: any) { log.push("set b " + v); } }; const e = (v: any) => (log.push("eval " + v), v); Object.assign(t, { a: e(1) }, { b: e(2) }, { [e("a")]: e(3) }); console.log(log.join("|")); }
{ const o: any = { a: 1 }; Object.assign(o, { a: 7 }, { ...o }, { z: o.a }); console.log(o); }
{ const o: any = { a: 1 }; Object.assign(o, { a: 7 }, { ...o, z: 1 }); console.log(o); }
{ const o: any = { a: 1 }; Object.assign(o, { a: 7 }, null, { [k + "x"]: o[k], [k]: o.a }); console.log(o); }
{ const o: any = Object.assign({}, { a: 1 }, { b: 2 }, { a: 3 }); console.log(o); }
{ const o: any = { a: 1 }; const e = (n: string) => { console.log("e", n); return n; }; Object.assign(o, { a: 7 }, ...[{ b: o.a }], { [e("c")]: o.a }); console.log(o); }
class T { a = 1; go() { Object.assign(this, { a: 7 }, { b: this.a }); return JSON.stringify(this); } } console.log(new T().go());
try { Object.assign(null as any, { a: console.log("evaluated") }); } catch (e: any) { console.log(e.constructor.name, e.message); }
{ const o = { ...{ a: 1 }, b: 2 } as any; const p = { ...o, a: 5, ...{ c: o.a } }; console.log(p); }
{ const o: any = { a: 1 }; console.log(Object.assign(Object.assign(o, { a: 2 }), { b: o.a }, { c: o.b })); }
