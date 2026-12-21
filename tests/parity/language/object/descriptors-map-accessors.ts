// Object.getOwnPropertyDescriptors + for-in + Object.defineProperty copies each
// accessor under its own name (three.js NodeMaterial.setDefaultValues).
class Mat {
  type = "Mat"; side = 0; version = 0;
  set needsUpdate(v: boolean) { if (v === true) this.version++; }
}
class Plain extends Mat { }
class Physical extends Mat {
  _a = 0; _b = 1;
  get sheen(): number { return this._a; }
  set sheen(v: number) { if (this._a > 0 !== v > 0) this.version++; this._a = v; }
  get coat(): number { return this._b; }
  set coat(v: number) { this._b = v * 2; }
  copy() { return "copy"; }
}
class NodeMat extends Mat {
  defaults(m: any) {
    const ds: any = Object.getOwnPropertyDescriptors(m.constructor.prototype);
    for (const key in ds) {
      if (Object.getOwnPropertyDescriptor(this.constructor.prototype, key) === undefined && ds[key].get !== undefined) {
        Object.defineProperty(this.constructor.prototype, key, ds[key]);
      }
    }
  }
}
class N0 extends NodeMat { constructor() { super(); this.defaults(new Plain()); } }
class N1 extends NodeMat { _a = 0; _b = 1; constructor() { super(); this.defaults(new Physical()); } }
const lib = new Map<string, any>([["p", N0], ["f", N1]]);
for (const k of ["p", "f"]) {
  const n: any = new (lib.get(k))();
  n.side = 2;
  n.sheen = 3;
  n.coat = 4;
  console.log(k, n.side, n.sheen, n.coat, n.version, n._a, n._b, typeof n.copy);
  console.log(Object.getOwnPropertyNames(Object.getPrototypeOf(n)).join());
}
