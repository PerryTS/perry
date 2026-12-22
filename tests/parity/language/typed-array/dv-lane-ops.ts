// R-DV-LANE (a): a DataView integer read under the ToInt32 operators is the
// lane's integer. Every getter kind, both byte orders, each operator, the
// uint32 values at and past 2^31, and the consumers that are no ToInt32
// operator (`+`, a compare of the bare read) which must keep the Number.
const buf = new ArrayBuffer(64);
const bytes = new Uint8Array(buf);
const view = new DataView(buf);
const seed = [0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x80, 0x80, 0x00, 0x00, 0x00, 0x7f, 0xff, 0xff, 0xff,
  0x01, 0x02, 0x03, 0x04, 0xfe, 0xdc, 0xba, 0x98, 0x00, 0x00, 0x00, 0x00, 0x80, 0x7f, 0x81, 0xff];
for (let i = 0; i < 64; i++) bytes[i] = seed[i % seed.length] ^ (i >= 32 ? 0x5a : 0);

function u8(v: DataView, a: number, b: number): number[] {
  return [v.getUint8(a) ^ v.getUint8(b), v.getUint8(a) | v.getUint8(b), v.getUint8(a) & v.getUint8(b),
    v.getUint8(a) << 24, v.getUint8(a) << v.getUint8(b), v.getUint8(a) >> 3, v.getUint8(a) >>> 1, ~v.getUint8(a),
    Math.imul(v.getUint8(a), 0x01010101), Math.clz32(v.getUint8(a)), v.getUint8(a) | 0, v.getUint8(a) + v.getUint8(b)];
}
function i8(v: DataView, a: number, b: number): number[] {
  return [v.getInt8(a) ^ v.getInt8(b), v.getInt8(a) | v.getInt8(b), v.getInt8(a) & v.getInt8(b),
    v.getInt8(a) << 24, v.getInt8(a) << v.getInt8(b), v.getInt8(a) >> 3, v.getInt8(a) >>> 1, ~v.getInt8(a),
    Math.imul(v.getInt8(a), 0x01010101), Math.clz32(v.getInt8(a)), v.getInt8(a) | 0, v.getInt8(a) + v.getInt8(b)];
}
function u16(v: DataView, a: number, b: number, le: boolean): number[] {
  return [v.getUint16(a, le) ^ v.getUint16(b, le), v.getUint16(a, true) | v.getUint16(b), v.getUint16(a, false) & v.getUint16(b, true),
    v.getUint16(a, le) << 16, v.getUint16(a, le) << v.getUint16(b, le), v.getUint16(a, le) >> 3, v.getUint16(a, le) >>> 1,
    ~v.getUint16(a, le), Math.imul(v.getUint16(a, le), 0x00010001), Math.clz32(v.getUint16(a, le)), v.getUint16(a, le) | 0,
    v.getUint16(a, le) + v.getUint16(b, le)];
}
function i16(v: DataView, a: number, b: number, le: boolean): number[] {
  return [v.getInt16(a, le) ^ v.getInt16(b, le), v.getInt16(a, true) | v.getInt16(b), v.getInt16(a, false) & v.getInt16(b, true),
    v.getInt16(a, le) << 16, v.getInt16(a, le) << v.getInt16(b, le), v.getInt16(a, le) >> 3, v.getInt16(a, le) >>> 1,
    ~v.getInt16(a, le), Math.imul(v.getInt16(a, le), 0x00010001), Math.clz32(v.getInt16(a, le)), v.getInt16(a, le) | 0,
    v.getInt16(a, le) + v.getInt16(b, le)];
}
function u32(v: DataView, a: number, b: number, le: boolean): number[] {
  return [v.getUint32(a, le) ^ v.getUint32(b, le), v.getUint32(a, true) | v.getUint32(b), v.getUint32(a, false) & v.getUint32(b, true),
    v.getUint32(a, le) << 1, v.getUint32(a, le) << v.getUint32(b, le), v.getUint32(a, le) >> 3, v.getUint32(a, le) >>> 1,
    v.getUint32(a, le) >>> 0, v.getUint32(a, le) >> 0, v.getUint32(a, le) >>> v.getUint32(b, le), v.getUint32(a, le) >> v.getUint32(b, le),
    ~v.getUint32(a, le), Math.imul(v.getUint32(a, le), v.getUint32(b, le)), Math.clz32(v.getUint32(a, le)), v.getUint32(a, le) | 0,
    (v.getUint32(a, le) ^ v.getUint32(b, le)) >>> 0, (v.getUint32(a, le) & 0xff) + 1, (v.getUint32(a, le) ^ 1) * 3,
    v.getUint32(a, le) + 1, v.getUint32(a, le) + v.getUint32(b, le), v.getUint32(a, le) * 2, -v.getUint32(a, le) | 0,
    -v.getUint32(a, le) ^ v.getUint32(b, le)];
}
function i32(v: DataView, a: number, b: number, le: boolean): number[] {
  return [v.getInt32(a, le) ^ v.getInt32(b, le), v.getInt32(a, true) | v.getInt32(b), v.getInt32(a, false) & v.getInt32(b, true),
    v.getInt32(a, le) << 1, v.getInt32(a, le) << v.getInt32(b, le), v.getInt32(a, le) >> 3, v.getInt32(a, le) >>> 1,
    v.getInt32(a, le) >>> 0, v.getInt32(a, le) >> 0, v.getInt32(a, le) >>> v.getInt32(b, le), v.getInt32(a, le) >> v.getInt32(b, le),
    ~v.getInt32(a, le), Math.imul(v.getInt32(a, le), v.getInt32(b, le)), Math.clz32(v.getInt32(a, le)), v.getInt32(a, le) | 0,
    (v.getInt32(a, le) ^ v.getInt32(b, le)) >>> 0, (v.getInt32(a, le) & 0xff) + 1, (v.getInt32(a, le) ^ 1) * 3,
    v.getInt32(a, le) + 1, v.getInt32(a, le) + v.getInt32(b, le), v.getInt32(a, le) * 2, -v.getInt32(a, le) | 0,
    -v.getInt32(a, le) ^ v.getInt32(b, le)];
}
// Compares: of chains built on the reads (integer context) and of the bare
// reads (Numbers: 0xffffffff > 0, never -1 > 0).
function cmp(v: DataView, a: number, b: number, le: boolean): string {
  let s = "";
  s += (v.getUint32(a, le) ^ v.getUint32(b, le)) === 0 ? "e" : "n";
  s += (v.getUint32(a, le) ^ v.getUint32(b, le)) < 0 ? "<" : ">";
  s += (v.getUint32(a, le) | 0) < (v.getUint32(b, le) | 0) ? "<" : ">";
  s += (v.getUint32(a, le) >>> 0) < (v.getUint32(b, le) >>> 0) ? "<" : ">";
  s += v.getUint32(a, le) < v.getUint32(b, le) ? "<" : ">";
  s += v.getUint32(a, le) > 0 ? "p" : "z";
  s += v.getUint32(a, le) === 0xffffffff ? "F" : "f";
  s += (v.getUint32(a, le) | 0) === -1 ? "M" : "m";
  s += v.getInt32(a, le) < v.getInt32(b, le) ? "<" : ">";
  s += (v.getInt8(a) & 0xff) >= (v.getUint8(b) & 0xff) ? "g" : "l";
  s += (v.getUint16(a, le) << 16) <= (v.getInt16(b, le) << 16) ? "l" : "g";
  s += (v.getInt16(a, le) >> 1) !== (v.getUint16(a, le) >> 1) ? "d" : "s";
  return s;
}
// A dynamic byte order (a Boolean, undefined, and values ToBoolean converts).
function order(v: DataView, a: number, le: any): number {
  return (v.getUint32(a, le) ^ v.getInt16(a, le)) | 0;
}
// The word compare of a match finder: the shape the rule was built for.
function match(v: DataView, p: number, c: number, max: number): number {
  let len = 0;
  while (len + 4 <= max) {
    const diff = v.getUint32(p + len, true) ^ v.getUint32(c + len, true);
    if (diff !== 0) return len + (Math.clz32(diff & -diff) ^ 31) / 8 | 0;
    len += 4;
  }
  return len;
}

let h = 0;
const mix = (xs: number[]): void => { for (const x of xs) h = (Math.imul(h, 31) + (x | 0) + (x > 0 ? 7 : x < 0 ? 3 : 1)) | 0; };
const pairs = [[0, 4], [4, 8], [8, 12], [12, 0], [16, 20], [20, 24], [24, 28], [28, 0], [1, 5], [3, 7], [33, 46], [60, 0]];
for (const [a, b] of pairs) {
  mix(u8(view, a, b)); mix(i8(view, a, b));
  for (const le of [true, false]) {
    mix(u16(view, a, b, le)); mix(i16(view, a, b, le)); mix(u32(view, a, b, le)); mix(i32(view, a, b, le));
  }
}
console.log("h", h);
console.log(u32(view, 0, 4, true).join(","));
console.log(u32(view, 4, 8, false).join(","));
console.log(u32(view, 4, 0, true).join(","));
console.log(i32(view, 4, 0, true).join(","));
console.log(i32(view, 12, 8, false).join(","));
console.log(u16(view, 0, 28, true).join(","));
console.log(i16(view, 28, 30, false).join(","));
console.log(u8(view, 0, 7).join(","), i8(view, 7, 0).join(","));
console.log(pairs.map(([a, b]) => cmp(view, a, b, true) + cmp(view, a, b, false)).join(" "));
console.log([true, false, undefined, null, 0, 1, "", "x", NaN, {}].map((le) => order(view, 4, le)).join(","));
bytes.set(bytes.subarray(0, 24), 32);
console.log(match(view, 0, 32, 24), match(view, 4, 36, 20));
bytes[32 + 13] ^= 0x10;
console.log(match(view, 0, 32, 24), match(view, 4, 36, 20), match(view, 12, 44, 12), match(view, 13, 45, 8));
