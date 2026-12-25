// A read of a field inside an accessor that a constructor's store or method-name read runs before the
// field is written yields undefined (ECMA-262 10.1.9.2, 10.1.8.1, 13.3.7.1); a wrong value was read here.
// the base constructor reads its own method's name; the subclass has a getter there
const show = (t: string, r: any) => console.log(t, typeof r, r === undefined, r === null, r ?? "dflt", r ? "t" : "f", r + 1, String(r), r == null, r !== 5);
class Base { [k: string]: any; constructor() { this.a = 1; const f = this.m; this.b = f; } m() { return 1; } }
class D extends Base {
  constructor() { super(); this.n = 5; }
  get m(): any { show("n", this.n); return () => 2; } }
const a: any = new D(); console.log(a.a, a.b(), a.n);
