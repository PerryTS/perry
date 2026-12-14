// ARGALLOC witness: element reads of escaped arguments objects through the
// generic indexed read (the in-line born-element arm and its fallbacks).
function rd(a: any, i: any): any { return a[i]; }
function keep(): any { return arguments; }
function keepS(): any { "use strict"; return arguments; }
function show(v: any): string {
  if (typeof v === "object" && v !== null) return "obj:" + JSON.stringify(v);
  if (typeof v === "function") return "fn:" + v.name;
  if (Object.is(v, -0)) return "-0";
  return typeof v + ":" + String(v);
}
function all(tag: string, a: any): void {
  const out: string[] = [];
  for (const i of [0, 1, 2, 3, 4, 5, -1, 1.5, "1", "2"]) out.push(show(rd(a, i)));
  console.log(tag, a.length, out.join(" "));
}
all("ints", keep(1, 2, 3));
all("mixed", keep(1.5, "s", { k: 1 }, [7], null, undefined));
all("special", keep(NaN, -0, true, Infinity, -Infinity));
all("strict", keepS("a", { b: 2 }, 3));
all("none", keep());
function mapped(a: any, b: any): any { a = "changed"; return arguments; }
all("mapped", mapped(1, 2));
function mappedLater(a: any, b: any): any { const r = arguments; b = 77; return r; }
all("mappedLater", mappedLater(1, 2));
const st = keep(1, 2, 3); st[1] = "stored";
all("stored", st);
const dl = keep(1, 2, 3); delete dl[1];
all("deleted", dl);
const ak = keep(1, 2, 3); ak.extra = 9;
all("addedKey", ak);
const dp = keep(1, 2, 3); Object.defineProperty(dp, 0, { get() { return "getter"; } });
all("defined", dp);
const fz = keep(4, 5); Object.freeze(fz);
all("frozen", fz);
const ps = keep(1, 2); Object.setPrototypeOf(ps, { 3: "proto3" });
all("protoSet", ps);
let t = 0;
for (let i = 0; i < 50000; i++) {
  const a = keep(i, i * 2, "x");
  t = (t + rd(a, 0) + rd(a, 1) + (rd(a, 2) === "x" ? 1 : 0) + (rd(a, 3) === undefined ? 1 : 0)) % 1000003;
}
console.log("loop", t);
