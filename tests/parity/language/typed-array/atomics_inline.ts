// Atomics element operations on declared integer typed arrays (the inline
// seq_cst arm) against the runtime's answers: every operation and kind, over
// an ArrayBuffer, a SharedArrayBuffer and offset views, with the inputs that
// must leave the inline arm (fractional, negative, out-of-range, NaN and
// non-Number indices and operands, other kinds, detached and growable
// buffers). Each call names a parameter declared as its kind, so it is the
// inline arm's site. Compared against Node.
function fmt(v: unknown): string {
  return typeof v === "bigint" ? v + "n" : Object.is(v, -0) ? "-0" : String(v);
}
function fail(e: unknown): string {
  return (e as Error).constructor.name;
}
function atInt8(u: Int8Array, op: string, i: any, v?: any, w?: any): string {
  try {
    switch (op) {
      case "load": return fmt(Atomics.load(u, i));
      case "store": return fmt(Atomics.store(u, i, v));
      case "add": return fmt(Atomics.add(u, i, v));
      case "sub": return fmt(Atomics.sub(u, i, v));
      case "and": return fmt(Atomics.and(u, i, v));
      case "or": return fmt(Atomics.or(u, i, v));
      case "xor": return fmt(Atomics.xor(u, i, v));
      case "exchange": return fmt(Atomics.exchange(u, i, v));
      default: return fmt(Atomics.compareExchange(u, i, v, w));
    }
  } catch (e) {
    return fail(e);
  }
}
function atUint8(u: Uint8Array, op: string, i: any, v?: any, w?: any): string {
  try {
    switch (op) {
      case "load": return fmt(Atomics.load(u, i));
      case "store": return fmt(Atomics.store(u, i, v));
      case "add": return fmt(Atomics.add(u, i, v));
      case "sub": return fmt(Atomics.sub(u, i, v));
      case "and": return fmt(Atomics.and(u, i, v));
      case "or": return fmt(Atomics.or(u, i, v));
      case "xor": return fmt(Atomics.xor(u, i, v));
      case "exchange": return fmt(Atomics.exchange(u, i, v));
      default: return fmt(Atomics.compareExchange(u, i, v, w));
    }
  } catch (e) {
    return fail(e);
  }
}
function atInt16(u: Int16Array, op: string, i: any, v?: any, w?: any): string {
  try {
    switch (op) {
      case "load": return fmt(Atomics.load(u, i));
      case "store": return fmt(Atomics.store(u, i, v));
      case "add": return fmt(Atomics.add(u, i, v));
      case "sub": return fmt(Atomics.sub(u, i, v));
      case "and": return fmt(Atomics.and(u, i, v));
      case "or": return fmt(Atomics.or(u, i, v));
      case "xor": return fmt(Atomics.xor(u, i, v));
      case "exchange": return fmt(Atomics.exchange(u, i, v));
      default: return fmt(Atomics.compareExchange(u, i, v, w));
    }
  } catch (e) {
    return fail(e);
  }
}
function atUint16(u: Uint16Array, op: string, i: any, v?: any, w?: any): string {
  try {
    switch (op) {
      case "load": return fmt(Atomics.load(u, i));
      case "store": return fmt(Atomics.store(u, i, v));
      case "add": return fmt(Atomics.add(u, i, v));
      case "sub": return fmt(Atomics.sub(u, i, v));
      case "and": return fmt(Atomics.and(u, i, v));
      case "or": return fmt(Atomics.or(u, i, v));
      case "xor": return fmt(Atomics.xor(u, i, v));
      case "exchange": return fmt(Atomics.exchange(u, i, v));
      default: return fmt(Atomics.compareExchange(u, i, v, w));
    }
  } catch (e) {
    return fail(e);
  }
}
function atInt32(u: Int32Array, op: string, i: any, v?: any, w?: any): string {
  try {
    switch (op) {
      case "load": return fmt(Atomics.load(u, i));
      case "store": return fmt(Atomics.store(u, i, v));
      case "add": return fmt(Atomics.add(u, i, v));
      case "sub": return fmt(Atomics.sub(u, i, v));
      case "and": return fmt(Atomics.and(u, i, v));
      case "or": return fmt(Atomics.or(u, i, v));
      case "xor": return fmt(Atomics.xor(u, i, v));
      case "exchange": return fmt(Atomics.exchange(u, i, v));
      default: return fmt(Atomics.compareExchange(u, i, v, w));
    }
  } catch (e) {
    return fail(e);
  }
}
function atUint32(u: Uint32Array, op: string, i: any, v?: any, w?: any): string {
  try {
    switch (op) {
      case "load": return fmt(Atomics.load(u, i));
      case "store": return fmt(Atomics.store(u, i, v));
      case "add": return fmt(Atomics.add(u, i, v));
      case "sub": return fmt(Atomics.sub(u, i, v));
      case "and": return fmt(Atomics.and(u, i, v));
      case "or": return fmt(Atomics.or(u, i, v));
      case "xor": return fmt(Atomics.xor(u, i, v));
      case "exchange": return fmt(Atomics.exchange(u, i, v));
      default: return fmt(Atomics.compareExchange(u, i, v, w));
    }
  } catch (e) {
    return fail(e);
  }
}
function atBigInt64(u: BigInt64Array, op: string, i: any, v?: any, w?: any): string {
  try {
    switch (op) {
      case "load": return fmt(Atomics.load(u, i));
      case "store": return fmt(Atomics.store(u, i, v));
      case "add": return fmt(Atomics.add(u, i, v));
      case "sub": return fmt(Atomics.sub(u, i, v));
      case "and": return fmt(Atomics.and(u, i, v));
      case "or": return fmt(Atomics.or(u, i, v));
      case "xor": return fmt(Atomics.xor(u, i, v));
      case "exchange": return fmt(Atomics.exchange(u, i, v));
      default: return fmt(Atomics.compareExchange(u, i, v, w));
    }
  } catch (e) {
    return fail(e);
  }
}
function atBigUint64(u: BigUint64Array, op: string, i: any, v?: any, w?: any): string {
  try {
    switch (op) {
      case "load": return fmt(Atomics.load(u, i));
      case "store": return fmt(Atomics.store(u, i, v));
      case "add": return fmt(Atomics.add(u, i, v));
      case "sub": return fmt(Atomics.sub(u, i, v));
      case "and": return fmt(Atomics.and(u, i, v));
      case "or": return fmt(Atomics.or(u, i, v));
      case "xor": return fmt(Atomics.xor(u, i, v));
      case "exchange": return fmt(Atomics.exchange(u, i, v));
      default: return fmt(Atomics.compareExchange(u, i, v, w));
    }
  } catch (e) {
    return fail(e);
  }
}

type Run = (op: string, i: any, v?: any, w?: any) => string;
const NUMBER_VALUES: any[] = [7, -1, 3.7, -3.7, -0, 0, 2 ** 31, -(2 ** 31), 2 ** 32 + 5, 2 ** 33 + 1,
  0x18000, 300, 1e20, -1e20, NaN, Infinity, -Infinity, 2 ** 63, -(2 ** 63), 2 ** 53 + 1,
  "12", true, undefined, null, { valueOf: () => 13 }, 5n];
const BIGINT_VALUES: any[] = [-5n, 2n ** 64n + 3n, 2n ** 63n, -(2n ** 63n), 2n ** 63n - 2n, 0n, 1n, -1n, 7n, 0xffn,
  1, "3", true, { valueOf: () => 4n }];
const INDICES: any[] = [0, 1, 1.9, -0, NaN, "2", -1, 2 ** 32, 2.0000001, { valueOf: () => 1 }, undefined];
const OPS = ["store", "load", "add", "sub", "and", "or", "xor", "exchange", "cmpxchg"];

function exercise(tag: string, run: Run, values: any[], len: number): void {
  for (const op of OPS) {
    for (const v of values) {
      const line: string[] = [];
      line.push(run(op, 1, v, values[0]));
      line.push(run("load", 1));
      console.log(tag, op, fmt(typeof v === "object" && v !== null ? "obj" : v), line.join(" "));
    }
  }
  const idx: string[] = [];
  for (const i of INDICES) idx.push(run("load", i));
  idx.push(run("load", len), run("store", len, values[0]), run("add", -1, values[0]));
  console.log(tag, "indices", idx.join(" "));
}

function views(tag: string, buf: ArrayBuffer | SharedArrayBuffer): void {
  const i8 = new Int8Array(buf, 1, 3), u8 = new Uint8Array(buf, 2, 4);
  const i16 = new Int16Array(buf, 6, 2), u16 = new Uint16Array(buf, 10, 3);
  const i32 = new Int32Array(buf), i32o = new Int32Array(buf, 8, 4), u32 = new Uint32Array(buf, 4, 2);
  const i64 = new BigInt64Array(buf, 16, 2), u64 = new BigUint64Array(buf, 32, 2);
  exercise(tag + " i8", (op, i, v, w) => atInt8(i8, op, i, v, w), NUMBER_VALUES, i8.length);
  exercise(tag + " u8", (op, i, v, w) => atUint8(u8, op, i, v, w), NUMBER_VALUES, u8.length);
  exercise(tag + " i16", (op, i, v, w) => atInt16(i16, op, i, v, w), NUMBER_VALUES, i16.length);
  exercise(tag + " u16", (op, i, v, w) => atUint16(u16, op, i, v, w), NUMBER_VALUES, u16.length);
  exercise(tag + " i32", (op, i, v, w) => atInt32(i32, op, i, v, w), NUMBER_VALUES, i32.length);
  exercise(tag + " i32+8", (op, i, v, w) => atInt32(i32o, op, i, v, w), NUMBER_VALUES, i32o.length);
  exercise(tag + " u32", (op, i, v, w) => atUint32(u32, op, i, v, w), NUMBER_VALUES, u32.length);
  exercise(tag + " i64", (op, i, v, w) => atBigInt64(i64, op, i, v, w), BIGINT_VALUES, i64.length);
  exercise(tag + " u64", (op, i, v, w) => atBigUint64(u64, op, i, v, w), BIGINT_VALUES, u64.length);
  console.log(tag, Array.from(new Uint8Array(buf)).join(","));
}

views("ab", new ArrayBuffer(64));
views("sab", new SharedArrayBuffer(64));

// A receiver that is not the declared kind leaves the inline arm.
const sab8 = new SharedArrayBuffer(16);
console.log("u8 as i32", atInt32(new Uint8Array(sab8) as any, "add", 1, 300), atInt32(new Uint8Array(sab8) as any, "load", 1));
console.log("i16 as u32", atUint32(new Int16Array(sab8) as any, "sub", 1, 1), atUint32(new Int16Array(sab8) as any, "load", 1));
console.log("u32 as i32", atInt32(new Uint32Array(sab8) as any, "store", 0, -1), atInt32(new Uint32Array(sab8) as any, "load", 0));
console.log("i64 as i32", atInt32(new BigInt64Array(sab8) as any, "add", 0, 1n), atInt32(new BigInt64Array(sab8) as any, "load", 0));
console.log("i32 as i64", atBigInt64(new Int32Array(sab8) as any, "add", 0, 1n), atBigInt64(new Int32Array(sab8) as any, "load", 0));
console.log("f64", atInt32(new Float64Array(4) as any, "load", 0), atInt32(new Float32Array(4) as any, "add", 0, 1));
console.log("clamped", atUint8(new Uint8ClampedArray(4) as any, "add", 0, 1));
console.log("plain", atInt32({ length: 4 } as any, "load", 0), atInt32(null as any, "load", 0), atInt32([1, 2] as any, "load", 0));
console.log("dataview", atInt32(new DataView(sab8) as any, "load", 0));

// A frozen empty array and a detached buffer.
const frozen = Object.freeze(new Int32Array(0));
console.log("frozen", atInt32(frozen, "store", 0, 1), atInt32(frozen, "load", 0));
const detachable = new ArrayBuffer(16);
const view = new Int32Array(detachable);
structuredClone(detachable, { transfer: [detachable] });
console.log("detached", OPS.map((op) => atInt32(view, op, 0, 1, 2)).join(" "));
console.log("detached bad index", atInt32(view, "load", -1), atInt32(view, "add", { valueOf: () => 0 }, 1));

// A growable SharedArrayBuffer: a length-tracking view and a fixed view.
const growable = new SharedArrayBuffer(8, { maxByteLength: 32 });
const tracking = new Int32Array(growable);
const fixed = new Int32Array(growable, 0, 2);
console.log("tracking", atInt32(tracking, "add", 1, 4), atInt32(tracking, "load", 3));
growable.grow(16);
console.log("tracking grown", atInt32(tracking, "add", 3, 5), atInt32(tracking, "load", 3), tracking.length);
console.log("fixed", atInt32(fixed, "load", 1), atInt32(fixed, "load", 2));
// A resizable ArrayBuffer whose fixed view goes out of bounds.
const resizable = new ArrayBuffer(16, { maxByteLength: 32 });
const rfixed = new Int32Array(resizable, 4, 2);
const rtrack = new Int32Array(resizable, 4);
console.log("resizable", atInt32(rfixed, "store", 1, 9), atInt32(rtrack, "load", 1), rtrack.length);
resizable.resize(8);
console.log("resized", atInt32(rfixed, "load", 0), atInt32(rtrack, "load", 0), atInt32(rtrack, "load", 1), rtrack.length);

// The coercion of an index object runs before the operand's.
const order: string[] = [];
const shared = new Int32Array(new SharedArrayBuffer(16));
console.log(
  "order",
  atInt32(shared, "add", { valueOf: () => (order.push("index"), 1) }, { valueOf: () => (order.push("value"), 2) }),
  atInt32(shared, "cmpxchg", { valueOf: () => (order.push("i"), 1) }, { valueOf: () => (order.push("e"), 2) }, { valueOf: () => (order.push("r"), 3) }),
  order.join(","),
);

// Loops: the hoisted receiver proof across many calls, with a call in the
// body that may run user code, and kinds that change between calls.
function sumLoad(u: Int32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + Atomics.load(u, i & 7)) | 0;
  return s;
}
function sumU(u: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + Atomics.load(u, i & 7)) >>> 0;
  return s;
}
function mixLeaf(u: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s = (s ^ (Atomics.load(u, i & 7) | 0)) + ((Atomics.load(u, (i + 1) & 7) + 1) | 0);
    s = (s - Atomics.load(u, i & 3) * 3) >>> 0;
  }
  return s;
}
function sumAdd(u: Int32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + Atomics.add(u, i & 7, 1)) | 0;
  return s;
}
function bump(u: Int32Array, n: number, side: () => void): number {
  let last = 0;
  for (let i = 0; i < n; i++) {
    last = Atomics.add(u, i % u.length, i);
    if (i === 5) side();
  }
  return last;
}
function tryIt(f: () => unknown): string {
  try {
    return fmt(f());
  } catch (e) {
    return fail(e);
  }
}
const loopBuf = new SharedArrayBuffer(32);
const loopView = new Int32Array(loopBuf);
for (let i = 0; i < 8; i++) loopView[i] = i * 3 - 7;
const loopU = new Uint32Array(loopBuf);
loopU[2] = 0xfffffff0;
loopU[5] = 0x80000001;
console.log("sumLoad sab", sumLoad(loopView, 1000));
console.log("sumLoad ab", sumLoad(new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]), 1000));
console.log("sumU sab", sumU(loopU, 1001), sumU(new Uint32Array([4e9, 1, 2, 3, 4, 5, 6, 7]), 999));
console.log("mixLeaf", mixLeaf(loopU, 777), tryIt(() => mixLeaf(new Uint8Array(8) as any, 9)));
console.log("leaf other kinds", sumU(new Int8Array([-1, -2, -3, -4, 5, 6, 7, 8]) as any, 100), sumLoad(new Uint16Array(8).fill(65535) as any, 33));
console.log("leaf bigint", tryIt(() => sumU(new BigUint64Array(8) as any, 3)), tryIt(() => mixLeaf(new BigInt64Array(8) as any, 3)));
console.log("leaf short", tryIt(() => sumLoad(new Int32Array(4), 10)), tryIt(() => sumU(new Uint32Array(0), 1)));
console.log("leaf non-ta", tryIt(() => sumU([1, 2] as any, 1)), tryIt(() => sumU(new Float64Array(8) as any, 1)));
console.log("sumAdd", sumAdd(loopView, 500), Array.from(loopView).join(","));
console.log("bump", bump(loopView, 40, () => {}), Array.from(loopView).join(","));
const detachLater = new ArrayBuffer(32);
const detachView = new Int32Array(detachLater);
console.log(
  "bump detach",
  tryIt(() =>
    bump(detachView, 40, () => {
      structuredClone(detachLater, { transfer: [detachLater] });
    }),
  ),
);
