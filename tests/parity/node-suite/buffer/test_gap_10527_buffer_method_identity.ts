// #10527: Buffer prototype methods read off an instance must return the
// canonical `Buffer.prototype` function (stable identity across repeated reads
// and across instances, matching `Buffer.prototype[m]`), work with `.call` on
// another buffer/Uint8Array, and preserve Node's `.length` and `.name`.
import { Buffer } from "node:buffer";

const b1: any = Buffer.from([10, 20, 30, 40, 50, 60, 70, 80]);
const b2: any = Buffer.from([1, 2, 3, 4, 5, 6, 7, 8]);

// 1. Direct dot-access identity: same on repeated read, across instances,
//    and strictly equal to Buffer.prototype.<m>.
console.log(
  "dot readUInt8:",
  b1.readUInt8 === b1.readUInt8,
  b1.readUInt8 === b2.readUInt8,
  b1.readUInt8 === Buffer.prototype.readUInt8,
);
console.log(
  "dot writeUInt8:",
  b1.writeUInt8 === b1.writeUInt8,
  b1.writeUInt8 === b2.writeUInt8,
  b1.writeUInt8 === Buffer.prototype.writeUInt8,
);
console.log(
  "dot toString:",
  b1.toString === b1.toString,
  b1.toString === b2.toString,
  b1.toString === Buffer.prototype.toString,
);
console.log(
  "dot copy:",
  b1.copy === b1.copy,
  b1.copy === b2.copy,
  b1.copy === Buffer.prototype.copy,
);
console.log(
  "dot slice:",
  b1.slice === b1.slice,
  b1.slice === b2.slice,
  b1.slice === Buffer.prototype.slice,
);
console.log(
  "dot subarray:",
  b1.subarray === b1.subarray,
  b1.subarray === b2.subarray,
  b1.subarray === Buffer.prototype.subarray,
);
console.log(
  "dot indexOf:",
  b1.indexOf === b1.indexOf,
  b1.indexOf === b2.indexOf,
  b1.indexOf === Buffer.prototype.indexOf,
);
console.log(
  "dot equals:",
  b1.equals === b1.equals,
  b1.equals === b2.equals,
  b1.equals === Buffer.prototype.equals,
);
console.log(
  "dot compare:",
  b1.compare === b1.compare,
  b1.compare === b2.compare,
  b1.compare === Buffer.prototype.compare,
);
console.log(
  "dot swap16:",
  b1.swap16 === b1.swap16,
  b1.swap16 === b2.swap16,
  b1.swap16 === Buffer.prototype.swap16,
);

// 2. Computed-key identity (the mysql2 MockBuffer `res[op]` read path).
const methods = [
  "readUInt8",
  "readInt8",
  "readUInt16LE",
  "readUInt32BE",
  "writeUInt8",
  "writeUInt32LE",
  "toString",
  "copy",
  "equals",
  "compare",
  "indexOf",
  "lastIndexOf",
  "includes",
  "fill",
  "write",
  "toJSON",
  "subarray",
  "slice",
  "swap16",
  "swap32",
  "swap64",
];
let computedOk = true;
for (const m of methods) {
  const f1 = b1[m];
  const f2 = b2[m];
  const fp = (Buffer.prototype as any)[m];
  if (!(f1 === b1[m] && f1 === f2 && f1 === fp)) {
    console.log("computed mismatch:", m);
    computedOk = false;
  }
}
console.log("computed all match:", computedOk);

// 3. `.call` on another Buffer and on a Uint8Array uses the explicit `this`,
//    not the buffer the method was read from.
const r = b1.readUInt8;
console.log("call readUInt8 on b2:", r.call(b2, 0), r.call(b2, 3));
console.log("call readUInt8 on u8:", r.call(new Uint8Array([99, 88]), 0));

const ts = b1.toString;
console.log("call toString on b2:", ts.call(Buffer.from("hello"), "utf8"));

const w = b1.writeUInt8;
const dst = Buffer.alloc(4);
w.call(dst, 0xab, 2);
console.log("call writeUInt8 on dst:", dst[2], b1[2]);

const sl = b1.slice;
console.log("call slice on b2:", sl.call(b2, 1, 4).toString("hex"));

const idx = b1.indexOf;
console.log("call indexOf on b2:", idx.call(b2, 5));

const eq = b1.equals;
console.log("call equals:", eq.call(b2, b2), eq.call(b2, b1));

// 4. `.length` and `.name` match Node.
const namedMethods = [
  "toString",
  "writeUInt8",
  "writeUInt32LE",
  "copy",
  "equals",
  "compare",
  "indexOf",
  "lastIndexOf",
  "includes",
  "fill",
  "write",
  "toJSON",
  "subarray",
  "slice",
  "swap16",
  "swap32",
  "swap64",
];
for (const m of namedMethods) {
  const f = b1[m];
  console.log("meta", m, f.name, f.length);
}
console.log(
  "read lengths:",
  b1.readUInt8.length,
  b1.readInt8.length,
  b1.readUInt16LE.length,
  b1.readUInt32BE.length,
  b1.readFloatLE.length,
  b1.readDoubleBE.length,
);

// 5. Detached call without a Buffer/Uint8Array receiver throws TypeError.
try {
  const detached = b1.readUInt8;
  detached(0);
  console.log("detached: no throw");
} catch (e: any) {
  console.log("detached:", e.name);
}

// 6. Own-property shadowing overrides only the receiver, not other instances
//    or Buffer.prototype.
const noop = () => 777;
b1.writeUInt8 = noop;
console.log(
  "shadow:",
  b1.writeUInt8 === noop,
  b2.writeUInt8 === Buffer.prototype.writeUInt8,
  b1.writeUInt8(),
);

// 7. A method read off one Buffer and called on another runs the builtin
//    body, not the other receiver's own shadow.
const shadowed: any = Buffer.from([7, 8, 9]);
shadowed.readUInt8 = () => 99;
console.log("extracted on shadowed:", b2.readUInt8.call(shadowed, 0));

// 8. A builtin stored under another name keeps its own body.
const aliased: any = Buffer.from([1, 2, 3, 4]);
(Buffer.prototype as any).readUInt16LE = Buffer.prototype.readUInt8;
console.log("aliased:", aliased.readUInt16LE(0), aliased["readUInt16LE"](1));
