// @ts-nocheck
// SETRW: certified Map has/delete on a module binding: hits, misses, return values, size, NaN / -0 keys.
const m = new Map();
for (let i = 0; i < 40; i++) m.set("k" + i, i);
m.set(NaN, "nan"); m.set(0, "zero"); m.set(1.5, "x");
let hits = 0;
for (let i = 0; i < 60; i++) if (m.has("k" + i)) hits++;
console.log(hits, m.has(NaN), m.has(-0), m.has(0), m.has(1.5), m.has("1.5"), m.has(undefined));
console.log(m.delete("k3"), m.delete("k3"), m.has("k3"), m.size);
console.log(m.delete(-0), m.has(0), m.delete(NaN), m.has(NaN), m.size);
const r = m.has("k4");
console.log(typeof r, r === true, typeof m.delete("nope"));
const k = {}; m.set(k, 1);
console.log(m.has(k), m.has({}), m.delete(k), m.has(k));
let order = [];
const mk = () => { order.push("recv"); return m; };
const key = () => { order.push("key"); return "k5"; };
console.log(mk().has(key()), mk().delete(key()), order.join(","));
for (let i = 0; i < 40; i++) m.delete("k" + i);
console.log(m.size, [...m.keys()].map(String).join(","));
console.log(m.has(), m.delete(), m.has("k5", "extra"), m.delete("zz", 1));
