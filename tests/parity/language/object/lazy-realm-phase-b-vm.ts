// Lazy realm step 2, R-V: a vm context created before the main realm observes
// the step-2 families births its own copies eagerly; the main realm's
// families are its own when born later.
import * as vm from "node:vm";
let bornU8: any, bornDate: any, bornWm: any, bornAb: any, bornVmU8: any, bornVmDate: any;
const keep: { i: number; s: string }[] = [];
for (let i = 0; i < 50; i++) {
  keep.push({ i, s: "v" + i });
  if (i === 10) {
    const ctx = vm.createContext({});
    const vmU8 = vm.runInContext("Uint8Array", ctx);
    const vmDate = vm.runInContext("Date", ctx);
    console.log("vm", typeof vmU8, typeof vmDate);
    const u8 = new Uint8Array([1, 2]);
    console.log("main u8", Object.getPrototypeOf(u8) === Uint8Array.prototype, u8 instanceof Uint8Array);
    console.log("distinct", vmU8 !== Uint8Array, vmDate !== Date);
    const d = new Date(5);
    console.log("main date", Object.getPrototypeOf(d) === Date.prototype, d.getTime());
    const wm = new WeakMap();
    console.log("main weakmap", Object.getPrototypeOf(wm) === WeakMap.prototype);
    const ab = new ArrayBuffer(2);
    console.log("main ab", Object.getPrototypeOf(ab) === ArrayBuffer.prototype);
    console.log("main TA", Object.getPrototypeOf(Uint8Array) === Object.getPrototypeOf(Int32Array));
    console.log("Buffer", Object.getPrototypeOf(Buffer.prototype) === Uint8Array.prototype, Buffer.from([7])[0]);
    bornU8 = u8;
    bornDate = d;
    bornWm = wm;
    bornAb = ab;
    bornVmU8 = vmU8;
    bornVmDate = vmDate;
  }
}
let sum = 0;
for (const k of keep) sum += k.i + k.s.length;
console.log("keep", keep.length, sum, keep[0].s, keep[49].s);
console.log("after u8", Object.getPrototypeOf(bornU8) === Uint8Array.prototype, new Uint8Array([3]) instanceof Uint8Array, Object.getPrototypeOf(new Uint8Array(1)) === Object.getPrototypeOf(bornU8), bornVmU8 !== Uint8Array, Uint8Array.BYTES_PER_ELEMENT, Uint8Array.from([9])[0]);
console.log("after date", Object.getPrototypeOf(bornDate) === Date.prototype, new Date(7).getTime(), bornDate.getTime(), typeof Date.now(), Date.UTC(2000, 0, 1), bornVmDate !== Date);
console.log("after wm", Object.getPrototypeOf(bornWm) === WeakMap.prototype, new WeakMap() instanceof WeakMap, bornWm instanceof WeakMap);
console.log("after ab", Object.getPrototypeOf(bornAb) === ArrayBuffer.prototype, new ArrayBuffer(3).byteLength, ArrayBuffer.isView(bornU8), bornAb.byteLength);
