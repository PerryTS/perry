// R-TA-STORE-LANE / R-TA-STORE-NUMBER: element stores into every integer kind
// from i32 chains and from proven Numbers (edge values that `fptosi` cannot
// take: NaN, -0, the infinities, 2^31, 2^32+5, 2^63, 1e300), used and discarded
// assignment values, a string key, and Uint8Clamped (not modular).
const show = (t: ArrayLike<number>): string =>
  Array.from(t as any, (v: number) => (Object.is(v, -0) ? "-0" : String(v))).join(",");

const EDGE: number[] = [NaN, -0, Infinity, -Infinity, 2147483648, 4294967301, -1, 300, -129, 40000,
  9223372036854775808, -9223372036854775808, 1e300, 2.5, -2.5, 255.5, 0.49999999999999994];

function fromNumbers(): string {
  const n = EDGE.length;
  const u8 = new Uint8Array(n), c8 = new Uint8ClampedArray(n), i8 = new Int8Array(n);
  const i16 = new Int16Array(n), u16 = new Uint16Array(n), i32 = new Int32Array(n), u32 = new Uint32Array(n);
  for (let i = 0; i < n; i++) {
    const v = EDGE[i] * 1;
    u8[i] = v; c8[i] = v; i8[i] = v; i16[i] = v; u16[i] = v; i32[i] = v; u32[i] = v;
  }
  return ["num u8 " + show(u8), "num c8 " + show(c8), "num i8 " + show(i8), "num i16 " + show(i16),
    "num u16 " + show(u16), "num i32 " + show(i32), "num u32 " + show(u32)].join("\n");
}

function products(): string {
  // the jpeg dequant shape: a product of two element reads, one maybe past the end
  const zz = new Int32Array(8), qt = new Uint16Array(6), p = new Int32Array(8), b = new Uint8Array(8);
  for (let i = 0; i < 8; i++) { zz[i] = (i * 1103515245) | 0; if (i < 6) qt[i] = 65535 - i * 999; }
  for (let i = 0; i < 8; i++) { p[i] = zz[i] * qt[i]; b[i] = zz[i] * qt[i]; }
  return "prod " + show(p) + " / " + show(b);
}

function fromChains(): string {
  const n = 9;
  const w = new Int32Array(n);
  for (let i = 0; i < n; i++) w[i] = (i * 2654435761) | 0;
  const u8 = new Uint8Array(n), c8 = new Uint8ClampedArray(n), i16 = new Int16Array(n), u32 = new Uint32Array(n);
  for (let i = 0; i < n; i++) {
    u8[i] = (w[i] >> 3) + 7;
    c8[i] = (w[i] >> 20) + 1;
    i16[i] = w[i] ^ 0x5a5a;
    u32[i] = (w[i] | 0) - 1;
  }
  return "chain " + show(u8) + " / " + show(c8) + " / " + show(i16) + " / " + show(u32);
}

function usedValues(): string {
  const u8 = new Uint8Array(4), i16 = new Int16Array(4), out: number[] = [];
  const big = new Int32Array([2147483647, -2147483648, 5, 0]);
  for (let i = 0; i < 4; i++) {
    const a = (u8[i] = big[i] + big[i]);
    const b = (i16[i] = EDGE[i] * 3);
    out.push(a, b);
  }
  return "used " + out.map((v) => (Object.is(v, -0) ? "-0" : String(v))).join(",") + " | " + show(u8) + " / " + show(i16);
}

function stringKey(): string {
  const u8: any = new Uint8Array(4);
  const keys: any[] = [0, "x", "1", 3, "length2", 9];
  const w = new Int32Array([300, 70000, -1, 513, 1, 2]);
  for (let i = 0; i < keys.length; i++) u8[keys[i]] = w[i] + 1;
  return "skey " + show(u8) + " x=" + u8.x + " length2=" + u8.length2 + " 9=" + u8[9];
}

console.log(fromNumbers());
console.log(products());
console.log(fromChains());
console.log(usedValues());
console.log(stringKey());
