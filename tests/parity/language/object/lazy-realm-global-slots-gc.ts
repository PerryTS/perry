// Lazy realm step 4 under a moving collector: the realm is first touched at
// i == 10 of an allocating loop (its population binds every declared slot of
// the global by a store), and read back by fresh paths after the loop.
let keep: any = null;
let touched: any = null;
for (let i = 0; i < 50; i++) {
  keep = { v: i, next: i % 8 === 0 ? null : keep, s: "s" + i, a: [i, i + 1] };
  if (i === 10) {
    const g: any = globalThis;
    touched = { m: new g["Map"]([[keep, i]]), e: new g["TypeError"]("t" + i), k: keep, p: g["parse" + "Int"] };
  }
}
const g: any = globalThis;
const late = ["Map", "Set", "Array", "Object", "Promise", "Error", "Symbol", "Math", "JSON", "Reflect", "parseInt", "setTimeout"];
console.log("kinds", late.map((n) => typeof g[n]).join(","));
console.log("map", touched.m.get(touched.k), touched.m instanceof Map, touched.m.size);
console.log("error", touched.e instanceof TypeError, touched.e instanceof Error, touched.e.message);
console.log("parseInt", touched.p === parseInt, touched.p("42"), g["parse" + "Int"]("0x10"));
console.log("ns", g["Math"].max(1, 5), g["JSON"].stringify([keep.v]), typeof g["Reflect"].apply);
const d = Object.getOwnPropertyDescriptor(g, "Map")!;
console.log("desc", d.writable, d.enumerable, d.configurable, d.value === Map);
console.log("self", g.globalThis === g, g.global === g, g.NaN !== g.NaN, g.Infinity, g.undefined);
console.log("last", keep.v, keep.s, keep.a.join("-"));
