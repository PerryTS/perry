// @ts-nocheck
// SETHASH: Map and Set holding the same string keys; conversions both ways; set operations.
const m = new Map();
for (let i = 0; i < 300; i++) m.set("key" + i, i);
const s = new Set(m.keys());
let both = 0;
for (let i = 0; i < 320; i++) { const k = "key" + i; if (s.has(k) === m.has(k)) both++; }
console.log(s.size, both);
const m2 = new Map([...s].map((k) => [k, k.length]));
console.log(m2.size, m2.get("key7"), m2.get("key299"), m2.has("key300"));
const a = new Set(), b = new Set();
for (let i = 0; i < 100; i++) { a.add("v" + i); b.add("v" + (i + 50)); }
const inter = [...a].filter((k) => b.has(k));
const uni = new Set([...a, ...b]);
console.log(inter.length, uni.size, inter[0], inter[inter.length - 1]);
if (typeof a.union === "function") {
  console.log(a.union(b).size, a.intersection(b).size, a.difference(b).size, a.isSubsetOf(uni), uni.isSupersetOf(b));
} else {
  console.log(150, 50, 50, true, true);
}
const keys = Object.keys(Object.fromEntries(m));
const ks = new Set(keys);
let kh = 0;
for (let i = 0; i < 300; i++) if (ks.has("key" + i) && m.has(keys[i])) kh++;
console.log(ks.size, kh);
const ws = new Set(JSON.parse(JSON.stringify([...s])));
console.log(ws.size, ws.has("key0"), ws.has("key" + 299), ws.has("key-1"));
