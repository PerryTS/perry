// Regression test for #5525: typed-array element access through an *untyped* receiver (the shape
// bcryptjs's Blowfish core uses — its `Int32Array` P/S boxes reach `_encipher`/`_key` as plain
// `Array.<number>` parameters).
function g(a: any, i: any): any { return a[i]; }
function s(a: any, i: any, v: any): void { a[i] = v; }

// (A) every inlined kind round-trips a representative value, incl. signed/
// unsigned narrowing wraps and float precision.
const i8 = new Int8Array(1);  s(i8, 0, 200);          // -> -56
const u8 = new Uint8Array(1); s(u8, 0, 300);          // -> 44
const i16 = new Int16Array(1); s(i16, 0, -1);
const u16 = new Uint16Array(1); s(u16, 0, 70000);     // -> 4464
const i32 = new Int32Array(1); s(i32, 0, 4294967297); // -> 1
const u32 = new Uint32Array(1); s(u32, 0, -1);        // -> 4294967295
const f32 = new Float32Array(1); s(f32, 0, 1.5);
const f64 = new Float64Array(1); s(f64, 0, 3.14159);
console.log("A=" + g(i8,0) + "," + g(u8,0) + "," + g(i16,0) + "," + g(u16,0) +
            "," + g(i32,0) + "," + g(u32,0) + "," + g(f32,0) + "," + g(f64,0));

// (B) index deferrals: OOB / negative / NaN must NOT take the inline load (the
// inline guard rejects them and defers to the runtime). The fractional case
// (`g(t,1.5)`) is included to prove the inline guard *defers* it to the slow
// path. This used to assert `g(t,1.5) === g(t,1)` because the untyped dynamic
// getter truncated a fractional index instead of returning `undefined` — a
// documented quirk the assertion mirrored so that inline == slow still held.
// The representation-selection series made both paths spec-correct (a
// non-integral canonical numeric index is not an own property, so `[[Get]]`
// yields `undefined`; §10.4.5.2), so the comparison is now `false` — matching
// `node --experimental-strip-types` exactly, on both the inline-eligible
// receiver and the view-guarded slow path (see (D)).
const t = new Int32Array(3); s(t, 0, 10); s(t, 1, 20); s(t, 2, 30);
console.log("B=" + (g(t,3) === undefined) + "," + (g(t,-1) === undefined) +
            "," + (g(t,1.5) === g(t,1)) + "," + (g(t,NaN) === undefined));
// (B2) the fractional index is `undefined` on BOTH paths, not merely "not
// equal to t[1]" — pin the value so a future regression that returns some
// other wrong thing (0, garbage, a truncated read) can't satisfy (B).
console.log("B2=" + (g(t,1.5) === undefined) + "," + (g(t,-0.5) === undefined) +
            "," + (g(t,2.7) === undefined));

// (C) inline-excluded kinds defer correctly: Uint8Clamped clamps, BigInt boxes.
const c = new Uint8ClampedArray(2); s(c, 0, 300); s(c, 1, -5);
const b = new BigInt64Array(1); s(b, 0, 5n);
console.log("C=" + g(c,0) + "," + g(c,1) + "," + (typeof g(b,0)) + "," + g(b,0));

// (D) external storage (#10516): an ArrayBuffer-backed view takes the slow path
// on its own storage byte, owning arrays keep the inline path, and every access
// must still be correct.
const own = new Int32Array(2); s(own, 0, 111); s(own, 1, 222);
const ab = new ArrayBuffer(8);
const v = new Int32Array(ab);           // external storage
s(v, 0, 333); s(v, 1, 444);
console.log("D=" + g(own,0) + "," + g(own,1) + "," + g(v,0) + "," + g(v,1));
