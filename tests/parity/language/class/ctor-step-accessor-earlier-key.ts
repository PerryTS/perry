// A read of a field inside an accessor that a constructor's store or method-name read runs before the
// field is written yields undefined (ECMA-262 10.1.9.2, 10.1.8.1, 13.3.7.1); a wrong value was read here.
// a key stored before the store that meets the accessor is there; the keys after it are not
const show = (t: string, r: any) => console.log(t, typeof r, r === undefined, r === null, r ?? "dflt", r ? "t" : "f", r + 1, String(r), r == null, r !== 5);
class Base { [k: string]: any; constructor(v: any) { this.a = 1; this.value = v; this.b = 2; } }
class D extends Base { constructor(v: any) { super(v); this.n = 5; }
  set value(v: any) { show("a", this.a); show("b", this.b); show("n", this.n); this._v = v; } get value(): any { return this._v; } }
const a: any = new D(1); a.value = 2; console.log(a.value, a.a, a.b, a.n);
