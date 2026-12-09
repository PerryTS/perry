// `%TypedArray%.prototype.lastIndexOf` borrowed for a Buffer is the typed-array
// method: an absent fromIndex starts at the end, a present one is
// ToIntegerOrInfinity, so NaN and an explicit undefined are index 0.
// `Buffer#lastIndexOf` searches the whole buffer for the same offsets.
import { Buffer } from "node:buffer";

const buf = Buffer.from([1, 2, 1, 3, 1]);
const u8 = new Uint8Array([1, 2, 1, 3, 1]);
class Sub extends Uint8Array {}
const sub = new Sub([1, 2, 1, 3, 1]);
const anyBuf: any = buf;
const TA: any = Object.getPrototypeOf(Uint8Array.prototype);

const offsets: [string, any][] = [
  ["NaN", NaN],
  ["undefined", undefined],
  ["null", null],
  ['"x"', "x"],
  ['"2"', "2"],
  ["{}", {}],
  ["2.7", 2.7],
  ["-1", -1],
  ["-5", -5],
  ["-6", -6],
  ["Infinity", Infinity],
  ["-Infinity", -Infinity],
  ["valueOf", { valueOf: () => 3 }],
];
for (const [name, o] of offsets) {
  console.log(
    name,
    "typed:",
    Uint8Array.prototype.lastIndexOf.call(buf, 1, o),
    Uint8Array.prototype.lastIndexOf.call(anyBuf, 1, o),
    Uint8Array.prototype.lastIndexOf.apply(anyBuf, [1, o]),
    TA.lastIndexOf.call(buf, 1, o),
    Reflect.apply(TA.lastIndexOf, buf, [1, o]),
    TA.lastIndexOf.bind(buf)(1, o),
    Uint8Array.prototype.lastIndexOf.call(u8, 1, o),
    Uint8Array.prototype.lastIndexOf.call(sub, 1, o),
    u8.lastIndexOf(1, o),
    "buffer:",
    buf.lastIndexOf(1, o),
    anyBuf.lastIndexOf(1, o),
    Buffer.prototype.lastIndexOf.call(buf, 1, o),
  );
}
console.log(
  "omitted",
  Uint8Array.prototype.lastIndexOf.call(buf, 1),
  TA.lastIndexOf.apply(buf, [1]),
  TA.lastIndexOf.call(u8, 1),
  buf.lastIndexOf(1),
  u8.lastIndexOf(1),
);

// A declared element type is not the receiver: the Buffer keeps its own method.
const search = (xs: number[], v: number, o: number) =>
  `${xs.indexOf(v)} ${xs.lastIndexOf(v)} ${xs.lastIndexOf(v, o)} ${xs.includes(v)}`;
console.log("Buffer as number[]", search(anyBuf, 1, NaN), "|", search(anyBuf, 257, NaN));
console.log("Uint8Array as number[]", search(u8 as any, 1, NaN), "|", search(u8 as any, 257, NaN));

// Array.prototype's methods, borrowed, compare elements and never reduce mod 256.
const AP: any = Array.prototype;
console.log(
  "Array.prototype",
  AP.lastIndexOf.call(buf, 1, NaN),
  AP.lastIndexOf.call(buf, 1),
  AP.lastIndexOf.call(buf, 257),
  AP.indexOf.call(buf, 257),
  AP.includes.call(buf, 257),
  AP.indexOf.call(buf, 3),
);

// fromIndex is converted before the needle is compared, even for a needle no
// byte can equal.
const seen: string[] = [];
const offset = (tag: string) => ({ valueOf() { seen.push(tag); return 0; } });
TA.lastIndexOf.call(u8, 300, offset("lastIndexOf"));
TA.indexOf.call(u8, 300, offset("indexOf"));
TA.includes.call(u8, 300, offset("includes"));
TA.lastIndexOf.call(new Uint8Array(0), 1, offset("empty"));
console.log("valueOf", seen.join(" "));
