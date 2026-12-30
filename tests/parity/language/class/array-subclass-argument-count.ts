// `super(...args)` of a class without a constructor passes on the arguments
// that `new` got. Array counts them, also below another such class.
const t = (label: string, f: () => any) => {
  try { console.log(label, String(f())); } catch (e: any) { console.log(label, "THROW", e.name, e.message); }
};
{
  class Q extends Array { a = this.length; }
  class R extends Q { b = this.a; }
  class S extends R {}
  const shape = (o: any) => [o.length, o.a, o.b, Object.keys(o).join("/")].join(" ");
  t("block", () => [shape(new R(3)), shape(new R()), shape(new R(1, 2)), shape(new R("x")), shape(new S(4)), shape(new Q(3))]);
}
const inside = (x: any) => {
  class Q extends Array { a = this.length; }
  class R extends Q { b = this.push(1); }
  const q = new R(x);
  return [q.length, q.a, q.b];
};
t("function", () => [inside(3), inside("x")]);
for (let i = 0; i < 2; i++) {
  class Q extends Array { a = this.length + i; }
  class R extends Q { b = this.push(i); }
  t("loop", () => { const q = new R(3), z = new R(), w = new R(1, 2); return [q.length, q.a, z.length, z.a, w.length, w.a]; });
}
const mix = (X: any) => class extends X { m = this.length; };
t("mixins", () => {
  class R extends mix(mix(Array)) { b = (this as any).length; }
  const q: any = new (R as any)(3), z: any = new R(), w: any = new (R as any)(1, 2);
  return [q.length, q.m, q.b, z.length, w.length, w.join("/")];
});
t("a function that counts", () => {
  function Old(this: any) { this.n = arguments.length; }
  class Q extends (Old as any) {}
  class R extends Q { b = (this as any).n; }
  const make = (K: any, ...a: any[]) => new K(...a).b;
  return [make(R), make(R, 3), make(R, 1, 2, 3)];
});
class G extends Array { a = this.length; }
class H extends G { b = this.a; }
for (const K of [G, H] as any[]) {
  t("a value " + K.name, () => [[], [3], ["x"], [1, 2], [1, 2, 3, 4, 5]].map((a) => { const o = new K(...a); return [o.length, o.a, o.b]; }));
}
t("Reflect.construct", () => { const o: any = Reflect.construct(H, [5]), z: any = Reflect.construct(H, []); return [o.length, o.a, z.length, z.a]; });
