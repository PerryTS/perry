// ECMA-262 10.2.1.2 OrdinaryCallBindThis steps 5-6: a nullish this-value of a sloppy
// function is the global object; the same function also runs on an object.
function get(this: any) { return this.val; }
console.log([undefined, { val: 7 }, null, { val: 8 }].map((r) => String(get.call(r))).join());
function keep(this: any) { const k = (this && this.keep) || function (v: any) { return v; }; return k(1); }
console.log(keep.call(undefined), keep.call({ keep: (v: any) => v + 1 }), (keep as any)());
function two(this: any) { return String(this.a) + String(this.b); }
console.log(two.call({ a: 1, b: 2 }), two.call({ b: 1, a: 2 }), two.call(undefined));
function chain(this: any) { return String(this?.p) + String(this?.q?.z); }
console.log(chain.call({ p: 1, q: { z: 3 } }), chain.call(null));
function deep(this: any) { return String(this.r && this.r.s); }
console.log(deep.call({ r: { s: 3 } }), deep.call(undefined));
function num(this: any) { return this.k + 1; }
console.log(num.call({ k: 1 }), num.call(undefined));
function loop(this: any) { let s = 0; for (let i = 0; i < 3; i++) s += this.step; return s; }
console.log(loop.call({ step: 1 }), loop.call(undefined));
function kind(this: any) { return typeof this.t; }
console.log(kind.call({ t: 1 }), kind.call(undefined));
class C { val = 3; }
(C.prototype as any).rd = get;
const c: any = new C(); const rd = c.rd;
console.log(c.rd(), rd(), get.call(c));
