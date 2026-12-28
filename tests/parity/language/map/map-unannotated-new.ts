// A variable or field initialised with `new Map(..)` and no annotation is
// walked and read as a Map. Types are erased, so whatever it holds later must
// still behave as itself.
const out: string[] = [];
const say = (name: string, ...v: unknown[]) => out.push(name + " " + v.map((x) => String(x)).join(" "));
const walk = (name: string, m: any) => {
  let s = "";
  for (const [k, v] of m) s += `${String(k)}=${String(v)};`;
  say(name, s);
};

const plain = new Map([["a", 1], ["b", 2]]);
const typed = new Map<string, number>();
typed.set("x", 1).set("y", 2).set("z", 3);
function outer() {
  let s = "";
  for (const [k, v] of plain) s += k + v;
  for (const [, v] of typed) s += v;
  for (const e of typed) s += e.length + e[0];
  for (const k of plain.keys()) s += k;
  for (const v of plain.values()) s += v;
  for (const [k, v] of plain.entries()) s += k + v;
  return s;
}
say("outer", outer(), (() => { let n = 0; for (const [, v] of typed) n += v; return n; })());

// changes during the walk
const live = new Map<number, number>([[0, 0]]);
const change = () => {
  let s = "";
  for (const [k, v] of live) {
    s += `${k}:${v},`;
    if (k < 5) live.set(k + 1, v + 10);
    if (k === 2) { live.delete(0); live.delete(3); }
    if (k === 4) live.delete(4);
  }
  return s;
};
say("live", change(), live.size, [...live.keys()].join());
const cleared = new Map([[1, 1], [2, 2], [3, 3]]);
const clear = () => { let s = 0; for (const [k] of cleared) { s += k; if (s === 1) { cleared.clear(); cleared.set(9, 9); } } return s; };
say("clear", clear());

// the same variable holds something else later
let v = new Map();
const readAll = (name: string) => {
  let s = "";
  try { for (const e of v) s += String(e) + "|"; } catch (e) { s += (e as Error).name; }
  let g = "";
  try { g = String((v as any).get("a")); } catch (e) { g = (e as Error).name; }
  let h = "";
  try { h = String((v as any).has("a")); } catch (e) { h = (e as Error).name; }
  say(name, s, g, h, (v as any)?.size);
};
v.set("a", 1);
readAll("map");
const others: [string, any][] = [
  ["array", [1, 2, 3]], ["string", "héy"], ["set", new Set(["a", 2])], ["weakmap", new WeakMap()], ["null", null], ["undefined", undefined],
  ["number", 5], ["object", { get: (k: string) => k + "!", has: () => 7, size: "s" }],
  ["iterable", { *[Symbol.iterator]() { yield 1; yield [2, 3]; } }],
  ["generator", (function* () { yield "g"; })()],
  ["typed", new Uint8Array([7, 8])],
  ["class", new (class { size = 3; get(k: string) { return "own " + k; } has() { return "maybe"; } *[Symbol.iterator]() { yield "c"; } })()],
  ["submap", new (class extends Map { get(k: any) { return "sub " + super.get(k); } })([["a", 5]])],
  ["proxy", new Proxy({ size: 1 } as any, { get: (t, k) => (k === "size" ? 42 : undefined) })],
];
for (const [name, value] of others) { v = value; readAll(name); }

class Holder {
  m = new Map<string, number>([["f", 1]]);
  static s = new Map([["st", 2]]);
  sum() { let s = ""; for (const [k, v] of this.m) s += k + v; for (const [k] of Holder.s) s += k; return s; }
}
const holder = new Holder();
say("field", holder.sum());
(holder as any).m = [["array", "pair"]];
say("field array", holder.sum());
(holder as any).m = new Set([["set", "pair"]]);
say("field set", holder.sum());

// an own iterator on the Map itself
const own = new Map([[1, 1]]);
(own as any)[Symbol.iterator] = function* () { yield ["own", "iterator"]; };
walk("own", own);
const ownDirect = () => { let s = ""; for (const [k, v] of own) s += `${k}${v}`; return s; };
say("own direct", ownDirect());

// other results of a `new Map` in one expression
const chained = new Map().set("k", [1, 2]).set("l", [3]);
say("chained", (() => { let n = 0; for (const [, l] of chained) n += l.length; return n; })());
const choose = (n: number) => { const m = n ? new Map([[n, n]]) : null; let s = 0; if (m) for (const [k] of m) s += k; return s; };
say("choose", choose(0), choose(4));
{
  class Map { get(k: string) { return "mine " + k; } *[Symbol.iterator]() { yield ["my", "map"]; } }
  const m = new Map();
  say("shadowed", m.get("q"), [...m].join());
  for (const [a, b] of m) say("shadowed walk", a, b);
}
// values keep their kind
const kinds = new Map<unknown, unknown>([[NaN, -0], [0, "zero"], [1n, 1n], [undefined, null], [{}, []], [true, Symbol("s").description]]);
const kindWalk = () => { let s = ""; for (const [k, v] of kinds) s += `${typeof k}/${typeof v}/${Object.is(v, -0)},`; return s; };
say("kinds", kindWalk(), kinds.get(NaN), kinds.get(-0), kinds.get(1n), kinds.has(undefined));
console.log(out.join("\n"));
