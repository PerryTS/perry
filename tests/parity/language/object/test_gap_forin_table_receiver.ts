// @ts-nocheck
// for-in over objects whose keys were all added by computed name (overflow
// table receivers): deletes, adds, attribute changes and growth mid-loop.
function mk(keys, base) { const o = {}; for (let j = 0; j < keys.length; j++) o[keys[j]] = base + j; return o; }
const KS = "a,b,c,d,e".split(",");
const out = [];
function line(o) { const s = []; for (const k in o) s.push(k + "=" + String(o[k])); return s.join(","); }
out.push(line(mk(KS, 1)));
{ const o = mk(KS, 10); const s = []; for (const k in o) { if (k === "b") delete o.d; s.push(k + "=" + o[k]); } out.push(s.join(",")); }
{ const o = mk(KS, 20); const s = []; for (const k in o) { delete o[k]; s.push(k + "=" + o[k]); } out.push(s.join(",") + "|" + Object.keys(o).length); }
{ const o = mk(KS, 30); const s = []; for (const k in o) { if (k === "a") { delete o.c; o.c = 99; for (let q = 0; q < 40; q++) o["x" + q] = q; } s.push(k + "=" + o[k]); } out.push(s.join(",") + "|" + line(o).length); }
{ const o = mk(KS, 40); const s = []; for (const k in o) { if (k === "a") Object.defineProperty(o, "c", { get() { return "G"; }, enumerable: true, configurable: true }); s.push(k + "=" + o[k]); } out.push(s.join(",")); }
{ const o = mk(KS, 50); const s = []; for (const k in o) { if (k === "a") Object.defineProperty(o, "d", { enumerable: false }); s.push(k + "=" + o[k]); } out.push(s.join(",")); }
{ const o = { p: 1, q: 2 }; for (let j = 0; j < KS.length; j++) o[KS[j]] = j; out.push(line(o)); delete o.p; out.push(line(o)); }
{ const o = Object.create(null); for (const k of KS) o[k] = k.toUpperCase(); out.push(line(o)); }
{ const p = mk(["m", "n"], 5); const o = Object.create(p); for (const k of KS) o[k] = k; out.push(line(o)); }
out.push(line(mk(["2", "x", "0", "y", "10"], 1)));
{ const o = {}; const sy = Symbol("s"); o[KS[0]] = 1; o[sy] = 2; o[KS[1]] = 3; out.push(line(o) + "|" + String(o[sy])); }
{ const o = mk(KS, 60); Object.freeze(o); out.push(line(o)); }
{ const o = mk(["a", "b", "c"], 70); const s = []; for (const k in o) for (const j in o) { if (j === "b") delete o.c; s.push(k + j + o[j] + o[k]); } out.push(s.join(",")); }
{ const o = mk(KS, 80); const s = []; for (const k in o) { o.e = "E"; s.push(k + "=" + o[k]); } out.push(s.join(",")); }
{ const o = mk(KS, 90); const c = Object.create(o); out.push(line(o) + "|" + c.a); }
{ const o = mk(KS, 1); Object.defineProperty(o, "b", { get() { return "GB"; }, enumerable: true }); out.push(line(o)); }
{ const o = mk(KS, 1); const s = []; for (let k in o) { const j = k; k = "a"; s.push(j + o[k] + o[j]); } out.push(s.join(",")); }
{ const ks = []; for (let q = 0; q < 100; q++) ks.push("k" + q); const o = mk(ks, 0); let t = 0, c = 0; for (const k in o) { t += o[k]; c++; if (c === 50) delete o.k99; } out.push(t + ":" + c); }
{ const o = mk(KS, 1); let t = 0; for (let r = 0; r < 1000; r++) for (const k in o) t += o[k]; out.push(String(t)); }
{ const pool = []; for (let i = 0; i < 8; i++) pool.push(i & 1 ? mk(KS, i) : { a: i, b: 1, c: 2, d: 3, e: 4 }); let t = 0; for (let i = 0; i < 64; i++) { const o = pool[i & 7]; for (const k in o) t += o[k]; } out.push(String(t)); }
{ const o = mk(KS, 1); const s = []; for (const k in o) { if (k === "a") { Object.defineProperty(o, "b", { writable: false }); } s.push(k + "=" + o[k]); } out.push(s.join(",")); }
{ const o = mk(KS, 1); Object.setPrototypeOf(o, { z: 9 }); const s = []; for (const k in o) s.push(k + "=" + o[k]); out.push(s.join(",")); }
{ const o = mk(KS, 100); const s = []; for (const k in o) { if (k === "a") { delete o.e; o.z = 7; } s.push(k + "=" + o[k]); } out.push(s.join(",") + "|" + line(o)); }
{ const o = mk(KS, 110); const s = []; for (const k in o) { if (k === "a") { delete o.e; delete o.d; } s.push(k + "=" + o[k]); } out.push(s.join(",") + "|" + line(o)); }
{ const o = mk(KS, 120); const s = []; for (const k in o) { if (k === "a") { delete o.e; delete o.d; o.z = 8; o.y = 9; } s.push(k + "=" + o[k]); } out.push(s.join(",") + "|" + line(o)); }
const UK = (process.argv.length > 99 ? "q" : "a,b,c,d,e,z,y").split(",");
function rm(o, k) { delete o[k]; }
function put(o, k, v) { o[k] = v; }
{ const o = mk(UK.slice(0, 5), 130); const s = []; for (const k in o) { if (k === UK[0]) { rm(o, UK[4]); put(o, UK[5], 7); } s.push(k + "=" + o[k]); } out.push(s.join(",") + "|" + line(o)); }
{ const o = mk(UK.slice(0, 5), 140); const s = []; for (const k in o) { if (k === UK[0]) { rm(o, UK[4]); rm(o, UK[3]); } s.push(k + "=" + o[k]); } out.push(s.join(",") + "|" + line(o)); }
{ const o = mk(UK.slice(0, 5), 150); const s = []; for (const k in o) { if (k === UK[0]) { rm(o, UK[4]); rm(o, UK[3]); put(o, UK[5], 8); put(o, UK[6], 9); } s.push(k + "=" + o[k]); } out.push(s.join(",") + "|" + line(o)); }
{ const o = mk(UK.slice(0, 5), 160); const s = []; for (const k in o) { if (k === UK[0]) { rm(o, UK[2]); for (let q = 0; q < 40; q++) put(o, "x" + q, q); put(o, UK[2], 5); } s.push(k + "=" + o[k]); } out.push(s.join(",") + "|" + line(o).length); }
function mut1(base, n) { const o = mk(UK.slice(0, 5), base); const s = []; for (const k in o) { if (k === UK[0]) { for (let q = 0; q < n.length; q++) rm(o, UK[n[q]]); } s.push(k + "=" + o[k]); } return s.join(",") + "|" + line(o); }
function mut2(base) { const o = mk(UK.slice(0, 5), base); const s = []; for (const k in o) { if (k === UK[0]) { rm(o, UK[1]); put(o, UK[5], 7); rm(o, UK[4]); put(o, UK[6], 8); } s.push(k + "=" + o[k]); } return s.join(",") + "|" + line(o); }
function mut3(base) { const o = mk(UK.slice(0, 5), base); const s = []; for (const k in o) { if (k === UK[0]) { rm(o, UK[2]); for (let q = 0; q < 40; q++) put(o, "x" + q, q); put(o, UK[2], 5); } s.push(k + "=" + o[k]); } return s.join(",") + "|" + line(o).length; }
out.push(mut1(200, [1]), mut1(210, [4]), mut1(220, [1, 4]), mut1(230, [3, 4]), mut1(240, [0, 2]), mut2(250), mut3(260));
console.log(out.join("\n"));
