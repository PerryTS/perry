// ECMA-262 10.2.11 step 24: a parameter default runs after `this` is bound, and here
// it alone reads `this`.
function f(this: any, a = this.val) { return String(a); }
console.log(f.call({ val: 1 }), (f as any)(), f.call({ val: 2 }), (f as any)(3));
const g = function (this: any, { k }: any = this, z = () => this.k) { return String(k) + z(); };
console.log(g.call({ k: 1 }), (g as any)(), g.call({ k: 2 }));
const base = { get y() { return String((this as any).own); } };
const o: any = { __proto__: base, own: 1, m() { return (super.y as any); } };
const m = o.m;
console.log(o.m(), m());
