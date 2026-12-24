// Object.defineProperties(o, map) defines every own enumerable key of `map`,
// also of a map that is a copy (a spread, a rest object, Object.assign) of
// one whose keys only the run knows.
const lit = {
  get zed() { return 5; },
  get slice() { return () => "got"; },
  length: 9,
};
const show = (name: string, f: () => any) => {
  let r: any;
  try { r = f(); } catch (e: any) { r = e.constructor.name; }
  console.log(name, JSON.stringify(r) ?? "undefined");
};
show("spread", () => { const o: any = {}; Object.defineProperties(o, { ...Object.getOwnPropertyDescriptors(lit) }); return [o.zed, o.slice(1), o.length]; });
show("rest", () => { const o: any = {}; const { length, ...rest } = Object.getOwnPropertyDescriptors(lit); Object.defineProperties(o, rest); return [o.zed, o.slice(1), o.length]; });
show("assign", () => { const o: any = {}; Object.defineProperties(o, Object.assign({}, Object.getOwnPropertyDescriptors(lit))); return [o.zed, o.slice(1), o.length]; });
show("twice", () => { const o: any = {}; const m = { ...{ ...Object.getOwnPropertyDescriptors(lit) } }; Object.defineProperties(o, m); return [o.zed, o.slice(1), o.length]; });
show("create", () => { const o: any = Object.create({ zed: 1 }, { ...Object.getOwnPropertyDescriptors(lit) }); return [o.zed, o.slice(1), o.length]; });
show("array spread", () => { const a: any = [1, 2]; const { length, ...rest } = { ...Object.getOwnPropertyDescriptors(lit) }; Object.defineProperties(a, rest); return [a.zed, a.slice(1), a.length]; });
show("array method", () => { const a: any = [1, 2]; Object.defineProperties(a, { ...Object.getOwnPropertyDescriptors({ slice() { return "own"; }, map: () => "arrow" }) }); return [a.slice(1), a.map((x: any) => x)]; });
show("getter map", () => { const o: any = { k: 1 }; Object.defineProperties(o, { ...{ get k() { return { get() { return "k2"; } }; } } }); return o.k; });
show("computed", () => { const o: any = { k: 1 }; const m: any = {}; m[["k", ""].join("")] = { value: "k3" }; Object.defineProperties(o, { ...m }); return o.k; });
show("numeric", () => { const o: any = {}; const m: any = {}; for (let i = 0; i < 3; i++) m[i] = { get() { return i * 10; } }; Object.defineProperties(o, { ...m }); return [o[0], o[1], o[2]]; });
class T { own = 1; }
show("prototype", () => { const { length, ...rest } = Object.getOwnPropertyDescriptors(lit); Object.defineProperties(T.prototype, rest); const t: any = new T(); return [t.zed, t.slice(1), t.own]; });
show("descriptor", () => { const o: any = {}; const d: any = { ...Object.getOwnPropertyDescriptors({ get: () => "g", enumerable: true }) }; const e: any = {}; for (const k in d) e[k] = d[k].value; Object.defineProperty(o, "p", { ...e }); return [o.p, Object.keys(o)]; });
