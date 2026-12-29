// A field keyed by a symbol: own-key order, descriptors, removal and every way
// to copy or list an instance, for the class of another module and its subclasses.
import { Mid, Two, Kid, KidSame, Thrower, Early, SetTag, Child, Shad, OwnShadow, Frozen, Loc, RegF, Undef, StrC, Unknown } from "./fixtures/symbol_field_classes.ts";
const ds = (d: any) => d && Reflect.ownKeys(d).map((k) => String(k) + "=" + (typeof d[k] === "function" ? "fn" : String(d[k]))).join(" ");
const show = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, "threw", e.constructor.name, e.message); } };
const T = Symbol.toStringTag;
for (const [n, C] of Object.entries({ Mid, Two, Kid, KidSame, Child, Shad, OwnShadow, Frozen, Loc, RegF, Undef, StrC }) as [string, any][]) {
  const o = new C();
  show(n + " own", () => Reflect.ownKeys(o));
  show(n + " keys", () => Object.keys(o).join());
  show(n + " names", () => Object.getOwnPropertyNames(o).join());
  show(n + " syms", () => Object.getOwnPropertySymbols(o));
  show(n + " in", () => { const r = []; for (const k in o) r.push(k); return r.join(); });
  show(n + " json", () => JSON.stringify(o));
  show(n + " spread", () => Reflect.ownKeys({ ...o }));
  show(n + " assign", () => Reflect.ownKeys(Object.assign({ z: 1 }, o)));
  show(n + " str", () => Object.prototype.toString.call(o));
  show(n + " desc", () => { const d: any = Object.getOwnPropertyDescriptors(o); return Reflect.ownKeys(d).map((k) => String(k) + ": " + ds(d[k])).join("; "); });
  show(n + " entries", () => Object.entries(o));
  show(n + " log", () => o);
  show(n + " clone", () => { try { return Object.keys(structuredClone(o)); } catch (e: any) { return e.name; } });
  show(n + " a.b", () => { o.a += 1; o.b += o.a; o.b++; return [o.a, o.b, "b" in o, T in o, Object.hasOwn(o, T)]; });
  if (n !== "Frozen") show(n + " del", () => { const r = [delete o[T], T in o, o[T]]; o.late = 1; o[T] = "again"; return [r, Reflect.ownKeys(o), o[T], o.b]; });
  if (n !== "Frozen") show(n + " delb", () => { delete o.b; o.b = "nb"; return [Reflect.ownKeys(o), o.b, o[T]]; });
  const q = new C();
  show(n + " write", () => { q[T] = "W"; q[Symbol.iterator] = 5; return [Reflect.ownKeys(q), q[T], Object.prototype.toString.call(q)]; });
  const z = new C(); Object.freeze(z);
  show(n + " frozen", () => { "use strict"; const r: any[] = []; for (const k of ["a", "b", T, "n"]) { try { z[k as any] = 9; r.push("set"); } catch (e: any) { r.push(e.message); } } r.push(z.a, z.b, z[T], Object.isFrozen(z)); return r; });
  const d = new C();
  show(n + " define", () => { Object.defineProperty(d, T, { enumerable: false, writable: false }); let m = ""; try { d[T] = 1; } catch (e: any) { m = e.message; } return [m, ds(Object.getOwnPropertyDescriptor(d, T)), Reflect.ownKeys(d), d.b, { ...d }]; });
  const g = new C();
  show(n + " getter", () => { Object.defineProperty(g, T, { get() { return "G" + this.b; } }); return [g[T], String(Object.prototype.toString.call(g)), g.b, Reflect.ownKeys(g)]; });
}
const seen: any = {};
show("thrower", () => { try { new Thrower(seen); } catch (e: any) { const t = seen.self = (globalThis as any).__t; return [e.message, Reflect.ownKeys(t), "b" in t, t.b, t[T], Object.keys(t), JSON.stringify(t)]; } });
show("thrower late", () => { const t = seen.self; t.b = 5; t.x = 6; return [Reflect.ownKeys(t), t]; });
show("early", () => new Early().log);
show("settag", () => { const c: any = new Child(); return [Object.hasOwn(c, T), c[T], SetTag.calls]; });
show("proxy", () => { const log: any[] = []; class R { constructor() { return new Proxy({}, { defineProperty(t, k, d) { log.push(k, d.value); return Reflect.defineProperty(t, k, d); } }); } } class Q extends (R as any) { a = 1; [T] = "p"; b = 2; } const o = new Q(); return [log, Reflect.ownKeys(o)]; });
show("sealed ret", () => { class R { constructor() { return Object.preventExtensions({ a: 1 }); } } class Q extends (R as any) { a = 1; [T] = "p"; b = 2; } try { return new Q(); } catch (e: any) { return e.name; } });
show("unknown", () => [Reflect.ownKeys(new Unknown())]);
show("proto", () => { const p: any = new Mid(); const c = Object.create(p); c.b = 7; c[T] = "C"; return [Reflect.ownKeys(c), c.a, p.b, p[T], Object.prototype.toString.call(Object.create(p))]; });
const many = []; for (let i = 0; i < 3000; i++) { const m: any = new Mid(); m.b = { i }; m[T] = "s" + i; many.push(m); }
show("gc", () => { let t = 0; for (let i = 0; i < 3000; i++) { if (many[i][T] !== "s" + i) return i; t += many[i].b.i; } return t; });
show("reflect", () => { const o: any = Reflect.construct(Mid, [], Kid); return [Reflect.ownKeys(o), o instanceof Kid, o.b]; });
function rd(o: any) { return o.a + ":" + o.b + ":" + String(o[T]); }
show("poly", () => [new Mid(), new Kid(), { a: 1, b: 2 }, { b: 1, a: 2 }, new StrC(), new Two()].map(rd).join(" "));
