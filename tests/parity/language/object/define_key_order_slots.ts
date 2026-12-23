import * as v8 from "node:v8";
// An object whose keys arrived out of the planned order and past the planned
// keys keeps every value with its own key through each redefinition.
const planned = () => { const o: any = { x: 1.5 }; o.a = 1; o.b = 7; return o; };
class P { x: any = 1.5; a: any; b: any; constructor(full: any) { if (full) { this.a = 1; this.b = 7; } } }
const sym = Symbol("s");
const show = (name: string, o: any) => {
  const r: string[] = [];
  for (const k of Object.getOwnPropertyNames(o)) {
    const d: any = Object.getOwnPropertyDescriptor(o, k);
    r.push(k + ":" + ("value" in d ? String(d.value) : "acc") + (d.writable ? "w" : "-") + (d.enumerable ? "e" : "-") + (d.configurable ? "c" : "-") + "=" + String(o[k]));
  }
  console.log(name, r.join(" "), "|", String(o.x), String(o.a), String(o.b), String(o.c), JSON.stringify(o), String(o[sym]));
};
const fill = (ks: any) => { const o: any = { x: 1.5 }; for (const k of ks) o[k] = k; return o; };
const run = (name: string, ks: any, act: (o: any, ks: any) => any) => {
  const o = fill(ks);
  try { const r = act(o, ks); show(name, o); if (r !== undefined) show(name + " result", r); } catch (e: any) { console.log(name, "threw", e.name); show(name, o); }
};
const acts: [string, (o: any, k: any) => any][] = [
  ["value", (o, k) => { Object.defineProperty(o, k[0], { value: "new" }); }],
  ["value hidden", (o, k) => { Object.defineProperty(o, k[0], { value: "new", enumerable: false }); }],
  ["value full", (o, k) => { Object.defineProperty(o, k[0], { value: "new", writable: true, enumerable: true, configurable: true }); }],
  ["value second", (o, k) => { Object.defineProperty(o, k[1], { value: "new", writable: false }); }],
  ["value third", (o, k) => { Object.defineProperty(o, k[2], { value: "new", writable: false }); }],
  ["value x", (o, k) => { Object.defineProperty(o, "x", { value: "new" }); }],
  ["attr only", (o, k) => { Object.defineProperty(o, k[0], { enumerable: false }); }],
  ["getter", (o, k) => { Object.defineProperty(o, k[0], { get() { return "g"; }, configurable: true, enumerable: true }); }],
  ["getter setter", (o, k) => { let v = "v0"; Object.defineProperty(o, k[0], { get() { return v; }, set(n: any) { v = n; }, configurable: true, enumerable: true }); o[k[0]] = "v1"; }],
  ["getter to data", (o, k) => { Object.defineProperty(o, k[0], { get() { return "g"; }, configurable: true }); Object.defineProperty(o, k[0], { value: "back", writable: true }); }],
  ["defineProperties", (o, k) => { Object.defineProperties(o, { [k[0]]: { value: "n0", enumerable: false }, [k[1]]: { value: "n1" }, fresh: { value: "f", enumerable: true } }); }],
  ["Reflect", (o, k) => { Reflect.defineProperty(o, k[0], { value: "new", configurable: false }); }],
  ["__defineGetter__", (o, k) => { o.__defineGetter__(k[0], () => "g"); }],
  ["new key", (o, k) => { Object.defineProperty(o, "n", { value: "nv", enumerable: true }); Object.defineProperty(o, k[0], { value: "new" }); }],
  ["freeze", (o, k) => { Object.freeze(o); }],
  ["freeze same", (o, k) => { Object.freeze(o); Object.defineProperty(o, k[0], { value: k[0] }); }],
  ["seal define", (o, k) => { Object.seal(o); Object.defineProperty(o, k[0], { value: "new" }); o[k[1]] = "set"; }],
  ["preventExtensions define", (o, k) => { Object.preventExtensions(o); Object.defineProperty(o, k[0], { value: "new" }); }],
  ["setPrototypeOf", (o, k) => { Object.setPrototypeOf(o, { p: 1 }); Object.defineProperty(o, k[0], { value: "new" }); }],
  ["delete readd", (o, k) => { delete o[k[0]]; o[k[0]] = "re"; Object.defineProperty(o, k[1], { value: "new" }); }],
  ["delete define", (o, k) => { delete o[k[1]]; Object.defineProperty(o, k[1], { value: "re", enumerable: true }); Object.defineProperty(o, k[0], { value: "new" }); }],
  ["delete many", (o, k) => { for (let i = 0; i < 40; i++) o["t" + i] = i; for (let i = 0; i < 40; i++) delete o["t" + i]; for (let i = 0; i < 9; i++) o["u" + i] = i; Object.defineProperty(o, "u8", { value: "new" }); Object.defineProperty(o, k[0], { value: "new0" }); }],
  ["assign from", (o, k) => Object.assign({}, o)],
  ["assign into", (o, k) => { Object.assign(o, { b: "B", a: "A", c: "C" }); }],
  ["spread", (o, k) => ({ ...o })],
  ["spread first", (o, k) => ({ z: 0, ...o, a: "own" })],
  ["rest", (o, k) => { const { x, ...r } = o; return r; }],
  ["json", (o, k) => JSON.parse(JSON.stringify(o))],
  ["entries", (o, k) => Object.fromEntries(Object.entries(o))],
  ["clone", (o, k) => structuredClone(o)],
  ["serialize", (o, k) => v8.deserialize(v8.serialize(o))],
  ["delete serialize", (o, k) => { delete o[k[1]]; return v8.deserialize(v8.serialize([o]))[0]; }],
  ["proxy", (o, k) => { const p: any = new Proxy(o, {}); p.b = "pb"; p.a = "pa"; Object.defineProperty(p, k[0], { value: "pd" }); }],
  ["create", (o, k) => Object.create(null, Object.getOwnPropertyDescriptors(o))],
  ["symbol", (o, k) => { o[sym] = "s1"; Object.defineProperty(o, sym, { value: "s2", enumerable: false }); o[sym] = "s3"; Object.defineProperty(o, k[0], { value: "new" }); }],
  ["gc", (o, k) => { const keep: any[] = []; for (let i = 0; i < 20000; i++) keep.push({ i, s: "k" + i }); Object.defineProperty(o, k[0], { value: "new" + keep.length }); }],
  ["ops", (o, k) => { o[k[0]] += "1"; o.a += "2"; o.b += "3"; o[k[2]] += "4"; }],
];
const orders: any[] = [["b", "a", "c"], ["b", "a", "c", "0"], ["a", "b", "c"], ["c", "b", "a"], ["b", "a", "c", "d", "e", "f", "g", "h", "i"]];
for (const ks of orders) for (const [n, a] of acts) run(ks.join("") + " " + n, ks, a);
const inst = (name: string, act: (o: any) => void) => { const o: any = new P(false); delete o.a; delete o.b; for (const k of ["b", "a", "c"]) o[k] = k; act(o); show("class " + name, o); };
inst("value", (o) => { Object.defineProperty(o, "b", { value: "new", enumerable: false }); });
inst("getter", (o) => { Object.defineProperty(o, "b", { get() { return "g"; }, configurable: true, enumerable: true }); });
inst("freeze", (o) => { Object.freeze(o); });
const parsed: any = JSON.parse('{"x":1.5,"b":"b","a":"a","c":"c"}');
Object.defineProperty(parsed, "b", { value: "new", enumerable: false });
show("parsed", parsed);
// The two reports: a getter and a hidden value on the key filled first.
const q1 = fill(["b", "a", "c", "0"]);
Object.defineProperty(q1, "b", { get() { return "g"; }, configurable: true, enumerable: true });
console.log(q1.a, q1.b, q1.c, q1.x);
const q4 = fill(["b", "a", "c", "0"]);
Object.defineProperty(q4, "b", { value: "new", writable: true, enumerable: false, configurable: true });
console.log(q4.a, q4.b, q4.c, q4.x);
// The first key deleted and stored again, and redefined then read by unknown keys.
const d1 = fill(["b", "a", "c"]);
const again: any = Object.keys(d1)[1];
delete d1[again]; d1[again] = "again";
console.log(d1.a, d1.b, d1.c, d1.x);
const d2 = fill(["b", "a", "c"]);
Object.defineProperty(d2, "b", { value: "new", writable: true, enumerable: false, configurable: true });
console.log(["a", "b", "c", "x"].map((k: any) => k + "=" + d2[k]).join(), "|", d2.a, d2.b, d2.c);
if (Math.random() > 2) console.log(planned(), new P(true));
