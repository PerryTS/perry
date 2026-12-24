// A read of a field inside an accessor that a constructor's store or method-name read runs before the
// field is written yields undefined (ECMA-262 10.1.9.2, 10.1.8.1, 13.3.7.1); a wrong value was read here.
// a setter of the class's own chain that returns early: the constructor's store runs it before the later keys exist
const show = (t: string, r: any) => console.log(t, typeof r, r === undefined, r === null, r ?? "dflt", r ? "t" : "f", r + 1, String(r), r == null, r !== 5);
class A { [k: string]: any;
  constructor(v: any) { this.value = v; this.n = 5; this.o = null; }
  set value(v: any) { if (v === 0) return; show("n", this.n); show("o", this.o); this._v = v; }
  get value(): any { return this._v; } }
const a: any = new A(1); a.value = 2; console.log(a.value, a.n, a.o);
