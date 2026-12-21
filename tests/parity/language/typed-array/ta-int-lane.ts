// R-TA-INT-LANE: typed-array element sites take an exact int32 key and an
// exact int32 store value as integers (no double copy). Keys at the edges
// (-1, 2^31-1, 2^32, fractions), values that wrap in every integer kind,
// Uint8Clamped and the float kinds (which keep the Number lane), and the
// assignment's own value: results must equal node's.
const N = 8;
const i8 = new Int8Array(N);
const u8 = new Uint8Array(N);
const c8 = new Uint8ClampedArray(N);
const i16 = new Int16Array(N);
const u16 = new Uint16Array(N);
const i32 = new Int32Array(N);
const u32 = new Uint32Array(N);
const f32 = new Float32Array(N);
const f64 = new Float64Array(N);

const ints = [0, 1, -1, 127, 128, 255, 256, -129, 32767, 32768, 65535, 65536, 2147483647, -2147483648];
const nums = [-0, 0.5, -1.5, 2147483648, 4294967296, 4294967297, NaN, Infinity, -Infinity, 1e20];

function fillInt(v: number): string {
  // `v | 0` and the counter `k` are exact int32 values and keys.
  const x = v | 0;
  for (let k = 0; k < N; k++) {
    i8[k] = x; u8[k] = x; c8[k] = x; i16[k] = x; u16[k] = x;
    i32[k] = x; u32[k] = x; f32[k] = x; f64[k] = x;
  }
  return [i8[3], u8[3], c8[3], i16[3], u16[3], i32[3], u32[3], f32[3], f64[3]].join(",");
}

function fillNum(v: number): string {
  for (let k = 0; k < N; k++) {
    i8[k] = v; u8[k] = v; c8[k] = v; i16[k] = v; u16[k] = v;
    i32[k] = v; u32[k] = v; f32[k] = v; f64[k] = v;
  }
  return [i8[5], u8[5], c8[5], i16[5], u16[5], i32[5], u32[5], Object.is(f32[5], -0), f64[5]].join(",");
}

for (const v of ints) console.log("int", v, fillInt(v));
for (const v of nums) console.log("num", v, fillNum(v));

// Keys: a counter that runs below 0 and past the length; int keys at the
// int32 edges; the same keys as raw Numbers.
function keyWalk(): string {
  const out: number[] = [];
  for (let k = -3; k < N + 3; k++) {
    i32[k] = k * 3;
    u8[k] = k + 250;
    out.push(i32[k] === undefined ? -999 : i32[k]);
    out.push(u8[k] === undefined ? -999 : u8[k]);
  }
  return out.join(",");
}
console.log("walk", keyWalk());

function edgeKeys(ks: number[]): string {
  const out: string[] = [];
  for (const raw of ks) {
    const k = raw | 0;
    i16[k] = 7;
    u32[raw] = 9;
    out.push(String(i16[k]) + "/" + String(u32[raw]) + "/" + String(i16[raw]));
  }
  return out.join(" ");
}
console.log("edge", edgeKeys([2147483647, -1, 4294967296, 4294967297, 1.5, -0, 3, 7, 8, -2147483648, NaN]));
console.log("own -1", Object.keys(i16).length, (i16 as any)["-1"], (u32 as any)["1.5"]);

// The assignment's value is the stored value, not the element.
function assignValue(v: number): string {
  const x = v | 0;
  const k = (v & 3) | 0;
  const a = (u8[k] = x);
  const b = (i8[k + 1] = x + 1);
  const c = (u16[k] = x >> 1);
  const d = (u32[k] = x & 0xffff);
  const e = (c8[k] = x);
  return [a, b, c, d, e, u8[k], i8[k + 1], u16[k], u32[k], c8[k]].join(",");
}
for (const v of [-1, 300, 70000, -2147483648, 2147483647]) console.log("assign", v, assignValue(v));

// Element to element: an int-kind read feeding an int-kind store.
function copyShift(): string {
  for (let k = 0; k < N; k++) i32[k] = (k - 4) * 1000003;
  for (let k = 0; k < N; k++) {
    u16[k] = i32[k];
    i8[k] = i32[k];
    u32[(k + 1) & 7] = i32[k];
  }
  return Array.from(u16).join(",") + "|" + Array.from(i8).join(",") + "|" + Array.from(u32).join(",");
}
console.log("copy", copyShift());

// A hash-table store shaped like deflate's insertTreeRange: int keys from
// Math.imul >>> and a loop-invariant int value.
const head = new Int32Array(1 << 10);
const tree = new Int32Array(64);
function insert(data: Uint8Array, from: number, to: number, count: number): number {
  const c = count | 0;
  let sum = 0;
  for (let pos = from; pos < to; pos++) {
    const h = Math.imul(data[pos] | (data[pos + 1] << 8), 0x9e3779b1) >>> 22;
    head[h] = c;
    const slot = (pos & 31) * 2;
    let left = slot + 1;
    tree[slot] = left;
    tree[left] = head[h] - 1;
    sum += tree[slot] + tree[left];
  }
  return sum;
}
const data = new Uint8Array(80);
for (let k = 0; k < 80; k++) data[k] = (k * 37) & 255;
console.log("insert", insert(data, 0, 70, 5), insert(data, 3, 50, -7), insert(data, 0, 60, 2147483647 + 2));
