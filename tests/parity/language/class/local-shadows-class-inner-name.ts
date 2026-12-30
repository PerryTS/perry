// A local of a method that has the name of the class expression's own binding
// is the one `new`, `extends`, `instanceof` and static reads see in its scope;
// outside that scope the name is the class again.
class Dog { bark() { return "dog"; } static s = "ds"; static make() { return "dm"; } }
var F = class _F { bark() { return "f"; } static s = "fs"; static make() { return "fm"; }
  a() { let _F = Dog; return new _F().bark(); }
  b() { let _F = Dog; return _F.s + _F.make(); }
  c() { let _F = Dog; return (new Dog() instanceof _F) + "," + (this instanceof _F); }
  d() { let _F: any = Dog; class Q extends _F {} return new (Q as any)().bark(); }
  e(_F: any) { class Q extends _F {} return new (Q as any)().bark(); }
  f(_F: any) { return new (class extends _F {} as any)().bark(); }
  g(_F: any) { const f = () => { class Q extends _F {} return new (Q as any)().bark(); }; return f(); }
  h() { { let _F = Dog; } class Q extends _F {} return new Q().bark(); }
  i() { class _F { bark() { return "inner"; } } class Q extends _F {} return new Q().bark(); }
  j() { let r = ""; for (const _F of [Dog]) { class Q extends _F {} r += new Q().bark(); } class R extends _F {} return r + new R().bark(); }
  k(_F: any) { return _F.name + typeof _F; }
  l() { try { throw Dog; } catch (_F: any) { class Q extends _F {} return new (Q as any)().bark(); } }
  m() { function _F(this: any) { this.z = 1; } class Q extends (_F as any) {} return (new Q() as any).z; }
  n() { function _F(this: any) { this.z = 1; } class Q extends _F {} return (new Q() as any).z; }
};
const o: any = new F();
console.log(o.a(), o.b(), o.c(), o.d(), o.e(Dog), o.f(Dog), o.g(Dog), o.h(), o.i(), o.j(), o.k(Dog), o.l(), o.m(), o.n());
function wrap() {
  const G = class _G { bark() { return "g"; } d() { let _G = Dog; class Q extends _G {} return new Q().bark(); } h() { class Q extends _G {} return new Q().bark(); } };
  return new G().d() + new G().h();
}
console.log(wrap());
