// `Buffer.prototype.indexOf` / `lastIndexOf` / `includes(value, byteOffset,
// end, encoding)` follow Node's `bidirectionalIndexOf`: a number needle is the
// byte `(value >>> 0) & 0xff`, a needle that is not a number, string or
// Uint8Array throws ERR_INVALID_ARG_TYPE, a number `end` (Node 26) bounds the
// search, and the methods keep these rules on a plain Uint8Array receiver.
import { Buffer } from "node:buffer";

const bytes = Buffer.from([49, 1, 2, 255]);
console.log("byte", bytes.indexOf(257), bytes.indexOf(-255), bytes.lastIndexOf(-1.5), bytes.includes(4294967041), bytes.indexOf(1.9), bytes.indexOf(NaN), bytes.indexOf(Infinity));

const values: unknown[] = [{}, [1], true, undefined, null, Symbol("s"), 1n];
for (const value of values) {
  for (const method of ["indexOf", "lastIndexOf", "includes"] as const) {
    try {
      console.log(method, (bytes as any)[method](value));
    } catch (e: any) {
      console.log(method, e.name, e.code, e.message);
    }
  }
}
let coerced = false;
try {
  bytes.indexOf({} as any, { valueOf: () => { coerced = true; return 0; } } as any);
} catch (e: any) {
  console.log("offset coerced first:", coerced, e.code);
}
try {
  bytes.indexOf({} as any, 0, "nope" as any);
} catch (e: any) {
  console.log("bad value, bad encoding:", e.code);
}

const text: any = Buffer.from("abcabc");
console.log("end", text.indexOf("c", 0, 2), text.indexOf("c", 0, 3), text.includes("c", 0, 2), text.indexOf("bc", 0, 2), text.indexOf("bc", 0, 3));
console.log("end last", text.lastIndexOf("a", undefined, 3), text.lastIndexOf(99, 5, 4), text.lastIndexOf("", 6, 3), text.lastIndexOf("c", -1, 5));
console.log("end number/view", text.indexOf(99, 0, 2), text.indexOf(99, 0, 3), text.indexOf(Buffer.from("ca"), 0, 4), text.indexOf(Buffer.from("ca"), 0, 3));
console.log("end clamps", text.indexOf("b", -100, 2), text.indexOf("b", 0, -1), text.indexOf("c", 0, 1e10), text.indexOf("", 4, 2), text.indexOf("c", 0, 2.9));
console.log("end + encoding", text.indexOf("6263", 0, 3, "hex"), text.indexOf("6263", 0, 2, "hex"), text.indexOf("c", 0, "latin1"), text.indexOf("c", "latin1", 2));
const wide: any = Buffer.from("abab", "utf16le");
console.log("end utf16le", wide.indexOf("b", 0, 4, "utf16le"), wide.indexOf("b", 0, 3, "utf16le"), wide.lastIndexOf("a", 7, 5, "utf16le"));

const u8 = new Uint8Array([1, 2, 1, 3, 1]);
const lastIndexOf: any = Buffer.prototype.lastIndexOf;
const indexOf: any = Buffer.prototype.indexOf;
const includes: any = Buffer.prototype.includes;
console.log("Uint8Array receiver", lastIndexOf.call(u8, 1, NaN), lastIndexOf.call(u8, 1, undefined), lastIndexOf.call(u8, 1, "x"), lastIndexOf.call(u8, 1), lastIndexOf.call(u8, 1, 2));
console.log("Uint8Array receiver", indexOf.call(u8, 257), indexOf.call(u8, "\u0002"), lastIndexOf.call(u8, "\u0001", "latin1"), includes.call(u8, 3, 0, 3), indexOf.call(u8, 1, 1, 2));
try {
  indexOf.call(u8, {});
} catch (e: any) {
  console.log("Uint8Array receiver", e.code);
}
