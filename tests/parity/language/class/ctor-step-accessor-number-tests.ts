// A read of a field inside an accessor that a constructor's store or method-name read runs before the
// field is written yields undefined (ECMA-262 10.1.9.2, 10.1.8.1, 13.3.7.1); a wrong value was read here.
// wrong-value hunt: number field read in the window, tests inline at the read
class Base { [k: string]: any; constructor(v: any) { this.value = v; } }
class D extends Base {
  constructor(v: any) { super(v); this.n = 5; this._v = v; }
  set value(v: any) {
    console.log("a", typeof this.n); console.log("b", this.n === undefined); console.log("c", this.n ?? 7);
    console.log("d", this.n ? 1 : 0); console.log("e", this.n + 1); console.log("f", this.n | 0);
    console.log("g", `${this.n}`); console.log("h", this.n == null); console.log("i", this.n !== undefined ? "set" : "unset");
    if (this.n === undefined) console.log("j undefined"); else console.log("j number");
    if (typeof this.n === "number") console.log("k number"); else console.log("k other");
    const r = this.n; console.log("l", r === undefined, typeof r, r ?? 9, Number.isNaN(r), r > 0, r < 0, r === r);
    console.log("m", this.n * 2, -this.n, this.n === 5, this.n !== 5, String(this.n), Number.isInteger(this.n), isNaN(this.n));
    this._v = v; }
  get value(): any { return this._v; } }
const a: any = new D(1); console.log(a.value, a.n);
