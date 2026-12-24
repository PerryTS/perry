// `(super.m)(x)`, `(super.m as T)(x)` and `super.m!(x)` keep `this` (#17791): a
// parenthesized reference stays a reference (ECMA-262 13.2.9.2), a type
// assertion has no effect at run time. `(0, super.m)(x)` is a plain value call.
const show = (n: string, f: () => any) => { try { console.log(n, String(f())); } catch (e: any) { console.log(n, e.name + ": " + e.message); } };
class A { v = 1; get g() { return function (this: any, x: number) { return this.v + x; }; } m(x: number, ...r: number[]) { return this.v + x + r.length; } get none(): any { return undefined; } static s(x: number) { return this.name + x; } async am(x: number) { return this.v + x; } }
class B extends A {
  v = 5; k = "m";
  plain() { return super.m(1); }
  paren() { return (super.m)(1); }
  parens() { return ((super.m))(1); }
  as() { return (super.m as any)(1); }
  bang() { return super.m!(1); }
  satisfies_() { return (super.m satisfies any)(1); }
  mixed() { return ((super.m as any)!)(1); }
  computed() { return (super[this.k as "m"] as any)(1); }
  literal() { return (super["m"])(1); }
  spread() { return (super.m as any)(...[1, 2, 3]); }
  computedSpread() { return (super[this.k as "m"])!(...([1, 2, 3] as any as [number])); }
  getter() { return (super.g)(1); }
  optional() { return (super.m as any)?.(1); }
  optionalParen() { return (super.m)?.(1); }
  optionalPlain() { return super.m?.(1); }
  optionalMissing() { return (super.none as any)?.(1); }
  arrow() { return (() => (super.m)(1))(); }
  sequence() { return (0, super.m)(1); }
  missing() { return ((super.constructor.prototype as any).nope)(1); }
  missingSuper() { return ((super.none) as any)(1); }
  static p() { return (super.s as any)(1); }
  static q() { return super.s!(...[2] as [number]); }
  async aw() { return (super.m as any)(await 1); }
  async am() { return (super.am)(1); }
}
const b: any = new B();
for (const k of ["plain", "paren", "parens", "as", "bang", "satisfies_", "mixed", "computed", "literal", "spread", "computedSpread", "getter", "optional", "optionalParen", "optionalPlain", "optionalMissing", "arrow", "sequence", "missing"]) show(k, () => b[k]());
show("static", () => B.p()); show("static spread", () => B.q());
const base = { v: 1, m(x: number) { return this.v + x; } };
const o: any = { __proto__: base, v: 7, a() { return (super.m)(1); }, b() { return (super.m as any)(1); }, c() { return (super["m"])!(...[1] as [number]); }, d() { return super.m(1); } };
for (const k of "abcd") show("object " + k, () => o[k]());
console.log("await", await b.aw(), await b.am());
try { b.missingSuper(); } catch (e: any) { console.log("missingSuper", e.name); }
export {};
