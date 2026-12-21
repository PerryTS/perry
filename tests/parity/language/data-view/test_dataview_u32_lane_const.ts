// R-U32-LANE: a const of an exact integer keeps it in an i64 slot. Consts the int32
// paths may take keep them; wide reads and mixed conditionals take the i64 slot;
// throwing reads and a non-integer other arm fall back to the Number.
const buf = new ArrayBuffer(64);
const dv = new DataView(buf);
for (let i = 0; i < 64; i++) dv.setUint8(i, (i * 37 + 11) & 255);
dv.setUint32(0, 0xfffffffe);
dv.setUint32(4, 0x80000000);
dv.setInt32(8, -2147483648);
dv.setUint16(12, 65535);

function sel(n: number): number {
  let t = 0;
  for (let s = 0; s < n; s++) {
    const file = s & 7;
    const c = (s & 2) !== 0 ? file + 1 : file;
    const d = Math.min(file, 2.5);
    t = t + c + d;
  }
  return t;
}

function wide(v: DataView, n: number): string {
  const out: number[] = [];
  const idx = new Int32Array(8);
  for (let k = 0; k < n; k++) {
    const a = v.getUint32((k & 3) * 4);
    const b = v.getInt32(8);
    const h = v.getUint16(12 + (k & 1) * 2);
    const m = (k & 1) !== 0 ? v.getUint32(0) : k;
    const q = (k & 2) !== 0 ? h : 7;
    idx[k & 7] = h & 7;
    out.push(a, b, h, m, q, a + b, a - 1, m * 3, a >>> 0, a | 0, (a ^ m) >>> 0,
      Math.imul(a, 3), m > 4294967293 ? 1 : 0, a === m ? 1 : 0, q + 1, h >> 1);
  }
  out.push(idx[0], idx[1], idx[2]);
  return out.join(",");
}

function int32demand(v: DataView, arr: Int32Array, n: number): number {
  let s = 0;
  for (let k = 0; k < n; k++) {
    const h = v.getUint16(12 + (k & 3) * 2);
    const sel2 = (k & 1) !== 0 ? h & 15 : k & 7;
    arr[sel2 & 7] = arr[sel2 & 7] + 1;
    s = (s + h + sel2) | 0;
  }
  return s;
}

console.log("sel", sel(100), sel(7));
console.log("wide", wide(dv, 9));
const arr = new Int32Array(8);
console.log("demand", int32demand(dv, arr, 33), Array.from(arr).join(","));

// Throwing lane reads: the read throws inside the conditional, in the
// declaration itself, and the catch reads an earlier binding afterwards.
function kind(e: unknown): string {
  return e instanceof RangeError ? "R" : e instanceof TypeError ? "T" : "?";
}

function oob(v: DataView, n: number): string {
  const out: string[] = [];
  const base = v.getUint32(0);
  const small = v.getUint16(12);
  for (let k = 0; k < n; k++) {
    const off = 56 + (k & 7);
    let r = "";
    try {
      const m = (k & 1) !== 0 ? v.getUint32(off) : k;
      r += "c1:" + m + ":" + (m | 0) + ":" + (m + 1);
    } catch (e) {
      r += "c1x" + kind(e) + ":" + base + ":" + (base + 1) + ":" + (base | 0) + ":" + (base >>> 0) + ":" + small;
    }
    try {
      const m = (k & 1) !== 0 ? k : v.getUint32(off);
      r += "|c2:" + m + ":" + (m ^ 5);
    } catch (e) {
      r += "|c2x" + kind(e) + ":" + (base - 1) + ":" + Math.imul(base, 3);
    }
    try {
      const a = v.getUint32(off);
      r += "|d:" + a + ":" + (a * 2) + ":" + (a | 0);
    } catch (e) {
      r += "|dx" + kind(e) + ":" + (base + small);
    }
    try {
      const b = v.getInt32(off - 1);
      const m = (k & 2) !== 0 ? b : v.getUint32(off - 2);
      r += "|e:" + b + ":" + m;
    } catch (e) {
      r += "|ex" + kind(e) + ":" + base;
    }
    let w = -1;
    try {
      w = (k & 1) !== 0 ? v.getUint32(off) : k;
    } catch (e) {
      w = -2;
    }
    r += "|w:" + w;
    out.push(r);
  }
  return out.join("\n");
}

function dead(v: DataView, k: number): string {
  const base = 7;
  try {
    const m = (k & 1) !== 0 ? v.getUint32(0) : k;
    const a = v.getUint32(4);
    return "ok:" + m + ":" + a + ":" + (m | 0) + ":" + (a + 1);
  } catch (e) {
    return "x" + kind(e) + ":" + base;
  }
}

function deadSum(): string {
  const out: string[] = [];
  const b1 = new ArrayBuffer(16);
  const d1 = new DataView(b1);
  d1.setUint32(0, 0xfffffff0);
  d1.setUint32(4, 0x80000001);
  for (let k = 0; k < 2; k++) out.push(dead(d1, k));
  b1.transfer();
  for (let k = 0; k < 2; k++) out.push("detached:" + dead(d1, k));
  // length-tracking view over a resizable buffer shrunk to 0
  const b2 = new ArrayBuffer(16, { maxByteLength: 64 });
  const d2 = new DataView(b2);
  d2.setUint32(0, 0xfffffff0);
  d2.setUint32(4, 0x80000001);
  for (let k = 0; k < 2; k++) out.push("rab:" + dead(d2, k));
  b2.resize(0);
  for (let k = 0; k < 2; k++) out.push("rab0:" + dead(d2, k));
  b2.resize(16);
  for (let k = 0; k < 2; k++) out.push("rab16:" + dead(d2, k));
  // fixed-length view past the end after a shrink
  const b3 = new ArrayBuffer(16, { maxByteLength: 64 });
  const d3 = new DataView(b3, 8, 8);
  b3.resize(4);
  for (let k = 0; k < 2; k++) out.push("oobview:" + dead(d3, k));
  return out.join("\n");
}

// A conditional whose other arm is not an integer: the declaration falls back.
function other(v: DataView, n: number): string {
  const out: string[] = [];
  for (let k = 0; k < n; k++) {
    const m1 = (k & 1) !== 0 ? v.getUint32(0) : undefined;
    const m2 = (k & 1) !== 0 ? v.getUint32(0) : 0.5;
    const m3 = (k & 1) !== 0 ? v.getUint32(0) : "s";
    const m4 = (k & 1) !== 0 ? v.getUint32(0) : -0;
    const m5 = (k & 1) !== 0 ? v.getUint32(4) : 2147483648.5;
    const m6 = (k & 1) !== 0 ? v.getUint32(0) : null;
    const m7 = (k & 1) !== 0 ? v.getUint32(0) : NaN;
    out.push([
      k,
      m1, m1 === undefined, m1 == null,
      m2, m2 + 1, m2 | 0, m2 * 2,
      m3, typeof m3, m3 + 1, m3 | 0,
      m4, Object.is(m4, -0), 1 / m4, Object.is(m4 * 1, -0), m4 | 0, m4 + 0, Object.is(m4 + 0, -0),
      m5, m5 * 2, m5 | 0, m5 >>> 0,
      m6, m6 === null, m6 + 1,
      m7, m7 !== m7, m7 | 0,
    ].join(","));
  }
  return out.join("\n");
}

console.log("oob\n" + oob(dv, 10));
console.log("dead\n" + deadSum());
console.log("other\n" + other(dv, 6));
