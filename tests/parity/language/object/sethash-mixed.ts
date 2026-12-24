// @ts-nocheck
// SETHASH: strings beside numbers, number-like strings, symbols, objects and bigints in one Set.
const s = new Set();
for (let i = 0; i < 30; i++) { s.add(i); s.add("" + i); }
console.log(s.size, s.has(1), s.has("1"), s.has(1.0), s.has("1.0"), s.has("01"), s.has(29), s.has("29"));
s.add(-0); s.add("-0"); s.add(NaN); s.add("NaN"); s.add(Infinity); s.add("Infinity");
console.log(s.has(0), s.has(-0), s.has("0"), s.has("-0"), s.has(NaN), s.has("NaN"), s.has(Infinity), s.has("Infinity"));
const sym = Symbol("1"), o = { k: "1" }, b = 1n;
s.add(sym); s.add(o); s.add(b); s.add("1n");
console.log(s.has(sym), s.has(Symbol("1")), s.has(o), s.has({ k: "1" }), s.has(1n), s.has(b), s.has("1n"), s.has(String(b)));
console.log(s.delete("1"), s.has("1"), s.has(1), s.delete(1), s.has(1), s.has("1"), s.size);
s.add(String(1)); s.add(1);
const order = [...s].slice(-4).map((v) => typeof v + ":" + String(v));
console.log(order.join(","));
const t = new Set(["true", true, "null", null, "undefined", undefined, "", 0]);
for (let i = 0; i < 12; i++) t.add("p" + i);
console.log(t.size, t.has(true), t.has("true"), t.has(null), t.has("null"), t.has(undefined), t.has("undefined"), t.has(""), t.has(0), t.has(false));
