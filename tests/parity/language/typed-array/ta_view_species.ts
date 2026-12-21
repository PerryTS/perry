// 23.2.4.1 TypedArraySpeciesCreate: the kind of a subarray view is its species
// constructor's, set on the receiver, on the kind's prototype or on the
// constructor. The elements are read and written in that kind.
const bits = (v: any) => (typeof v === "bigint" ? v.toString() + "n" : String(v));
{
  const d = new Uint8Array(16);
  const dv = d.subarray(0, 2);
  dv[0] = 1;
  console.log("Uint8Array", bits(dv[0]), dv.length);
  const a: any = new Uint8Array(16);
  a.constructor = Float32Array;
  const w = a.subarray(0, 1);
  w[0] = -1.5;
  console.log(bits(w[0]), w.BYTES_PER_ELEMENT, bits(a[0]));
  const b: any = new Uint8Array(16);
  b.constructor = { [Symbol.species]: Float32Array };
  const u = b.subarray(0, 1);
  u[0] = -1.5;
  console.log(bits(u[0]), u.length);
}
{
  const d = new Int8Array(16);
  const dv = d.subarray(0, 2);
  dv[0] = 1;
  console.log("Int8Array", bits(dv[0]), dv.length);
  const a: any = new Int8Array(16);
  a.constructor = Float32Array;
  const w = a.subarray(0, 1);
  w[0] = -1.5;
  console.log(bits(w[0]), w.BYTES_PER_ELEMENT, bits(a[0]));
  const b: any = new Int8Array(16);
  b.constructor = { [Symbol.species]: Float32Array };
  const u = b.subarray(0, 1);
  u[0] = -1.5;
  console.log(bits(u[0]), u.length);
}
{
  const d = new Uint8ClampedArray(16);
  const dv = d.subarray(0, 2);
  dv[0] = 1;
  console.log("Uint8ClampedArray", bits(dv[0]), dv.length);
  const a: any = new Uint8ClampedArray(16);
  a.constructor = Float32Array;
  const w = a.subarray(0, 1);
  w[0] = -1.5;
  console.log(bits(w[0]), w.BYTES_PER_ELEMENT, bits(a[0]));
  const b: any = new Uint8ClampedArray(16);
  b.constructor = { [Symbol.species]: Float32Array };
  const u = b.subarray(0, 1);
  u[0] = -1.5;
  console.log(bits(u[0]), u.length);
}
{
  const d = new Int16Array(16);
  const dv = d.subarray(0, 2);
  dv[0] = 1;
  console.log("Int16Array", bits(dv[0]), dv.length);
  const a: any = new Int16Array(16);
  a.constructor = Float32Array;
  const w = a.subarray(0, 1);
  w[0] = -1.5;
  console.log(bits(w[0]), w.BYTES_PER_ELEMENT, bits(a[0]));
  const b: any = new Int16Array(16);
  b.constructor = { [Symbol.species]: Float32Array };
  const u = b.subarray(0, 1);
  u[0] = -1.5;
  console.log(bits(u[0]), u.length);
}
{
  const d = new Uint16Array(16);
  const dv = d.subarray(0, 2);
  dv[0] = 1;
  console.log("Uint16Array", bits(dv[0]), dv.length);
  const a: any = new Uint16Array(16);
  a.constructor = Float32Array;
  const w = a.subarray(0, 1);
  w[0] = -1.5;
  console.log(bits(w[0]), w.BYTES_PER_ELEMENT, bits(a[0]));
  const b: any = new Uint16Array(16);
  b.constructor = { [Symbol.species]: Float32Array };
  const u = b.subarray(0, 1);
  u[0] = -1.5;
  console.log(bits(u[0]), u.length);
}
{
  const d = new Int32Array(16);
  const dv = d.subarray(0, 2);
  dv[0] = 1;
  console.log("Int32Array", bits(dv[0]), dv.length);
  const a: any = new Int32Array(16);
  a.constructor = Float32Array;
  const w = a.subarray(0, 1);
  w[0] = -1.5;
  console.log(bits(w[0]), w.BYTES_PER_ELEMENT, bits(a[0]));
  const b: any = new Int32Array(16);
  b.constructor = { [Symbol.species]: Float32Array };
  const u = b.subarray(0, 1);
  u[0] = -1.5;
  console.log(bits(u[0]), u.length);
}
{
  const d = new Uint32Array(16);
  const dv = d.subarray(0, 2);
  dv[0] = 1;
  console.log("Uint32Array", bits(dv[0]), dv.length);
  const a: any = new Uint32Array(16);
  a.constructor = Float32Array;
  const w = a.subarray(0, 1);
  w[0] = -1.5;
  console.log(bits(w[0]), w.BYTES_PER_ELEMENT, bits(a[0]));
  const b: any = new Uint32Array(16);
  b.constructor = { [Symbol.species]: Float32Array };
  const u = b.subarray(0, 1);
  u[0] = -1.5;
  console.log(bits(u[0]), u.length);
}
{
  const d = new Float16Array(16);
  const dv = d.subarray(0, 2);
  dv[0] = 1;
  console.log("Float16Array", bits(dv[0]), dv.length);
  const a: any = new Float16Array(16);
  a.constructor = Float32Array;
  const w = a.subarray(0, 1);
  w[0] = -1.5;
  console.log(bits(w[0]), w.BYTES_PER_ELEMENT, bits(a[0]));
  const b: any = new Float16Array(16);
  b.constructor = { [Symbol.species]: Float32Array };
  const u = b.subarray(0, 1);
  u[0] = -1.5;
  console.log(bits(u[0]), u.length);
}
{
  const d = new Float32Array(16);
  const dv = d.subarray(0, 2);
  dv[0] = 1;
  console.log("Float32Array", bits(dv[0]), dv.length);
  const a: any = new Float32Array(16);
  a.constructor = Int16Array;
  const w = a.subarray(0, 1);
  w[0] = -1.5;
  console.log(bits(w[0]), w.BYTES_PER_ELEMENT, bits(a[0]));
  const b: any = new Float32Array(16);
  b.constructor = { [Symbol.species]: Int16Array };
  const u = b.subarray(0, 1);
  u[0] = -1.5;
  console.log(bits(u[0]), u.length);
}
{
  const d = new Float64Array(16);
  const dv = d.subarray(0, 2);
  dv[0] = 1;
  console.log("Float64Array", bits(dv[0]), dv.length);
  const a: any = new Float64Array(16);
  a.constructor = Float32Array;
  const w = a.subarray(0, 1);
  w[0] = -1.5;
  console.log(bits(w[0]), w.BYTES_PER_ELEMENT, bits(a[0]));
  const b: any = new Float64Array(16);
  b.constructor = { [Symbol.species]: Float32Array };
  const u = b.subarray(0, 1);
  u[0] = -1.5;
  console.log(bits(u[0]), u.length);
}
{
  const d = new BigInt64Array(16);
  const dv = d.subarray(0, 2);
  dv[0] = 1n;
  console.log("BigInt64Array", bits(dv[0]), dv.length);
  const a: any = new BigInt64Array(16);
  a.constructor = BigUint64Array;
  const w = a.subarray(0, 1);
  w[0] = -1n;
  console.log(bits(w[0]), w.BYTES_PER_ELEMENT, bits(a[0]));
  const b: any = new BigInt64Array(16);
  b.constructor = { [Symbol.species]: BigUint64Array };
  const u = b.subarray(0, 1);
  u[0] = -1n;
  console.log(bits(u[0]), u.length);
}
{
  const d = new BigUint64Array(16);
  const dv = d.subarray(0, 2);
  dv[0] = 1n;
  console.log("BigUint64Array", bits(dv[0]), dv.length);
  const a: any = new BigUint64Array(16);
  a.constructor = BigInt64Array;
  const w = a.subarray(0, 1);
  w[0] = -1n;
  console.log(bits(w[0]), w.BYTES_PER_ELEMENT, bits(a[0]));
  const b: any = new BigUint64Array(16);
  b.constructor = { [Symbol.species]: BigInt64Array };
  const u = b.subarray(0, 1);
  u[0] = -1n;
  console.log(bits(u[0]), u.length);
}
