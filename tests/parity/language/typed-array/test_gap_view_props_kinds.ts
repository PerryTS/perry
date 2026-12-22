function readView(t: any) {
  return String(t.length) + "/" + String(t.byteLength) + "/" + String(t.byteOffset) + "/" + typeof t.buffer;
}
const results: string[] = [];
for (const C of [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float16Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array] as any[]) {
  const view = new C(2);
  const old = Object.getPrototypeOf(C.prototype);
  Object.setPrototypeOf(C.prototype, {length: 4, byteLength: 3, byteOffset: 2, buffer: "shadow"});
  const one = readView(view);
  Object.setPrototypeOf(C.prototype, null);
  const two = readView(view);
  Object.setPrototypeOf(C.prototype, old);
  results.push(C.name + " " + one + " " + two + " " + readView(view));
}
console.log(results.join("\n"));
