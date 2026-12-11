function show(label: string, r: any) {
  console.log(label + " -> " + r[Symbol.toStringTag] + " " + r.constructor.name + " [" + Array.from(r).join(",") + "]");
}
function tryit(label: string, f: any) { try { show(label, f()); } catch (e: any) { console.log(label + " -> throws " + e.constructor.name); } }
const C_i8: Int8Array = new Int8Array([1, 2, 3, 4]);
for (const m of ["slice", "subarray"]) tryit("i8." + m, () => C_i8[m](1));
for (const m of ["map", "filter"]) tryit("i8." + m, () => C_i8[m]((v: any) => v));
for (const m of ["slice", "subarray"]) { const r = C_i8[m](2); console.log("i8.bare." + m, r.length); }
for (const m of ["at", "indexOf", "includes"]) { try { console.log("i8." + m, String(C_i8[m](1))); } catch (e: any) { console.log("i8." + m, "throws", e.constructor.name); } }
const C_u8: Uint8Array = new Uint8Array([1, 2, 3, 4]);
for (const m of ["slice", "subarray"]) tryit("u8." + m, () => C_u8[m](1));
for (const m of ["map", "filter"]) tryit("u8." + m, () => C_u8[m]((v: any) => v));
for (const m of ["slice", "subarray"]) { const r = C_u8[m](2); console.log("u8.bare." + m, r.length); }
for (const m of ["at", "indexOf", "includes"]) { try { console.log("u8." + m, String(C_u8[m](1))); } catch (e: any) { console.log("u8." + m, "throws", e.constructor.name); } }
const C_u8c: Uint8ClampedArray = new Uint8ClampedArray([1, 2, 3, 4]);
for (const m of ["slice", "subarray"]) tryit("u8c." + m, () => C_u8c[m](1));
for (const m of ["map", "filter"]) tryit("u8c." + m, () => C_u8c[m]((v: any) => v));
for (const m of ["slice", "subarray"]) { const r = C_u8c[m](2); console.log("u8c.bare." + m, r.length); }
for (const m of ["at", "indexOf", "includes"]) { try { console.log("u8c." + m, String(C_u8c[m](1))); } catch (e: any) { console.log("u8c." + m, "throws", e.constructor.name); } }
const C_i16: Int16Array = new Int16Array([1, 2, 3, 4]);
for (const m of ["slice", "subarray"]) tryit("i16." + m, () => C_i16[m](1));
for (const m of ["map", "filter"]) tryit("i16." + m, () => C_i16[m]((v: any) => v));
for (const m of ["slice", "subarray"]) { const r = C_i16[m](2); console.log("i16.bare." + m, r.length); }
for (const m of ["at", "indexOf", "includes"]) { try { console.log("i16." + m, String(C_i16[m](1))); } catch (e: any) { console.log("i16." + m, "throws", e.constructor.name); } }
const C_u16: Uint16Array = new Uint16Array([1, 2, 3, 4]);
for (const m of ["slice", "subarray"]) tryit("u16." + m, () => C_u16[m](1));
for (const m of ["map", "filter"]) tryit("u16." + m, () => C_u16[m]((v: any) => v));
for (const m of ["slice", "subarray"]) { const r = C_u16[m](2); console.log("u16.bare." + m, r.length); }
for (const m of ["at", "indexOf", "includes"]) { try { console.log("u16." + m, String(C_u16[m](1))); } catch (e: any) { console.log("u16." + m, "throws", e.constructor.name); } }
const C_i32: Int32Array = new Int32Array([1, 2, 3, 4]);
for (const m of ["slice", "subarray"]) tryit("i32." + m, () => C_i32[m](1));
for (const m of ["map", "filter"]) tryit("i32." + m, () => C_i32[m]((v: any) => v));
for (const m of ["slice", "subarray"]) { const r = C_i32[m](2); console.log("i32.bare." + m, r.length); }
for (const m of ["at", "indexOf", "includes"]) { try { console.log("i32." + m, String(C_i32[m](1))); } catch (e: any) { console.log("i32." + m, "throws", e.constructor.name); } }
const C_u32: Uint32Array = new Uint32Array([1, 2, 3, 4]);
for (const m of ["slice", "subarray"]) tryit("u32." + m, () => C_u32[m](1));
for (const m of ["map", "filter"]) tryit("u32." + m, () => C_u32[m]((v: any) => v));
for (const m of ["slice", "subarray"]) { const r = C_u32[m](2); console.log("u32.bare." + m, r.length); }
for (const m of ["at", "indexOf", "includes"]) { try { console.log("u32." + m, String(C_u32[m](1))); } catch (e: any) { console.log("u32." + m, "throws", e.constructor.name); } }
const C_f16: Float16Array = new Float16Array([1, 2, 3, 4]);
for (const m of ["slice", "subarray"]) tryit("f16." + m, () => C_f16[m](1));
for (const m of ["map", "filter"]) tryit("f16." + m, () => C_f16[m]((v: any) => v));
for (const m of ["slice", "subarray"]) { const r = C_f16[m](2); console.log("f16.bare." + m, r.length); }
for (const m of ["at", "indexOf", "includes"]) { try { console.log("f16." + m, String(C_f16[m](1))); } catch (e: any) { console.log("f16." + m, "throws", e.constructor.name); } }
const C_f32: Float32Array = new Float32Array([1, 2, 3, 4]);
for (const m of ["slice", "subarray"]) tryit("f32." + m, () => C_f32[m](1));
for (const m of ["map", "filter"]) tryit("f32." + m, () => C_f32[m]((v: any) => v));
for (const m of ["slice", "subarray"]) { const r = C_f32[m](2); console.log("f32.bare." + m, r.length); }
for (const m of ["at", "indexOf", "includes"]) { try { console.log("f32." + m, String(C_f32[m](1))); } catch (e: any) { console.log("f32." + m, "throws", e.constructor.name); } }
const C_f64: Float64Array = new Float64Array([1, 2, 3, 4]);
for (const m of ["slice", "subarray"]) tryit("f64." + m, () => C_f64[m](1));
for (const m of ["map", "filter"]) tryit("f64." + m, () => C_f64[m]((v: any) => v));
for (const m of ["slice", "subarray"]) { const r = C_f64[m](2); console.log("f64.bare." + m, r.length); }
for (const m of ["at", "indexOf", "includes"]) { try { console.log("f64." + m, String(C_f64[m](1))); } catch (e: any) { console.log("f64." + m, "throws", e.constructor.name); } }
const C_bi64: BigInt64Array = new BigInt64Array([1n, 2n, 3n, 4n]);
for (const m of ["slice", "subarray"]) tryit("bi64." + m, () => C_bi64[m](1));
for (const m of ["map", "filter"]) tryit("bi64." + m, () => C_bi64[m]((v: any) => v));
for (const m of ["slice", "subarray"]) { const r = C_bi64[m](2); console.log("bi64.bare." + m, r.length); }
for (const m of ["at", "indexOf", "includes"]) { try { console.log("bi64." + m, String(C_bi64[m](1n))); } catch (e: any) { console.log("bi64." + m, "throws", e.constructor.name); } }
const C_bu64: BigUint64Array = new BigUint64Array([1n, 2n, 3n, 4n]);
for (const m of ["slice", "subarray"]) tryit("bu64." + m, () => C_bu64[m](1));
for (const m of ["map", "filter"]) tryit("bu64." + m, () => C_bu64[m]((v: any) => v));
for (const m of ["slice", "subarray"]) { const r = C_bu64[m](2); console.log("bu64.bare." + m, r.length); }
for (const m of ["at", "indexOf", "includes"]) { try { console.log("bu64." + m, String(C_bu64[m](1n))); } catch (e: any) { console.log("bu64." + m, "throws", e.constructor.name); } }
const BU = Buffer.from([1, 2, 3, 4]);
for (const m of ["slice", "subarray"]) tryit("buffer." + m, () => BU[m](1));
for (const m of ["toString"]) console.log("buffer." + m, BU[m]("hex"));
for (const k of [0, 1]) { try { (C_u8 as any)[k](); } catch (e) { console.log("u8.numkey", e.constructor.name); } }
const KS = ["slice", "subarray"];
for (const m of KS) tryit("u8.var." + m, () => C_u8[m](1));
function viaParam(t: any, m: any) { return t[m](1); }
for (const m of ["slice", "subarray"]) tryit("u8.param." + m, () => viaParam(C_u8, m));
