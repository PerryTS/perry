// @ts-nocheck
// Object.keys and object spread over objects filled by computed keys (overflow-table
// receivers): verbatim copies must hold only for plain string-keyed data tables.
const K = (process.argv.length > 99 ? "q" : "a,b,c,d,e,f,g,h,i,j").split(",");
function mk(n, base) { const o = {}; for (let j = 0; j < n; j++) o[K[j]] = base + j; return o; }
function ln(o) { return Object.keys(o).map((k) => k + "=" + String(o[k])).join(","); }
function ks(o) { return Object.keys(o).join(","); }
function sp(o) { const t = { ...o }; return ln(t) + "#" + Object.getOwnPropertySymbols(t).length; }
function fi(o) { const s = []; for (const k in o) s.push(k); return s.join(","); }
function sizes(base) { const r = []; for (let n = 0; n <= 10; n++) { const o = mk(n, base); r.push(n + ":" + ks(o) + "/" + sp(o) + "/" + fi({ ...o })); } return r.join(" "); }
function del(base) { const o = mk(6, base); delete o[K[1]]; delete o[K[4]]; const a = ks(o) + "/" + sp(o); o[K[1]] = 77; return a + "/" + ks(o) + "/" + sp(o); }
function delAll(base) { const o = mk(3, base); for (let j = 0; j < 3; j++) delete o[K[j]]; return "[" + ks(o) + "]" + sp(o) + "/" + Object.keys(o).length; }
function grow(base) { const o = mk(3, base); for (let q = 0; q < 40; q++) o["x" + q] = q; delete o.x3; const t = { ...o }; return Object.keys(o).length + ":" + Object.keys(t).length + ":" + ks(t).slice(0, 40) + ":" + t.x39; }
const S = Symbol("s");
function sym(base) { const o = mk(3, base); o[S] = 9; const t = { ...o }; return ks(o) + "/" + sp(o) + "/" + String(t[S]); }
function idx(base) { const o = mk(2, base); const names = ["10", "1", "01", "-1", "1.5", "4294967295", "2"]; for (let j = 0; j < names.length; j++) o[names[j]] = j; return ks(o) + "/" + ks({ ...o }) + "/" + fi(o); }
function under(base) { const o = mk(2, base); o["_x"] = 1; o["#y"] = 2; o["$z"] = 3; o["constructor"] = 4; return ks(o) + "/" + sp(o); }
function acc(base) { const o = mk(3, base); let calls = 0; Object.defineProperty(o, "g", { get() { calls++; return 5; }, enumerable: true, configurable: true }); const t = { ...o }; return ks(o) + "/" + ln(t) + "/" + calls + "/" + typeof Object.getOwnPropertyDescriptor(t, "g").get; }
function nonEnum(base) { const o = mk(4, base); Object.defineProperty(o, K[1], { enumerable: false }); return ks(o) + "/" + sp(o) + "/" + fi(o); }
function plainDefine(base) { const o = mk(4, base); Object.defineProperty(o, K[2], { value: 42, writable: true, enumerable: true, configurable: true }); return ks(o) + "/" + sp(o); }
function readOnly(base) { const o = mk(3, base); Object.defineProperty(o, K[0], { writable: false }); const t = { ...o }; t[K[0]] = 1; return sp(o) + "/" + t[K[0]] + "/" + Object.getOwnPropertyDescriptor(t, K[0]).writable; }
function frozen(base) { const o = mk(4, base); Object.freeze(o); const t = { ...o }; t[K[0]] = 100; t.z = 1; return ks(o) + "/" + ln(t) + "/" + Object.isFrozen(t); }
function nullProto(base) { const o = Object.create(null); for (let j = 0; j < 4; j++) o[K[j]] = base + j; const t = { ...o }; return ks(o) + "/" + ln(t) + "/" + (Object.getPrototypeOf(t) === Object.prototype); }
function mutGetter(base, mode) { const o = mk(4, base); Object.defineProperty(o, "m", { get() { if (mode === 0) delete o[K[3]]; else if (mode === 1) o.late = 1; else o[K[3]] = 99; return "M"; }, enumerable: true, configurable: true }); const t = { ...o }; return ln(t) + "|" + ks(o); }
function mutGetterFirst(base) { const o = {}; Object.defineProperty(o, "m", { get() { delete o[K[1]]; o[K[2]] = 50; return "M"; }, enumerable: true, configurable: true }); for (let j = 0; j < 4; j++) o[K[j]] = base + j; return ln({ ...o }) + "|" + ks(o); }
function tails(base) { const o = mk(4, base); const t1 = { ...o, z: 1, a: "A" }; const t2 = { p: 0, ...o }; const t3 = { ...o, ...o }; return ln(t1) + "/" + ln(t2) + "/" + ln(t3); }
function indep(base) { const o = mk(4, base); const t = { ...o }; t[K[0]] = "T"; delete t[K[1]]; t.n = 1; o[K[2]] = "O"; const k = Object.keys(o); k.push("zz"); return ln(o) + "/" + ln(t) + "/" + ks(o) + "/" + k.length; }
function chain(base) { const o = mk(5, base); let t = o; for (let r = 0; r < 4; r++) { t = { ...t }; t["r" + r] = r; } delete t[K[0]]; return ln(t) + "/" + ks({ ...t }); }
function protoKeys(base) { const p = mk(2, base); const o = Object.create(p); for (let j = 2; j < 5; j++) o[K[j]] = j; return ks(o) + "/" + sp(o) + "/" + fi(o); }
function proto__(base) { const o = mk(2, base); o["__proto__"] = 5; return ks(o) + "/" + sp(o); }
function many(base) { let acc = 0; const pool = []; for (let i = 0; i < 16; i++) pool.push(mk(1 + (i % 9), base + i)); for (let r = 0; r < 2000; r++) { const o = pool[r & 15]; acc += Object.keys(o).length; const t = { ...o }; acc += t[K[0]]; } return acc; }
function keysThenMut(base) { const o = mk(4, base); const a = Object.keys(o); o[K[0]] = 5; delete o[K[1]]; o.zz = 1; return a.join(",") + "/" + ks(o) + "/" + Object.values(o).join(",") + "/" + JSON.stringify(Object.entries({ ...o })); }
const out = [];
for (let r = 0; r < 3; r++) {
  const b = 100 * r;
  out.push(sizes(b), del(b), delAll(b), grow(b), sym(b), idx(b), under(b), acc(b), nonEnum(b), plainDefine(b), readOnly(b), frozen(b), nullProto(b));
  out.push(mutGetter(b, 0), mutGetter(b, 1), mutGetter(b, 2), mutGetterFirst(b), tails(b), indep(b), chain(b), protoKeys(b), proto__(b), many(b), keysThenMut(b));
}
console.log(out.join("\n"));
