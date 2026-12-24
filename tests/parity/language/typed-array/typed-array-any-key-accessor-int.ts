// A typed-array read under a computed key that is not proven numeric is the
// integer-indexed exotic [[Get]] (10.4.5.4) whatever consumes its value: a
// canonical numeric string reads the element, any other string the ordinary
// [[Get]], which finds the %TypedArray%.prototype accessors (`length`,
// `byteLength`, `byteOffset`, `buffer`) and the constructor's
// BYTES_PER_ELEMENT. The int consumers (`| 0`, `^`, `>>>`, `~`) apply ToInt32
// to that value exactly as the Number consumers apply ToNumber.

const names: any[] = JSON.parse(
  '["length", "byteLength", "byteOffset", "BYTES_PER_ELEMENT", "buffer", "5", "-1", "1.5", "nope"]',
);
const TOP: string = names[0];
const CK = "length";
const CC = "len" + "gth";

function show(label: string, v: unknown): void {
  console.log(label, typeof v === "bigint" ? v + "n" : String(v));
}

// Statically typed receivers, any key, under every consumer.
function u8i(o: Uint8Array, k: any) { return o[k] | 0; }
function u8x(o: Uint8Array, k: any) { return o[k] ^ 1; }
function u8u(o: Uint8Array, k: any) { return o[k] >>> 0; }
function u8t(o: Uint8Array, k: any) { return ~o[k]; }
function u8n(o: Uint8Array, k: any) { return o[k] + 1; }
function u8v(o: Uint8Array, k: any) { return o[k]; }
function u8s(o: Uint8Array, k: string) { return (o as any)[k] | 0; }
function bfi(o: Buffer, k: any) { return o[k] | 0; }
function i8i(o: Int8Array, k: any) { return o[k] | 0; }
function c8i(o: Uint8ClampedArray, k: any) { return o[k] | 0; }
function i16i(o: Int16Array, k: any) { return o[k] | 0; }
function u16i(o: Uint16Array, k: any) { return o[k] | 0; }
function i32i(o: Int32Array, k: any) { return o[k] | 0; }
function u32i(o: Uint32Array, k: any) { return o[k] >>> 0; }
function f32i(o: Float32Array, k: any) { return o[k] | 0; }
function f64i(o: Float64Array, k: any) { return o[k] | 0; }
function anyi(o: any, k: any) { return o[k] | 0; }
function anyv(o: any, k: any) { return o[k]; }

const back = new ArrayBuffer(96);
const u8 = new Uint8Array(back, 8, 40); u8[5] = 35;
const whole = new Uint8Array(256); whole[5] = 35;
const bf = Buffer.alloc(32); bf[5] = 35;
const i8 = new Int8Array(back, 8, 16); i8[5] = -35;
const c8 = new Uint8ClampedArray(16); c8[5] = 35;
const i16 = new Int16Array(back, 16, 8); i16[5] = -350;
const u16 = new Uint16Array(16); u16[5] = 350;
const i32 = new Int32Array(back, 32, 8); i32[5] = -3500;
const u32 = new Uint32Array(16); u32[5] = 0xfffffff0;
const f32 = new Float32Array(16); f32[5] = 35.5;
const f64 = new Float64Array(back, 8, 8); f64[5] = -35.5;

for (const k of names) {
  show("u8 |0 " + k, u8i(u8, k));
  show("u8 ^ " + k, u8x(u8, k));
  show("u8 >>> " + k, u8u(u8, k));
  show("u8 ~ " + k, u8t(u8, k));
  show("u8 +1 " + k, u8n(u8, k));
  const v = u8v(u8, k);
  show("u8 v " + k, v === u8.buffer ? "BUF" : v);
  show("u8 str " + k, u8s(u8, k));
  show("whole |0 " + k, u8i(whole, k));
  show("buffer |0 " + k, bfi(bf, k));
  show("i8 " + k, i8i(i8, k));
  show("c8 " + k, c8i(c8, k));
  show("i16 " + k, i16i(i16, k));
  show("u16 " + k, u16i(u16, k));
  show("i32 " + k, i32i(i32, k));
  show("u32 " + k, u32i(u32, k));
  show("f32 " + k, f32i(f32, k));
  show("f64 " + k, f64i(f64, k));
}

// Every kind through an untyped receiver.
const kinds = [
  "Int8Array", "Uint8Array", "Uint8ClampedArray", "Int16Array", "Uint16Array", "Int32Array",
  "Uint32Array", "Float32Array", "Float64Array", "BigInt64Array", "BigUint64Array",
];
for (const kn of kinds) {
  const C: any = (globalThis as any)[kn];
  const ta = new C(new ArrayBuffer(64), 8, 4);
  for (const k of ["length", "byteLength", "byteOffset", "BYTES_PER_ELEMENT", "buffer"]) {
    show(kn + " any |0 " + k, anyi(ta, k));
    const v = anyv(ta, k);
    show(kn + " any v " + k, v === ta.buffer ? "BUF" : v);
  }
}

// The key spelled as a const, a value of unknown origin and a concatenation,
// at top level and inside a loop.
show("const", whole[CK] | 0);
show("top", (whole as any)[TOP] | 0);
show("concat", (whole as any)[CC] | 0);
show("i16 top", (i16 as any)[TOP] | 0);
let sum = 0;
for (let i = 0; i < names.length; i++) {
  sum = (sum + ((whole as any)[names[i]] | 0) + ((u8 as any)[names[i]] ^ 0) + ((whole as any)[TOP] | 0)) | 0;
}
show("loop", sum);

// ArrayBuffer and DataView carry byteLength/byteOffset too, and no elements.
const ab = new ArrayBuffer(24);
const dv = new DataView(ab, 4, 12);
for (const k of ["byteLength", "byteOffset", "length", "buffer", "0"]) {
  show("ab " + k, anyi(ab, k));
  show("dv " + k, anyi(dv, k));
  const w = anyv(dv, k);
  show("dv v " + k, w === ab ? "AB" : w);
}

// The well-known symbol accessor and a symbol held in an untyped value.
const tag: any = Symbol.toStringTag;
show("tag", (whole as any)[Symbol.toStringTag]);
show("tag top", (whole as any)[tag]);
show("tag i16", anyv(i16, tag));
show("tag |0", u8i(whole, tag));
