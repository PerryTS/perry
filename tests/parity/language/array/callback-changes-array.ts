// An array changed by the callback of one of its iteration methods: elements are read when the method reaches them.
type Change = (a: any[]) => void;
const shift = (a: any[]) => { for (let k = 0; k < 40; k++) a.shift(); };
const changes: Record<string, Change> = {
  "shift, then longer": (a) => { shift(a); a.length = 2000000; }, "shift, then 60": (a) => { shift(a); a.length = 60; }, "shift, push": (a) => { shift(a); for (let i = 0; i < 9; i++) a.push("p" + i); },
  shorter: (a) => { a.length = 9; }, "length 0": (a) => { a.length = 0; }, longer: (a) => { for (let i = 0; i < 300; i++) a.push("n"); }, "far store": (a) => { a[1100000] = 7; }, "deleted ends": (a) => { delete a[63]; delete a[5]; delete a[0]; },
  accessor: (a) => { Object.defineProperty(a, 50, { get: () => "read", enumerable: true, configurable: true }); Object.defineProperty(a, 8, { get: () => "read 8", enumerable: true, configurable: true }); },
  "accessor that shifts": (a) => { Object.defineProperty(a, 8, { get() { a.length = 12; return "read 8"; }, enumerable: true, configurable: true }); }, "shift, longer, accessor": (a) => { shift(a); a.length = 2000000; Object.defineProperty(a, 50, { get: () => "read", enumerable: true }); },
  "own prototype": (a) => { a.length = 20; delete a[6]; Object.setPrototypeOf(a, Object.create(Array.prototype, { 6: { value: "inherited 6" }, 40: { value: "inherited 40" } })); }, "named key": (a) => { (a as any).name = "x"; delete a[7]; }, frozen: (a) => { Object.freeze(a); }, sort: (a) => { a.sort((x, y) => String(y).length - String(x).length); }, unshift: (a) => { a.unshift(...new Array(100).fill("u")); },
};
const contents: Record<string, (i: number) => any> = { ints: (i) => i, floats: (i) => i + 0.5, strings: (i) => "text " + i, objects: (i) => ({ i }) };
type Seen = (v: any, i: number) => any;
const methods: Record<string, (a: any[], seen: Seen) => any> = {
  forEach: (a, f) => a.forEach((v, i) => { f(v, i); }), map: (a, f) => Object.keys(a.map((v, i) => f(v, i))).length, "map, no result": (a, f) => { a.map((v, i) => f(v, i)); return 0; }, filter: (a, f) => a.filter((v, i) => { f(v, i); return i % 9 === 0; }), some: (a, f) => a.some((v, i) => { f(v, i); return false; }), every: (a, f) => a.every((v, i) => { f(v, i); return true; }),
  find: (a, f) => a.find((v, i) => { f(v, i); return i === 61; }), findIndex: (a, f) => a.findIndex((v, i) => { f(v, i); return i === 61; }), findLast: (a, f) => a.findLast((v, i) => { f(v, i); return i === 1; }), findLastIndex: (a, f) => a.findLastIndex((v, i) => { f(v, i); return i === 1; }),
  flatMap: (a, f) => a.flatMap((v, i) => { f(v, i); return i % 9 ? [] : [v, i]; }), reduce: (a, f) => a.reduce((s, v, i) => { f(v, i); return s + 1; }, 0), "reduce, no start": (a, f) => a.reduce((s, v, i) => { f(v, i); return i; }),
};
// The callback as a value: the methods are called, not written out as a loop.
const called: Record<string, (a: any[], seen: Seen) => any> = { forEach: (a, f) => a.forEach(f), map: (a, f) => Object.keys(a.map(f)).length, filter: (a, f) => a.filter(f).length, some: (a, f) => a.some((v, i) => (f(v, i), false)), find: (a, f) => a.find((v, i) => (f(v, i), false)), findLast: (a, f) => a.findLast((v, i) => (f(v, i), false)) };
const text = (v: any) => (v === undefined ? "u" : typeof v === "object" ? "o" + v.i : String(v));
for (const [group, set] of [["", methods], ["called ", called]] as const) for (const [m, method] of Object.entries(set)) for (const [c, change] of Object.entries(changes)) for (const [k, make] of Object.entries(contents)) for (const at of k === "ints" ? [0, 30] : [0]) {
  const a: any[] = []; for (let i = 0; i < 64; i++) a.push(make(i));
  const seen: string[] = []; let n = 0; let r: any;
  try { r = method(a, (v, i) => { seen.push(i + ":" + text(v)); if (n++ === at) change(a); return 1; }); } catch (e: any) { r = e.name; }
  console.log(group + m, c, k, at, seen.length, seen.join(" "), JSON.stringify(r) ?? "undefined", a.length);
}
export {};
