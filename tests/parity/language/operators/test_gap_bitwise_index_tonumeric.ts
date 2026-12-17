// A bitwise operator applies ToNumeric to each operand (ToPrimitive with hint
// number: valueOf/toString/Symbol.toPrimitive, once each, left operand first)
// before ToInt32/ToUint32; a Symbol throws TypeError, and so does a BigInt
// beside a Number. Its result used as an array index (an element key) must
// see those conversions too, not the operand's raw bits.

const p: any[] = [];
for (let i = 0; i < 64; i++) p.push(i);
const q: number[] = [];
for (let i = 0; i < 64; i++) q.push(i * 10);
const ta = new Int32Array(64);
for (let i = 0; i < 64; i++) ta[i] = i * 100;

const str: any = (globalThis as any).nope ?? "12";
const obj: any = { valueOf() { return 20; } };
const strObj: any = { toString() { return "9"; } };
const prim: any = { [Symbol.toPrimitive](hint: string) { return hint === "number" ? 33 : 1; } };

function f1(x: any) { return p[x & 63]; }
function f2(x: any) { return p[(x & 63) >> 1]; }
function f3(x: any) { return p[x >> 1]; }
function f4(x: any) { return p[x | 0]; }
function f5(x: any) { return q[(x & 63) >> 1]; }
function f6(x: any) { return p[x ^ 1]; }
function f7(x: any) { return p[(x >>> 1) & 7]; }
function f8(x: any) { return p[~x & 7]; }
function f9(x: any) { return p[x << 1]; }
function f10(x: any) { return p[x >>> 0]; }
function f11(x: any) { return ta[x & 63]; }
function f12(x: any) { const k = (x & 63) >> 1; return p[k]; }
function f13(x: any) { return p[(x & 7) | (x & 8)]; }

const forms = [f1, f2, f3, f4, f5, f6, f7, f8, f9, f10, f11, f12, f13];
const operands: any[] = [
  12, -3, 2.9, "12", " 7 ", "0x1f", "", "abc", obj, strObj, prim,
  null, undefined, true, false, [5], [], NaN, Infinity, -0, 4294967300,
];
for (const a of operands) {
  console.log(String(a), forms.map((f) => String(f(a))).join(" "));
}

// Stores keyed by a bitwise result.
function st(x: any, v: number) { const r: any[] = [0, 0, 0, 0, 0, 0, 0, 0]; r[x & 7] = v; return r.join(","); }
console.log(st("5", 1), st(obj, 2), st(true, 3), st(null, 4));
function stTa(x: any, v: number) { const r = new Int32Array(8); r[x & 7] = v; return Array.from(r).join(","); }
console.log(stTa("6", 1), stTa(obj, 2), stTa(undefined, 3));

// Two unproven operands.
function g1(x: any, y: any) { return p[x & y]; }
function g2(x: any, y: any) { return p[(x | y) & 63]; }
console.log(g1("13", "7"), g1(obj, "31"), g2("3", obj), g2(true, 4));

// valueOf call order and count: each operand converted once, left first.
const log: string[] = [];
const a: any = { valueOf() { log.push("a"); return 5; } };
const b: any = { valueOf() { log.push("b"); return 3; } };
function h(x: any, y: any) { return p[(x & 63) ^ (y & 63)]; }
console.log(h(a, b), log.join(""));
log.length = 0;
function h2(x: any, y: any) { return p[x << y]; }
console.log(h2(b, a), log.join(""));

// BigInt: both BigInt gives a BigInt, whose key is its decimal string.
function bi(x: any, y: any) { return p[x & y]; }
console.log(bi(13n, 7n), bi(-1n, 21n));
function biStore(x: any, y: any) { const r: any = []; r[x | y] = 1; return Object.keys(r).join(","); }
console.log(biStore(2n, 1n));

// A BigInt beside a Number, and a Symbol, throw TypeError (operand order).
function tryIt(fn: () => unknown) {
  try { return String(fn()); } catch (e) { return (e as Error).constructor.name; }
}
console.log(
  tryIt(() => f1(5n)), tryIt(() => f2(5n)), tryIt(() => f10(5n)), tryIt(() => f8(5n)),
  tryIt(() => f1(Symbol("s"))), tryIt(() => f7(Symbol("s"))), tryIt(() => bi(1n, 2)),
);
log.length = 0;
const bad: any = { valueOf() { log.push("bad"); throw new RangeError("boom"); } };
console.log(tryIt(() => h(a, bad)), tryIt(() => h(bad, a)), log.join(""));

// Number-typed operands keep their exact ToInt32.
function n1(x: number) { return p[x & 63]; }
function n2(x: number) { return p[(x >>> 26) & 63]; }
console.log(n1(77), n1(-1), n1(2.5), n2(-1), n2(4294967295), n2(NaN));

// Math.imul and Math.clz32 coerce too.
function m1(x: any) { return p[Math.imul(x, 3) & 63]; }
function m2(x: any) { return p[Math.clz32(x) & 63]; }
console.log(m1("5"), m1(obj), m2("1"), m2(obj), m2(null));
