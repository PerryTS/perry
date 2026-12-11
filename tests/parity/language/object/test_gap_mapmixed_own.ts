// @ts-nocheck
// MAPMIXED: a Map with an own `get`, a Map whose prototype was replaced, beside a literal: the own/proto method runs.
const lit = { get(k) { return "lit"; }, set(k, v) { return this; } };
const own = new Map();
own.get = function (k) { return "own:" + k; };
const plain = new Map();
const out = [];
for (let i = 0; i < 6; i++) { const r = [lit, own, plain][i % 3]; r.set("k", i); out.push(String(r.get("k"))); }
console.log(out.join(","));
const relinked = new Map();
Object.setPrototypeOf(relinked, { get(k) { return "relinked"; }, set() { return "rs"; } });
const out2 = [];
for (let i = 0; i < 4; i++) { const r = [relinked, lit, new Map()][i % 3]; out2.push(String(r.set("x", 1)), String(r.get("x"))); }
console.log(out2.join(","));
