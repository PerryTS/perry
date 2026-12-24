function show(label: string, r: any) {
  console.log(label + " -> " + r[Symbol.toStringTag] + " " + r.constructor.name + " [" + Array.from(r).join(",") + "]");
}
function tryit(label: string, f: any) { try { show(label, f()); } catch (e: any) { console.log(label + " -> throws " + e.constructor.name); } }
class VSub_i8 extends Int8Array {}
function fresh_i8(): Int8Array { return new Int8Array([1, 2, 3, 4, 5, 6]); }
{ const a: any = fresh_i8(); tryit("i8.slice.ctor", () => a.slice({ valueOf() { a.constructor = VSub_i8; return 1; } }, 4)); }
{ const a: any = fresh_i8(); tryit("i8.slice.proto", () => a.slice(1, { valueOf() { Object.setPrototypeOf(a, VSub_i8.prototype); return 4; } })); }
{ const a: any = fresh_i8(); tryit("i8.slice.plain", () => a.slice({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_i8(); tryit("i8.slice.str", () => a.slice("1", "3")); }
{ const a: any = fresh_i8(); a.constructor = VSub_i8; tryit("i8.slice.ownctor", () => a.slice(1, 3)); }
{ const a: any = fresh_i8(); tryit("i8.subarray.ctor", () => a.subarray({ valueOf() { a.constructor = VSub_i8; return 1; } }, 4)); }
{ const a: any = fresh_i8(); tryit("i8.subarray.proto", () => a.subarray(1, { valueOf() { Object.setPrototypeOf(a, VSub_i8.prototype); return 4; } })); }
{ const a: any = fresh_i8(); tryit("i8.subarray.plain", () => a.subarray({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_i8(); tryit("i8.subarray.str", () => a.subarray("1", "3")); }
{ const a: any = fresh_i8(); a.constructor = VSub_i8; tryit("i8.subarray.ownctor", () => a.subarray(1, 3)); }
{ const a: any = fresh_i8(); tryit("i8.map.cbctor", () => a.map((v: any, i: any) => { if (i === 0) a.constructor = VSub_i8; return v; })); }
{ const a: any = fresh_i8(); tryit("i8.filter.cbctor", () => a.filter((v: any, i: any) => { if (i === 0) a.constructor = VSub_i8; return v; })); }
class VSub_u8 extends Uint8Array {}
function fresh_u8(): Uint8Array { return new Uint8Array([1, 2, 3, 4, 5, 6]); }
{ const a: any = fresh_u8(); tryit("u8.slice.ctor", () => a.slice({ valueOf() { a.constructor = VSub_u8; return 1; } }, 4)); }
{ const a: any = fresh_u8(); tryit("u8.slice.proto", () => a.slice(1, { valueOf() { Object.setPrototypeOf(a, VSub_u8.prototype); return 4; } })); }
{ const a: any = fresh_u8(); tryit("u8.slice.plain", () => a.slice({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_u8(); tryit("u8.slice.str", () => a.slice("1", "3")); }
{ const a: any = fresh_u8(); a.constructor = VSub_u8; tryit("u8.slice.ownctor", () => a.slice(1, 3)); }
{ const a: any = fresh_u8(); tryit("u8.subarray.ctor", () => a.subarray({ valueOf() { a.constructor = VSub_u8; return 1; } }, 4)); }
{ const a: any = fresh_u8(); tryit("u8.subarray.proto", () => a.subarray(1, { valueOf() { Object.setPrototypeOf(a, VSub_u8.prototype); return 4; } })); }
{ const a: any = fresh_u8(); tryit("u8.subarray.plain", () => a.subarray({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_u8(); tryit("u8.subarray.str", () => a.subarray("1", "3")); }
{ const a: any = fresh_u8(); a.constructor = VSub_u8; tryit("u8.subarray.ownctor", () => a.subarray(1, 3)); }
{ const a: any = fresh_u8(); tryit("u8.map.cbctor", () => a.map((v: any, i: any) => { if (i === 0) a.constructor = VSub_u8; return v; })); }
{ const a: any = fresh_u8(); tryit("u8.filter.cbctor", () => a.filter((v: any, i: any) => { if (i === 0) a.constructor = VSub_u8; return v; })); }
class VSub_u8c extends Uint8ClampedArray {}
function fresh_u8c(): Uint8ClampedArray { return new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); }
{ const a: any = fresh_u8c(); tryit("u8c.slice.ctor", () => a.slice({ valueOf() { a.constructor = VSub_u8c; return 1; } }, 4)); }
{ const a: any = fresh_u8c(); tryit("u8c.slice.proto", () => a.slice(1, { valueOf() { Object.setPrototypeOf(a, VSub_u8c.prototype); return 4; } })); }
{ const a: any = fresh_u8c(); tryit("u8c.slice.plain", () => a.slice({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_u8c(); tryit("u8c.slice.str", () => a.slice("1", "3")); }
{ const a: any = fresh_u8c(); a.constructor = VSub_u8c; tryit("u8c.slice.ownctor", () => a.slice(1, 3)); }
{ const a: any = fresh_u8c(); tryit("u8c.subarray.ctor", () => a.subarray({ valueOf() { a.constructor = VSub_u8c; return 1; } }, 4)); }
{ const a: any = fresh_u8c(); tryit("u8c.subarray.proto", () => a.subarray(1, { valueOf() { Object.setPrototypeOf(a, VSub_u8c.prototype); return 4; } })); }
{ const a: any = fresh_u8c(); tryit("u8c.subarray.plain", () => a.subarray({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_u8c(); tryit("u8c.subarray.str", () => a.subarray("1", "3")); }
{ const a: any = fresh_u8c(); a.constructor = VSub_u8c; tryit("u8c.subarray.ownctor", () => a.subarray(1, 3)); }
{ const a: any = fresh_u8c(); tryit("u8c.map.cbctor", () => a.map((v: any, i: any) => { if (i === 0) a.constructor = VSub_u8c; return v; })); }
{ const a: any = fresh_u8c(); tryit("u8c.filter.cbctor", () => a.filter((v: any, i: any) => { if (i === 0) a.constructor = VSub_u8c; return v; })); }
class VSub_i16 extends Int16Array {}
function fresh_i16(): Int16Array { return new Int16Array([1, 2, 3, 4, 5, 6]); }
{ const a: any = fresh_i16(); tryit("i16.slice.ctor", () => a.slice({ valueOf() { a.constructor = VSub_i16; return 1; } }, 4)); }
{ const a: any = fresh_i16(); tryit("i16.slice.proto", () => a.slice(1, { valueOf() { Object.setPrototypeOf(a, VSub_i16.prototype); return 4; } })); }
{ const a: any = fresh_i16(); tryit("i16.slice.plain", () => a.slice({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_i16(); tryit("i16.slice.str", () => a.slice("1", "3")); }
{ const a: any = fresh_i16(); a.constructor = VSub_i16; tryit("i16.slice.ownctor", () => a.slice(1, 3)); }
{ const a: any = fresh_i16(); tryit("i16.subarray.ctor", () => a.subarray({ valueOf() { a.constructor = VSub_i16; return 1; } }, 4)); }
{ const a: any = fresh_i16(); tryit("i16.subarray.proto", () => a.subarray(1, { valueOf() { Object.setPrototypeOf(a, VSub_i16.prototype); return 4; } })); }
{ const a: any = fresh_i16(); tryit("i16.subarray.plain", () => a.subarray({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_i16(); tryit("i16.subarray.str", () => a.subarray("1", "3")); }
{ const a: any = fresh_i16(); a.constructor = VSub_i16; tryit("i16.subarray.ownctor", () => a.subarray(1, 3)); }
{ const a: any = fresh_i16(); tryit("i16.map.cbctor", () => a.map((v: any, i: any) => { if (i === 0) a.constructor = VSub_i16; return v; })); }
{ const a: any = fresh_i16(); tryit("i16.filter.cbctor", () => a.filter((v: any, i: any) => { if (i === 0) a.constructor = VSub_i16; return v; })); }
class VSub_u16 extends Uint16Array {}
function fresh_u16(): Uint16Array { return new Uint16Array([1, 2, 3, 4, 5, 6]); }
{ const a: any = fresh_u16(); tryit("u16.slice.ctor", () => a.slice({ valueOf() { a.constructor = VSub_u16; return 1; } }, 4)); }
{ const a: any = fresh_u16(); tryit("u16.slice.proto", () => a.slice(1, { valueOf() { Object.setPrototypeOf(a, VSub_u16.prototype); return 4; } })); }
{ const a: any = fresh_u16(); tryit("u16.slice.plain", () => a.slice({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_u16(); tryit("u16.slice.str", () => a.slice("1", "3")); }
{ const a: any = fresh_u16(); a.constructor = VSub_u16; tryit("u16.slice.ownctor", () => a.slice(1, 3)); }
{ const a: any = fresh_u16(); tryit("u16.subarray.ctor", () => a.subarray({ valueOf() { a.constructor = VSub_u16; return 1; } }, 4)); }
{ const a: any = fresh_u16(); tryit("u16.subarray.proto", () => a.subarray(1, { valueOf() { Object.setPrototypeOf(a, VSub_u16.prototype); return 4; } })); }
{ const a: any = fresh_u16(); tryit("u16.subarray.plain", () => a.subarray({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_u16(); tryit("u16.subarray.str", () => a.subarray("1", "3")); }
{ const a: any = fresh_u16(); a.constructor = VSub_u16; tryit("u16.subarray.ownctor", () => a.subarray(1, 3)); }
{ const a: any = fresh_u16(); tryit("u16.map.cbctor", () => a.map((v: any, i: any) => { if (i === 0) a.constructor = VSub_u16; return v; })); }
{ const a: any = fresh_u16(); tryit("u16.filter.cbctor", () => a.filter((v: any, i: any) => { if (i === 0) a.constructor = VSub_u16; return v; })); }
class VSub_i32 extends Int32Array {}
function fresh_i32(): Int32Array { return new Int32Array([1, 2, 3, 4, 5, 6]); }
{ const a: any = fresh_i32(); tryit("i32.slice.ctor", () => a.slice({ valueOf() { a.constructor = VSub_i32; return 1; } }, 4)); }
{ const a: any = fresh_i32(); tryit("i32.slice.proto", () => a.slice(1, { valueOf() { Object.setPrototypeOf(a, VSub_i32.prototype); return 4; } })); }
{ const a: any = fresh_i32(); tryit("i32.slice.plain", () => a.slice({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_i32(); tryit("i32.slice.str", () => a.slice("1", "3")); }
{ const a: any = fresh_i32(); a.constructor = VSub_i32; tryit("i32.slice.ownctor", () => a.slice(1, 3)); }
{ const a: any = fresh_i32(); tryit("i32.subarray.ctor", () => a.subarray({ valueOf() { a.constructor = VSub_i32; return 1; } }, 4)); }
{ const a: any = fresh_i32(); tryit("i32.subarray.proto", () => a.subarray(1, { valueOf() { Object.setPrototypeOf(a, VSub_i32.prototype); return 4; } })); }
{ const a: any = fresh_i32(); tryit("i32.subarray.plain", () => a.subarray({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_i32(); tryit("i32.subarray.str", () => a.subarray("1", "3")); }
{ const a: any = fresh_i32(); a.constructor = VSub_i32; tryit("i32.subarray.ownctor", () => a.subarray(1, 3)); }
{ const a: any = fresh_i32(); tryit("i32.map.cbctor", () => a.map((v: any, i: any) => { if (i === 0) a.constructor = VSub_i32; return v; })); }
{ const a: any = fresh_i32(); tryit("i32.filter.cbctor", () => a.filter((v: any, i: any) => { if (i === 0) a.constructor = VSub_i32; return v; })); }
class VSub_u32 extends Uint32Array {}
function fresh_u32(): Uint32Array { return new Uint32Array([1, 2, 3, 4, 5, 6]); }
{ const a: any = fresh_u32(); tryit("u32.slice.ctor", () => a.slice({ valueOf() { a.constructor = VSub_u32; return 1; } }, 4)); }
{ const a: any = fresh_u32(); tryit("u32.slice.proto", () => a.slice(1, { valueOf() { Object.setPrototypeOf(a, VSub_u32.prototype); return 4; } })); }
{ const a: any = fresh_u32(); tryit("u32.slice.plain", () => a.slice({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_u32(); tryit("u32.slice.str", () => a.slice("1", "3")); }
{ const a: any = fresh_u32(); a.constructor = VSub_u32; tryit("u32.slice.ownctor", () => a.slice(1, 3)); }
{ const a: any = fresh_u32(); tryit("u32.subarray.ctor", () => a.subarray({ valueOf() { a.constructor = VSub_u32; return 1; } }, 4)); }
{ const a: any = fresh_u32(); tryit("u32.subarray.proto", () => a.subarray(1, { valueOf() { Object.setPrototypeOf(a, VSub_u32.prototype); return 4; } })); }
{ const a: any = fresh_u32(); tryit("u32.subarray.plain", () => a.subarray({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_u32(); tryit("u32.subarray.str", () => a.subarray("1", "3")); }
{ const a: any = fresh_u32(); a.constructor = VSub_u32; tryit("u32.subarray.ownctor", () => a.subarray(1, 3)); }
{ const a: any = fresh_u32(); tryit("u32.map.cbctor", () => a.map((v: any, i: any) => { if (i === 0) a.constructor = VSub_u32; return v; })); }
{ const a: any = fresh_u32(); tryit("u32.filter.cbctor", () => a.filter((v: any, i: any) => { if (i === 0) a.constructor = VSub_u32; return v; })); }
class VSub_f16 extends Float16Array {}
function fresh_f16(): Float16Array { return new Float16Array([1, 2, 3, 4, 5, 6]); }
{ const a: any = fresh_f16(); tryit("f16.slice.ctor", () => a.slice({ valueOf() { a.constructor = VSub_f16; return 1; } }, 4)); }
{ const a: any = fresh_f16(); tryit("f16.slice.proto", () => a.slice(1, { valueOf() { Object.setPrototypeOf(a, VSub_f16.prototype); return 4; } })); }
{ const a: any = fresh_f16(); tryit("f16.slice.plain", () => a.slice({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_f16(); tryit("f16.slice.str", () => a.slice("1", "3")); }
{ const a: any = fresh_f16(); a.constructor = VSub_f16; tryit("f16.slice.ownctor", () => a.slice(1, 3)); }
{ const a: any = fresh_f16(); tryit("f16.subarray.ctor", () => a.subarray({ valueOf() { a.constructor = VSub_f16; return 1; } }, 4)); }
{ const a: any = fresh_f16(); tryit("f16.subarray.proto", () => a.subarray(1, { valueOf() { Object.setPrototypeOf(a, VSub_f16.prototype); return 4; } })); }
{ const a: any = fresh_f16(); tryit("f16.subarray.plain", () => a.subarray({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_f16(); tryit("f16.subarray.str", () => a.subarray("1", "3")); }
{ const a: any = fresh_f16(); a.constructor = VSub_f16; tryit("f16.subarray.ownctor", () => a.subarray(1, 3)); }
{ const a: any = fresh_f16(); tryit("f16.map.cbctor", () => a.map((v: any, i: any) => { if (i === 0) a.constructor = VSub_f16; return v; })); }
{ const a: any = fresh_f16(); tryit("f16.filter.cbctor", () => a.filter((v: any, i: any) => { if (i === 0) a.constructor = VSub_f16; return v; })); }
class VSub_f32 extends Float32Array {}
function fresh_f32(): Float32Array { return new Float32Array([1, 2, 3, 4, 5, 6]); }
{ const a: any = fresh_f32(); tryit("f32.slice.ctor", () => a.slice({ valueOf() { a.constructor = VSub_f32; return 1; } }, 4)); }
{ const a: any = fresh_f32(); tryit("f32.slice.proto", () => a.slice(1, { valueOf() { Object.setPrototypeOf(a, VSub_f32.prototype); return 4; } })); }
{ const a: any = fresh_f32(); tryit("f32.slice.plain", () => a.slice({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_f32(); tryit("f32.slice.str", () => a.slice("1", "3")); }
{ const a: any = fresh_f32(); a.constructor = VSub_f32; tryit("f32.slice.ownctor", () => a.slice(1, 3)); }
{ const a: any = fresh_f32(); tryit("f32.subarray.ctor", () => a.subarray({ valueOf() { a.constructor = VSub_f32; return 1; } }, 4)); }
{ const a: any = fresh_f32(); tryit("f32.subarray.proto", () => a.subarray(1, { valueOf() { Object.setPrototypeOf(a, VSub_f32.prototype); return 4; } })); }
{ const a: any = fresh_f32(); tryit("f32.subarray.plain", () => a.subarray({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_f32(); tryit("f32.subarray.str", () => a.subarray("1", "3")); }
{ const a: any = fresh_f32(); a.constructor = VSub_f32; tryit("f32.subarray.ownctor", () => a.subarray(1, 3)); }
{ const a: any = fresh_f32(); tryit("f32.map.cbctor", () => a.map((v: any, i: any) => { if (i === 0) a.constructor = VSub_f32; return v; })); }
{ const a: any = fresh_f32(); tryit("f32.filter.cbctor", () => a.filter((v: any, i: any) => { if (i === 0) a.constructor = VSub_f32; return v; })); }
class VSub_f64 extends Float64Array {}
function fresh_f64(): Float64Array { return new Float64Array([1, 2, 3, 4, 5, 6]); }
{ const a: any = fresh_f64(); tryit("f64.slice.ctor", () => a.slice({ valueOf() { a.constructor = VSub_f64; return 1; } }, 4)); }
{ const a: any = fresh_f64(); tryit("f64.slice.proto", () => a.slice(1, { valueOf() { Object.setPrototypeOf(a, VSub_f64.prototype); return 4; } })); }
{ const a: any = fresh_f64(); tryit("f64.slice.plain", () => a.slice({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_f64(); tryit("f64.slice.str", () => a.slice("1", "3")); }
{ const a: any = fresh_f64(); a.constructor = VSub_f64; tryit("f64.slice.ownctor", () => a.slice(1, 3)); }
{ const a: any = fresh_f64(); tryit("f64.subarray.ctor", () => a.subarray({ valueOf() { a.constructor = VSub_f64; return 1; } }, 4)); }
{ const a: any = fresh_f64(); tryit("f64.subarray.proto", () => a.subarray(1, { valueOf() { Object.setPrototypeOf(a, VSub_f64.prototype); return 4; } })); }
{ const a: any = fresh_f64(); tryit("f64.subarray.plain", () => a.subarray({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_f64(); tryit("f64.subarray.str", () => a.subarray("1", "3")); }
{ const a: any = fresh_f64(); a.constructor = VSub_f64; tryit("f64.subarray.ownctor", () => a.subarray(1, 3)); }
{ const a: any = fresh_f64(); tryit("f64.map.cbctor", () => a.map((v: any, i: any) => { if (i === 0) a.constructor = VSub_f64; return v; })); }
{ const a: any = fresh_f64(); tryit("f64.filter.cbctor", () => a.filter((v: any, i: any) => { if (i === 0) a.constructor = VSub_f64; return v; })); }
class VSub_bi64 extends BigInt64Array {}
function fresh_bi64(): BigInt64Array { return new BigInt64Array([1n, 2n, 3n, 4n, 5n, 6n]); }
{ const a: any = fresh_bi64(); tryit("bi64.slice.ctor", () => a.slice({ valueOf() { a.constructor = VSub_bi64; return 1; } }, 4)); }
{ const a: any = fresh_bi64(); tryit("bi64.slice.proto", () => a.slice(1, { valueOf() { Object.setPrototypeOf(a, VSub_bi64.prototype); return 4; } })); }
{ const a: any = fresh_bi64(); tryit("bi64.slice.plain", () => a.slice({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_bi64(); tryit("bi64.slice.str", () => a.slice("1", "3")); }
{ const a: any = fresh_bi64(); a.constructor = VSub_bi64; tryit("bi64.slice.ownctor", () => a.slice(1, 3)); }
{ const a: any = fresh_bi64(); tryit("bi64.subarray.ctor", () => a.subarray({ valueOf() { a.constructor = VSub_bi64; return 1; } }, 4)); }
{ const a: any = fresh_bi64(); tryit("bi64.subarray.proto", () => a.subarray(1, { valueOf() { Object.setPrototypeOf(a, VSub_bi64.prototype); return 4; } })); }
{ const a: any = fresh_bi64(); tryit("bi64.subarray.plain", () => a.subarray({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_bi64(); tryit("bi64.subarray.str", () => a.subarray("1", "3")); }
{ const a: any = fresh_bi64(); a.constructor = VSub_bi64; tryit("bi64.subarray.ownctor", () => a.subarray(1, 3)); }
{ const a: any = fresh_bi64(); tryit("bi64.map.cbctor", () => a.map((v: any, i: any) => { if (i === 0) a.constructor = VSub_bi64; return v; })); }
{ const a: any = fresh_bi64(); tryit("bi64.filter.cbctor", () => a.filter((v: any, i: any) => { if (i === 0) a.constructor = VSub_bi64; return v; })); }
class VSub_bu64 extends BigUint64Array {}
function fresh_bu64(): BigUint64Array { return new BigUint64Array([1n, 2n, 3n, 4n, 5n, 6n]); }
{ const a: any = fresh_bu64(); tryit("bu64.slice.ctor", () => a.slice({ valueOf() { a.constructor = VSub_bu64; return 1; } }, 4)); }
{ const a: any = fresh_bu64(); tryit("bu64.slice.proto", () => a.slice(1, { valueOf() { Object.setPrototypeOf(a, VSub_bu64.prototype); return 4; } })); }
{ const a: any = fresh_bu64(); tryit("bu64.slice.plain", () => a.slice({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_bu64(); tryit("bu64.slice.str", () => a.slice("1", "3")); }
{ const a: any = fresh_bu64(); a.constructor = VSub_bu64; tryit("bu64.slice.ownctor", () => a.slice(1, 3)); }
{ const a: any = fresh_bu64(); tryit("bu64.subarray.ctor", () => a.subarray({ valueOf() { a.constructor = VSub_bu64; return 1; } }, 4)); }
{ const a: any = fresh_bu64(); tryit("bu64.subarray.proto", () => a.subarray(1, { valueOf() { Object.setPrototypeOf(a, VSub_bu64.prototype); return 4; } })); }
{ const a: any = fresh_bu64(); tryit("bu64.subarray.plain", () => a.subarray({ valueOf() { return 2; } }, 5)); }
{ const a: any = fresh_bu64(); tryit("bu64.subarray.str", () => a.subarray("1", "3")); }
{ const a: any = fresh_bu64(); a.constructor = VSub_bu64; tryit("bu64.subarray.ownctor", () => a.subarray(1, 3)); }
{ const a: any = fresh_bu64(); tryit("bu64.map.cbctor", () => a.map((v: any, i: any) => { if (i === 0) a.constructor = VSub_bu64; return v; })); }
{ const a: any = fresh_bu64(); tryit("bu64.filter.cbctor", () => a.filter((v: any, i: any) => { if (i === 0) a.constructor = VSub_bu64; return v; })); }
