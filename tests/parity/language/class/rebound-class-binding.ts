// A variable whose initial value is a class expression gets another class later.
class Other { v = "other"; static s() { return "Other.s"; } static t = "Other.t"; m() { return "Other.m"; } }
let a: any = class A { v = "first"; static s() { return "A.s"; } static t = "A.t"; m() { return "A.m"; } };
console.log(new a().v, a.s(), a.t, new a().m());
a = Other;
console.log(new a().v, a.s(), a.t, new a().m(), a === Other, new a() instanceof Other, a.name);
let b: any; b ??= class { v = "b1"; static s() { return "b1.s"; } static t = "b1.t"; };
console.log(new b().v, b.s(), b.t);
b = Other; console.log(new b().v, b.s(), b.t);
let c: any = Other; c ??= class { v = "c1"; static s() { return "c1.s"; } static t = "c1.t"; };
console.log(new c().v, c.s(), c.t);
let d: any = Other; d ||= class { v = "d1"; static s() { return "d1.s"; } static t = "d1.t"; };
console.log(new d().v, d.s(), d.t);
let e: any = Other; e &&= class { v = "e1"; static s() { return "e1.s"; } static t = "e1.t"; };
console.log(new e().v, e.s(), e.t);
let e2: any = null; e2 &&= class { v = "e1"; static s() { return "e1.s"; } };
try { console.log(new e2().v); } catch (x: any) { console.log(x.constructor.name); }
let f: any; f = class { v = "f1"; static s() { return "f1.s"; } static t = "f1.t"; };
console.log(new f().v, f.s(), f.t);
function setF() { f = Other; } setF();
console.log(new f().v, f.s(), f.t);
let g: any; if (Math.random() > 2) g = class { v = "g1"; static s() { return "g"; } }; else g = Other;
console.log(new g().v, g.s(), g.t);
function local(which: number) {
  let q: any = class Q { v = "q"; static s() { return "q.s"; } static t = "q.t"; };
  if (which) q = Other;
  let r: any = Other; r ??= class { v = "r"; static s() { return "r.s"; } };
  return [new q().v, q.s(), q.t, new r().v, r.s()].join();
}
console.log(local(0), local(1));
class D { v = "D"; static s() { return "D.s"; } static t = "D.t"; }
const D0 = D;
try { (D as any) = Other; } catch (x: any) { console.log(x.constructor.name); }
console.log(new D().v, D.s(), D.t, new D0().v);
let h: any = class { static s() { return "h.s"; } }; class Sub extends h { v = "sub"; }
h = Other; class Sub2 extends h {}
console.log((Sub as any).s(), (Sub2 as any).s(), (new Sub2() as any).v);
let i: any = class { v = "i1"; static s() { return "i1"; } }; [i] = [Other]; console.log(new i().v, i.s());
let j: any = class { v = "j1"; static s() { return "j1"; } }; ({ j } = { j: Other } as any); console.log(new j().v, j.s());
let k: any = class { v = "k1"; static s() { return "k1"; } }; for (k of [Other]) console.log(new k().v, k.s());
let l: any = class { v = "l1"; static s() { return "l1"; } }; l = { s() { return "obj"; }, t: 5 }; console.log(l.s(), l.t); try { new l(); } catch (x: any) { console.log(x.constructor.name); }
let m: any = class M1 { v = "m1"; static s() { return "m1"; } }; m = class M2 { v = "m2"; static s() { return "m2"; } }; console.log(new m().v, m.s(), m.name);
let n: any = class { static t = 1; }; n.t = 2; n.z = 3; const n0 = n; n = Other; n.t2 = 9; console.log(n0.t, n0.z, n0.t2, (Other as any).t2, n.t);
let o: any = class { x = 1 }; const o1 = new o(); o = Other; console.log(o1 instanceof o, new Other() instanceof o);
var w: any = class { v = "w1"; static s() { return "w1"; } }; w = Other; console.log(new w().v, w.s(), typeof w, w.prototype === Other.prototype);
var u: any = class U { v = "u1"; static s() { return "u1"; } }; var u: any = Other; console.log(new u().v, u.s());
