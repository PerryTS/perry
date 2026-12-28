// The own names of a class prototype after definitions, deletes and symbol keys (ECMA-262 10.1.11.1),
// the descriptors copied from one prototype to another, and copy loops over class instances.
const out = [];
const log = (...a) => out.push(a.map(String).join(" "));
class A { m() { return 1; } get g() { return 2; } set g(v) { this._g = v; } }
class B extends A { constructor() { super(); this.x = 1; this.y = "s"; } n() { return 3; } }
// N1: named data define adds a key; map lists it
Object.defineProperty(A.prototype, "added", { value: 7, enumerable: true, configurable: true, writable: true });
let d = Object.getOwnPropertyDescriptors(A.prototype);
for (const k in d) log("N1", k, typeof d[k].value, d[k].get !== undefined, d[k].set !== undefined);
// N2: accessor define under a named key
Object.defineProperty(A.prototype, "acc", { get() { return 41; }, set(v) { this._acc = v; }, enumerable: false, configurable: true });
d = Object.getOwnPropertyDescriptors(A.prototype);
for (const k in d) if (d[k].set !== undefined) log("N2", k);
// N3: define under a computed key (unknown to the solver)
const names = ["p" + (out.length % 7), "q" + out.length];
for (const nm of names) Object.defineProperty(A.prototype, nm, { value: nm.length, enumerable: true, configurable: true });
d = Object.getOwnPropertyDescriptors(A.prototype);
log("N3", Object.keys(d).join(","));
// N4: define then delete
Object.defineProperty(A.prototype, "gone", { value: 1, configurable: true });
delete A.prototype.gone; delete A.prototype.m;
d = Object.getOwnPropertyDescriptors(A.prototype);
log("N4", Object.keys(d).join(","), d.gone === undefined, d.m === undefined);
// N5: symbol key and copying accessors from one prototype to another
const sym = Symbol("s");
Object.defineProperty(A.prototype, sym, { value: 5 });
class C { get h() { return "h" + this.x; } set h(v) { this.x = v; } k() {} }
const dc = Object.getOwnPropertyDescriptors(C.prototype);
for (const key in dc) {
  if (Object.getOwnPropertyDescriptor(B.prototype, key) === undefined && dc[key].get !== undefined) Object.defineProperty(B.prototype, key, dc[key]);
}
const b = new B();
log("N5", b.h, Object.getOwnPropertyNames(B.prototype).join(","), Object.getOwnPropertySymbols(A.prototype).length);
// copy the accessors' values
const src = new B(); src.x = 99;
const db = Object.getOwnPropertyDescriptors(B.prototype);
for (const p in db) {
  if (db[p].set !== undefined && src[p] !== undefined) { const value = src[p]; if (b[p] && b[p].copy !== undefined) b[p].copy(value); else b[p] = value; }
}
log("N6", b.x, b.h, typeof b.n, typeof b.m);
// I1: for-in over a class instance: own fields, inherited enumerable names, no methods
const i1 = new B(); const seen = [];
for (const k in i1) seen.push(k + ":" + typeof i1[k]);
log("I1", seen.join(","));
// I2: key added / deleted during the loop
const i2 = new B(); const s2 = [];
for (const k in i2) { s2.push(k); if (k === "x") { delete i2.y; i2.z = 1; } }
log("I2", s2.join(","), Object.keys(i2).join(","));
// I3: getter with a side effect on the source, setter on the target
let hits = 0;
class S { constructor() { this.a = 1; this.b = 2; } }
const s3 = new S(); Object.defineProperty(s3, "b", { get() { hits++; s3.c = hits; return 20; }, enumerable: true, configurable: true });
class T { constructor() { this.a = 0; } set b(v) { this._b = v * 2; } }
const t3 = new T();
for (const k in s3) { const v = s3[k]; if (t3[k] === undefined || true) t3[k] = v; }
log("I3", hits, t3.a, t3._b, Object.keys(t3).join(","), Object.keys(s3).join(","));
// I4: k rebound, closure over k, v rebound
const i4 = new B(); const fns = []; const o4 = {};
for (let k in i4) { fns.push(() => k); let v = i4[k]; if (k === "x") { k = "w"; v = "re"; } o4[k] = v; }
log("I4", fns.map((f) => f()).join(","), JSON.stringify(o4));
// I5: target = source, frozen target, proxy source, array / string / Map source
const i5 = new B(); let readOnly = 0; for (const k in i5) { try { i5[k] = i5[k]; } catch (e) { readOnly++; } }
const fz = Object.freeze(new B()); let threw = 0;
for (const k in i5) { try { fz[k] = 5; } catch (e) { threw++; } }
log("I5", readOnly, i5.x, i5.y, fz.x, threw >= 0);
const px = new Proxy(new B(), { ownKeys(t) { return ["x", "zz"]; }, getOwnPropertyDescriptor(t, k) { return { value: t[k], enumerable: true, configurable: true }; }, get(t, k) { return k === "zz" ? "viaproxy" : t[k]; } });
const o5 = {}; for (const k in px) o5[k] = px[k];
log("I5p", JSON.stringify(o5));
const o6 = {}; for (const k in [7, 8]) o6[k] = [7, 8][k]; for (const k in "ab") o6["s" + k] = "ab"[k]; for (const k in new Map([[1, 2]])) o6.map = k;
log("I6", JSON.stringify(o6));
// I7: instance escaped to unknown code before and in the loop
const i7 = new B(); const sink = [];
(globalThis.__esc = (o) => { sink.push(o); o["e" + sink.length] = sink.length; return o; })(i7);
const s7 = [];
for (const k in i7) { s7.push(k); globalThis.__esc(i7); }
log("I7", s7.join(","), Object.keys(i7).length);
// I8: enumerable name written on a superclass prototype by computed key
function chain(name) { A.prototype[name] = function () { return name; }; }
chain("c1"); chain("c2");
const i8 = new B(); const s8 = [];
for (const k in i8) s8.push(k + ":" + typeof i8[k]);
log("I8", s8.join(","));
// I9: async body
(async () => { const i9 = new B(); const s9 = []; for (const k in i9) { await null; s9.push(k); if (k === "x") i9.late = 1; } log("I9", s9.join(",")); console.log(out.join("\n")); })();
