// The keys, order and values of a copy, and what may be done to it later, for each kind of source and prefix.
class Point { x: any; y: any; constructor(i: number) { this.x = i; this.y = [i]; } sum() { return this.x; } }
class Late { p: number; q?: string; constructor(i: number) { this.p = i; if (i % 2) this.q = "q" + i; } }
class Wide { [key: string]: any; constructor(i: number) { for (let k = 0; k < 40; k++) this["w" + k] = i + k; } }
const late = (i: number, full: boolean) => { const o: any = { x: i, m: "m" }; if (full) o.y = [i]; return o; };
const either = (i: number) => { const o: any = { x: i }; if (i & 1) o.y = [i]; if (i & 2) o.m = "m"; return o; };
const outOfOrder = (i: number) => { const o: any = { x: i }; if (i % 2) { o.t2 = 2; o.t1 = 1; } else { o.t1 = 1; o.t2 = 2; } return o; };
const byKey = (keys: string[], i: number) => { const o: any = {}; for (const k of keys) o[k] = k + i; return o; };
const spilled = (i: number) => { const o: any = {}; o.x = i; o.a = 1; o.b = 2; o.c = 3; o.d = 4; o.e = 5; o.f = 6; o.g = 7; o.h = [i]; return o; };
const sources: [string, (i: number) => any][] = [
  ["literal", (i) => ({ x: i, y: { i } })],
  ["empty", () => ({})],
  ["copy with room", (i) => ({ ...{ x: i, y: "y" }, x: i + 1 })],
  ["class", (i) => new Point(i)],
  ["class, optional field", (i) => new Late(i)],
  ["class, 40 fields", (i) => new Wide(i)],
  ["late key set", (i) => late(i, true)],
  ["late key unset", (i) => late(i, false)],
  ["two late keys, each set or not", either],
  ["late keys in two orders", outOfOrder],
  ["keys by index", (i) => ({ b: i, 2: "two", a: 1, 1: "one" })],
  ["computed keys", (i) => byKey(["x", "k1", "k2"], i)],
  ["more keys than slots", spilled],
  ["frozen", (i) => Object.freeze({ x: i, y: 1 })],
  ["not extensible", (i) => Object.preventExtensions({ x: i, y: 1 })],
  ["null prototype", (i) => Object.assign(Object.create(null), { x: i, y: 1 })],
  ["getter", (i) => ({ x: 0, get y() { return i; } })],
  ["symbol", (i) => ({ x: i, [Symbol.for("s")]: i })],
  ["array", (i) => [i, "b"]],
  ["undefined", () => undefined],
];
const forms: [string, (s: any, i: number) => any][] = [
  ["{...s}", (s) => ({ ...s })],
  ["{...s, z}", (s, i) => ({ ...s, z: i })],
  ["{...s, x, z, w}", (s, i) => ({ ...s, x: "x" + i, z: i, w: null })],
  ["{z, ...s}", (s, i) => ({ z: [i], ...s })],
  ["{x, ...s}", (s, i) => ({ x: "first" + i, ...s })],
  ["{y, z, x, ...s, v}", (s, i) => ({ y: 0, z: 1, x: 2, ...s, v: i })],
  ["{...s, ...s}", (s) => ({ ...s, ...s })],
  ["{...point, ...s, ...literal}", (s, i) => ({ ...new Point(i), ...s, ...{ x: 9, n: i } })],
];
const describe = (o: any) => {
  const names: string[] = [];
  for (const k in o) names.push(k);
  return names.join() + " " + (names.join() === Object.keys(o).join()) + " " + JSON.stringify(o) + " " + JSON.stringify(structuredClone(o)) +
    " " + Object.getOwnPropertySymbols(o).length + " " + (Object.getPrototypeOf(o) === Object.prototype) + " " + Object.isExtensible(o);
};
for (const [name, make] of sources) {
  for (const [form, copy] of forms) {
    const out = new Set<string>();
    for (let i = 0; i < 4; i++) {
      const s = make(i);
      const before = JSON.stringify(s);
      const o = copy(s, i);
      let line = describe(o);
      const first = Object.keys(o)[0];
      delete o[first];
      o.added = i;
      o[first] = "again";
      o["by" + i] = i;
      delete o.z;
      line += " | " + describe(o);
      if (JSON.stringify(s) !== before) line += " SOURCE CHANGED";
      out.add(line);
    }
    console.log(name, form, [...out].join("\n  "));
  }
}

// More layouts of the prefix than one source shape remembers, twice in turn, and a source of many layouts.
const base = { x: 1, y: "y" };
let checked = 0;
for (let round = 0; round < 6; round++) {
  for (let n = 0; n < 24; n++) {
    const prefix: any = {};
    for (let k = 0; k <= n % 12; k++) prefix[(n < 12 ? "p" : "r") + k] = round;
    const a: any = { ...{ ...prefix }, ...base, tail: n };
    const b: any = { ...prefix, x: round };
    if (Object.keys(a).length === (n % 12) + 4 && a.y === "y" && a.tail === n && b.x === round) checked++;
  }
}
console.log(checked);

let acc: any = {};
for (let i = 0; i < 300; i++) acc = { ...acc, ["k" + i]: i };
let front: any = {};
for (let i = 0; i < 60; i++) front = { ["k" + i]: i, ...front };
console.log(Object.keys(acc).length, acc.k0, acc.k299, Object.keys(front).slice(0, 4).join(), front.k0, front.k59);

let sum = 0;
let state: any = { n: 0, list: [0], text: "t" };
for (let i = 0; i < 20000; i++) {
  state = { ...state, n: i, list: [i], text: "t" + i };
  const o: any = { id: i, ...(i % 3 ? new Point(i) : late(i, i % 2 === 0)), extra: state.list };
  sum += o.x + o.extra[0] + (o.y ? o.y[0] : 0) + state.text.length;
}
console.log(sum, JSON.stringify(state));
