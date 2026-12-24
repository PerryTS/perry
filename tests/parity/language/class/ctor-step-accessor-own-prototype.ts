// A read of a field inside an accessor that a constructor's store or method-name read runs before the
// field is written yields undefined (ECMA-262 10.1.9.2, 10.1.8.1, 13.3.7.1); a wrong value was read here.
// the accessor is on the class's own prototype (defineProperty), store and write in one constructor
const show = (t: string, r: any) => console.log(t, typeof r, r === undefined, r === null, r ?? "dflt", r ? "t" : "f", r + 1, String(r), r == null, r !== 5);
class A { [k: string]: any; constructor(v: any) { this.value = v; this.n = 5; } }
Object.defineProperty(A.prototype, "value", { set(this: any, v: any) { show("n", this.n); this._v = v; }, get(this: any) { return this._v; } });
const a: any = new A(1); a.value = 2; console.log(a.value, a.n);
