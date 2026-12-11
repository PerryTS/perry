// @ts-nocheck
// SETRW: a Set of strings past the small extent: built vs literal text, short vs long, add twice,
// has after delete, Object.keys strings, symbols, String objects and numbers in the same Set.
const t = new Set();
const K = [];
for (let i = 0; i < 200; i++) K.push("w" + (i * 7) + "_" + (i & 3));
for (const k of K) t.add(k);
let hits = 0;
for (let i = 0; i < 300; i++) if (t.has("w" + (i * 7) + "_" + (i & 3))) hits++;
console.log(t.size, hits);
t.add("abc"); t.add("ab" + "c"); t.add(["a", "b", "c"].join(""));
console.log(t.size, t.has("abc"), t.has("a" + "bc"), t.has("abcd".slice(0, 3)), t.has("ab"));
const obj = { alpha: 1, beta: 2, w0_0: 3 };
for (const k of Object.keys(obj)) console.log(k, t.has(k));
t.add("alpha");
console.log(t.has(Object.keys(obj)[0]), t.has("al" + "pha"));
const sym = Symbol("abc"), sym2 = Symbol("");
t.add(sym); t.add(sym2);
console.log(t.has(sym), t.has(Symbol("abc")), t.has(""), t.has(sym2));
t.add("");
console.log(t.has(""), t.has(sym2), t.size);
const so = new String("abc");
console.log(t.has(so), t.has(String(so)), t.has(so.valueOf()));
t.add(7); t.add("7");
console.log(t.has(7), t.has("7"), t.has(7.0), t.has("7.0"));
console.log(t.delete("w0_0"), t.has("w0_0"), t.delete("w0" + "_0"), t.size);
t.add("w" + 0 + "_0");
console.log(t.has("w0_0"), [...t].indexOf("w0_0") === t.size - 1);
for (let i = 0; i < 200; i += 2) t.delete(K[i]);
let left = 0;
for (let i = 0; i < 200; i++) if (t.has("w" + (i * 7) + "_" + (i & 3))) left++;
console.log(left, t.size);
const big = "x".repeat(1000);
t.add(big);
console.log(t.has("x".repeat(999) + "x"), t.has("x".repeat(999)));
const u = new Set(["é", "日本", "a\u0000b"]);
for (let i = 0; i < 40; i++) u.add("n" + i);
console.log(u.has("é"), u.has("é"), u.has("é"), u.has("日" + "本"), u.has("a\u0000" + "b"));
