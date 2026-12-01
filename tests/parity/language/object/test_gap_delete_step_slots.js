// Moved slots: compiled reads of a literal's fields after a named delete
// moved the later keys down (named reads, destructuring, spread, JSON,
// assign, for-in, values, methods), with the delete in the same function,
// in a callee, through an alias, in a closure and conditionally.
const out = [];
function mk(i) { return { a: i, b: i + 1, c: i + 2, d: i + 3 }; }
function del(o) { delete o.b; }
function rd(o) { return o.a * 1000 + o.c * 10 + o.d; }
let acc = 0;
for (let i = 0; i < 300; i++) {
  const o = mk(i);
  const before = rd(o);
  del(o);
  const after = rd(o);
  acc += after - before + (o.b === undefined ? 1 : 100);
}
out.push("callee " + acc);
// Same function: reads before and after, literal never escapes.
let s1 = 0;
for (let i = 0; i < 300; i++) {
  const t = { a: i, b: "x", c: i * 2, d: i * 3, e: "e" + i };
  s1 += t.c + t.d;
  delete t.b;
  s1 += t.a + t.c + t.d + t.e.length;
  const { a, c, d, e } = t;
  s1 += a + c + d + e.length;
}
out.push("local " + s1);
// Alias: delete through one binding, read through the other.
let s2 = 0;
for (let i = 0; i < 300; i++) {
  const t = { a: 1, b: 2, c: 3, d: i };
  const u = t;
  delete u.a;
  s2 += t.b * 100 + t.c * 10 + t.d + (t.a === undefined ? 0 : 1e6);
}
out.push("alias " + s2);
// Closure deletes later.
let s3 = 0;
for (let i = 0; i < 300; i++) {
  const t = { p: i, q: -i, r: 2 * i, s: 7 };
  const kill = () => { delete t.q; };
  s3 += t.r;
  kill();
  s3 += t.p + t.r + t.s + Object.keys(t).length;
}
out.push("closure " + s3);
// Conditional delete: two shapes reach the same reads.
let s4 = 0;
for (let i = 0; i < 300; i++) {
  const t = { a: i, b: 5, c: 6, d: 7 };
  if (i % 3 === 0) delete t.b;
  if (i % 5 === 0) delete t.c;
  s4 += t.a + (t.b ?? 100) + (t.c ?? 1000) + t.d;
}
out.push("cond " + s4);
// Readers over the moved record.
const r = { a: 1, b: { n: 2 }, c: "three", d: [4], e: 5.5 };
delete r.b;
out.push(JSON.stringify(r), JSON.stringify({ ...r }), JSON.stringify(Object.assign({}, r)));
const ks = []; for (const k in r) ks.push(k + "=" + JSON.stringify(r[k]));
out.push(ks.join(";"), Object.values(r).map(v => JSON.stringify(v)).join(","));
const { c: cc, ...rest } = r; out.push(cc, JSON.stringify(rest));
delete r.a; out.push(r.c, r.d[0], r.e, JSON.stringify(r));
// Methods reading `this` after a delete before their key.
let s5 = 0;
for (let i = 0; i < 200; i++) {
  const m = { x: i, y: 1, z: 2, sum() { return this.x + this.z; }, w: 3 };
  delete m.y;
  s5 += m.sum() + m.w;
}
out.push("methods " + s5);
// Records kept in an array, deleted in one pass, read in another.
const arr = [];
for (let i = 0; i < 100; i++) arr.push({ k: i, gone: true, v: i * i, tag: "t" + (i % 7) });
for (const o of arr) delete o.gone;
let s6 = 0; for (const o of arr) s6 += o.v + o.tag.length + o.k;
out.push("array " + s6 + " " + Object.keys(arr[5]).join(","));
// Module-level object deleted inside a function, read at top level.
const G = { a: 10, b: 20, c: 30, d: 40 };
function dropA() { delete G.a; }
const g0 = G.c + G.d; dropA(); out.push(g0, G.b, G.c, G.d, String(G.a));
// Receivers with a class id or a non-default prototype.
class P3 { constructor(i) { this.a = i; this.b = i + 1; this.c = i + 2; this.d = i + 3; } sum() { return this.a + this.c + this.d; } }
let s7 = 0;
for (let i = 0; i < 100; i++) { const o = new P3(i); delete o.b; s7 += o.sum() + o.d + (o.b === undefined ? 0 : 1e6); }
out.push("class " + s7 + " " + Object.keys(new P3(1)).join(","));
function E5(i) { this.x = i; this.y = -i; this.z = 2 * i; }
E5.prototype.get = function () { return this.x + this.z; };
let s8 = 0;
for (let i = 0; i < 100; i++) { const o = new E5(i); delete o.y; s8 += o.get() + o.z; }
out.push("es5 " + s8);
const base = { inh: "I", b: "protoB" };
let s9 = "";
for (let i = 0; i < 3; i++) { const o = Object.create(base); o.a = i; o.b = "own"; o.c = i * 10; delete o.b; s9 += o.a + o.b + o.c + o.inh + ";"; }
out.push("create " + s9);
const sp = { a: 1, b: 2, c: 3 }; Object.setPrototypeOf(sp, { b: "pb", z: "pz" });
delete sp.b; out.push("setproto " + sp.a + sp.b + sp.c + sp.z + " " + Object.keys(sp).join(","));
console.log(out.join("\n"));
