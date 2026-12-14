// Plain-JS typed-array loops (TYPEDARR1: R-TA-KIND + R-REGION-SHAPE). The
// owners are module bindings born by `new TA(n)` (some with `.fill`), so the
// whole-program facts prove their kind and length; each loop is written in a
// shape the indexed-owner region admits (`<=` bound, Math.min bound, a start
// of unknown sign, a `?:` body) or must refuse.
const N = 16;
const u8 = new Uint8Array(N).fill(1);
const i8 = new Int8Array(N);
const u16 = new Uint16Array(N);
const i16 = new Int16Array(N);
const u32 = new Uint32Array(N);
const i32 = new Int32Array(N).fill(-1);
const f32 = new Float32Array(N);
const f64 = new Float64Array(N).fill(0.5);
const c8 = new Uint8ClampedArray(N);
const b64 = new BigInt64Array(N);
const ub64 = new BigUint64Array(N);

const show = (t) => Array.from(t, (v) => (Object.is(v, -0) ? "-0" : String(v))).join(",");

export function storeLe(start, end, v) {
  for (let p = start; p <= Math.min(end, 0xf); p++) u8[p] = v;
  for (let p = start; p <= Math.min(end, 0xf); p++) i8[p] = v;
  for (let p = start; p <= Math.min(end, 0xf); p++) u16[p] = v;
  for (let p = start; p <= Math.min(end, 0xf); p++) i16[p] = v;
  for (let p = start; p <= Math.min(end, 0xf); p++) u32[p] = v;
  for (let p = start; p <= Math.min(end, 0xf); p++) i32[p] = v;
  for (let p = start; p <= Math.min(end, 0xf); p++) f32[p] = v;
  for (let p = start; p <= Math.min(end, 0xf); p++) f64[p] = v;
  for (let p = start; p <= Math.min(end, 0xf); p++) c8[p] = v;
  return [u8, i8, u16, i16, u32, i32, f32, f64, c8].map(show).join(" | ");
}

export function storeBig(start, end, v) {
  for (let p = start; p <= Math.min(end, 0xf); p++) b64[p] = v;
  for (let p = start; p <= Math.min(end, 0xf); p++) ub64[p] = v;
  return show(b64) + " | " + show(ub64);
}

// The tui width-table loop (tui/dist/text/width.js `mark`).
export function mark(table, kind) {
  for (let index = 0; index < table.length; index += 2) {
    const start = table[index] | 0;
    const end = table[index + 1] | 0;
    for (let point = start; point <= Math.min(end, 0xf); point++) {
      u8[point] = kind === 4 ? u8[point] | 4 : kind;
    }
  }
  return show(u8);
}

export function reduceLe(start, end) {
  let s = 0;
  for (let p = start; p <= Math.min(end, 0xf); p++) s = (s + (i32[p] > 3 ? i32[p] : 1)) | 0;
  let f = 0;
  for (let p = start; p <= Math.max(end, 0); p++) f = f + f64[p];
  return s + " " + f;
}

// `<` bound past the length: the region refuses, the original loop reads
// `undefined` and ignores the stores.
export function pastEnd(start, end) {
  let s = 0;
  for (let p = start; p < end; p++) {
    u16[p] = p;
    s = (s + (u16[p + 1] | 0)) | 0;
  }
  return s + " " + u16.length + " " + show(u16);
}

export function minMaxEdges(a, b) {
  let n = 0;
  for (let p = 0; p <= Math.min(a, b); p++) n++;
  let m = 0;
  for (let p = Math.max(a, 0); p < Math.min(b, N); p++) {
    f32[p] = Math.min(a, b) - Math.max(p, 2);
    m = m + 1;
  }
  return n + " " + m + " " + show(f32);
}

export function selectArms(k) {
  for (let p = 0; p <= 7; p++) i16[p] = k > 2 ? p * k : k < -2 ? -p : i16[p] + 1;
  return show(i16);
}
