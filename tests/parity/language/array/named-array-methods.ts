// #12607: an array that carries named properties reads a builtin method from
// Array.prototype unless it owns that very name. The receivers reach each site
// through one untyped parameter, plain and named arrays in turn.
const log: string[] = [];
const show = (v: any): string => Array.isArray(v) ? `[${Array.from({ length: v.length }, (_, i) => i in v ? show(v[i]) : "hole").join()}]` : typeof v === "object" && v !== null && v[Symbol.iterator] ? "it" + show([...v]) : String(v);
const say = (name: string, f: () => any) => {
  let r: string;
  try { r = show(f()); } catch (e: any) { r = e.constructor.name; }
  log.push(`${name}: ${r}`);
};
const calls: [string, (a: any) => any][] = [
  ["map", (a) => a.map((x: any, i: number, self: any) => x + i + (self === a ? 0 : 100))],
  ["filter", (a) => a.filter((x: any) => x !== 2)],
  ["forEach", (a) => { let s = 0; a.forEach((x: any) => { s += x; }); return s; }],
  ["reduce", (a) => a.reduce((p: any, x: any) => p + x, 0)],
  ["reduceRight", (a) => a.reduceRight((p: any, x: any) => p + "," + x)],
  ["some", (a) => a.some((x: any) => x > 2)], ["every", (a) => a.every((x: any) => x > 0)],
  ["find", (a) => a.find((x: any) => x > 1)], ["findIndex", (a) => a.findIndex((x: any) => x > 1)],
  ["findLast", (a) => a.findLast((x: any) => x < 3)], ["findLastIndex", (a) => a.findLastIndex((x: any) => x < 3)],
  ["indexOf", (a) => a.indexOf(2)], ["lastIndexOf", (a) => a.lastIndexOf(2, -1)], ["includes", (a) => a.includes(undefined)],
  ["join", (a) => a.join("-")], ["at", (a) => a.at(-1)], ["slice", (a) => a.slice(1)], ["slice2", (a) => a.slice(0, 2)],
  ["keys", (a) => a.keys()], ["values", (a) => a.values()], ["entries", (a) => a.entries()],
  ["flat", (a) => a.flat()], ["flatMap", (a) => a.flatMap((x: any) => [x, x])],
  ["toReversed", (a) => a.toReversed()], ["toSorted", (a) => a.toSorted((x: any, y: any) => y - x)], ["with", (a) => a.with(0, 9)],
  ["push", (a) => a.push(7) + ":" + a.length], ["pop", (a) => a.pop()], ["shift", (a) => a.shift()], ["sort", (a) => a.sort((x: any, y: any) => y - x)],
];
const makers: [string, () => any][] = [
  ["plain", () => [1, 2, 3]],
  ["named", () => Object.assign([1, 2, 3], { tag: "t", meta: 2 })],
  ["own", () => { const a: any = [1, 2, 3]; for (const [n] of calls) a[n] = () => "own " + n; return a; }],
  ["own deleted", () => { const a: any = [1, 2, 3]; a.keep = 1; for (const [n] of calls) { a[n] = 1; delete a[n]; } return a; }],
  ["own accessor", () => { const a: any = [1, 2, 3]; a.tag = 1; for (const [n] of calls) Object.defineProperty(a, n, { get() { return () => "got " + n; }, configurable: true }); return a; }],
  ["not callable", () => { const a: any = [1, 2, 3]; for (const [n] of calls) a[n] = 1; return a; }],
  ["symbol key", () => { const a: any = [1, 2, 3]; a[Symbol("map")] = 1; return a; }],
  ["holes", () => { const a: any = [1, , 3]; a.tag = 1; return a; }],
  ["index accessor", () => { const a: any = [1, 2, 3]; a.tag = 1; Object.defineProperty(a, 1, { get: () => 2.5, enumerable: true, configurable: true }); return a; }],
  ["fixed length", () => { const a: any = [1, 2, 3]; a.tag = 1; Object.defineProperty(a, "length", { writable: false }); return a; }],
  ["frozen", () => Object.freeze(Object.assign([1, 2, 3], { tag: 1 }))],
  ["constructor undefined", () => { const a: any = [1, 2, 3]; a.constructor = undefined; return a; }],
  ["constructor species", () => { const a: any = [1, 2, 3]; a.constructor = { [Symbol.species]: function (n: number) { const r: any = []; r.push("species"); return r; } }; return a; }],
  ["constructor bad", () => { const a: any = [1, 2, 3]; a.constructor = 1; return a; }],
  ["own proto", () => { const a: any = Object.assign([1, 2, 3], { tag: 1 }); return Object.setPrototypeOf(a, Object.create(Array.prototype, { map: { value: () => "proto map" } })); }],
  ["match", () => /(\d)/.exec("a1b")],
  ["proxy", () => new Proxy(Object.assign([1, 2, 3], { tag: 1 }), {})],
];
const call = (f: (a: any) => any, a: any) => f(a);
for (let round = 0; round < 2; round++)
  for (const [mn, make] of makers) for (const [n, f] of calls) {
    if (mn === "holes" && (n === "toReversed" || n === "with")) continue;
    const a = make();
    say(`${mn} ${n}`, () => call(f, a));
    if (n === "push" || n === "pop" || n === "shift" || n === "sort") log.push(show(a.length) + (a.tag ?? "") + show(Object.keys(a)));
  }
const sparse: any = [1, 2]; sparse.tag = 1; sparse[5000000] = 3;
say("sparse", () => { let s = ""; sparse.forEach((x: any, i: number) => { s += i + "=" + x + ";"; }); return s + sparse.indexOf(3) + sparse.pop(); });
// An argument that installs the name runs after the method was read.
const late: any = [1, 2]; late.tag = 1;
say("late own", () => late.map((late.map = () => "late", (x: any) => x * 2)));
say("late own next", () => late.map((x: any) => x));
// Collections move the array and its holder.
let sum = 0;
for (let i = 0; i < 40000; i++) { const a: any = [i, i + 1]; a.tag = { i }; sum += a.map((x: any) => ({ x }).x)[1] + a.tag.i; }
log.push(String(sum));
console.log(log.join("\n"));
