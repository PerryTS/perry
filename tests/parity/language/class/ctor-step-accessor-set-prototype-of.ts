// A read of a field inside an accessor that a constructor's store or method-name read runs before the
// field is written yields undefined (ECMA-262 10.1.9.2, 10.1.8.1, 13.3.7.1); a wrong value was read here.
// an object with the accessor is put between the class prototype and its parent's
const show = (t: string, r: any) => console.log(t, typeof r, r === undefined, r === null, r ?? "dflt", r ? "t" : "f", r + 1, String(r), r == null, r !== 5);
class Base { [k: string]: any; constructor(v: any) { this.value = v; } }
class D extends Base { constructor(v: any) { super(v); this.n = 5; this.o = null; } }
const mid: any = { set value(v: any) { show("n", (this as any).n); show("o", (this as any).o); (this as any)._v = v; }, get value(): any { return (this as any)._v; } };
Object.setPrototypeOf(mid, Base.prototype); Object.setPrototypeOf(D.prototype, mid);
const a: any = new D(1); a.value = 2; console.log(a.value, a.n, a.o);
