// `delete` of a `super` property throws a ReferenceError (ECMA-262 13.5.1.2); a type assertion around the
// property does not change that.
const m: any = "m";
class P { m(): any { return 1; } static m(): any { return 2; } }
function name(f: any): any { try { return f(); } catch (e: any) { return e.name; } }
class A extends P {
  a(): any { return delete (super.m as any); }
  b(): any { return delete (super[m]!); }
  static s(): any { return delete ((super.m as any)); }
}
const a: any = new A();
console.log(name(() => a.a()), name(() => a.b()), name(() => (A as any).s()));
export {};
