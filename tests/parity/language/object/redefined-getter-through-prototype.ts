// A getter redefined as data after a delete is read by value through a prototype.
const show = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, e.name + ": " + e.message); } };
function build() { const o: any = { a: 1, b: 2, get g() { return 3; } }; delete o.a; return o; }
{
  const o = build();
  Object.defineProperty(o, "g", { value: 7, writable: true, enumerable: true, configurable: true });
  const c: any = Object.create(o);
  show("create", () => [o.g, c.g, "g" in c, c["g" + ""], Reflect.get(c, "g")]);
  c.g = 9; show("set", () => [c.g, o.g, Object.keys(c)]);
}
{
  const o = build();
  const c: any = Object.create(o);
  show("before", () => c.g);
  Object.defineProperty(o, "g", { value: 8 });
  show("after", () => [o.g, c.g]);
  show("desc", () => Object.getOwnPropertyDescriptor(o, "g"));
  show("store", () => { c.g = 1; return c.g; });
}
{
  class A { x() { return 1; } y() { return 2; } get g() { return 3; } }
  const p: any = A.prototype; const i: any = new A();
  show("class before", () => i.g);
  delete p.x;
  Object.defineProperty(p, "g", { value: 7, writable: true, configurable: true });
  show("class", () => [p.g, i.g, i["g" + ""], (new A() as any).g, i.y(), i.x]);
  class B extends A {}
  show("sub", () => (new B() as any).g);
}
{
  function F(this: any) {} const p: any = (F as any).prototype; p.z = 1;
  Object.defineProperty(p, "g", { get() { return 3; }, configurable: true }); const i = new (F as any)();
  delete p.z; Object.defineProperty(p, "g", { value: 5 });
  show("function", () => [i.g, p.g]);
}
{
  const o = build();
  Object.defineProperty(o, "g", { value: 7 }); delete o.b;
  show("json", () => [JSON.stringify(o), { ...o }, Object.entries(o)]);
}
