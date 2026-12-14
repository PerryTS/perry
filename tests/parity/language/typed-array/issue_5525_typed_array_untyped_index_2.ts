// Regression test for #5525: typed-array element access through an *untyped* receiver (the shape
// bcryptjs's Blowfish core uses — its `Int32Array` P/S boxes reach `_encipher`/`_key` as plain
// `Array.<number>` parameters).
// All accesses go through untyped params, so the access site can't narrow the
// receiver and must route through the dynamic get/set dispatchers.
function g(a: any, k: any): any { return a[k]; }
function s(a: any, k: any, v: any): void { a[k] = v; }

// (A) typed array with a NON-statically-numeric index (mirrors bcryptjs
// `lr[off]` / `lr[off + 1]` where `off` is an `any` param).
const ta = new Int32Array(4);
const off: any = 0;
s(ta, off, 100);
s(ta, off + 1, -7);
console.log("A=" + g(ta, off) + "," + g(ta, off + 1) + "," + (g(ta, 9) === undefined));

// (B) plain object reached through the untyped path: a runtime string key and a
// numeric-string key must land as ordinary properties, not elements.
const o: any = {};
const key: any = "fo" + "o"; // runtime (non-literal) string
s(o, key, 42);
s(o, "7", 9);
console.log("B=" + g(o, key) + "," + o.foo + "," + g(o, "7"));

// (C) a Symbol key must resolve through the symbol side-table on both get & set.
const sym: any = Symbol("x");
const o2: any = {};
s(o2, sym, "viaSym");
console.log("C=" + g(o2, sym) + "," + (g(o2, "nope") === undefined));

// (D) a plain array grown through the untyped write path.
const arr: any = [];
s(arr, 0, 11);
s(arr, 1, 22);
console.log("D=" + arr[0] + "," + arr[1] + "," + arr.length);

// (E) the dynamic `+` plain-number fast path must not change string concat or
// mixed-operand coercion.
function add(a: any, b: any): any { return a + b; }
console.log("E=" + add(2, 3) + "," + add("x", 5) + "," + add(1, "y") + "," + add(2.5, 0.5));
