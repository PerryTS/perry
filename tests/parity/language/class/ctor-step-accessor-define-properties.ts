// A read of a field inside an accessor that a constructor's store or method-name read runs before the
// field is written yields undefined (ECMA-262 10.1.9.2, 10.1.8.1, 13.3.7.1); a wrong value was read here.
// the accessor is installed with Object.defineProperties
const show = (t: string, r: any) => console.log(t, typeof r, r === undefined, r === null, r ?? "dflt", r ? "t" : "f", r + 1, String(r), r == null, r !== 5);
class Base { [k: string]: any; constructor(v: any) { this.value = v; } }
class D extends Base { constructor(v: any) { super(v); this.n = 5; this.o = null; } }
Object.defineProperties(D.prototype, { value: { set(this: any, v: any) { show("n", this.n); show("o", this.o); this._v = v; }, get(this: any) { return this._v; }, configurable: true } });
const a: any = new D(1); a.value = 2; console.log(a.value, a.n, a.o);
