// R-DV-KIND-READ: an integer DataView get is an integer in the element
// type's interval, for every byte pattern and both byte orders. A get that
// throws returns nothing; an own or subclass get is not the rule (a replaced
// prototype method: dv-kind-read-replaced.ts).
const buf = new ArrayBuffer(16);
const dv = new DataView(buf);
const bytes = new Uint8Array(buf);
function fill(seed: number): void {
  for (let i = 0; i < 16; i++) bytes[i] = (seed + i * 37) & 255;
}
function all(v: DataView, o: number, le: boolean): number[] {
  const a = v.getInt8(o);
  const b = v.getUint8(o);
  const c = v.getInt16(o, le);
  const d = v.getUint16(o, le);
  const e = v.getInt32(o, le);
  const f = v.getUint32(o, le);
  // Uses that an interval feeds: sums past the kind, keys, compares, signs.
  return [a, b, c, d, e, f, f + 1, f * 2, e - 1, a < 0 ? 1 : 0, c < 0 ? 1 : 0, f > 2147483648 ? 1 : 0, 1 / (b + 1) > 0 ? 1 : 0];
}
for (const seed of [0, 1, 127, 128, 200, 255]) {
  fill(seed);
  console.log(seed, all(dv, 0, false).join(","), all(dv, 3, true).join(","));
}
bytes.fill(255);
console.log("ff", all(dv, 0, false).join(","), all(dv, 8, true).join(","));
bytes.fill(0);
bytes[0] = 128;
console.log("80", all(dv, 0, false).join(","), all(dv, 0, true).join(","));
// getUint32 at its maximum used in arithmetic: must not wrap.
bytes.fill(255);
let top = dv.getUint32(4);
top = top + 1;
console.log(top, top === 4294967296, dv.getUint32(0, true) + dv.getUint32(4, true));
// Zero is +0.
bytes.fill(0);
console.log(Object.is(dv.getInt8(0), 0), Object.is(dv.getInt32(0, true), 0), 1 / dv.getUint16(2));
// Float and BigInt gets keep their own values.
bytes[0] = 128;
console.log(Object.is(dv.getFloat32(0), -0), dv.getFloat64(0), dv.getBigInt64(0), dv.getBigUint64(0, true));
// Out-of-range offsets throw a RangeError and return nothing.
function attempt(f: () => number): string {
  try {
    return String(f());
  } catch (e) {
    return (e as Error).constructor.name;
  }
}
console.log(
  attempt(() => dv.getUint8(16)),
  attempt(() => dv.getUint32(13)),
  attempt(() => dv.getInt16(-1)),
  attempt(() => dv.getInt32(Infinity)),
  attempt(() => dv.getUint16(15, true)),
  attempt(() => dv.getUint8(15)),
);
// A view with an offset and a length reads through its own window.
const win = new DataView(buf, 4, 4);
bytes[4] = 0xfe;
bytes[7] = 0x81;
console.log(win.getInt8(0), win.getUint8(3), win.getInt32(0), win.getUint32(0, true), attempt(() => win.getUint8(4)));
// A subclass method and an own method are not the intrinsic get.
class Wide extends DataView {
  getUint8(o: number): number {
    return 1000.5 + o;
  }
}
function first(v: DataView): number {
  const x = v.getUint8(1);
  return x + 1;
}
console.log(first(new Wide(buf)), first(win));
const own: any = new DataView(buf);
own.getInt8 = function (): number {
  return -0;
};
console.log(Object.is(own.getInt8(0), -0));
// A detached buffer: TypeError.
const gone = new ArrayBuffer(8);
const gv = new DataView(gone);
new Uint8Array(gone)[0] = 200;
console.log(gv.getUint8(0), gv.getInt8(0));
(gone as any).transfer();
console.log(attempt(() => gv.getUint8(0)), attempt(() => gv.getUint32(0)));
// The result as a key and a bit operand: an integer consumer of the interval.
const hist = new Int32Array(256);
function tally(v: DataView, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    let b = v.getUint8(i);
    hist[b] += 1;
    s = (s + (b << 1)) | 0;
  }
  return s;
}
bytes.fill(200);
console.log(tally(dv, 16), hist[200], hist[72]);
