// R-THIS-CALLABLE: a call that reaches a method node after the node's
// `this` half has run for its function still binds `this` (the replay).
class P { lm = 7; }
class K1 { f: any = 0; }
class K2 { f: any = 0; }
const k1 = new K1(), k2 = new K2();
class A {
  v: any;
  constructor(v: any) { this.v = v; }
  me(): any { return this.v; }
}
const objs: any[] = [new A(new P()), { me: 1 }, { me: "x" }];
const a: any = objs[0];
k1.f = a.me();
function later(o: any): any { return o.me(); }
const box: any = { o: a };
k2.f = [box].map((b: any) => later(b.o))[0];
console.log(k1.f.lm, k2.f.lm, typeof objs[1].me);
