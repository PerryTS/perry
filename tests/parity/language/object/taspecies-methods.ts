const LOG: string[] = [];
function log(s: string) { LOG.push(s); }
function desc(v: any): string {
  if (v === undefined) return "u";
  if (v instanceof ArrayBuffer) return "buf" + v.byteLength;
  if (typeof v === "object" && v !== null && typeof v.length === "number") return "arr" + v.length;
  return typeof v + ":" + String(v);
}
function res(label: string, r: any, x: any, C: any) {
  let s = label + " -> ";
  if (r && typeof r === "object" && ArrayBuffer.isView(r)) {
    s += r.constructor.name + " sub=" + (r instanceof C) + " same=" + (r instanceof x.constructor) + " shared=" + (r.buffer === x.buffer) + " [" + Array.from(r).join(",") + "]";
  } else s += "value " + String(r);
  if (LOG.length) s += " log=" + LOG.join(";");
  LOG.length = 0;
  console.log(s);
}
function err(label: string, e: any) {
  let s = label + " -> throws " + (e && e.constructor ? e.constructor.name : String(e));
  if (LOG.length) s += " log=" + LOG.join(";");
  LOG.length = 0;
  console.log(s);
}
{
  const x: Int16Array = new Int16Array([1, 2, 3, 4]);
  try { const r = x.slice(1, 3); res("plain.slice", r, x, Int16Array); } catch (e) { err("plain.slice", e); }
  try { const r = x.subarray(1, 3); res("plain.subarray", r, x, Int16Array); } catch (e) { err("plain.subarray", e); }
  try { const r = x.map((v) => v * 2); res("plain.map", r, x, Int16Array); } catch (e) { err("plain.map", e); }
  try { const r = x.filter((v) => v > 1); res("plain.filter", r, x, Int16Array); } catch (e) { err("plain.filter", e); }
  try { const r = x.slice(); res("plain.slice0", r, x, Int16Array); } catch (e) { err("plain.slice0", e); }
  try { const r = x.subarray(-2); res("plain.subarrayneg", r, x, Int16Array); } catch (e) { err("plain.subarrayneg", e); }
}
class S_sub extends Int16Array {}
{
  const x: S_sub = new S_sub([1, 2, 3, 4]);
  try { const r = x.slice(1, 3); res("sub.slice", r, x, S_sub); } catch (e) { err("sub.slice", e); }
  try { const r = x.subarray(1, 3); res("sub.subarray", r, x, S_sub); } catch (e) { err("sub.subarray", e); }
  try { const r = x.map((v) => v * 2); res("sub.map", r, x, S_sub); } catch (e) { err("sub.map", e); }
  try { const r = x.filter((v) => v > 1); res("sub.filter", r, x, S_sub); } catch (e) { err("sub.filter", e); }
  try { const r = x.slice(); res("sub.slice0", r, x, S_sub); } catch (e) { err("sub.slice0", e); }
  try { const r = x.subarray(-2); res("sub.subarrayneg", r, x, S_sub); } catch (e) { err("sub.subarrayneg", e); }
}
class S_subctor extends Int16Array { constructor(a: any, b: any, c: any) { log("ctor(" + desc(a) + "," + desc(b) + "," + desc(c) + ")"); super(a, b, c); } }
{
  const x: S_subctor = new S_subctor([1, 2, 3, 4]);
  LOG.length = 0;
  try { const r = x.slice(1, 3); res("subctor.slice", r, x, S_subctor); } catch (e) { err("subctor.slice", e); }
  try { const r = x.subarray(1, 3); res("subctor.subarray", r, x, S_subctor); } catch (e) { err("subctor.subarray", e); }
  try { const r = x.map((v) => v * 2); res("subctor.map", r, x, S_subctor); } catch (e) { err("subctor.map", e); }
  try { const r = x.filter((v) => v > 1); res("subctor.filter", r, x, S_subctor); } catch (e) { err("subctor.filter", e); }
  try { const r = x.slice(); res("subctor.slice0", r, x, S_subctor); } catch (e) { err("subctor.slice0", e); }
  try { const r = x.subarray(-2); res("subctor.subarrayneg", r, x, S_subctor); } catch (e) { err("subctor.subarrayneg", e); }
}
class S_spother extends Int16Array { static get [Symbol.species]() { log("species"); return Uint8Array; } }
{
  const x: S_spother = new S_spother([1, 2, 3, 4]);
  try { const r = x.slice(1, 3); res("spother.slice", r, x, S_spother); } catch (e) { err("spother.slice", e); }
  try { const r = x.subarray(1, 3); res("spother.subarray", r, x, S_spother); } catch (e) { err("spother.subarray", e); }
  try { const r = x.map((v) => v * 2); res("spother.map", r, x, S_spother); } catch (e) { err("spother.map", e); }
  try { const r = x.filter((v) => v > 1); res("spother.filter", r, x, S_spother); } catch (e) { err("spother.filter", e); }
  try { const r = x.slice(); res("spother.slice0", r, x, S_spother); } catch (e) { err("spother.slice0", e); }
  try { const r = x.subarray(-2); res("spother.subarrayneg", r, x, S_spother); } catch (e) { err("spother.subarrayneg", e); }
}
class S_spdefprop extends Int16Array {}
Object.defineProperty(S_spdefprop, Symbol.species, { value: Uint8Array });
{
  const x: S_spdefprop = new S_spdefprop([1, 2, 3, 4]);
  try { const r = x.slice(1, 3); res("spdefprop.slice", r, x, S_spdefprop); } catch (e) { err("spdefprop.slice", e); }
  try { const r = x.subarray(1, 3); res("spdefprop.subarray", r, x, S_spdefprop); } catch (e) { err("spdefprop.subarray", e); }
  try { const r = x.map((v) => v * 2); res("spdefprop.map", r, x, S_spdefprop); } catch (e) { err("spdefprop.map", e); }
  try { const r = x.filter((v) => v > 1); res("spdefprop.filter", r, x, S_spdefprop); } catch (e) { err("spdefprop.filter", e); }
  try { const r = x.slice(); res("spdefprop.slice0", r, x, S_spdefprop); } catch (e) { err("spdefprop.slice0", e); }
  try { const r = x.subarray(-2); res("spdefprop.subarrayneg", r, x, S_spdefprop); } catch (e) { err("spdefprop.subarrayneg", e); }
}
class S_spundef extends Int16Array { static get [Symbol.species]() { return undefined; } }
{
  const x: S_spundef = new S_spundef([1, 2, 3, 4]);
  try { const r = x.slice(1, 3); res("spundef.slice", r, x, S_spundef); } catch (e) { err("spundef.slice", e); }
  try { const r = x.subarray(1, 3); res("spundef.subarray", r, x, S_spundef); } catch (e) { err("spundef.subarray", e); }
  try { const r = x.map((v) => v * 2); res("spundef.map", r, x, S_spundef); } catch (e) { err("spundef.map", e); }
  try { const r = x.filter((v) => v > 1); res("spundef.filter", r, x, S_spundef); } catch (e) { err("spundef.filter", e); }
  try { const r = x.slice(); res("spundef.slice0", r, x, S_spundef); } catch (e) { err("spundef.slice0", e); }
  try { const r = x.subarray(-2); res("spundef.subarrayneg", r, x, S_spundef); } catch (e) { err("spundef.subarrayneg", e); }
}
class S_spnull extends Int16Array { static get [Symbol.species]() { return null; } }
{
  const x: S_spnull = new S_spnull([1, 2, 3, 4]);
  try { const r = x.slice(1, 3); res("spnull.slice", r, x, S_spnull); } catch (e) { err("spnull.slice", e); }
  try { const r = x.subarray(1, 3); res("spnull.subarray", r, x, S_spnull); } catch (e) { err("spnull.subarray", e); }
  try { const r = x.map((v) => v * 2); res("spnull.map", r, x, S_spnull); } catch (e) { err("spnull.map", e); }
  try { const r = x.filter((v) => v > 1); res("spnull.filter", r, x, S_spnull); } catch (e) { err("spnull.filter", e); }
  try { const r = x.slice(); res("spnull.slice0", r, x, S_spnull); } catch (e) { err("spnull.slice0", e); }
  try { const r = x.subarray(-2); res("spnull.subarrayneg", r, x, S_spnull); } catch (e) { err("spnull.subarrayneg", e); }
}
class S_sparrow extends Int16Array { static get [Symbol.species]() { return () => 1; } }
{
  const x: S_sparrow = new S_sparrow([1, 2, 3, 4]);
  try { const r = x.slice(1, 3); res("sparrow.slice", r, x, S_sparrow); } catch (e) { err("sparrow.slice", e); }
  try { const r = x.subarray(1, 3); res("sparrow.subarray", r, x, S_sparrow); } catch (e) { err("sparrow.subarray", e); }
  try { const r = x.map((v) => v * 2); res("sparrow.map", r, x, S_sparrow); } catch (e) { err("sparrow.map", e); }
  try { const r = x.filter((v) => v > 1); res("sparrow.filter", r, x, S_sparrow); } catch (e) { err("sparrow.filter", e); }
  try { const r = x.slice(); res("sparrow.slice0", r, x, S_sparrow); } catch (e) { err("sparrow.slice0", e); }
  try { const r = x.subarray(-2); res("sparrow.subarrayneg", r, x, S_sparrow); } catch (e) { err("sparrow.subarrayneg", e); }
}
class S_spnum extends Int16Array { static get [Symbol.species]() { return 5; } }
{
  const x: S_spnum = new S_spnum([1, 2, 3, 4]);
  try { const r = x.slice(1, 3); res("spnum.slice", r, x, S_spnum); } catch (e) { err("spnum.slice", e); }
  try { const r = x.subarray(1, 3); res("spnum.subarray", r, x, S_spnum); } catch (e) { err("spnum.subarray", e); }
  try { const r = x.map((v) => v * 2); res("spnum.map", r, x, S_spnum); } catch (e) { err("spnum.map", e); }
  try { const r = x.filter((v) => v > 1); res("spnum.filter", r, x, S_spnum); } catch (e) { err("spnum.filter", e); }
  try { const r = x.slice(); res("spnum.slice0", r, x, S_spnum); } catch (e) { err("spnum.slice0", e); }
  try { const r = x.subarray(-2); res("spnum.subarrayneg", r, x, S_spnum); } catch (e) { err("spnum.subarrayneg", e); }
}
class Short_Int16Array extends Int16Array { constructor(a: any, b: any, c: any) { log("short(" + desc(a) + ")"); super(1); } }
class S_spshort extends Int16Array { static get [Symbol.species]() { return Short_Int16Array; } }
{
  const x: S_spshort = new S_spshort([1, 2, 3, 4]);
  try { const r = x.slice(1, 3); res("spshort.slice", r, x, S_spshort); } catch (e) { err("spshort.slice", e); }
  try { const r = x.subarray(1, 3); res("spshort.subarray", r, x, S_spshort); } catch (e) { err("spshort.subarray", e); }
  try { const r = x.map((v) => v * 2); res("spshort.map", r, x, S_spshort); } catch (e) { err("spshort.map", e); }
  try { const r = x.filter((v) => v > 1); res("spshort.filter", r, x, S_spshort); } catch (e) { err("spshort.filter", e); }
  try { const r = x.slice(); res("spshort.slice0", r, x, S_spshort); } catch (e) { err("spshort.slice0", e); }
  try { const r = x.subarray(-2); res("spshort.subarrayneg", r, x, S_spshort); } catch (e) { err("spshort.subarrayneg", e); }
}
function Plain_Int16Array(n: any) { log("plain(" + desc(n) + ")"); return { length: 9 }; }
class S_spplain extends Int16Array { static get [Symbol.species]() { return Plain_Int16Array; } }
{
  const x: S_spplain = new S_spplain([1, 2, 3, 4]);
  try { const r = x.slice(1, 3); res("spplain.slice", r, x, S_spplain); } catch (e) { err("spplain.slice", e); }
  try { const r = x.subarray(1, 3); res("spplain.subarray", r, x, S_spplain); } catch (e) { err("spplain.subarray", e); }
  try { const r = x.map((v) => v * 2); res("spplain.map", r, x, S_spplain); } catch (e) { err("spplain.map", e); }
  try { const r = x.filter((v) => v > 1); res("spplain.filter", r, x, S_spplain); } catch (e) { err("spplain.filter", e); }
  try { const r = x.slice(); res("spplain.slice0", r, x, S_spplain); } catch (e) { err("spplain.slice0", e); }
  try { const r = x.subarray(-2); res("spplain.subarrayneg", r, x, S_spplain); } catch (e) { err("spplain.subarrayneg", e); }
}
class S_spcross extends Int16Array { static get [Symbol.species]() { return BigInt64Array; } }
{
  const x: S_spcross = new S_spcross([1, 2, 3, 4]);
  try { const r = x.slice(1, 3); res("spcross.slice", r, x, S_spcross); } catch (e) { err("spcross.slice", e); }
  try { const r = x.subarray(1, 3); res("spcross.subarray", r, x, S_spcross); } catch (e) { err("spcross.subarray", e); }
  try { const r = x.map((v) => v * 2); res("spcross.map", r, x, S_spcross); } catch (e) { err("spcross.map", e); }
  try { const r = x.filter((v) => v > 1); res("spcross.filter", r, x, S_spcross); } catch (e) { err("spcross.filter", e); }
  try { const r = x.slice(); res("spcross.slice0", r, x, S_spcross); } catch (e) { err("spcross.slice0", e); }
  try { const r = x.subarray(-2); res("spcross.subarrayneg", r, x, S_spcross); } catch (e) { err("spcross.subarrayneg", e); }
}
class G_Int16Array extends Int16Array { constructor(a: any, b: any, c: any) { log("g(" + desc(a) + "," + desc(b) + "," + desc(c) + ")"); super(a, b, c); } }
{
  const x: Int16Array = new Int16Array([1, 2, 3, 4]);
  Object.defineProperty(x, "constructor", { get() { log("getctor"); return G_Int16Array; } });
  try { const r = x.slice(1, 3); res("ctorget.slice", r, x, G_Int16Array); } catch (e) { err("ctorget.slice", e); }
  try { const r = x.subarray(1, 3); res("ctorget.subarray", r, x, G_Int16Array); } catch (e) { err("ctorget.subarray", e); }
  try { const r = x.map((v) => v * 2); res("ctorget.map", r, x, G_Int16Array); } catch (e) { err("ctorget.map", e); }
  try { const r = x.filter((v) => v > 1); res("ctorget.filter", r, x, G_Int16Array); } catch (e) { err("ctorget.filter", e); }
  try { const r = x.slice(); res("ctorget.slice0", r, x, G_Int16Array); } catch (e) { err("ctorget.slice0", e); }
  try { const r = x.subarray(-2); res("ctorget.subarrayneg", r, x, G_Int16Array); } catch (e) { err("ctorget.subarrayneg", e); }
}
{
  const x: Int16Array = new Int16Array([1, 2, 3, 4]);
  Object.defineProperty(x, "constructor", { value: undefined });
  try { const r = x.slice(1, 3); res("ctorundef.slice", r, x, Int16Array); } catch (e) { err("ctorundef.slice", e); }
  try { const r = x.subarray(1, 3); res("ctorundef.subarray", r, x, Int16Array); } catch (e) { err("ctorundef.subarray", e); }
  try { const r = x.map((v) => v * 2); res("ctorundef.map", r, x, Int16Array); } catch (e) { err("ctorundef.map", e); }
  try { const r = x.filter((v) => v > 1); res("ctorundef.filter", r, x, Int16Array); } catch (e) { err("ctorundef.filter", e); }
  try { const r = x.slice(); res("ctorundef.slice0", r, x, Int16Array); } catch (e) { err("ctorundef.slice0", e); }
  try { const r = x.subarray(-2); res("ctorundef.subarrayneg", r, x, Int16Array); } catch (e) { err("ctorundef.subarrayneg", e); }
}
{
  const x: Int16Array = new Int16Array([1, 2, 3, 4]);
  Object.defineProperty(x, "constructor", { value: 7 });
  try { const r = x.slice(1, 3); res("ctornum.slice", r, x, Int16Array); } catch (e) { err("ctornum.slice", e); }
  try { const r = x.subarray(1, 3); res("ctornum.subarray", r, x, Int16Array); } catch (e) { err("ctornum.subarray", e); }
  try { const r = x.map((v) => v * 2); res("ctornum.map", r, x, Int16Array); } catch (e) { err("ctornum.map", e); }
  try { const r = x.filter((v) => v > 1); res("ctornum.filter", r, x, Int16Array); } catch (e) { err("ctornum.filter", e); }
  try { const r = x.slice(); res("ctornum.slice0", r, x, Int16Array); } catch (e) { err("ctornum.slice0", e); }
  try { const r = x.subarray(-2); res("ctornum.subarrayneg", r, x, Int16Array); } catch (e) { err("ctornum.subarrayneg", e); }
}
{
  const x: Int16Array = new Int16Array([1, 2, 3, 4]);
  Object.defineProperty(x, "constructor", { value: { [Symbol.species]: Uint8Array } });
  try { const r = x.slice(1, 3); res("ctorobj.slice", r, x, Uint8Array); } catch (e) { err("ctorobj.slice", e); }
  try { const r = x.subarray(1, 3); res("ctorobj.subarray", r, x, Uint8Array); } catch (e) { err("ctorobj.subarray", e); }
  try { const r = x.map((v) => v * 2); res("ctorobj.map", r, x, Uint8Array); } catch (e) { err("ctorobj.map", e); }
  try { const r = x.filter((v) => v > 1); res("ctorobj.filter", r, x, Uint8Array); } catch (e) { err("ctorobj.filter", e); }
  try { const r = x.slice(); res("ctorobj.slice0", r, x, Uint8Array); } catch (e) { err("ctorobj.slice0", e); }
  try { const r = x.subarray(-2); res("ctorobj.subarrayneg", r, x, Uint8Array); } catch (e) { err("ctorobj.subarrayneg", e); }
}
class P_Int16Array extends Int16Array {}
{
  const x: Int16Array = new Int16Array([1, 2, 3, 4]);
  Object.setPrototypeOf(x, P_Int16Array.prototype);
  try { const r = x.slice(1, 3); res("protolink.slice", r, x, P_Int16Array); } catch (e) { err("protolink.slice", e); }
  try { const r = x.subarray(1, 3); res("protolink.subarray", r, x, P_Int16Array); } catch (e) { err("protolink.subarray", e); }
  try { const r = x.map((v) => v * 2); res("protolink.map", r, x, P_Int16Array); } catch (e) { err("protolink.map", e); }
  try { const r = x.filter((v) => v > 1); res("protolink.filter", r, x, P_Int16Array); } catch (e) { err("protolink.filter", e); }
  try { const r = x.slice(); res("protolink.slice0", r, x, P_Int16Array); } catch (e) { err("protolink.slice0", e); }
  try { const r = x.subarray(-2); res("protolink.subarrayneg", r, x, P_Int16Array); } catch (e) { err("protolink.subarrayneg", e); }
}
{
  const x: Int16Array = new Int16Array(new ArrayBuffer(Int16Array.BYTES_PER_ELEMENT * 6), Int16Array.BYTES_PER_ELEMENT, 4);
  x.set([1, 2, 3, 4]);
  try { const r = x.slice(1, 3); res("view.slice", r, x, Int16Array); } catch (e) { err("view.slice", e); }
  try { const r = x.subarray(1, 3); res("view.subarray", r, x, Int16Array); } catch (e) { err("view.subarray", e); }
  try { const r = x.map((v) => v * 2); res("view.map", r, x, Int16Array); } catch (e) { err("view.map", e); }
  try { const r = x.filter((v) => v > 1); res("view.filter", r, x, Int16Array); } catch (e) { err("view.filter", e); }
  try { const r = x.slice(); res("view.slice0", r, x, Int16Array); } catch (e) { err("view.slice0", e); }
  try { const r = x.subarray(-2); res("view.subarrayneg", r, x, Int16Array); } catch (e) { err("view.subarrayneg", e); }
}
