// An object literal with static-key accessors keeps source key order,
// data values and accessor results (R-LIT-ACCESSOR).
let hits = 0;
function make(seed: number) {
  const o = {
    a: seed,
    get x() { hits++; return seed * 2; },
    b: "b" + seed,
    get y() { return this.a + 1; },
    c: [seed],
  };
  return o;
}
for (let i = 0; i < 3; i++) {
  const o = make(i);
  console.log(Object.keys(o).join(","), o.a, o.x, o.b, o.y, o.c[0]);
  console.log(JSON.stringify(o));
  for (const k in o) console.log("in", k);
}
console.log("hits", hits);

// get and set of one key placed apart: one key, position of the first half.
let stored = 0;
const apart = {
  get v() { return stored; },
  m: 1,
  set v(n: number) { stored = n * 10; },
  n: 2,
};
apart.v = 4;
console.log(Object.keys(apart).join(","), apart.v, stored);
const sd = Object.getOwnPropertyDescriptor(apart, "v")!;
console.log(typeof sd.get, typeof sd.set, sd.enumerable, sd.configurable, "value" in sd, "writable" in sd);

// setter only and getter only.
const halves = { get g() { return 1; }, set s(v: number) { stored = v; }, z: 0 };
console.log(halves.g, (halves as any).s, Object.keys(halves).join(","));
(halves as any).s = 7;
try { (halves as any).g = 9; } catch (e) { console.log("set getter-only", (e as Error).name); }
console.log(stored, halves.g);
