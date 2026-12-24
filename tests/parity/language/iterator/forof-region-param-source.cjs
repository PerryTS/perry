// A for-of whose source declaration and loop land in different regions of a split body: the loop reads its source from a region parameter.
function a(x, y) {}
const ar = (p, q, r) => p;
class K { constructor(u, v, w, z) {} static s() {} }
class D extends K {}
function* g(v, w) {}
async function af(z) {}
function t5(a, b, c, d, e, f, h) {}
function nm(x) {} Object.defineProperty(nm, "name", { value: "renamed" });
function ln(x) {} Object.defineProperty(ln, "length", { value: 9 });
function lg(x) {} Object.defineProperty(lg, "length", { get() { return 4; } });
function pp(x) {} Object.setPrototypeOf(pp, { tag: 1, __proto__: Function.prototype });
const mk = () => [
  ["plain", a.bind(null)], ["partial1", a.bind(null, 1)], ["partial3", a.bind(null, 1, 2, 3)], ["partial6", t5.bind(null, 1, 2, 3, 4, 5, 6)],
  ["bob", a.bind(null).bind(null, 1)], ["bobob", t5.bind(null, 1).bind(null, 2).bind(null)], ["arrow", ar.bind(null, 1)],
  ["class", K.bind(null, 1)], ["derived", D.bind(null)], ["static", K.s.bind(K)], ["gen", g.bind(null)], ["async", af.bind(null, 1)],
  ["native", Math.max.bind(null, 1)], ["call", Function.prototype.call.bind(a)], ["apply", Function.prototype.apply.bind(a)],
  ["nm", nm.bind(null)], ["ln", ln.bind(null, 1)], ["lg", lg.bind(null)], ["pp", pp.bind(null)], ["sloppy", function s(q) {}.bind(1)],
];
// Fresh bound functions: presence and length before name is ever read, then name, then the row again (name materialized).
for (const [n, f] of mk()) { const p = Object.getPrototypeOf(f); console.log(n, p === Function.prototype ? "Fp" : p === K ? "K" : p === Object.getPrototypeOf(g) ? "Gp" : p === Object.getPrototypeOf(af) ? "Ap" : p === null ? "null" : "other:" + (p.tag ?? "")); }
const edits = [
  ["defLen", f => Object.defineProperty(f, "length", { value: 42 })], ["defName", f => Object.defineProperty(f, "name", { value: "zz" })],
  ["delLen", f => delete f.length], ["delName", f => delete f.name], ["addFoo", f => { f.foo = 5; }], ["addProto", f => { f.prototype = 3; }],
  ["setProto", f => Object.setPrototypeOf(f, { tag: 7 })], ["setNull", f => Object.setPrototypeOf(f, null)], ["freeze", f => Object.freeze(f)],
  ["lenGetter", f => Object.defineProperty(f, "length", { get() { return 11; }, configurable: true })], ["sym", f => { f[Symbol.iterator] = 1; }],
];
for (const [e, op] of edits) for (const pick of [0, 1, 6, 12]) {
  const f = mk()[pick][1]; op(f);
  const r = ["length", "name", "prototype", "foo", "tag", "call"].map(k => { let v; try { v = (k === "caller") ? "x" : f[k]; } catch (er) { v = "T"; } return k + "=" + (typeof v === "function" ? "fn" : String(v)) + (k in f ? 1 : 0) + (Object.hasOwn(f, k) ? 1 : 0); });
  console.log(e, pick, r.join(" "), Reflect.ownKeys(f).map(String).join(","));
}
const { AsyncResource } = require("async_hooks");
for (const [n, f] of mk()) console.log(n, performance.timerify(f).length, AsyncResource.bind(f).length, f.bind(null).length, f.bind(null, 1, 2).length, f.bind(null).name);
for (const [n, f] of mk().slice(0, 4)) { let r = ""; try { f.length = 9; r += "ok"; } catch (er) { r += er.constructor.name; } try { f.name = "q"; r += " ok"; } catch (er) { r += " " + er.constructor.name; } console.log(n, r, f.length, f.name); }
let s = 0; const hot = mk(); for (let i = 0; i < 20000; i++) { const f = hot[i % hot.length][1]; s += f.length + ("prototype" in f ? 100 : 0) + (f.hasOwnProperty("length") ? 1000 : 0) + ("call" in f ? 10000 : 0); }
console.log(s);
for (const [n, f] of mk()) { const k = "length"; const d = Object.getOwnPropertyDescriptor(f, "length");
  console.log(n, d && d.value, f.length, f[k], typeof f.call, f.call === Function.prototype.call, typeof f.toString, f.foo, f.valueOf === Object.prototype.valueOf, typeof f.prototype, f.constructor === Function); }
for (const [n, f] of mk()) { const k = "length"; console.log(n, f[k], Object.getOwnPropertyDescriptor(f, k).value, JSON.stringify(Object.getOwnPropertyDescriptors(f).length)); }
for (const [n, f] of mk()) console.log(n, new AsyncResource("x").bind(f).length, AsyncResource.bind(f).length);
