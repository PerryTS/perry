// Lazy realm step 2, R-V: a vm context created before the main realm observes
// the step-2 families births its own copies eagerly; the main realm's
// families are its own when born later.
import * as vm from "node:vm";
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
