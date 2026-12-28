// The global `Map` replaced where the compiler may not see it: what
// `new Map(..)` builds then behaves as itself, not as a Map.
class Other {
  size = "mine";
  items: any[];
  constructor(items?: any) { this.items = items ? [...items] : []; }
  get(k: any) { return "other " + String(k); }
  set(k: any, v: any) { this.items.push([k, v]); return "set " + v; }
  has() { return "maybe"; }
  forEach(f: any) { f("only", "once"); }
  *[Symbol.iterator]() { yield ["from", "other"]; }
  keys() { return ["k1", "k2"]; }
}
const Real = Map;
const put = (target: any, value: any) => { target.Map = value; };
function use(name: string) {
  const m = new Map<string, number>([["a", 1]]);
  const n = new Map();
  let s = "";
  for (const [k, v] of m) s += `${k}=${v};`;
  for (const k of m.keys()) s += k + ",";
  const inner = () => { let t = ""; for (const [k, v] of n) t += k + v; return t; };
  m.forEach((v, k) => { s += `${k}:${v};`; });
  console.log(name, s, inner(), m.get("a"), m.has("b"), String(m.size), String(n.set("q", 5) === n), [...m].length);
}
use("before");
put(globalThis, Other);
use("other");
put(globalThis, function () { return [["array", 1], ["array", 2]]; });
try { use("array"); } catch (e) { console.log("array", (e as Error).name); }
put(globalThis, function () { return new Set([["set", 1]]); });
try { use("set"); } catch (e) { console.log("set", (e as Error).name); }
put(globalThis, Real);
use("after");
