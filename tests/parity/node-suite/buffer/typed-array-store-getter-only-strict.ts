"use strict";
// %TypedArray%.prototype length, buffer, byteLength and byteOffset are
// getters without a setter: in strict code a store throws a TypeError and
// creates no own property, through literal and computed keys alike.
function lit(t: any): string {
  const r: string[] = [];
  try { t.length = 1; r.push("no throw"); } catch (e) { r.push((e as any).constructor.name); }
  try { t.byteLength = 1; r.push("no throw"); } catch (e) { r.push((e as any).constructor.name); }
  try { t.byteOffset = 1; r.push("no throw"); } catch (e) { r.push((e as any).constructor.name); }
  try { t.buffer = null; r.push("no throw"); } catch (e) { r.push((e as any).constructor.name); }
  return r.join(",");
}
function comp(t: any, k: string): string {
  try { t[k] = 1; return k + ":no throw"; } catch (e) { return k + ":" + (e as any).constructor.name; }
}
const keys = ["length", "buffer", "byteLength", "byteOffset"];
for (const t of [new Uint8Array(4), new Float64Array(2), new Int32Array(new ArrayBuffer(16), 4, 2)] as any[]) {
  console.log(lit(t), keys.map((k) => comp(t, k)).join(" "), t.length, t.byteLength, t.byteOffset, Object.keys(t).join("|"));
}
let n = 0;
const u: any = new Uint16Array(3);
for (let i = 0; i < 3; i++) { try { u["length"] = i; } catch (_) { n++; } }
console.log("loop throws", n, u.length, Object.getOwnPropertyNames(u).join("|"));
