// The test of `for (...; i < a.length; ...)` runs before every step, and `<`
// converts both operands: a `valueOf` of either one is program code of the
// loop, which may change the length the loop would keep. And `arguments.length`
// of a function that reads nothing else of `arguments` is the call's count.
const log = (...a: any[]) => console.log(...a);
const opaque = (x: any) => [x][Math.random() > 2 ? 1 : 0];

// The left operand empties the Array.
function left(a: any, i: any) { let n = 0; for (; i < a.length; ) { n++; if (n > 5) break; } return n; }
const xs: any = [1, 2, 3];
let hits = 0;
log("left", left(xs, { valueOf() { hits++; if (hits === 2) xs.length = 0; return 1; } }), hits, xs.length);

// It grows the Array, under `<=`.
function leftLe(a: any, i: any) { let n = 0; for (; i <= a.length; ) { n++; if (n > 7) break; } return n; }
const ys: any = [1];
hits = 0;
log("left le", leftLe(ys, { valueOf() { hits++; if (hits < 4) ys.push(0); return 4 + (hits > 5 ? 9 : 0) - (hits < 4 ? 3 : 0); } }), hits, ys.length);

// The left operand of the sum is converted at every test.
function leftSum(a: any, i: any) { let n = 0; for (; i + 1 < a.length; ) { n++; if (n > 5) break; } return n; }
const zs: any = [1, 2, 3];
hits = 0;
log("left sum", leftSum(zs, { valueOf() { hits++; if (hits === 3) zs.length = 1; return 0; } }), hits, zs.length);

// The bound itself is an object: converted at every test.
function bound(o: any) { let n = 0; for (let i = 0; i < o.length; i++) { n++; if (n > 9) break; } return n; }
hits = 0;
log("bound", bound({ length: { valueOf() { hits++; return 3; } } }), hits);
const grow: any = { length: { valueOf() { hits++; if (hits === 2) grow.length = 6; return 3; } } };
hits = 0;
log("bound replaced", bound(grow), hits);

// A data slot named `length` need not hold a Number.
log("no number", bound({ length: "3" }), bound({ length: 2.5 }), bound({ length: true }), bound({ length: null }), bound({ length: NaN }), bound({ length: undefined }), bound({ length: Infinity }), bound({ length: 1e12 }));
const digits = opaque("1") + "00000";
log("long string", boundSum({ length: digits }));
function boundSum(o: any) { let s = 0; for (let i = 0; i < o.length; i++) s += i; return s; }
class Sized { length: any; constructor(n: any) { this.length = n; } count() { let c = 0; const t = this; for (let i = 0; i < t.length; i++) c++; return c; } }
log("class", new Sized("5").count(), new Sized(2.5).count(), new Sized(3).count());

// The conversion writes a binding the body reads.
let base = 1;
function binding(o: any, z: any) { let n = 0; for (let i = z; i < o.length; i += 0.5) { n += base; if (n > 90) break; } return n; }
log("binding", binding({ length: { valueOf() { base = 10; return 3; } } }, 0.5));

// The update writes the counter and reads the Array.
function update(a: any) { let n = 0; for (let i: any = 0; i < a.length; i = i + 1, n += a.length) n += i; return n; }
log("update", update([4, 5, 6]), update("ab"));

// `arguments.length` as the bound: direct call, value call, methods.
function count() { let s = 0; for (let i = 0; i < arguments.length; i++) s += i + 1; return s; }
function countLe() { let s = 0; for (let i = 1; i <= arguments.length; i++) s += i; return s; }
function countOff() { let s = 0; for (let i = 0; i + 2 < arguments.length; i++) s += i + 1; return s; }
log("count", (count as any)(), (count as any)(1), (count as any)(1, 2, 3), opaque(count)(), opaque(count)(1, 2), opaque(count)(...[1, 2, 3, 4]));
log("count le", (countLe as any)(1, 2, 3), (countLe as any)(), "off", (countOff as any)(1, 2, 3, 4), (countOff as any)(1));
class C {
  m() { let s = 0; for (let i = 0; i < arguments.length; i++) s += i + 1; return s; }
  static t() { let s = 0; for (let i = 0; i < arguments.length; i++) s += i + 1; return s; }
  n() { return (this as any).m(1, 2, 3) + (this as any).m(); }
}
log("methods", new C().n(), (C as any).t(1, 2), opaque(new C()).m(1, 2, 3, 4));

// `arguments` with a length that is written, or a getter: no count.
function written() { let s = 0; for (let i = 0; i < arguments.length; i++) { s += i + 1; arguments.length = 2; } return s; }
function getter() { let g = 0; Object.defineProperty(arguments, "length", { get() { g++; return g > 3 ? 0 : 5; } }); let s = 0; for (let i = 0; i < arguments.length; i++) s += i + 1; return s + ":" + g; }
log("no count", (written as any)(1, 2, 3, 4), (getter as any)(1, 2));
