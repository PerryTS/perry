import "./classes_early.ts";
export function methods(n: number) {
  class Counter { n: number; constructor(n: number) { this.n = n; } next() { return ++this.n; } get twice() { return this.n * 2; } set twice(v: number) { this.n = v / 2; } }
  return new Counter(n);
}
export function privates(n: number) {
  class Vault { #v: number; constructor(v: number) { this.#v = v; } #peek() { return this.#v; } read() { return this.#peek(); } static has(o: any) { return #v in o; } bump() { this.#v++; return this; } }
  const v = new Vault(n);
  return [v.read(), v.bump().read(), Vault.has(v), Vault.has({}), Object.keys(v).length];
}
export function statics(n: number) {
  class Table { static size = n; static #hidden = n + 1; static list: number[] = []; static { for (let i = 0; i < 3; i++) this.list.push(i * n); } static hidden() { return this.#hidden; } a = Table.size; }
  const t = new Table();
  return [Table.size, Table.hidden(), Table.list, t, Table.name, Table.length];
}
export function expression(n: number) {
  const Shape = class Named { side: number; constructor(side: number) { this.side = side; } area() { return this.side * this.side; } };
  const s = new Shape(n);
  return [s, s.area(), Shape.name, s instanceof Shape];
}
export function derived(n: number) {
  class Base { a: number; constructor(a: number) { this.a = a; } who() { return "base" + this.a; } }
  class Child extends Base { b: number; constructor(a: number) { super(a); this.b = a + 1; } who() { return "child:" + super.who(); } }
  const c = new Child(n);
  return [c, c.who(), c instanceof Base, c instanceof Child, Object.getPrototypeOf(Child) === Base];
}
export function builtin(n: number) {
  class Fail extends Error { code: number; constructor(code: number) { super("fail " + code); this.code = code; this.name = "Fail"; } }
  const f = new Fail(n);
  class List extends Array<number> { sum() { let t = 0; for (const x of this) t += x; return t; } }
  const l = new List(); l.push(n, n + 1);
  return [f.code, f.message, String(f), f instanceof Fail, f instanceof Error, l.length, l.sum(), l instanceof List, Array.isArray(l)];
}
export function plain(n: number) {
  class Cell { a: number; b: string; constructor(a: number) { this.a = a; this.b = "s" + a; } }
  return new Cell(n);
}
export function literal(n: number) { return { a: n, b: "s" + n, inner: { c: [n, n + 1, `t${n}`] } }; }
export function closure(n: number) { let c = n; return { inc: () => ++c, get: function () { return c; } }; }
export function generic(n: number) {
  class Box<T> { v: T; constructor(v: T) { this.v = v; } get() { return this.v; } }
  const a = new Box<number>(n), b = new Box<string>("x" + n);
  return [a, b, a.get(), b.get(), a instanceof Box, b instanceof Box];
}
export class Declared { z: number; constructor(z: number) { this.z = z; } show() { return "z" + this.z; } }
export function makeDeclared(n: number) { return new Declared(n); }
export function computed(k: string, n: number) {
  class Dyn { [k](x: number) { return x + n; } static [k + "S"] = n; [Symbol.iterator]() { return [n, n + 1][Symbol.iterator](); } }
  const d: any = new Dyn();
  return [d[k](1), (Dyn as any)[k + "S"], [...d]];
}
export function wide(n: number) {
  class Wide { constructor(n: number) { for (const k of ["p", "q", "r"]) (this as any)[k] = n; } }
  return new Wide(n);
}
