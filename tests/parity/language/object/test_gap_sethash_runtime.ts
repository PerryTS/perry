// @ts-nocheck
// SETHASH: runtime-built string Sets: every length 0..40 (inline vs heap, the same text built
// two ways), property-name strings vs built ones, deletes, regrowth past several doublings.
const s = new Set();
const mk = (n, c) => { let t = ""; for (let i = 0; i < n; i++) t += String.fromCharCode(97 + ((i * c) % 26)); return t; };
for (let n = 0; n <= 40; n++) s.add(mk(n, 3));
let h = 0;
for (let n = 0; n <= 40; n++) { const t = mk(n, 3); if (s.has(t) && s.has(t.split("").join("")) && s.has((t + "!").slice(0, n))) h++; }
console.log(s.size, h, s.has(mk(5, 5)), s.has(mk(17, 5)), s.has("abc"));
for (let n = 0; n <= 40; n += 3) s.delete(mk(n, 3));
let left = 0;
for (let n = 0; n <= 40; n++) if (s.has(mk(n, 3))) left++;
console.log(s.size, left);
const g = new Set();
for (let i = 0; i < 5000; i++) g.add("k" + i + "_" + (i % 7));
let gh = 0, gm = 0;
for (let i = 0; i < 6000; i++) { if (g.has("k" + i + "_" + (i % 7))) gh++; if (g.has("k" + i + "_" + ((i + 1) % 7))) gm++; }
console.log(g.size, gh, gm);
for (let i = 0; i < 5000; i += 2) g.delete("k" + i + "_" + (i % 7));
for (let i = 0; i < 2000; i++) g.add("z" + i);
let after = 0;
for (let i = 0; i < 5000; i++) if (g.has("k" + i + "_" + (i % 7))) after++;
console.log(g.size, after, g.has("z1999"), g.has("z2000"), [...g][0], [...g][g.size - 1]);
const o = { alpha: 1, beta: 2, gamma_delta_epsilon: 3, k1_1: 4 };
for (const k of Object.keys(o)) console.log(k, g.has(k), s.has(k));
for (const k of Object.keys(o)) g.add(k);
console.log(g.has("al" + "pha"), g.has("gamma_" + "delta_epsilon"), g.has(["k1", "1"].join("_")));
const u = new Set();
for (const t of ["é", "日本", "a\u0000b", "😀", "ab́", "x".repeat(300)]) u.add(t);
for (let i = 0; i < 20; i++) u.add("pad" + i);
console.log(u.has("é"), u.has("é"), u.has("日" + "本"), u.has("a\u0000" + "b"), u.has("\ud83d" + "\ude00"), u.has("x".repeat(299) + "x"), u.has("x".repeat(299)));
s.clear();
for (let r = 0; r < 3; r++) { for (let i = 0; i < 100; i++) s.add("r" + i); for (let i = 0; i < 100; i += 3) s.delete("r" + i); }
let rr = 0; for (let i = 0; i < 100; i++) if (s.has("r" + i)) rr++;
console.log(s.size, rr);
