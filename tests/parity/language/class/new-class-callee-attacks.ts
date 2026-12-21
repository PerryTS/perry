// R-NEW-CLASS soundness: callees that are not one run-once class keep the
// generic construct (binding reassigned, dead zone, hoisted var, a class per
// evaluation, a replaced [[Prototype]], Reflect.construct, mutated prototype).
var __commonJS = (cb: any, mod?: any) => () =>
  (mod || cb((mod = { exports: {} }).exports, mod), mod.exports);

var require_a = __commonJS((exports: any) => {
  // Dead zone: the method runs before the class binding is initialized.
  function early() { return new Late(); }
  try { early(); console.log("tdz: no throw"); } catch (e: any) { console.log("tdz:", e.constructor.name); }
  class Late { x = 1; again() { return new Late(); } }
  console.log("late:", early().again().x);

  // A var assigned later: undefined first.
  var V: any;
  function makeV() { return new V(); }
  try { makeV(); console.log("var: no throw"); } catch (e: any) { console.log("var:", e.constructor.name); }
  V = class { y = 2; };
  console.log("var later:", makeV().y);

  // Binding reassigned: two class objects.
  let K: any = class A { name = "A"; };
  function makeK() { return new K().name; }
  console.log(makeK());
  K = class B { name = "B"; };
  console.log(makeK());

  // A class per evaluation.
  const makers: any[] = [];
  for (let i = 0; i < 3; i++) {
    class P { i = i; static id = i; }
    makers.push(() => new P());
  }
  console.log(makers.map((m) => m().i).join(","), makers[0]() instanceof makers[1]().constructor);

  // A derived class whose [[Prototype]] is replaced: super() calls the new one.
  class Root { from = "Root"; }
  class Other { from = "Other"; }
  class Kid extends Root { again() { return new Kid(); } }
  console.log("kid:", new Kid().again().from);
  Object.setPrototypeOf(Kid, Other);
  console.log("kid after:", new Kid().again().from, new Kid() instanceof Root);

  // Prototype mutated, prototype property replacement refused.
  class M { again() { return new M(); } }
  (M.prototype as any).extra = function () { return "extra"; };
  console.log("proto write:", Reflect.set(M, "prototype", {}), Reflect.defineProperty(M, "prototype", { value: {} }));
  console.log("m:", (new M().again() as any).extra());

  // Reflect.construct with another new.target, beside a plain new.
  class R { nt: any; constructor() { this.nt = new.target.name; } again() { return new R(); } }
  class S2 {}
  const r: any = Reflect.construct(R, [], S2);
  console.log("reflect:", r.nt, r instanceof S2, R.prototype.again.call(r).nt, R.prototype.again.call(r) instanceof R);

  // A callee that is a function, a class or undefined by a flag.
  function Fn(this: any) { this.f = 1; }
  let pick: any = 0;
  function make(): any { const C: any = pick === 0 ? Fn : pick === 1 ? R : undefined; return new C(); }
  console.log("fn:", make().f); pick = 1; console.log("pick:", make().nt);
  pick = 2; try { make(); } catch (e: any) { console.log("undef:", e.constructor.name); }
  exports.ok = true;
});
console.log(require_a().ok);
