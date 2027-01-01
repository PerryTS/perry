// Inherited read-only data, symbol accessors, private accessors, a replaced
// prototype and static setters behind a run-time parent, after a `delete`.
const sym = Symbol("sym");
const roSym = Symbol("roSym");
function makeBase(tag: string) {
  class Base {
    x: any;
    #p: any = "p0";
    constructor() { this.x = 1; }
    set [sym](v: any) { (this as any)._s = tag + v; }
    get [sym]() { return "got" + (this as any)._s; }
    set #acc(v: any) { this.#p = tag + v; }
    get #acc() { return this.#p; }
    setP(v: any) { this.#acc = v; return this.#acc; }
    static set st(v: any) { (this as any)._st = tag + v; }
    static y: any = 1;
  }
  Object.defineProperty(Base.prototype, "ro", { value: "fixed", writable: false, configurable: true });
  Object.defineProperty(Base.prototype, roSym, { value: "fixedSym", writable: false, configurable: true });
  Object.defineProperty(Base.prototype, "rw", { value: "shadow me", writable: true, configurable: true });
  return Base;
}
const extend = (B: any) => class extends B {};
const Child: any = extend(makeBase("a"));
const Grand: any = extend(Child);
const attempt = (f: () => void) => { try { f(); return "ok"; } catch (e: any) { return e.constructor.name; } };

for (const C of [Child, Grand]) {
  const d = new C(); delete d.x;
  console.log(attempt(() => { d.ro = 1; }), d.ro, Object.keys(d).join());
  console.log(Reflect.set(d, "ro", 1), Reflect.set(d, roSym, 1), attempt(() => { d[roSym] = 1; }), d[roSym]);
  console.log(attempt(() => { Object.assign(d, { ro: 1 }); }), Object.keys(d).join());
  d.rw = 2; console.log(d.rw, Object.keys(d).join());
  d[sym] = 5; console.log(d._s, d[sym], Object.getOwnPropertySymbols(d).length);
  console.log(Reflect.set(d, sym, 6), d._s, Object.getOwnPropertySymbols(d).length);
  Object.assign(d, { [sym]: 7 }); console.log(d._s, Object.getOwnPropertySymbols(d).length);
  console.log(d.setP(8), Object.keys(d).join());

  delete C.y; C.st = 3; console.log(C._st, Object.prototype.hasOwnProperty.call(C, "st"));

  const o: any = { a: 1, b: 2 }; delete o.a;
  Object.setPrototypeOf(o, new C());
  o.ro2 = 1; o[sym] = 9; console.log(o._s, attempt(() => { o.ro = 1; }), Object.keys(o).join());

  const e = new C(); delete e.x;
  Object.setPrototypeOf(e, { set z(v: any) { (this as any)._z = "z" + v; } });
  e.z = 4; console.log(e._z, Object.keys(e).join());
}
