// Object.fromEntries, groupBy and other consumers read the iterator a Map or Set has now.
const t = (l: string, f: () => any) => { try { console.log(l, f()); } catch (e: any) { console.log(l, e.constructor.name); } };
const own: any = new Map<any, any>([["a", 1]]); own[Symbol.iterator] = function* () { yield ["own", 9]; };
const oset: any = new Set<any>([["a", 1]]); oset[Symbol.iterator] = function* () { yield ["oset", 9]; };
const oarr: any = [["a", 1]]; oarr[Symbol.iterator] = function* () { yield ["oarr", 9]; };
const nm: any = new Map<any, any>([["a", 1]]); Object.setPrototypeOf(nm, null); const ns: any = new Set<any>([["a", 1]]); Object.setPrototypeOf(ns, null);
const bad: any = new Map<any, any>([["a", 1]]); bad[Symbol.iterator] = 5; const und: any = new Set<any>([["a", 1]]); und[Symbol.iterator] = undefined;
class SM extends Map<any, any> { *[Symbol.iterator](): any { yield ["sub", 3]; } }
for (const [n, v] of [["own", own], ["oset", oset], ["oarr", oarr], ["nullmap", nm], ["nullset", ns], ["bad", bad], ["undef", und], ["sub", new SM([["a", 1]])], ["plain", new Map([["a", 1]])], ["pset", new Set([["a", 1]])]] as [string, any][]) {
  t(n + " fromEntries", () => Object.fromEntries(v)); t(n + " groupBy", () => JSON.stringify(Object.groupBy(v, (x: any) => String(x[0]))));
  t(n + " Map.groupBy", () => [...Map.groupBy(v, (x: any) => String(x[0])).entries()].join("/")); t(n + " spread", () => [...v].join("/")); t(n + " from", () => Array.from(v).join("/"));
  t(n + " new Map", () => new Map(v).size + "" + [...new Map(v).keys()]); t(n + " new Set", () => [...new Set(v)].join("/")); t(n + " forof", () => { let r = ""; for (const x of v) r += x; return r; });
  t(n + " destr", () => { const [x] = v; return String(x); }); t(n + " max", () => Math.max(...v)); t(n+" WeakSet", () => { new WeakSet(v); return "ok"; }); t(n+" u8", () => new Uint8Array(v).length);
  t(n + " yield*", () => { function* g(): any { yield* v; } return [...g()].join("/"); }); t(n + " args", () => ((...a: any[]) => a.join("/"))(...v)); 
}
t("grown by the callback", () => { const m = new Set([1]); return JSON.stringify(Object.groupBy(m, (x) => { if (x < 3) m.add(x + 1); return "k"; })); });
t("closed by a throw", () => { let closed = 0; const it: any = { [Symbol.iterator]: () => ({ next: () => ({ value: 1, done: false }), return() { closed++; return {}; } }) };
  try { Object.groupBy(it, () => { throw new Error("x"); }); } catch (e: any) { return [closed, e.message].join(); } });
