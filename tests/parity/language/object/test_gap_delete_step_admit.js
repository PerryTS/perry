// Receivers the named-delete step must refuse although their shape alone
// looks admissible: exotics (process.env, URL, arguments), prototypes read
// through a chain, objects with elements or symbols, builtin-born records,
// function prototype objects, Object.create with descriptors.
const out = [];
function tryIt(f) { try { return String(f()); } catch (e) { return e.constructor.name; } }
// process.env: a delete unsets the variable.
process.env.DLX_A = "1"; process.env.DLX_B = "2"; process.env.DLX_C = "3";
out.push(String(delete process.env.DLX_A), String(process.env.DLX_A), String("DLX_A" in process.env), process.env.DLX_B, process.env.DLX_C);
out.push(Object.keys(process.env).filter(k => k.startsWith("DLX_")).sort().join(","));
// URL: href/host/... live on the prototype; an own delete changes nothing.
const u = new URL("https://ex.org:8080/p/q?x=1#h");
out.push(String(delete u.href), String(delete u.host), String(delete u.search), u.href, u.host, u.search, u.pathname, u.hash);
// arguments: named keys added by the program, then deleted.
function ar(a, b, c) { arguments.x = 1; arguments.y = 2; delete arguments.x; return [arguments.length, a, b, c, String(arguments.x), arguments.y, arguments[1]].join(","); }
out.push(ar(1, 2, 3));
function ar2(a, b) { const r = []; r.push(String(delete arguments.length), String(arguments.length)); return r.join(","); }
out.push(ar2(4, 5));
// A prototype read hot through a chain, then a named delete on it.
const base = { a: 1, b: 2, c: 3, d: 4 };
const kids = []; for (let i = 0; i < 8; i++) { const k = Object.create(base); k["own" + (i % 3)] = i; kids.push(k); }
function rdc(o) { return o.c * 10 + o.d; }
let s = 0; for (let r = 0; r < 200; r++) for (const k of kids) s += rdc(k);
delete base.b;
let t = 0; for (let r = 0; r < 200; r++) for (const k of kids) t += rdc(k);
out.push(s, t, String(kids[0].b), Object.keys(base).join(","));
delete base.a; out.push(rdc(kids[3]), String(kids[3].a), Object.keys(base).join(","));
// Elements and symbols beside the named keys.
const sy = Symbol("s");
const el = { a: 1, b: 2, c: 3, 0: "z", 1: "y", [sy]: "sym" };
delete el.a; out.push(Object.keys(el).join(","), el.b, el.c, el[0], el[1], el[sy]);
delete el.b; out.push(JSON.stringify(el), el[sy], Object.getOwnPropertySymbols(el).length);
// Function prototype object: constructor is non-enumerable.
function F() {} F.prototype.a = 1; F.prototype.b = 2; F.prototype.c = 3;
delete F.prototype.a;
out.push(Object.keys(F.prototype).join(","), Object.getOwnPropertyNames(F.prototype).join(","), String(new F().b), String(new F().constructor === F));
delete F.prototype.b; out.push(new F().c, String(new F().b));
// Object.create with descriptors (default attributes false).
const od = Object.create(Object.prototype, { a: { value: 1, enumerable: true }, b: { value: 2, enumerable: true, configurable: true }, c: { value: 3, enumerable: true, writable: true, configurable: true } });
out.push(String(Reflect.deleteProperty(od, "a")), tryIt(() => { "use strict"; return delete od.a; }), String(delete od.b), Object.keys(od).join(","), od.c, od.a);
const od2 = Object.defineProperties({}, { x: { value: 1, enumerable: true, configurable: true }, y: { value: 2, configurable: true }, z: { value: 3, enumerable: true, configurable: true, writable: true } });
delete od2.x; out.push(Object.keys(od2).join(","), Object.getOwnPropertyNames(od2).join(","), od2.y, tryIt(() => { "use strict"; od2.y = 9; return od2.y; }));
// Builtin-born records with configurable data keys.
const g = /(?<p>a)(?<q>b)(?<r>c)/.exec("abc").groups;
delete g.p; out.push(Object.keys(g).join(","), g.q, g.r);
const pd = Object.getOwnPropertyDescriptor({ v: 1 }, "v");
delete pd.writable; out.push(Object.keys(pd).join(","), pd.value, pd.configurable);
const jp = JSON.parse('{"a":1,"b":2,"c":3}'); delete jp.a; out.push(JSON.stringify(jp), jp.c);
const fe = Object.fromEntries([["a", 1], ["b", 2], ["c", 3]]); delete fe.b; out.push(JSON.stringify(fe), fe.c);
// A getter literal and a setter literal beside data keys.
const gl = { a: 1, get g() { return this.a + 10; }, c: 3 };
delete gl.a; out.push(String(gl.g), gl.c, Object.keys(gl).join(","));
const sl = { a: 1, set s(v) { this.c = v; }, c: 3 };
delete sl.a; sl.s = 7; out.push(sl.c, Object.keys(sl).join(","));
// Frozen-after-delete and delete-after-preventExtensions.
const pe = { a: 1, b: 2, c: 3 }; delete pe.a; Object.freeze(pe);
out.push(tryIt(() => { "use strict"; return delete pe.b; }), Object.keys(pe).join(","));
// Constructors that define attributed keys on `this` (the layout carries
// the attributes; the delete must see them).
function P(i) { Object.defineProperty(this, "k", { value: i, enumerable: true }); this.a = i; this.b = i + 1; this.c = i + 2; }
for (let i = 0; i < 50; i++) { const o = new P(i); if (i === 49) {
  out.push(tryIt(() => Reflect.deleteProperty(o, "k")), tryIt(() => { "use strict"; return delete o.k; }), Object.keys(o).join(","), o.k);
  delete o.a; const d = Object.getOwnPropertyDescriptor(o, "k");
  out.push(Object.keys(o).join(","), o.b, o.c, o.k, String(d.configurable), String(d.writable), tryIt(() => { "use strict"; o.k = 1; return o.k; })); } }
function Q(i) { this.a = i; Object.defineProperty(this, "h", { value: i, writable: true, configurable: true }); this.b = i + 1; }
const q = new Q(5); delete q.a; out.push(Object.keys(q).join(","), q.h, q.b, JSON.stringify(q));
class R { constructor(i) { Object.defineProperty(this, "k", { value: i, enumerable: true }); this.a = i; this.b = 2; } }
const rr = new R(3); out.push(tryIt(() => Reflect.deleteProperty(rr, "k")), String(delete rr.a), Object.keys(rr).join(","), rr.k, rr.b);
// Class instances: constructor fields and declared fields, read by
// compiled code after a named delete in a callee.
class C4 { constructor(i) { this.a = i; this.b = i + 1; this.c = i + 2; this.d = i + 3; } sum() { return this.a + this.c * 10 + this.d * 100; } }
class D4 { a = 1; b = 2; c = 3; d = 4; tot() { return this.a + this.c * 10 + this.d * 100; } }
function dropB(o) { delete o.b; }
function readCD(o) { return o.c * 10 + o.d; }
let cs = 0, ds = 0;
for (let i = 0; i < 300; i++) {
  const x = new C4(i); const y = new D4();
  cs += readCD(x); ds += readCD(y);
  dropB(x); dropB(y);
  cs += readCD(x) + x.sum() + (x.b === undefined ? 1 : 1e6) + Object.keys(x).length;
  ds += readCD(y) + y.tot() + (y.b === undefined ? 1 : 1e6) + Object.keys(y).length;
}
const lx = new C4(1); dropB(lx); const ly = new D4(); dropB(ly);
out.push(cs, ds, JSON.stringify(lx), JSON.stringify(ly), String(lx instanceof C4), String(ly instanceof D4), JSON.stringify({ ...lx }));
console.log(out.join("\n"));
