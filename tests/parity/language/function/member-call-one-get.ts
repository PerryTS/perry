// ECMA-262 13.3.6.1/13.3.6.2: a member call reads its member ONCE, then the arguments, then IsCallable; the TypeError names the callee.
const out: string[] = [];
const t = (n: string, f: any) => { let r; try { r = "= " + String(f()); } catch (e) { r = String(e); } console.log(n, "[" + out.splice(0).join() + "]", r); };
const arg = (): any => { out.push("arg"); return 1; };
const values: any[] = [undefined, null, 5, "s", true, {}, [1], Symbol.iterator, 7n];
const names = ["undefined", "null", "number", "string", "boolean", "object", "array", "symbol", "bigint"];
values.forEach((v, i) => {
  const n = names[i];
  const own: any = { z: v }; t("own data " + n, () => own.z(1)); t("own data arg " + n, () => own.z(arg()));
  const acc: any = { get z() { out.push("get"); return v; } };
  t("own getter " + n, () => acc.z(1)); t("own getter arg " + n, () => acc.z(arg())); t("own getter 0 " + n, () => acc.z());
  const inh: any = Object.create(acc); t("inherited getter " + n, () => inh.z(1));
  const inhd: any = Object.create(own); t("inherited data " + n, () => inhd.z(1));
  const nul: any = Object.create(null, { z: { get() { out.push("get"); return v; } } }); t("null proto getter " + n, () => nul.z(1));
  const nuld: any = Object.create(null); nuld.z = v; t("null proto data " + n, () => nuld.z(1));
  class K { get z(): any { out.push("get"); return v; } } const k: any = new K(); t("class getter " + n, () => k.z(1)); t("class getter arg " + n, () => k.z(arg()));
  class S { static get z(): any { out.push("get"); return v; } } const s: any = S; t("static getter " + n, () => s.z(1));
  class F { z: any = v; } const f: any = new F(); t("class field " + n, () => f.z(1));
  const p: any = new Proxy({}, { get(_t, key) { out.push("trap " + String(key)); return v; } }); t("proxy " + n, () => p.z(1)); t("proxy arg " + n, () => p.z(arg()));
  const ip: any = Object.create(p); t("proxy on chain " + n, () => ip.z(1));
  const a: any = [1]; Object.setPrototypeOf(a, acc); t("array relinked " + n, () => a.z(1));
  const w: any = new WeakMap(); Object.setPrototypeOf(w, acc); t("weakmap relinked " + n, () => w.z(1));
  const m: any = new Map(); Object.setPrototypeOf(m, acc); t("map relinked " + n, () => m.z(1));
  const d: any = new Date(0); Object.setPrototypeOf(d, acc); t("date relinked " + n, () => d.z(1));
  const u: any = new Uint8Array(1); Object.setPrototypeOf(u, acc); t("typed array relinked " + n, () => u.z(1));
  const e: any = new Error("x"); Object.setPrototypeOf(e, acc); t("error relinked " + n, () => e.z(1));
  const g: any = function () {}; Object.setPrototypeOf(g, acc); t("function relinked " + n, () => g.z(1));
  const r: any = /x/; Object.setPrototypeOf(r, acc); t("regexp relinked " + n, () => r.z(1));
  const pr: any = Promise.resolve(1); Object.setPrototypeOf(pr, acc); t("promise relinked " + n, () => pr.z(1));
  const b: any = Buffer.from("a"); Object.setPrototypeOf(b, acc); t("buffer relinked " + n, () => b.z(1));
  t("optional member " + n, () => own.z?.(1)); t("optional getter " + n, () => acc.z?.(1)); t("optional getter arg " + n, () => acc.z?.(arg()));
  t("optional receiver " + n, () => acc?.z(1));
  const key: any = "z"; t("computed " + n, () => acc[key](1));
  t("spread " + n, () => acc.z(...[1, 2]));
});
class Good { v = 3; get z(): any { out.push("get"); return function (this: any, x: any) { return this.v + x; }; } }
const good: any = new Good(); t("good class getter", () => good.z(1)); t("good class getter arg", () => good.z(arg()));
const lit: any = { v: 4, get z() { out.push("get"); return function (this: any, x: any) { return this.v + x; }; } }; t("good literal getter", () => lit.z(1));
const gp: any = new Proxy({ v: 5 } as any, { get(tt, key) { out.push("trap " + String(key)); return key === "z" ? function (this: any, x: any) { return x + 1; } : (tt as any)[key]; } }); t("good proxy", () => gp.z(1));
t("good optional", () => lit.z?.(2));
class Up { get z(): any { out.push("up"); return undefined; } } class Down extends Up {} const down: any = new Down(); t("class chain", () => down.z(1));
const thrower: any = { get z() { out.push("get"); throw new RangeError("mine"); } }; t("getter throws", () => thrower.z(1)); t("getter throws arg", () => thrower.z(arg()));
const setOnly: any = { set z(_v: any) { out.push("set"); } }; t("setter only", () => setOnly.z(1));
const ob: any = {}; t("absent", () => ob.z(1)); t("absent nested", () => ({ q: ob } as any).q.z(1));
for (const [n, v] of [["number", 5], ["string", "s"], ["boolean", true], ["symbol", Symbol.iterator], ["bigint", 7n]] as any[]) t("primitive absent " + n, () => v.z(1));
for (const nm of ["forEach", "push", "get", "has", "toString", "then", "next", "map", "sort", "getTime", "toJSON", "valueOf", "hasOwnProperty", "constructor"]) {
  const c: any = {}; Object.defineProperty(c, nm, { get() { out.push("get"); return undefined; } }); const kk: any = nm;
  t("name computed " + nm, () => c[kk](1));
}
const nx: any = { get next() { out.push("get"); return undefined; } }; t("next", () => nx.next()); const gt: any = { get get() { out.push("get"); return undefined; } }; t("get", () => gt.get(1));
const ps: any = { get push() { out.push("get"); return undefined; } }; t("push", () => ps.push(1)); const fe: any = { get forEach() { out.push("get"); return undefined; } }; t("forEach", () => fe.forEach(1));
const ts: any = { get toString() { out.push("get"); return undefined; } }; t("toString", () => ts.toString());
class Ts { get toString(): any { out.push("get"); return undefined; } } const tsi: any = new Ts(); t("class toString", () => tsi.toString());
const pp: any = new Proxy([1, 2] as any, { get(tt, key) { out.push("trap " + String(key)); return key === "push" || key === "map" || key === "join" ? undefined : (tt as any)[key]; } }); t("proxy push", () => pp.push(1)); t("proxy map", () => pp.map(1)); t("proxy join", () => pp.join());
class Arr extends Array { get map(): any { out.push("get"); return undefined; } } const ar: any = new Arr(); t("array subclass map", () => ar.map(1));
// `size` is an accessor of the collection prototypes, never a method: the call throws.
const mp: any = new Map([[1, 2]]); t("map size", () => mp.size(1)); t("map size 0", () => mp.size()); t("map size read", () => mp.size); const st: any = new Set([1]); t("set size", () => st.size(1)); t("set size 0", () => st.size());
class SubMap extends Map {} const sm: any = new SubMap([[1, 2], [3, 4]]); t("map subclass size", () => sm.size(1)); t("map subclass size read", () => sm.size);
class SizeMap extends (Map as any) { size(x: any) { return x + 10; } } const zm: any = new SizeMap(); t("map subclass own size", () => zm.size(1));
