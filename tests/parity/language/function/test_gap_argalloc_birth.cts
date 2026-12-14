// ARGALLOC witness: arguments objects born young under GC pressure (births
// while a collection marks), sloppy and strict interleaved, kept and read
// back through every observer of the birth facts.
function keep(): any { return arguments; }
function keepS(): any { "use strict"; return arguments; }
function facts(o: any): string {
  const d = Object.getOwnPropertyDescriptor(o, "length")!;
  const c = Object.getOwnPropertyDescriptor(o, "callee");
  const it = Object.getOwnPropertyDescriptor(o, Symbol.iterator)!;
  return [Object.keys(o).join(","), Object.getOwnPropertyNames(o).join(","), d.enumerable, d.writable, d.configurable,
    c ? (c.get ? "accessor" : "data") + c.enumerable + c.configurable : "none",
    it.enumerable, it.value === Array.prototype.values, Object.prototype.toString.call(o)].join(";");
}
console.log("sloppy", facts(keep(1, 2)));
console.log("strict", facts(keepS(1, 2)));
const kept: any[] = [];
const junk: any[] = [];
let sum = 0;
for (let i = 0; i < 300000; i++) {
  const a = (i & 1) ? keepS(i, { v: i }, "s" + (i % 7)) : keep(i, { v: i }, "s" + (i % 7));
  junk[i & 1023] = { big: new Array(16).fill(i), s: "j" + i };
  if (i % 997 === 0) kept.push(a);
  sum = (sum + a[0] + a[1].v + a[2].length + a.length) % 1000003;
}
console.log("sum", sum, kept.length);
let check = 0, bad = 0;
for (const a of kept) {
  if (a[1].v !== a[0] || a[2] !== "s" + (a[0] % 7) || a.length !== 3) bad++;
  check = (check + a[0] + [...a].length) % 1000003;
}
console.log("kept", check, bad, facts(kept[5]), facts(kept[6]));
console.log("strictCallee", (() => { try { return kept[1].callee; } catch (e) { return (e as any).constructor.name; } })());
console.log("sloppyCallee", kept[0].callee === keep);
function* gen(): any { const a = arguments; yield a.length; yield a[1]; yield [...a].join("|"); }
console.log("gen", [...gen(1, "two", 3)].join(","));
function relay(): any { return keep.apply(null, arguments as any); }
console.log("relay", facts(relay(1, 2, 3)), relay(1, 2, 3)[2]);
const big: number[] = []; for (let i = 0; i < 3000; i++) big.push(i * 3);
const ab = keep.apply(null, big);
console.log("big", ab.length, ab[0], ab[2999], facts(ab).length);
const holey = keep.apply(null, [, 5, , 7] as any);
console.log("holey", holey.length, holey[0], holey[1], 0 in holey, Object.keys(holey).join(","));
