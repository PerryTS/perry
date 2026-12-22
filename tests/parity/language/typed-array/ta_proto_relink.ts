// ECMA-262 10.1.8.1 / 23.2.7: a kind prototype given another [[Prototype]]
// no longer reaches %TypedArray%.prototype: its members and length are gone,
// and the given prototype's are found. Uint8Array and
// Uint8ClampedArray are left out: the runtime still runs their builtin methods.
{
  const before: any = new Int8Array(2);
  console.log("Int8Array", before.length, typeof before.fill);
  Object.setPrototypeOf(Int8Array.prototype, { length: "abc", pick(o: any) { return o.x; } });
  const t: any = new Int8Array(2);
  const n: any = t.length;
  const f: any = t.fill;
  console.log(typeof n === "string" ? "string" : "number", n + 1, f === undefined ? "gone" : "there");
  console.log(t.pick({ x: "Int8Array" }), t.hasOwnProperty("length"));
  try {
    t.fill(1);
    console.log("ran");
  } catch (e: any) {
    console.log(e.name);
  }
  Object.setPrototypeOf(Int8Array.prototype, null);
  const z: any = new Int8Array(2);
  console.log(z.hasOwnProperty === undefined, z.pick === undefined);
}
{
  const before: any = new Int16Array(2);
  console.log("Int16Array", before.length, typeof before.fill);
  Object.setPrototypeOf(Int16Array.prototype, { length: "abc", pick(o: any) { return o.x; } });
  const t: any = new Int16Array(2);
  const n: any = t.length;
  const f: any = t.fill;
  console.log(typeof n === "string" ? "string" : "number", n + 1, f === undefined ? "gone" : "there");
  console.log(t.pick({ x: "Int16Array" }), t.hasOwnProperty("length"));
  try {
    t.fill(1);
    console.log("ran");
  } catch (e: any) {
    console.log(e.name);
  }
  Object.setPrototypeOf(Int16Array.prototype, null);
  const z: any = new Int16Array(2);
  console.log(z.hasOwnProperty === undefined, z.pick === undefined);
}
{
  const before: any = new Uint16Array(2);
  console.log("Uint16Array", before.length, typeof before.fill);
  Object.setPrototypeOf(Uint16Array.prototype, { length: "abc", pick(o: any) { return o.x; } });
  const t: any = new Uint16Array(2);
  const n: any = t.length;
  const f: any = t.fill;
  console.log(typeof n === "string" ? "string" : "number", n + 1, f === undefined ? "gone" : "there");
  console.log(t.pick({ x: "Uint16Array" }), t.hasOwnProperty("length"));
  try {
    t.fill(1);
    console.log("ran");
  } catch (e: any) {
    console.log(e.name);
  }
  Object.setPrototypeOf(Uint16Array.prototype, null);
  const z: any = new Uint16Array(2);
  console.log(z.hasOwnProperty === undefined, z.pick === undefined);
}
{
  const before: any = new Int32Array(2);
  console.log("Int32Array", before.length, typeof before.fill);
  Object.setPrototypeOf(Int32Array.prototype, { length: "abc", pick(o: any) { return o.x; } });
  const t: any = new Int32Array(2);
  const n: any = t.length;
  const f: any = t.fill;
  console.log(typeof n === "string" ? "string" : "number", n + 1, f === undefined ? "gone" : "there");
  console.log(t.pick({ x: "Int32Array" }), t.hasOwnProperty("length"));
  try {
    t.fill(1);
    console.log("ran");
  } catch (e: any) {
    console.log(e.name);
  }
  Object.setPrototypeOf(Int32Array.prototype, null);
  const z: any = new Int32Array(2);
  console.log(z.hasOwnProperty === undefined, z.pick === undefined);
}
{
  const before: any = new Uint32Array(2);
  console.log("Uint32Array", before.length, typeof before.fill);
  Object.setPrototypeOf(Uint32Array.prototype, { length: "abc", pick(o: any) { return o.x; } });
  const t: any = new Uint32Array(2);
  const n: any = t.length;
  const f: any = t.fill;
  console.log(typeof n === "string" ? "string" : "number", n + 1, f === undefined ? "gone" : "there");
  console.log(t.pick({ x: "Uint32Array" }), t.hasOwnProperty("length"));
  try {
    t.fill(1);
    console.log("ran");
  } catch (e: any) {
    console.log(e.name);
  }
  Object.setPrototypeOf(Uint32Array.prototype, null);
  const z: any = new Uint32Array(2);
  console.log(z.hasOwnProperty === undefined, z.pick === undefined);
}
{
  const before: any = new Float16Array(2);
  console.log("Float16Array", before.length, typeof before.fill);
  Object.setPrototypeOf(Float16Array.prototype, { length: "abc", pick(o: any) { return o.x; } });
  const t: any = new Float16Array(2);
  const n: any = t.length;
  const f: any = t.fill;
  console.log(typeof n === "string" ? "string" : "number", n + 1, f === undefined ? "gone" : "there");
  console.log(t.pick({ x: "Float16Array" }), t.hasOwnProperty("length"));
  try {
    t.fill(1);
    console.log("ran");
  } catch (e: any) {
    console.log(e.name);
  }
  Object.setPrototypeOf(Float16Array.prototype, null);
  const z: any = new Float16Array(2);
  console.log(z.hasOwnProperty === undefined, z.pick === undefined);
}
{
  const before: any = new Float32Array(2);
  console.log("Float32Array", before.length, typeof before.fill);
  Object.setPrototypeOf(Float32Array.prototype, { length: "abc", pick(o: any) { return o.x; } });
  const t: any = new Float32Array(2);
  const n: any = t.length;
  const f: any = t.fill;
  console.log(typeof n === "string" ? "string" : "number", n + 1, f === undefined ? "gone" : "there");
  console.log(t.pick({ x: "Float32Array" }), t.hasOwnProperty("length"));
  try {
    t.fill(1);
    console.log("ran");
  } catch (e: any) {
    console.log(e.name);
  }
  Object.setPrototypeOf(Float32Array.prototype, null);
  const z: any = new Float32Array(2);
  console.log(z.hasOwnProperty === undefined, z.pick === undefined);
}
{
  const before: any = new Float64Array(2);
  console.log("Float64Array", before.length, typeof before.fill);
  Object.setPrototypeOf(Float64Array.prototype, { length: "abc", pick(o: any) { return o.x; } });
  const t: any = new Float64Array(2);
  const n: any = t.length;
  const f: any = t.fill;
  console.log(typeof n === "string" ? "string" : "number", n + 1, f === undefined ? "gone" : "there");
  console.log(t.pick({ x: "Float64Array" }), t.hasOwnProperty("length"));
  try {
    t.fill(1);
    console.log("ran");
  } catch (e: any) {
    console.log(e.name);
  }
  Object.setPrototypeOf(Float64Array.prototype, null);
  const z: any = new Float64Array(2);
  console.log(z.hasOwnProperty === undefined, z.pick === undefined);
}
{
  const before: any = new BigInt64Array(2);
  console.log("BigInt64Array", before.length, typeof before.fill);
  Object.setPrototypeOf(BigInt64Array.prototype, { length: "abc", pick(o: any) { return o.x; } });
  const t: any = new BigInt64Array(2);
  const n: any = t.length;
  const f: any = t.fill;
  console.log(typeof n === "string" ? "string" : "number", n + 1, f === undefined ? "gone" : "there");
  console.log(t.pick({ x: "BigInt64Array" }), t.hasOwnProperty("length"));
  try {
    t.fill(1n);
    console.log("ran");
  } catch (e: any) {
    console.log(e.name);
  }
  Object.setPrototypeOf(BigInt64Array.prototype, null);
  const z: any = new BigInt64Array(2);
  console.log(z.hasOwnProperty === undefined, z.pick === undefined);
}
{
  const before: any = new BigUint64Array(2);
  console.log("BigUint64Array", before.length, typeof before.fill);
  Object.setPrototypeOf(BigUint64Array.prototype, { length: "abc", pick(o: any) { return o.x; } });
  const t: any = new BigUint64Array(2);
  const n: any = t.length;
  const f: any = t.fill;
  console.log(typeof n === "string" ? "string" : "number", n + 1, f === undefined ? "gone" : "there");
  console.log(t.pick({ x: "BigUint64Array" }), t.hasOwnProperty("length"));
  try {
    t.fill(1n);
    console.log("ran");
  } catch (e: any) {
    console.log(e.name);
  }
  Object.setPrototypeOf(BigUint64Array.prototype, null);
  const z: any = new BigUint64Array(2);
  console.log(z.hasOwnProperty === undefined, z.pick === undefined);
}
