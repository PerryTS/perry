// super, accessors and extracted methods of two evaluations after their prototypes change.
function mk(k: string) { class A { static s() { return 's' + k; } get g() { return 'g' + k; } set w(v: any) { (this as any)._w = k + v; } m() { return 'm' + k; } #p() { return 'p' + k; } get #q() { return 'q' + k; } getP() { return this.#p; } getQ() { return this.#q; } async am() { await 0; return 'am' + k; } *gen() { yield 'y' + k; } arrow() { return () => 'a' + k; } } return A; }
const make = (B: any, k: string) => class extends B { get g() { return super.g + '/' + k; } m() { return super.m() + '/' + k; } set w(v: any) { super.w = v + k; } static s() { return super.s() + '/' + k; } arrow() { const f = super.arrow(); return () => f() + '/' + k; } };
const A = mk('1'), B = mk('2');
const D: any = make(A, 'd'), E: any = make(B, 'e');
const d = new D(), e = new E();
console.log(d.g, d.m(), e.g, e.m(), D.s(), E.s(), d.arrow()(), e.arrow()());
Object.setPrototypeOf(D.prototype, B.prototype); Object.setPrototypeOf(D, B);
console.log(d.g, d.m(), D.s(), d.arrow()()); d.w = 5; console.log(d._w);
Object.setPrototypeOf(E.prototype, D.prototype); console.log(e.g, e.m());
const a = new A(), b = new B();
const p = (a as any).getP(); console.log(p.call(b), p.call({}), p.call(undefined), (a as any).getQ(), (b as any).getQ());
console.log((A.prototype as any).m.call(b), (B.prototype as any).m.call(a), (A as any).s.call(B));
(A.prototype as any).am.call(b).then(console.log);
console.log([...(A.prototype as any).gen.call(b)], (A.prototype as any).arrow.call(b)());
const x: any = {}; x.m = (A.prototype as any).m; console.log(x.m());
Object.setPrototypeOf(b, A.prototype); console.log((b as any).m(), (b as any).g);
