// DVINLINE1: DataView get*/set* at sites the whole-program facts prove
// (every receiver a DataView birth, no write onto DataView.prototype) run
// inline; every case the inline arm does not admit must take the runtime
// path with node's exact result or error. The receivers below are real
// DataViews only, so their sites are inline; the borrowed and lying
// receivers live in their own functions.

function show(label: string, f: () => unknown): void {
  try {
    const v = f();
    console.log(label, typeof v === "bigint" ? v.toString() + "n" : String(v));
  } catch (e) {
    const err = e as Error;
    // TypeError texts differ between engines for detached/out-of-bounds
    // views; RangeError texts are node's.
    console.log(label, err.constructor.name, err instanceof RangeError ? err.message : "");
  }
}

const GETTERS = ["Int8", "Uint8", "Int16", "Uint16", "Int32", "Uint32", "Float32", "Float64"] as const;
const SIZES: Record<string, number> = { Int8: 1, Uint8: 1, Int16: 2, Uint16: 2, Int32: 4, Uint32: 4, Float32: 4, Float64: 8 };

function fill(dv: DataView): void {
  for (let i = 0; i < dv.byteLength; i++) dv.setUint8(i, (i * 37 + 0x81) & 0xff);
}

// Every accessor, both literal orders, the default order and a variable order.
function readAll(dv: DataView, p: number, le: boolean): string {
  const out: number[] = [];
  out.push(dv.getInt8(p), dv.getUint8(p));
  out.push(dv.getInt16(p), dv.getInt16(p, true), dv.getInt16(p, false), dv.getInt16(p, le));
  out.push(dv.getUint16(p), dv.getUint16(p, true), dv.getUint16(p, false), dv.getUint16(p, le));
  out.push(dv.getInt32(p), dv.getInt32(p, true), dv.getInt32(p, false), dv.getInt32(p, le));
  out.push(dv.getUint32(p), dv.getUint32(p, true), dv.getUint32(p, false), dv.getUint32(p, le));
  out.push(dv.getFloat32(p), dv.getFloat32(p, true), dv.getFloat32(p, false), dv.getFloat32(p, le));
  out.push(dv.getFloat64(p), dv.getFloat64(p, true), dv.getFloat64(p, false), dv.getFloat64(p, le));
  return out.join(",");
}

const buf = new ArrayBuffer(24);
const dv = new DataView(buf);
fill(dv);
for (const p of [0, 1, 3, 16]) {
  console.log("read", p, readAll(dv, p, true));
  console.log("read", p, readAll(dv, p, false));
}

// Uint32 above 2^31 is a positive Number; Int32 of the same bits negative.
dv.setUint32(0, 0x9e3779b1, true);
console.log("u32 hi", dv.getUint32(0, true), dv.getInt32(0, true), dv.getUint32(0) >>> 0, dv.getUint32(0, true) ^ 1);

// Offsets: 0, last valid, one past, negative, fractional, NaN, string, object, -0, 2^31, huge.
function offsets(v: DataView): void {
  for (const g of GETTERS) {
    const size = SIZES[g];
    const last = v.byteLength - size;
    show(`${g} @0`, () => (v as any)["get" + g](0, true));
    show(`${g} @last`, () => (v as any)["get" + g](last, true));
    show(`${g} @past`, () => (v as any)["get" + g](last + 1, true));
  }
  show("u32 @last", () => v.getUint32(v.byteLength - 4, true));
  show("u32 @past", () => v.getUint32(v.byteLength - 3, true));
  show("u32 @-1", () => v.getUint32(-1, true));
  show("u32 @1.5", () => v.getUint32(1.5, true));
  show("u32 @-0.5", () => v.getUint32(-0.5, true));
  show("u32 @-0", () => v.getUint32(-0, true));
  show("u32 @NaN", () => v.getUint32(NaN, true));
  show("u32 @'2'", () => v.getUint32("2" as any, true));
  show("u32 @'x'", () => v.getUint32("x" as any, true));
  show("u32 @obj", () => v.getUint32({ valueOf() { return 3; } } as any, true));
  show("u32 @undef", () => v.getUint32(undefined as any, true));
  show("u32 @2^31", () => v.getUint32(2 ** 31, true));
  show("u32 @Inf", () => v.getUint32(Infinity, true));
  show("u32 @2^53", () => v.getUint32(2 ** 53, true));
  show("u32 @sym", () => v.getUint32(Symbol("s") as any, true));
  show("u32 @big", () => v.getUint32(1n as any, true));
  show("set @past", () => v.setUint32(v.byteLength - 3, 1, true));
  show("set @-1", () => v.setUint32(-1, 1, true));
  show("set @1.5", () => { v.setUint16(1.5, 0xabcd); return v.getUint16(1); });
}
offsets(dv);

// Order values that are not a Boolean: truthiness through the runtime.
function orders(v: DataView): void {
  v.setUint32(4, 0x01020304);
  for (const le of [true, false, undefined, 0, 1, "", "x", null, {}, NaN, 2n] as any[]) {
    show(`order ${typeof le}:${String(le)}`, () => v.getUint32(4, le));
    show(`order16 ${typeof le}:${String(le)}`, () => v.getUint16(4, le));
  }
}
orders(dv);

// Setters: conversions to every kind, both orders.
function setters(v: DataView): void {
  const values = [0, -0, 1, -1, 1.9, -1.9, 255, 256, -129, 65535, 65536, 2 ** 31, 2 ** 32 + 5, -(2 ** 31) - 1,
    2 ** 63, -(2 ** 64), 1e300, NaN, Infinity, -Infinity, 0.1, 3.4028235e38, 1e-46];
  for (const x of values) {
    const row: (number | string)[] = [];
    v.setInt8(0, x); row.push(v.getInt8(0));
    v.setUint8(0, x); row.push(v.getUint8(0));
    v.setInt16(0, x); row.push(v.getInt16(0));
    v.setInt16(0, x, true); row.push(v.getInt16(0, true));
    v.setUint16(0, x, false); row.push(v.getUint16(0));
    v.setInt32(0, x, true); row.push(v.getInt32(0, true));
    v.setUint32(0, x); row.push(v.getUint32(0));
    v.setFloat32(0, x, true); row.push(v.getFloat32(0, true));
    v.setFloat32(0, x); row.push(v.getFloat32(0));
    v.setFloat64(0, x); row.push(v.getFloat64(0), v.getUint32(0), v.getUint32(4));
    v.setFloat64(0, x, true); row.push(v.getFloat64(0, true), v.getUint32(0, true));
    console.log("set", x, row.join(","));
  }
  // Values needing ToNumber: run once, in order after the offset.
  const log: string[] = [];
  const off = { valueOf() { log.push("off"); return 2; } };
  const val = { valueOf() { log.push("val"); return 0x1234; } };
  v.setUint16(off as any, val as any);
  console.log("tonumber", log.join(">"), v.getUint16(2));
  show("set str", () => { v.setInt32(0, "42" as any, true); return v.getInt32(0, true); });
  show("set bool", () => { v.setInt32(0, true as any, true); return v.getInt32(0, true); });
  show("set undef", () => { v.setFloat64(0, undefined as any); return v.getFloat64(0); });
  show("set bigint", () => v.setInt32(0, 5n as any));
  show("set sym", () => v.setInt32(0, Symbol("q") as any));
  show("set ret", () => v.setUint8(0, 1));
  // A variable order on set.
  for (const le of [true, false, undefined, 1, ""] as any[]) {
    v.setUint32(8, 0xa1b2c3d4, le);
    console.log("set order", String(le), v.getUint32(8, true), v.getUint32(8, false));
  }
}
setters(dv);

// BigInt accessors stay on the runtime.
dv.setBigInt64(0, -5n, true);
dv.setBigUint64(8, 2n ** 64n - 3n);
console.log("bigint", dv.getBigInt64(0, true).toString(), dv.getBigUint64(8).toString(), dv.getBigUint64(0, true).toString());
show("bigint set num", () => dv.setBigInt64(0, 5 as any));

// A view over part of a buffer: byteOffset and byteLength bound it.
const big = new ArrayBuffer(32);
const whole = new DataView(big);
for (let i = 0; i < 32; i++) whole.setUint8(i, i);
const part = new DataView(big, 5, 10);
console.log("part", part.byteOffset, part.byteLength, part.getUint32(0, true), part.getUint32(6, true), part.getUint8(9));
show("part past", () => part.getUint32(7, true));
part.setUint16(8, 0xfffe, true);
console.log("part write", whole.getUint8(13), whole.getUint8(14), whole.getUint8(15));
const u8 = new Uint8Array(big, 4, 12);
const sub = new DataView(u8.buffer, u8.byteOffset + 2, 6);
console.log("sub", sub.getUint16(0), sub.getInt32(2, true));

// Detached buffers: transfer() and structuredClone transfer.
function detached(): void {
  const b1 = new ArrayBuffer(8);
  const v1 = new DataView(b1);
  v1.setUint32(0, 7, true);
  console.log("before detach", v1.getUint32(0, true));
  const moved = b1.transfer();
  console.log("moved", new DataView(moved).getUint32(0, true), b1.byteLength, b1.detached);
  show("detached get", () => v1.getUint32(0, true));
  show("detached set", () => v1.setUint32(0, 1, true));
  show("detached get8", () => v1.getUint8(0));
  show("detached bytelength", () => v1.byteLength);
  const b2 = new ArrayBuffer(8);
  const v2 = new DataView(b2);
  structuredClone(b2, { transfer: [b2] });
  show("cloned get", () => v2.getFloat64(0));
}
detached();

// Resizable buffers: a fixed view shrunk out of bounds, a length-tracking view.
function resizable(): void {
  const rb = new ArrayBuffer(16, { maxByteLength: 32 });
  const fixed = new DataView(rb, 4, 8);
  const tracking = new DataView(rb, 4);
  new DataView(rb).setUint32(8, 0xdeadbeef);
  console.log("rb", fixed.getUint32(4), tracking.getUint32(4), tracking.byteLength);
  rb.resize(10);
  show("shrunk fixed", () => fixed.getUint8(0));
  show("shrunk tracking ok", () => tracking.getUint16(4));
  show("shrunk tracking past", () => tracking.getUint32(4));
  rb.resize(32);
  show("grown fixed", () => fixed.getUint32(4));
  show("grown tracking", () => tracking.getUint32(24));
  console.log("grown len", tracking.byteLength, fixed.byteLength);
}
resizable();

// A borrowed method on something that is no DataView, and a receiver typed
// DataView that is really something else.
function borrowed(): void {
  const g = DataView.prototype.getUint32;
  show("borrow u8", () => g.call(new Uint8Array(8), 0));
  show("borrow obj", () => g.call({}, 0));
  show("borrow dv", () => g.call(new DataView(new ArrayBuffer(4)), 0));
  const s = DataView.prototype.setFloat64;
  show("borrow set", () => s.call(new ArrayBuffer(8), 0, 1));
}
borrowed();
function lying(v: DataView): void {
  show("lying", () => v.getUint32(0, true));
  show("lying set", () => v.setUint8(0, 1));
}
lying({ getUint32() { return 99; }, setUint8() { return "own"; } } as any as DataView);
lying(new Uint8Array(4) as any as DataView);
lying(new DataView(new ArrayBuffer(4)));

// Accesses with collections between them: the data pointer is reloaded.
function churn(): void {
  const views: DataView[] = [];
  let sum = 0;
  let keep: object[] = [];
  for (let i = 0; i < 20000; i++) {
    const v = new DataView(new ArrayBuffer(16 + (i % 7)));
    v.setUint32(0, i * 2654435761, true);
    v.setFloat64(8, i / 3);
    keep.push({ i, s: "x" + i, a: [i, i + 1] });
    if (keep.length > 500) keep = [];
    sum = (sum + v.getUint32(0, true) + Math.floor(v.getFloat64(8))) % 1000000007;
    if (i % 1000 === 0) views.push(v);
  }
  let check = 0;
  for (const v of views) check = (check * 31 + v.getUint32(0, true)) >>> 0;
  console.log("churn", sum, check, views.length);
}
churn();
