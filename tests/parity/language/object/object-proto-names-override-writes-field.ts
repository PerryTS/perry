// added_members.ts again, with overrides that write a field whose value the compiler may have proven
class Box { v = 1; w = "a"; bump() { return this.v + 1; } }
const box = new Box(); const rec = { n: 5, s: "k", arr: [1, 2, 3] }; let local = 10;
const row = (n: string, k: string, r: any) => console.log(n, k, r === "mine" ? "mine" : "BUILTIN " + typeof r, box.v, typeof box.v, box.w, box.bump(), rec.n, typeof rec.n, rec.s, rec.arr.length, local, typeof local);
const add = (n: string, P: any, mk: () => any) => { for (const k of ["hasOwnProperty", "propertyIsEnumerable", "valueOf", "isPrototypeOf", "toLocaleString"]) {
  const had = Object.prototype.hasOwnProperty.call(P, k); if (had) continue; box.v = 1; box.w = "a"; rec.n = 5; rec.s = "k"; rec.arr = [1, 2, 3]; local = 10;
  try { P[k] = function (this: any) { box.v = 1.5 as any; box.w = "changed"; (rec as any).n = "text"; rec.s = k; rec.arr = []; (local as any) = "str"; return "mine"; }; } catch (e) { console.log(n, k, "refused"); continue; }
  const o = mk(); let r: any; const before = box.v + rec.n + local;
  try { r = k === "hasOwnProperty" ? o.hasOwnProperty("a") : k === "propertyIsEnumerable" ? o.propertyIsEnumerable("a") : k === "valueOf" ? o.valueOf() : k === "isPrototypeOf" ? o.isPrototypeOf({}) : o.toLocaleString(); } catch (e) { r = "threw"; }
  row(n, k, r); console.log(before, box.v + rec.n + local); } };
add("Array", Array.prototype, () => [1]); add("Map", Map.prototype, () => new Map()); add("Set", Set.prototype, () => new Set()); add("Date", Date.prototype, () => new Date(0)); add("RegExp", RegExp.prototype, () => /a/); add("Promise", Promise.prototype, () => Promise.resolve()); add("String", String.prototype, () => "a"); add("Error", Error.prototype, () => new Error("x")); add("U8", Uint8Array.prototype, () => new Uint8Array(1)); add("F64", Float64Array.prototype, () => new Float64Array(1));
