// `super.key = value` looks the key up from the parent prototype: a setter, a
// read-only value or a plain add, with a parent known only at run time.
const sym = Symbol("sym");
function makeBase(tag: string) {
  class Base {
    x: any;
    constructor() { this.x = 1; }
    set w(v: any) { (this as any)._w = tag + v; }
    set [sym](v: any) { (this as any)._s = tag + v; }
  }
  Object.defineProperty(Base.prototype, "ro", { value: "fixed", writable: false });
  return Base;
}
const extend = (B: any) => class extends B {
  set w(v: any) { super.w = v + "c"; }
  setRo(v: any) { super.ro = v; }
  setPlain(v: any) { super.plain = v; }
  setSym(v: any) { super[sym] = v; }
};
const plain = (B: any) => class extends B {};
const Base: any = makeBase("a");
const attempt = (f: () => void) => { try { f(); return "ok"; } catch (e: any) { return e.constructor.name; } };
for (const C of [extend(Base), extend(plain(Base)), plain(extend(Base)), extend(plain(plain(Base)))] as any[]) {
  for (const drop of [false, true]) {
    const d = new C(); if (drop) delete d.x;
    d.w = 5; console.log(d._w, Object.keys(d).join());
    console.log(attempt(() => d.setRo(1)), d.ro, Object.keys(d).join());
    d.setPlain(3); console.log(d.plain, Object.keys(d).join());
    d.setSym(4); console.log(d._s, Object.getOwnPropertySymbols(d).length);
  }
}
