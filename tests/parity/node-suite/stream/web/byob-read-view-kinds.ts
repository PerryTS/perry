// The value of a BYOB read has the kind of the view that was passed in.
const kinds: any[] = [
  Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array,
  Float32Array, Float64Array, BigInt64Array, BigUint64Array, DataView,
];
const stream = (): any =>
  new ReadableStream({
    type: "bytes",
    start(c: any) {
      const bytes = new Uint8Array(8);
      bytes[0] = 1;
      c.enqueue(bytes);
    },
  } as any);
for (const Kind of kinds) {
  const { value } = await stream().getReader({ mode: "byob" }).read(new Kind(new ArrayBuffer(8)));
  console.log(
    value.constructor.name, value instanceof Kind, Object.getPrototypeOf(value) === Kind.prototype,
    Object.prototype.toString.call(value), value.byteLength, value.buffer instanceof ArrayBuffer,
  );
}
{
  const { value } = await stream().getReader({ mode: "byob" }).read(new BigInt64Array(1));
  console.log("bigint", typeof value[0], value[0] === 1n, value[0] + 1n, value instanceof BigInt64Array, value instanceof Uint8Array);
  const again = new BigInt64Array(value.buffer);
  console.log("bigint again", typeof again[0], again[0] === 1n);
}
{
  const { value } = await stream().getReader({ mode: "byob" }).read(new Uint16Array(4));
  console.log("number", typeof value[0], value[0] === 1, value[0] + 1, value.length, value instanceof Uint16Array);
}
{
  const { value } = await stream().getReader({ mode: "byob" }).read(new DataView(new ArrayBuffer(8)));
  console.log("DataView", value.getUint8(0), value.getBigInt64(0, true) === 1n, typeof value[0]);
}
export {};
