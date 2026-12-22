// parts of the other kind, `in`, and a descriptor changed before it is defined
class AA { ax = 1; }
class BB { bx = 2; }
class P { get a(): any { return new AA(); } m() { return 1; } set w(v: any) { (this as any)._w = v; } get e(): any { return new AA(); } }
const ds: any = Object.getOwnPropertyDescriptors(P.prototype);
const a = ds.a, m = ds.m, w = ds.w;
console.log(a.value, a.writable, a.set, typeof a.get, "get" in a, "value" in a, "set" in a);
console.log(m.get, m.set, typeof m.value, "get" in m, "value" in m, m.writable, m.enumerable, w.get, typeof w.set);
console.log(ds.zz, "zz" in ds, "a" in ds, Object.keys(a).join(), Object.keys(m).join(), ds.a === ds.a);
class T { own = 1; }
a.enumerable = true; a.get = function () { return new BB(); };
for (const k in ds) { const d = ds[k]; if (d.get === undefined && d.set === undefined) continue; if (k === "e") { d.get = () => new BB(); d.configurable = false; } Object.defineProperty(T.prototype, k, d); }
const t: any = new T(); t.w = 6;
console.log(t.a.bx, t.a.ax, t.e.bx, t._w);
const s: string[] = []; for (const k in t) s.push(k); console.log(s.join());
const dd: any = Object.getOwnPropertyDescriptor(T.prototype, "e"); console.log(dd.configurable, dd.enumerable);
delete ds.a; let n = ""; for (const k in ds) n += k + " "; console.log(n, ds.a);
const md = Object.getOwnPropertyDescriptors(P.prototype) as any; md.m.value = () => 42; md.m.enumerable = false; Object.defineProperty(T.prototype, "m", md.m); console.log(t.m(), new P().m());
md.m.get = () => 1; try { Object.defineProperty({}, "m", md.m); console.log("no throw"); } catch (x: any) { console.log(x instanceof TypeError); }
