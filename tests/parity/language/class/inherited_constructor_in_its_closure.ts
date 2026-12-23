// A subclass without a constructor, made in a closure of the parent's constructor.
class B { v: any; w: any; mk: any; deep: any; constructor(d: any, q: any = d * 2) { const t = [d, q]; this.v = t; this.w = q; this.mk = (k: any) => new S(d + k); this.deep = () => () => { const s = new S2(d + 1, 9); return s; }; } sum() { return this.w + 1; } }
class S extends B { own = 5; name = "s"; get twice() { return this.w * 2; } }
class S2 extends S { extra = this.w + 1; }
const b = new B(1), s = b.mk(2), s2 = b.deep()();
console.log(JSON.stringify(s), JSON.stringify(s2), Object.keys(s2).join(), s instanceof S, s2 instanceof B);
console.log(s.v.join(), s.w, s.own, s.name, s.twice, s.sum(), s2.extra, s2.w, s2.name, s2.twice, s2.sum());
const s3 = s.mk(1), s4 = s2.deep()(); console.log(s3.v.join(), s3.own, s3.name, s4.v.join(), s4.extra, s4.own);
for (let i = 0; i < 3; i++) { const z = b.mk(i); z.own += i; z.late = i; console.log(z.own, z.late, z.w, z.constructor.name); }
class C { a: any; f: any; constructor(p: any, q?: any) { this.a = arguments.length; this.f = () => new D(3); } } class D extends C { z = this.a; }
const d = new C(1, 2).f(); console.log(d.a, d.z);
