// `%TypedArray%.prototype.indexOf` / `lastIndexOf` (IsStrictlyEqual) and
// `includes` (SameValueZero) on a plain Uint8Array or a subclass instance: a
// string, an out-of-range or a fractional number matches no element. A Buffer
// keeps Node's rules (a string searches its bytes, a number its low byte).
const plain = new Uint8Array([49, 1, 2, 0]);
const loose: any = plain;
console.log("typed", plain.indexOf(257), plain.includes(257), plain.indexOf(1.5), plain.lastIndexOf(257), plain.includes(-0), plain.indexOf(-256));
console.log("any", loose.indexOf("1"), loose.lastIndexOf("1"), loose.includes("1"), loose.indexOf(257), loose.includes(1.5), loose.indexOf(1n), loose.indexOf(true));
console.log("fromIndex", loose.indexOf(1, NaN), loose.lastIndexOf(1, NaN), loose.lastIndexOf(1, undefined), loose.lastIndexOf(1), loose.indexOf(2, -2), loose.includes(49, 1));
console.log("NaN needle", new Float64Array([NaN]).includes(NaN), loose.includes(NaN), loose.indexOf(NaN));

class Bytes extends Uint8Array {}
const sub: any = new Bytes([1, 2, 1]);
console.log("subclass", sub.indexOf(257), sub.indexOf("1"), sub.includes(1.5), sub.lastIndexOf(1, NaN), sub.indexOf(1, 1));

const indexOf: any = Uint8Array.prototype.indexOf;
console.log("borrowed", indexOf.call(plain, 257), indexOf.call(plain, "1"));

const buf: any = Buffer.from([49, 1, 2]);
console.log("Buffer", buf.indexOf("1"), buf.indexOf(257), buf.includes(257), buf.indexOf(1.5), buf.lastIndexOf("1"));

// Non-empty receiver converts `fromIndex` before rejecting an unmatched needle;
// an empty receiver short-circuits before converting `fromIndex`.
const throwingOffset = { valueOf() { throw "offset"; } };
const one: any = new Uint8Array([1]);
const empty: any = new Uint8Array(0);
for (const [label, fn] of [
  ["indexOf", () => one.indexOf(257, throwingOffset)],
  ["lastIndexOf", () => one.lastIndexOf(257, throwingOffset)],
  ["includes", () => one.includes(257, throwingOffset)],
  ["empty indexOf", () => empty.indexOf(257, throwingOffset)],
  ["empty lastIndexOf", () => empty.lastIndexOf(257, throwingOffset)],
  ["empty includes", () => empty.includes(257, throwingOffset)],
] as const) {
  try {
    console.log("order", label, "ret", fn());
  } catch (e) {
    console.log("order", label, "threw", e);
  }
}

// A `fromIndex` whose `valueOf` shrinks or detaches the buffer ends the scan at
// the new length: an index past it fails HasProperty, so no 0 byte matches;
// `includes` reads it with [[Get]], so an `undefined` needle matches.
const shrinking = (abLen: number, act: (ab: any) => void, run: (u: any, from: any) => unknown) => {
  const ab: any = new (ArrayBuffer as any)(abLen, { maxByteLength: 8 });
  const u: any = new Uint8Array(ab);
  u.set([1, 0, 0, 0].slice(0, abLen));
  return run(u, { valueOf() { act(ab); return 0; } });
};
console.log(
  "shrink",
  shrinking(4, (ab) => ab.resize(1), (u, from) => u.indexOf(0, from)),
  shrinking(4, (ab) => ab.resize(1), (u, from) => u.includes(0, from)),
  shrinking(4, (ab) => ab.resize(2), (u, from) => u.lastIndexOf(0, { valueOf() { from.valueOf(); return 3; } })),
  shrinking(4, (ab) => ab.transfer(), (u, from) => u.indexOf(0, from)),
  shrinking(4, (ab) => ab.resize(1), (u, from) => u.includes(undefined, from)),
  shrinking(4, (ab) => ab.resize(1), (u, from) => u.indexOf(undefined, from)),
);

const clamped: any = new Uint8ClampedArray([49, 1, 2]);
console.log("clamped", clamped.indexOf("1"), clamped.indexOf(257), clamped.includes(1.5), clamped.lastIndexOf(1), clamped.includes(2));
