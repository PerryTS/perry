// R-TA-KIND-READ: a read of an integer typed-array element is an integer in
// its kind's range (never -0, never NaN); out of bounds it is undefined.
// Each kind at both ends, in and out of bounds, Uint32 values above 2^31,
// Uint8Clamped, -0 stored into an Int32Array, and arithmetic on the reads
// whose result leaves int32.

function ends(name: string, a: any, lo: number, hi: number): void {
  a[0] = lo;
  a[1] = hi;
  a[2] = lo - 1; // wraps (Uint8Clamped clamps)
  a[3] = hi + 1;
  const x = a[0];
  const y = a[1];
  // products and sums past int32 must stay exact doubles
  const prod = x * y * 3;
  const sum = x + y + y + y;
  const sh = (y * 4017 + 2048) >> 12;
  const neg = -x;
  console.log(name, x, y, a[2], a[3], prod, sum, sh, neg, Object.is(neg, -0), x / y, y % 7);
  // out of bounds: undefined, and the arithmetic sees NaN / ToInt32 0
  const oob = a[a.length];
  const oobNeg = a[-1];
  console.log(name, "oob", oob, oobNeg, oob === undefined, a[a.length] == 0,
    a[a.length] * 2 + 1, (a[a.length] * 3 + 5) >> 1, a[a.length] | 0, a[a.length] << 4);
}

ends("i8", new Int8Array(4), -128, 127);
ends("u8", new Uint8Array(4), 0, 255);
ends("u8c", new Uint8ClampedArray(4), 0, 255);
ends("i16", new Int16Array(4), -32768, 32767);
ends("u16", new Uint16Array(4), 0, 65535);
ends("i32", new Int32Array(4), -2147483648, 2147483647);
ends("u32", new Uint32Array(4), 0, 4294967295);

// Uint32 above 2^31: the value is not an int32
const u = new Uint32Array(3);
u[0] = 0x80000000;
u[1] = 0xffffffff;
u[2] = 3000000000;
let us = 0;
for (let i = 0; i < 3; i++) us += u[i];
console.log("u32", u[0], u[1], u[2], us, u[0] > 0, u[1] + 1, u[0] * 2, u[1] >> 0, u[1] >>> 0, u[0] | 0);

// Uint8Clamped stores round and clamp
const c = new Uint8ClampedArray(6);
c[0] = 300; c[1] = -5; c[2] = 1.5; c[3] = 2.5; c[4] = 254.6; c[5] = NaN;
console.log("u8c", c[0], c[1], c[2], c[3], c[4], c[5], c[0] + c[1] + c[4]);

// -0 stored into an integer kind reads back +0
const z = new Int32Array(2);
z[0] = -0;
z[1] = -0.5;
const z0 = z[0];
console.log("negzero", Object.is(z0, 0), Object.is(z0, -0), 1 / z0, 1 / z[1], Object.is(-z0, -0));
const f = new Float64Array(1);
f[0] = -0;
console.log("f64 negzero kept", Object.is(f[0], -0), 1 / f[0]);

// An IDCT-shaped block: reads into locals, products past int32 before a shift
function idct(p: Int32Array): number {
  let acc = 0;
  for (let i = 0; i < 8; i++) {
    const row = 8 * i;
    if (p[1 + row] == 0 && p[2 + row] == 0) {
      acc += (5793 * p[row] + 512) >> 10;
      continue;
    }
    let v0 = (5793 * p[0 + row] + 128) >> 8;
    let v2 = p[2 + row];
    let v3 = p[6 + row];
    let v5 = p[3 + row] << 4;
    let t = (v2 * 1567 + v3 * 3784 + 128) >> 8;
    let big = v2 * v3; // may leave int32
    acc += v0 + t + v5 + big;
  }
  return acc;
}
const blk = new Int32Array(64);
for (let i = 0; i < 64; i++) blk[i] = (i * 2654435761) | 0;
console.log("idct", idct(blk));
for (let i = 0; i < 64; i++) blk[i] = i % 3 === 0 ? 0 : 2147483647 - i;
console.log("idct2", idct(blk));
blk.fill(0); blk[0] = -2147483648; blk[8] = 2147483647;
console.log("idct3", idct(blk));

// A read whose key may run past the end: the value is Number | undefined
function tail(a: Uint8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = a[i];
    s = s * 3 + (v === undefined ? 1000 : v);
    s = s % 1000000007;
  }
  return s;
}
const b8 = new Uint8Array([255, 0, 128, 1]);
console.log("tail", tail(b8, 4), tail(b8, 7));

// Int16 sum loop past int16 and int32
const s16 = new Int16Array(1000);
for (let i = 0; i < 1000; i++) s16[i] = i % 2 ? 32767 : -32768;
let m = 1;
for (let i = 0; i < 1000; i++) m = (m * 2 + s16[i] * s16[i]) % 1000000007;
console.log("i16", m);
