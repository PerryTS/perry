// 23.2.4.1: the species constructor reached through K.prototype.constructor.
{
  (Uint8Array.prototype as any).constructor = Float32Array;
  const c = new Uint8Array(16);
  const s = c.subarray(0, 1);
  s[0] = -1.5 as any;
  console.log("Uint8Array", String(s[0]), s.length, String(c[0]));
}
{
  (Int8Array.prototype as any).constructor = Float32Array;
  const c = new Int8Array(16);
  const s = c.subarray(0, 1);
  s[0] = -1.5 as any;
  console.log("Int8Array", String(s[0]), s.length, String(c[0]));
}
{
  (Uint8ClampedArray.prototype as any).constructor = Float32Array;
  const c = new Uint8ClampedArray(16);
  const s = c.subarray(0, 1);
  s[0] = -1.5 as any;
  console.log("Uint8ClampedArray", String(s[0]), s.length, String(c[0]));
}
{
  (Int16Array.prototype as any).constructor = Float32Array;
  const c = new Int16Array(16);
  const s = c.subarray(0, 1);
  s[0] = -1.5 as any;
  console.log("Int16Array", String(s[0]), s.length, String(c[0]));
}
{
  (Uint16Array.prototype as any).constructor = Float32Array;
  const c = new Uint16Array(16);
  const s = c.subarray(0, 1);
  s[0] = -1.5 as any;
  console.log("Uint16Array", String(s[0]), s.length, String(c[0]));
}
{
  (Int32Array.prototype as any).constructor = Float32Array;
  const c = new Int32Array(16);
  const s = c.subarray(0, 1);
  s[0] = -1.5 as any;
  console.log("Int32Array", String(s[0]), s.length, String(c[0]));
}
{
  (Uint32Array.prototype as any).constructor = Float32Array;
  const c = new Uint32Array(16);
  const s = c.subarray(0, 1);
  s[0] = -1.5 as any;
  console.log("Uint32Array", String(s[0]), s.length, String(c[0]));
}
{
  (Float16Array.prototype as any).constructor = Float32Array;
  const c = new Float16Array(16);
  const s = c.subarray(0, 1);
  s[0] = -1.5 as any;
  console.log("Float16Array", String(s[0]), s.length, String(c[0]));
}
{
  (Float32Array.prototype as any).constructor = Int16Array;
  const c = new Float32Array(16);
  const s = c.subarray(0, 1);
  s[0] = -1.5 as any;
  console.log("Float32Array", String(s[0]), s.length, String(c[0]));
}
{
  (Float64Array.prototype as any).constructor = Float32Array;
  const c = new Float64Array(16);
  const s = c.subarray(0, 1);
  s[0] = -1.5 as any;
  console.log("Float64Array", String(s[0]), s.length, String(c[0]));
}
{
  (BigInt64Array.prototype as any).constructor = BigUint64Array;
  const c = new BigInt64Array(16);
  const s = c.subarray(0, 1);
  s[0] = -1n as any;
  console.log("BigInt64Array", String(s[0]), s.length, String(c[0]));
}
{
  (BigUint64Array.prototype as any).constructor = BigInt64Array;
  const c = new BigUint64Array(16);
  const s = c.subarray(0, 1);
  s[0] = -1n as any;
  console.log("BigUint64Array", String(s[0]), s.length, String(c[0]));
}
