// class member order, method .length (defaults, rest, duplicates), delete + re-add, accessors
class A {
  zeta(a, b) { return a + b; }
  alpha(a, b = 1, c) { return a; }
  get mid() { return 1; }
  set mid(v) {}
  rest(a, ...r) { return r.length; }
  dup(a) { return 1; }
  beta() { return 2; }
  dup(a, b, c) { return 3; }
  static sm(x, y) { return x; }
  static get sg() { return 5; }
}
console.log(Object.getOwnPropertyNames(A.prototype).join(","));
console.log(Object.getOwnPropertyNames(A).join(","));
const p = A.prototype as any;
console.log(p.zeta.length, p.alpha.length, p.rest.length, p.dup.length, p.beta.length, (A as any).sm.length);
console.log(new A().dup(1, 2, 3), A.length);
delete p.zeta;
p.zeta = function (q) { return q; };
console.log(Object.getOwnPropertyNames(A.prototype).join(","));
class B extends A {
  gamma(x, y, z) { return x; }
  alpha(a) { return 2; }
}
const bp = B.prototype as any;
console.log(Object.getOwnPropertyNames(B.prototype).join(","), bp.alpha.length, bp.gamma.length, bp.beta.length);
console.log(new B().beta(), new B() instanceof A, typeof B, B.length);
class C { constructor(a, b, c = 2, ...d) {} m() {} }
class D extends C {}
console.log(C.length, D.length, typeof C, Object.keys(new C(1, 2)).length);
const o = { b() { return 1; }, a(x, y) { return 2; }, get c() { return 3; } };
console.log(Object.keys(o).join(","), (o as any).a.length, o.c);
// dynamic reads: class length and method length through values the compiler does not fold
const ks: any[] = [A, B, C, D];
const pick = (i: number) => ks[i % ks.length];
console.log([0, 1, 2, 3].map(i => pick(i).length).join(","), Object.getOwnPropertyDescriptor(C, "length")!.value, Reflect.get(C, "length"));
const inst: any = [new A(), new B()][Date.now() > 0 ? 0 : 1];
const nm = ["al", "pha"].join("");
const bound = inst[nm];
console.log(bound.length, inst["re" + "st"].length, inst[["d", "up"].join("")].length, (new B() as any)[nm].length);
