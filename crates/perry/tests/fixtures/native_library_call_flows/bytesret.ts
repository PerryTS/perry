import { bytes, bsame, blie } from "natx";

// `bytes` as a result: a plain Uint8Array over its own ArrayBuffer.
const a = bytes(4);
console.log(a.length, a.byteLength, a.byteOffset, a[0] + 1, a[9]);
console.log(Object.getPrototypeOf(a) === Uint8Array.prototype, Object.keys(a).join());
console.log(a.buffer.byteLength, a.buffer instanceof ArrayBuffer, a.buffer === a.buffer);
const w = new Uint16Array(a.buffer);
w[0] = 0x0102;
console.log(a[0], a[1], w.length, a.buffer.slice(1, 3).byteLength);
let sum = 0;
for (const x of bytes(6)) sum += x;
console.log("sum", sum, bytes(0).length);
// The library returns the cell it was handed: the program gets another
// object, without the expando and over another buffer.
const mine: any = new Uint8Array([7, 8, 9]);
mine.tag = "t";
const copy: any = bsame(mine);
copy[0] = 70;
console.log(copy === mine, copy.tag, mine[0], copy[0], copy.length, copy.buffer === mine.buffer);
// Anything but a Uint8Array is a TypeError at the boundary.
for (const n of [-1, 2]) {
  try {
    console.log("no throw", blie(n).length);
  } catch (e: any) {
    console.log("lie", e instanceof TypeError);
  }
}
try {
  bsame("text");
  console.log("no throw");
} catch (e: any) {
  console.log("text", e instanceof TypeError);
}
