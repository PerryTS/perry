// TAIDX1: typed-array element reads with keys that have no integer proof,
// updates `ta[k]++` keyed by a byte read / any value, Math.clz32 and Math.imul
// on arbitrary Numbers. Every miss must keep the language's answer.

const lengths = new Uint8Array(16);
for (let i = 0; i < 16; i++) lengths[i] = i * 3;

function readAt(t: Uint8Array, k: number): number | undefined {
  return t[k];
}

// Module byte array, double loop counter as the key.
let acc = 0;
for (let len = 2; len <= 9; len++) acc += lengths[len];
console.log("loop sum", acc);
const keys: any[] = [0, 3, 15, 16, -1, 1.5, NaN, -0, 2 ** 32, "4", "x", Infinity];
for (const k of keys) console.log("read", String(k), readAt(lengths, k as number));

// Every kind, read by a key from another typed array.
const kinds: any[] = [
  new Int8Array([-1, 127, -128]), new Uint8Array([255, 1, 2]), new Uint8ClampedArray([300, -5, 7]),
  new Int16Array([-2, 3, 4]), new Uint16Array([65535, 5, 6]), new Int32Array([-7, 8, 9]),
  new Uint32Array([4294967295, 10, 11]), new Float32Array([0.5, 1.25, -2]), new Float64Array([Math.PI, -0, 3]),
];
const idx = new Uint8Array([2, 0, 1, 7]);
for (const t of kinds) {
  const out: any[] = [];
  for (let j = 0; j < idx.length; j++) out.push(t[idx[j]]);
  console.log(t.constructor.name, out.join(","));
}

// Updates keyed by a byte read, every kind, including wrap and clamp.
function bump(t: any, src: Uint8Array): void {
  for (let j = 0; j < src.length; j++) t[src[j]]++;
}
function bumpTyped(h: Uint32Array, src: Uint8Array): void {
  for (let j = 0; j < src.length; j++) h[src[j]]++;
  for (let j = 0; j + 1 < src.length; j++) h[256 + src[j + 1]]--;
}
const src = new Uint8Array([0, 1, 1, 2, 2, 2, 9]);
for (const t of kinds) {
  const c = t.slice();
  bump(c, src);
  console.log("bump", c.constructor.name, Array.from(c).join(","));
}
const h = new Uint32Array(512);
bumpTyped(h, src);
console.log("hist", h[0], h[1], h[2], h[9], h[257], h[258], h[265], h.length);
const u8 = new Uint8Array([255, 0]);
const k0 = new Uint8Array([0, 1]);
u8[k0[0]]++; u8[k0[1]]--;
console.log("u8 wrap", u8[0], u8[1]);
const cl = new Uint8ClampedArray([255, 0]);
cl[k0[0]]++; cl[k0[1]]--;
console.log("clamped", cl[0], cl[1]);
const i8 = new Int8Array([127]);
i8[k0[0]]++;
console.log("i8 wrap", i8[0]);

// Keys that are not Numbers: string, object with toString (runs once), symbol, out of range.
const t32 = new Uint32Array(4);
let calls = 0;
const objKey = { toString() { calls++; return "2"; } };
function upd(t: Uint32Array, k: any): any { return t[k]++; }
console.log("upd str", upd(t32, "1"), t32[1]);
console.log("upd obj", upd(t32, objKey), t32[2], "toString calls", calls);
console.log("upd oob", upd(t32, 9), t32.length, (t32 as any)[9]);
console.log("upd neg", upd(t32, -1), (t32 as any)[-1]);
console.log("upd frac", upd(t32, 1.5), (t32 as any)[1.5]);
console.log("upd named", upd(t32, "foo"), (t32 as any).foo);
const sym = Symbol("s");
console.log("upd sym", upd(t32, sym), String((t32 as any)[sym]));

// A receiver typed as a typed array that is something else.
const fake: any = [5, 6, 7];
console.log("fake upd", upd(fake as Uint32Array, idx[0]), fake.join(","));
console.log("fake read", readAt(fake as Uint8Array, 1), readAt({ 1: "one" } as any, 1));

// Detached and resized buffers inside a loop.
const rab = new ArrayBuffer(8, { maxByteLength: 16 });
const view = new Uint8Array(rab);
for (let i = 0; i < 8; i++) view[i] = i + 1;
let seen = "";
for (let k = 0; k < 8; k++) {
  if (k === 4) rab.resize(3);
  seen += String(view[k]) + " ";
}
console.log("resizable", seen, view.length);
const plain = new ArrayBuffer(4);
const pv = new Uint8Array(plain);
pv[1] = 9;
const moved = plain.transfer();
const kk = new Uint8Array([1]);
console.log("detached", pv[kk[0]], pv.length, new Uint8Array(moved)[1]);
pv[kk[0]]++;
console.log("detached upd", pv[kk[0]]);

// A subarray view.
const base = new Uint8Array([10, 20, 30, 40, 50]);
const sub = base.subarray(1, 4);
sub[kk[0]]++;
console.log("subarray", Array.from(sub).join(","), base[2], readAt(sub, 2), readAt(sub, 3));

// Length changed in the middle of an expression by a callback.
const rab2 = new ArrayBuffer(6, { maxByteLength: 8 });
const v2 = new Uint8Array(rab2);
v2.fill(1);
const shrinkKey = { toString() { rab2.resize(1); return "4"; } };
console.log("shrink key", upd(v2 as any, shrinkKey), v2.length, v2[4]);

// Math.clz32 / Math.imul on every kind of Number.
const nums: any[] = [0, 1, -1, 0.5, 2 ** 31, 2 ** 32, 2 ** 32 + 1, 1e20, -1e20, NaN, Infinity, -Infinity, "8", 2 ** 53];
console.log("clz32", nums.map((n) => Math.clz32(n)).join(","));
let vo = 0;
const valued = { valueOf() { vo++; return 3; } };
console.log("clz32 obj", Math.clz32(valued as any), vo);
console.log("imul", nums.map((n) => Math.imul(n, 0x9e3779b1)).join(","));
console.log("imul2", nums.map((n) => Math.imul(n, n)).join(","));
console.log("imul obj", Math.imul(valued as any, valued as any), vo);
let hsh = 0;
const data = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);
const dv = new DataView(data.buffer);
for (let p = 0; p + 4 <= data.length; p++) hsh ^= Math.imul(dv.getUint32(p, true), 0x9e3779b1) >>> (32 - 15);
console.log("hash", hsh);

// Module views with a byteOffset (tracked views), read by keys without an
// integer proof: a double loop counter, a byte read, a fraction, -0, strings.
const backing = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
const tail = backing.subarray(3, 8);
const offView = new Uint8Array(backing.buffer, 2, 5);
let tsum = 0;
for (let len = 0.0; len < 7; len += 1) tsum += (tail[len] ?? 100) + (offView[len] ?? 1000);
console.log("view loop", tsum);
const vk = new Uint8Array([4, 0, 5, 1]);
let vs = "";
for (let j = 0; j < vk.length; j++) vs += String(tail[vk[j]]) + "/" + String(offView[vk[j]]) + " ";
console.log("view keys", vs);
const vkeys: any[] = [-0, 0.5, 4.0000001, 4294967295, 4294967296, -1, "2", "-0", "1.0", NaN];
for (const k of vkeys) console.log("view read", String(k), (tail as any)[k], (offView as any)[k]);
// A tracked view whose buffer is resized under it, and one whose buffer moves.
const rab3 = new ArrayBuffer(8, { maxByteLength: 16 });
const rview = new Uint8Array(rab3, 2);
rview.set([11, 12, 13, 14, 15, 16]);
let rs = "";
for (let k = 0; k < 6; k += 1) {
  if (k === 3) rab3.resize(4);
  rs += String(rview[vk[1] + k]) + " ";
}
console.log("resized view", rs, rview.length);
const pb = new ArrayBuffer(6);
const pview = new Uint8Array(pb, 1, 3);
pview[1] = 42;
pb.transfer();
console.log("detached view", pview[vk[3]], pview.length);

// String keys on updates: canonical numeric strings are elements, others are properties.
const t8 = new Uint8Array(4);
console.log("upd -0str", upd(t8 as any, "-0"), (t8 as any)["-0"], t8[0]);
console.log("upd 1.0str", upd(t8 as any, "1.0"), (t8 as any)["1.0"], t8[1]);
console.log("upd -0num", upd(t8 as any, -0), t8[0]);
// An object key whose toString resizes / detaches between the update's read and store.
const rab4 = new ArrayBuffer(4, { maxByteLength: 8 });
const v4 = new Uint8Array(rab4);
v4.fill(5);
let flips = 0;
const flipKey = { toString() { flips++; if (flips === 2) rab4.resize(1); return "2"; } };
console.log("flip key", upd(v4 as any, flipKey), v4.length, v4[2], flips);
let detachCalls = 0;
const db = new ArrayBuffer(4);
const dview = new Uint8Array(db);
dview.fill(3);
const detachKey = { toString() { detachCalls++; if (detachCalls === 2) db.transfer(); return "1"; } };
console.log("detach key", upd(dview as any, detachKey), dview.length, dview[1], detachCalls);
