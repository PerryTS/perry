// DVINLINE-BIGINT: get/setBigInt64 and get/setBigUint64 on a declared DataView are one
// unaligned 64-bit load or store (byte-swapped for big-endian); a non-BigInt value,
// an out-of-range offset, a detached or shrunk buffer and a replaced method keep the
// exact semantics of the runtime path.
function getS(dv: DataView, p: number, le: boolean): bigint { return dv.getBigInt64(p, le); }
function getU(dv: DataView, p: number, le: boolean): bigint { return dv.getBigUint64(p, le); }
function getSB(dv: DataView, p: number): bigint { return dv.getBigInt64(p); }
function getUL(dv: DataView, p: number): bigint { return dv.getBigUint64(p, true); }
function setS(dv: DataView, p: number, v: bigint, le: boolean): void { dv.setBigInt64(p, v, le); }
function setU(dv: DataView, p: number, v: bigint, le: boolean): void { dv.setBigUint64(p, v, le); }
function setUL(dv: DataView, p: number, v: unknown): void { dv.setBigUint64(p, v as bigint, true); }
function sumLoop(dv: DataView, n: number): bigint {
  let s = 0n;
  for (let i = 0; i + 8 <= n; i += 3) s += dv.getBigInt64(i, (i & 1) === 0);
  return s;
}
function show(label: string, f: () => unknown): void {
  try { console.log(label, String(f())); } catch (e) { console.log(label, "threw", (e as Error).name); }
}
function hex(dv: DataView): string {
  let s = "";
  for (let i = 0; i < dv.byteLength; i++) s += dv.getUint8(i).toString(16).padStart(2, "0");
  return s;
}

const ab = new ArrayBuffer(40);
const bytes = new Uint8Array(ab);
for (let i = 0; i < bytes.length; i++) bytes[i] = (i * 73 + 5) & 255;
for (const off of [0, 3, 8]) {
  const dv = new DataView(ab, off);
  for (const p of [0, 1, 7, dv.byteLength - 8, dv.byteLength - 7, -1, 1.9, NaN]) {
    show(`get@${off}+${p}`, () => [getS(dv, p, true), getS(dv, p, false), getU(dv, p, true), getU(dv, p, false), getSB(dv, p), getUL(dv, p)].join(" "));
  }
}

const values: unknown[] = [0n, 1n, -1n, 2n ** 63n, -(2n ** 63n), 2n ** 64n - 1n, 2n ** 64n, 2n ** 64n + 5n, -(2n ** 64n) - 3n,
  0x0102030405060708n, 2n ** 200n + 0xabcdefn, -(2n ** 130n) - 7n];
const w = new DataView(new ArrayBuffer(24), 5, 16);
for (const v of values) {
  for (const le of [true, false]) {
    show(`set ${v} le=${le}`, () => {
      setS(w, 1, v as bigint, le);
      const a = getS(w, 1, le) + "/" + getU(w, 1, le) + "/" + hex(w);
      setU(w, 7, v as bigint, !le);
      return a + "/" + getU(w, 7, !le) + "/" + getS(w, 7, le);
    });
  }
}
for (const v of [1, 1.5, "12", "x", true, null, undefined, Symbol("s"), { valueOf() { return 3n; } }, [4n]]) {
  show(`setUL ${typeof v}`, () => { setUL(w, 0, v); return getUL(w, 0); });
}
show("set past end", () => setS(w, 9, 1n, true));
show("set negative", () => setS(w, -1, 1n, true));
show("set non-bigint past end", () => setUL(w, 9, 1));

show("loop", () => sumLoop(new DataView(ab), 40));
show("loop short", () => sumLoop(new DataView(ab, 30), 10));

// Aliasing views: a store through one DataView is read through the other and a typed array.
{
  const a = new ArrayBuffer(32);
  const d1 = new DataView(a), d2 = new DataView(a, 3);
  setS(d1, 3, -2n, false);
  show("alias", () => getU(d2, 0, false) + " " + getS(d2, 0, true) + " " + Array.from(new Uint8Array(a, 0, 12)).join(","));
}

// Detached and resizable buffers.
{
  const a = new ArrayBuffer(16);
  const dv = new DataView(a);
  setU(dv, 0, 0xfedcba9876543210n, true);
  const moved = a.transfer(32);
  show("detached get", () => getS(dv, 0, true));
  show("detached set", () => setS(dv, 0, 1n, true));
  show("moved", () => getU(new DataView(moved), 0, true));
  const r = new ArrayBuffer(24, { maxByteLength: 64 });
  const track = new DataView(r, 8);
  const fixed = new DataView(r, 8, 16);
  setS(track, 8, 99n, true);
  show("track", () => getS(track, 8, true) + " " + track.byteLength);
  r.resize(12);
  show("track shrunk", () => getS(track, 0, true));
  show("fixed oob", () => getS(fixed, 0, true));
  r.resize(64);
  show("track grown", () => getS(track, 48, true) + " " + getS(track, 8, true));
  const s = new SharedArrayBuffer(16);
  const sd = new DataView(s, 1);
  setU(sd, 2, 77n, false);
  show("shared", () => getU(sd, 2, false) + " " + getS(new DataView(s), 3, false));
}

// A replaced prototype method and a non-DataView receiver.
{
  const dv = new DataView(new ArrayBuffer(16));
  const orig = DataView.prototype.getBigInt64;
  (DataView.prototype as unknown as { getBigInt64: unknown }).getBigInt64 = function () { return 42n; };
  show("replaced", () => getS(dv, 0, true));
  DataView.prototype.getBigInt64 = orig;
  show("restored", () => getS(dv, 0, true));
  show("not a dataview", () => getS(new Uint8Array(16) as unknown as DataView, 0, true));
}
