// F4 F5 F6 F7 F8 F14 F18: receivers the step declines keep the full path
"use strict";
const out = [];
function sloppy(o) { return Function("o", "return delete o.k")(o); }
function tryStrict(f) { try { return String(f()); } catch (e) { return e.constructor.name; } }
const nc = { a: 1, k: 2, z: 3 };
Object.defineProperty(nc, "k", { configurable: false });
out.push(sloppy(nc), tryStrict(() => delete nc.k), Object.keys(nc).join(","));
out.push(String(delete nc.a), Object.keys(nc).join(","), nc.k, nc.z);
const fr = Object.freeze({ a: 1, k: 2 });
out.push(sloppy(fr), tryStrict(() => delete fr.a), Object.keys(fr).join(","));
const se = Object.seal({ a: 1, k: 2 });
out.push(sloppy(se), Object.keys(se).join(","));
const pe = Object.preventExtensions({ a: 1, k: 2, c: 3 });
out.push(String(delete pe.k), Object.keys(pe).join(","), pe.c);
out.push(tryStrict(() => { pe.k = 9; return pe.k; }));
const acc = { a: 1, get k() { return 5; }, c: 3 };
out.push(String(delete acc.k), Object.keys(acc).join(","), acc.c);
const p = { a: 1, b: 2, c: 3 };
const ch = Object.create(p); ch.own = 1;
out.push(ch.b, String("b" in ch));
delete p.b; out.push(String(ch.b), String("b" in ch), Object.keys(p).join(","), ch.c);
const seen = []; for (const k in ch) seen.push(k); out.push(seen.join(","));
class K { m() { return 1; } n() { return 2; } }
const ki = new K(); ki.f = 1; ki.g = 2; ki.h = 3;
out.push(String(delete K.prototype.m), String(typeof ki.m), ki.n());
delete ki.g; out.push(Object.keys(ki).join(","), ki.h);
const arr = [1, 2, 3]; arr.named = 4; arr.other = 5;
out.push(String(delete arr[1]), String(1 in arr), arr.length, tryStrict(() => delete arr.length));
delete arr.named; out.push(Object.keys(arr).join(","), arr.other);
function f(a, b) { return a + b; } f.user = 1; f.other = 2;
out.push(tryStrict(() => delete f.prototype), String(delete f.name), String(f.name), String(delete f.length), f.length);
delete f.user; out.push(String(f.user), f.other, f(1, 2));
out.push(String(delete Math.max), typeof Math.max, String(delete JSON.parse), typeof JSON.parse);
globalThis.gx = 1; out.push(String(delete globalThis.gx), typeof globalThis.gx);
const nul = Object.create(null); nul.a = 1; nul.b = 2; nul.c = 3;
delete nul.a; out.push(Object.keys(nul).join(","), nul.c);
delete nul["c"]; out.push(Object.keys(nul).join(","), nul.b);
const comp = { a: 1, b: 2, c: 3, d: 4 }; const kk = "b";
delete comp[kk]; out.push(Object.keys(comp).join(","));
delete comp.c; out.push(Object.keys(comp).join(","), comp.d, comp.a);
comp.b = 7; out.push(JSON.stringify(comp));
console.log(out.join("\n"));
