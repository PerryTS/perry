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
console.log("end non-finite", text.indexOf("c", 0, NaN), text.indexOf("c", 0, Infinity), text.indexOf("c", 0, -Infinity), text.lastIndexOf("c", undefined, NaN), text.lastIndexOf("c", undefined, Infinity));
console.log("start vs end", text.indexOf("c", -3, 4), text.indexOf("c", -4, 6), text.indexOf("c", 5, 2), text.lastIndexOf("c", 5, 2), text.lastIndexOf("c", 1, 6), text.lastIndexOf("bc", undefined, 5), text.lastIndexOf("bc", 3, 5));
console.log("empty last", text.lastIndexOf("", -1, 3), text.lastIndexOf("", 2, 6), text.lastIndexOf("", 6, -1), text.indexOf("", 3, -1), text.indexOf("", 9, 9));
const wide: any = Buffer.from("abab", "utf16le");
console.log("end utf16le", wide.indexOf("b", 0, 4, "utf16le"), wide.indexOf("b", 0, 3, "utf16le"), wide.lastIndexOf("a", 7, 5, "utf16le"));
console.log("end utf16le empty/view", wide.indexOf("", 5, 3, "utf16le"), wide.lastIndexOf("", 8, 3, "utf16le"), wide.indexOf(Buffer.from("b", "utf16le"), 0, 3, "utf16le"), wide.indexOf(Buffer.from("b", "utf16le"), 0, 4, "utf16le"), wide.lastIndexOf(Buffer.from("a", "utf16le"), undefined, 5, "utf16le"));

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

// Resizable length-tracking view: default `end` reads current length, not construction length.
const rabGrown = new ArrayBuffer(2, { maxByteLength: 8 });
const tracked = new Uint8Array(rabGrown);
rabGrown.resize(4);
tracked[3] = 7;
console.log("RAB grown", indexOf.call(tracked, 7), lastIndexOf.call(tracked, 7), includes.call(tracked, 7));

// Out-of-bounds fixed-length view and detached view report length 0.
const rabOob = new ArrayBuffer(4, { maxByteLength: 8 });
const fixedOob = new Uint8Array(rabOob, 0, 4);
fixedOob[1] = 9;
rabOob.resize(2);
console.log("RAB oob", indexOf.call(fixedOob, 9), lastIndexOf.call(fixedOob, 9), includes.call(fixedOob, 9));
const abDet = new ArrayBuffer(4);
const detView = new Uint8Array(abDet);
detView[1] = 9;
abDet.transfer();
console.log("RAB detached", indexOf.call(detView, 9), lastIndexOf.call(detView, 9), includes.call(detView, 9));

// Explicit `end` is not capped to entry-time length before `offset.valueOf()` grows the view;
// omitted `end` captures entry-time `this.length`, matching Node 26.
const rabExp1 = new ArrayBuffer(2, { maxByteLength: 8 });
const viewExp1 = new Uint8Array(rabExp1);
const growZero = { valueOf() { rabExp1.resize(4); viewExp1[3] = 7; return 0; } };
console.log("RAB explicit end indexOf", indexOf.call(viewExp1, 7, growZero, 4));

const rabExp2 = new ArrayBuffer(2, { maxByteLength: 8 });
const viewExp2 = new Uint8Array(rabExp2);
const growNaN = { valueOf() { rabExp2.resize(4); viewExp2[3] = 7; return NaN; } };
console.log("RAB explicit end lastIndexOf", lastIndexOf.call(viewExp2, 7, growNaN, 4));

const rabExp3 = new ArrayBuffer(2, { maxByteLength: 8 });
const viewExp3 = new Uint8Array(rabExp3);
const growEmptyNaN = { valueOf() { rabExp3.resize(4); return NaN; } };
console.log("RAB explicit end empty lastIndexOf", lastIndexOf.call(viewExp3, "", growEmptyNaN, 4));

const rabOmit1 = new ArrayBuffer(2, { maxByteLength: 8 });
const viewOmit1 = new Uint8Array(rabOmit1);
const growOmitZero = { valueOf() { rabOmit1.resize(4); viewOmit1[3] = 7; return 0; } };
console.log("RAB omitted end indexOf", indexOf.call(viewOmit1, 7, growOmitZero));

const rabOmit2 = new ArrayBuffer(2, { maxByteLength: 8 });
const viewOmit2 = new Uint8Array(rabOmit2);
const growOmitNaN = { valueOf() { rabOmit2.resize(4); return NaN; } };
console.log("RAB omitted end empty lastIndexOf", lastIndexOf.call(viewOmit2, "", growOmitNaN));
