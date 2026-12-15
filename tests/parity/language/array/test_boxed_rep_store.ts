// Non-pointer element stores (boolean, undefined, null, number) into plain
// Arrays whose whole-program facts leave the elements boxed: holes, appends,
// sparse keys, a length shrink mid-loop, old elements that are objects,
// strings or numbers (retired under allocation), raw-double Arrays,
// frozen/sealed/non-extensible/non-writable Arrays and a prototype setter.
{
function sieve(flags, size) {
  let c = 0;
  for (let i = 2; i <= size; i += 1) {
    if (flags[i - 1]) { c += 1; let k = i + i; while (k <= size) { flags[k - 1] = false; k += i; } }
  }
  return c;
}
function storeAll(a, n, v) { for (let i = 0; i < n; i++) a[i] = v; return a; }
function storeStep(a, from, to, step, v) { for (let k = from; k < to; k += step) a[k] = v; return a; }
function shrinkMid(a, n) { for (let i = 0; i < n; i++) { if (i === 5) a.length = 3; a[i] = false; } return a; }
function show(tag, a) {
  const keys = Object.keys(a).join(",");
  console.log(tag, a.length, JSON.stringify(a.map((x) => x === undefined ? "u" : x)), keys, a.map(x => typeof x).join(""));
}
const f = new Array(5000); f.fill(true);
console.log("sieve", sieve(f, 5000), f.filter(x => x).length);
const g = new Array(50); g.fill(true); console.log("sieve50", sieve(g, 50)); show("g", g);
// holes: store into a hole-y array (element adds)
const h = new Array(10); storeStep(h, 1, 10, 3, false); show("holes", h); console.log("in", 0 in h, 1 in h, 4 in h);
// append past length and beyond (sparse)
const p = [true, true]; storeStep(p, 0, 6, 1, false); show("append", p);
const q = [true, true]; storeStep(q, 4, 5, 1, null); show("sparse", q);
// length change mid-loop
const s = new Array(8).fill(true); shrinkMid(s, 8); show("shrink", s);
// old value is an object / string (pointer retired)
const o = [{ a: 1 }, "str", true, 1.5, 7, undefined, null]; storeAll(o, 7, false); show("ptrold", o);
// F64-kind array (numbers) then boolean
const d = [1.5, 2.5, 3.5, 4.5]; storeAll(d, 4, true); show("f64", d); console.log(d[0] + d[1]);
const di = [1, 2, 3]; storeStep(di, 0, 3, 2, undefined); show("int", di);
// undefined / null values
const u = new Array(4).fill(false); storeAll(u, 4, undefined); show("undef", u); console.log("in", 2 in u);
const nn = new Array(4).fill(1); storeAll(nn, 4, null); show("null", nn);
function storeAllX(a, n, v) { for (let i = 0; i < n; i++) a[i] = v; return a; }
function storeStepX(a, from, to, step, v) { for (let k = from; k < to; k += step) a[k] = v; return a; }
// frozen / sealed arrays
function t(tag, fn) { try { fn(); } catch (e) { console.log(tag, "threw", e.constructor.name); } }
t('fz', () => { const fz = Object.freeze([true, true]); storeAllX(fz, 2, false); show("frozen", fz); });
t('se', () => { const se = Object.seal([true, true]); storeStepX(se, 0, 4, 1, false); show("sealed", se); });
t('ne', () => { const ne = Object.preventExtensions([true, true]); storeStepX(ne, 0, 4, 1, false); show("nonext", ne); });
// defineProperty non-writable element
t('nw', () => { const nw = [true, true, true]; Object.defineProperty(nw, 1, { value: true, writable: false }); storeAllX(nw, 3, false); show("nonwritable", nw); });
}
{
function fill3(a, n) { for (let i = 0; i < n; i++) a[i] = false; return a; }
function storeB(a, n) { for (let i = 0; i < n; i++) a[i] = true; return a; }
let hits = 0;
const proto = Object.create(Array.prototype);
Object.defineProperty(proto, 2, { set(v) { hits++; }, get() { return "P"; } });
const a = new Array(5); Object.setPrototypeOf(a, proto); fill3(a, 5);
console.log("custom-proto", hits, a[2], Object.keys(a).join(","), a.length);
const b = new Array(6).fill(false); storeB(b, 6); console.log("plain", b.join(","));
const c = new Array(3); storeB(c, 5); console.log("grow", c.join(","), c.length);
const d = []; d[3] = false; storeB(d, 2); console.log("sparse", JSON.stringify(d), Object.keys(d).join(","));
}
{
function nullStep(a, from, step) { for (let k = from; k < a.length; k += step) a[k] = null; return a; }
function falseStep(a, from, step) { for (let k = from; k < a.length; k += step) a[k] = false; return a; }
function numFirst(a, n) { for (let i = 0; i < n; i++) a[i] = 3.25; return a; }
function undefAll(a, n) { for (let i = 0; i < n; i++) a[i] = undefined; return a; }
function churn(n) { let s = 0; for (let i = 0; i < n; i++) { const o = { x: i, y: [i, i + 1], z: "s" + i }; s += o.y[1] + o.z.length; } return s; }
function mk(round) {
  const o = new Array(8);
  for (let i = 0; i < 8; i++) o[i] = i % 3 === 2 ? "s" + (round + i) : { id: i, k: [round + i] };
  return o;
}
let total = 0;
for (let round = 0; round < 60; round++) {
  const o = mk(round);
  total += churn(3000);
  nullStep(o, round % 2, 2);
  total += churn(3000);
  falseStep(o, 1, 3);
  let live = 0;
  for (let i = 0; i < o.length; i++) { const e = o[i]; if (e && typeof e === "object") live += e.id * 100 + e.k[0]; else if (typeof e === "string") live += e.length; else live += String(e).length; }
  total += live;
  numFirst(o, 2);
  total += churn(1000) + o[0] + o[1];
}
console.log("total", total);
const strs = new Array(5).fill("str"); undefAll(strs, 3);
console.log("strs", JSON.stringify(strs.map((x) => x === undefined ? "u" : x)));
const mixed = new Array(5).fill(1.5); mixed[1] = {}; mixed[3] = "x"; falseStep(mixed, 0, 1); console.log("mixed", mixed.join(","));
const f = new Array(3).fill(0.5); nullStep(f, 0, 1); console.log("f64->null", JSON.stringify(f));
const g = new Array(4).fill(7); falseStep(g, 0, 2); console.log("int->bool", g.join(","), g[1] + g[3]);
const h = new Array(6); falseStep(h, 1, 2); console.log("holes", JSON.stringify(h), Object.keys(h).join(","));
}
