// A class declared in a function extends the parent its heritage evaluated to in the same
// call: statics, prototype, super and instanceof follow that evaluation (#15293).
function family(): any[] {
  class P { static m() { return "P.m"; } k() { return "P.k"; } }
  class C extends P { static m() { return "C>" + super.m(); } k() { return "C>" + super.k(); } }
  return [P, C];
}
const f1 = family(), f2 = family();
const P1 = f1[0], C1 = f1[1], P2 = f2[0], C2 = f2[1];
P2.m = () => "P2.m";
P2.prototype.k = () => "P2.k";
P2.x = 5;
console.log([C1.m(), C2.m(), new C1().k(), new C2().k(), C2.x, String(C1.x)].join(" "));
console.log([Object.getPrototypeOf(C2) === P2, Object.getPrototypeOf(C2.prototype) === P2.prototype, new C2() instanceof P2, new C2() instanceof P1, new C1() instanceof P1].join(" "));
function withStatic(): any[] {
  class P { static tag = "p"; static m() { return "P.m:" + this.tag; } }
  class C extends P { static tag2 = "c"; static m() { return "C>" + super.m(); } }
  return [P, C];
}
const s1 = withStatic(), s2 = withStatic();
s2[0].m = function (this: any) { return "S2:" + this.tag2; };
console.log([s1[1].m(), s2[1].m(), Object.getPrototypeOf(s2[1]) === s2[0], new s2[1]() instanceof s1[0]].join(" "));
let picks = 0;
class Base { hi() { return "base"; } }
class Other extends Base { hi() { return "other"; } }
function pick(b: any) { picks++; return b; }
function sub(b: any): any { class D extends pick(b) { who() { return "D>" + super.hi(); } } return D; }
const D1 = sub(Base), D2 = sub(Other);
console.log([picks, new D1().who(), new D2().who(), Object.getPrototypeOf(D2) === Other, new D2() instanceof Other, new D1() instanceof Other].join(" "));
