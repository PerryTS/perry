// A built-in object whose prototype is set to null has no inherited member
// left: a read of one is undefined (ECMA-262 10.1.8.1 OrdinaryGet step 2).
function report(label: string, v: any) {
  console.log(label, typeof v, v === undefined, v ? "truthy" : "falsy");
}
{
  const c: any = [1, 2];
  Object.setPrototypeOf(c, null);
  console.log(typeof c.map, typeof c.push, typeof c.length, typeof c.toString);
  const m = c.map, p = c.push;
  report("array map", m);
  report("array push", p);
  const r = c.map?.((x: number) => x);
  console.log(r === undefined ? "skipped" : "called", c.at?.(0) ?? "no at");
}
{
  const c: any = [1, 2];
  c.__proto__ = null;
  const m = c.map;
  report("dunder", m);
}
{
  const c: any = [1, 2];
  Reflect.setPrototypeOf(c, null);
  const m = c.map;
  report("reflect", m);
}
{
  const c: any = [1, 2];
  if (Date.now() > 0) Object.setPrototypeOf(c, null);
  const m = c.map;
  report("maybe", m);
  if (m) console.log("has map"); else console.log("no map");
}
{
  const o: any = { __proto__: null, x: 1 };
  const t = o.toString;
  report("literal", t);
  console.log(o.x);
}
{
  function fn() { return 7; }
  Object.setPrototypeOf(fn, null);
  const c = (fn as any).call;
  report("function call", c);
  console.log(fn());
}
{
  class K { static s = 1; }
  Object.setPrototypeOf(K, null);
  const c = (K as any).call;
  report("class call", c);
  console.log(K.s);
}
{
  const b: any = function () { return 1; }.bind(null);
  Object.setPrototypeOf(b, null);
  const c = b.call;
  report("bound call", c);
  console.log(b());
}
{
  const m: any = new Map([[1, 2]]);
  Object.setPrototypeOf(m, null);
  const g = m.get;
  report("map get", g);
  console.log(Map.prototype.get.call(m, 1));
}
{
  const re: any = /a/;
  Object.setPrototypeOf(re, null);
  const e = re.exec;
  report("regexp exec", e);
}
// The read comes first, the null later.
{
  const c: any = [1, 2];
  const read = (x: any) => { const m = x.map; return m; };
  report("before", read(c));
  Object.setPrototypeOf(c, null);
  report("after", read(c));
}
// Null and back.
{
  const c: any = [1, 2];
  Object.setPrototypeOf(c, null);
  const m1 = c.map;
  Object.setPrototypeOf(c, Array.prototype);
  const m2 = c.map;
  report("at null", m1);
  report("back", m2);
  console.log(c.map((x: number) => x * 2).join());
}
// A re-link to an object keeps what that object's chain holds.
{
  const c: any = [1, 2];
  Object.setPrototypeOf(c, {});
  const m = c.map, t = c.toString;
  report("relink map", m);
  report("relink toString", t);
  const d: any = [1, 2];
  Object.setPrototypeOf(d, Object.create(null));
  const u = d.toString;
  report("relink to a null-prototype object", u);
}
// The null further up: every link is asked, to the end of the chain.
{
  const a: any = { p: 1 }, b: any = { q: 2 };
  const c: any = [1, 2];
  Object.setPrototypeOf(a, b);
  Object.setPrototypeOf(c, a);
  const t1 = c.toString;
  Object.setPrototypeOf(b, null);
  const t2 = c.toString;
  report("three links", t1);
  report("three links cut", t2);
  console.log(c.p, c.q);
}
{
  class C { x = 1; }
  const o: any = new C();
  const t1 = o.toString;
  Object.setPrototypeOf(C.prototype, null);
  const t2 = o.toString;
  report("class prototype", t1);
  report("class prototype cut", t2);
  console.log(o.x);
}
{
  const c: any = [1, 2];
  Object.setPrototypeOf(c, new Proxy(Object.create(null), {}));
  const t = c.toString;
  report("proxy of a null-prototype object", t);
  const d: any = [1, 2];
  Object.setPrototypeOf(d, new Proxy({}, {}));
  const u = d.toString, m = d.map;
  report("proxy of an object", u);
  report("proxy of an object, map", m);
}
for (const cut of [true, false]) {
  const c: any = [1, 2];
  Object.setPrototypeOf(c, cut ? Object.create(null) : {});
  const t = c.toString;
  report("two paths " + cut, t);
}
{
  const c: any = [1, 2];
  Object.setPrototypeOf(c, { __proto__: null, toString() { return "own"; } } as any);
  const t = c.toString;
  report("held by a link", t);
  console.log(c.toString());
}
