// Regression test for #5525: typed-array element access through an *untyped* receiver (the shape
// bcryptjs's Blowfish core uses — its `Int32Array` P/S boxes reach `_encipher`/`_key` as plain
// `Array.<number>` parameters).
// Read/write a typed array reached only through untyped params — the access
// site cannot know the static type, so it goes through the dynamic dispatcher.
function get(a: any, i: number): any { return a[i]; }
function set(a: any, i: number, v: any): void { a[i] = v; }

// (A) Int32Array with the exact Blowfish-style bit ops; values must round-trip
// through the dynamic get/set path bit-for-bit.
const s = new Int32Array(1024);
for (let k = 0; k < 1024; k++) set(s, k, (k * 2654435761) | 0);
let acc = 0;
for (let k = 0; k < 1024; k++) acc = (acc ^ (get(s, k) >>> 24)) | 0;
console.log("A=" + acc);

// (B) out-of-bounds and negative reads → undefined; OOB write is dropped.
console.log("B=" + (get(s, 1024) === undefined) + "," + (get(s, -1) === undefined));
set(s, 5000, 123); // dropped, must not crash or grow
console.log("B2=" + (get(s, 5000) === undefined) + "," + get(s, 0));

// (C) per-kind coercion through the untyped store path.
const u8 = new Uint8Array(4);
set(u8, 0, 257);            // wraps to 1
set(u8, 1, -1);            // wraps to 255
const clamp = new Uint8ClampedArray(2);
set(clamp, 0, 300);        // clamps to 255
set(clamp, 1, -5);         // clamps to 0
const f64a = new Float64Array(2);
set(f64a, 0, 3.5);
console.log("C=" + get(u8, 0) + "," + get(u8, 1) + "," + get(clamp, 0) + "," + get(clamp, 1) + "," + get(f64a, 0));

// (D) exotic keys must still resolve as ordinary [[Get]]/[[Set]], NOT elements:
// `length` reads the real length, a string expando round-trips.
const anyU8: any = u8;
anyU8["foo"] = 42;
console.log("D=" + anyU8["length"] + "," + anyU8["foo"]);

// (E) BigInt kinds (deferred to the full dispatcher) still round-trip a bigint.
const big = new BigInt64Array(2);
set(big, 0, 9007199254740993n);
const bv: any = get(big, 0);
console.log("E=" + (typeof bv) + "," + bv);

// (F) an ArrayBuffer-backed offset view must still alias the buffer through the
// dynamic path (the fast path defers buffer-backed views to the slow path).
const buf = new ArrayBuffer(16);
const whole = new Int32Array(buf);
const view = new Int32Array(buf, 4, 2); // elements 1..2 of `whole`
set(view, 0, 777);
console.log("F=" + get(whole, 1) + "," + get(view, 0));
