// A property name with an unpaired surrogate on an ordinary object: it is a
// name like any other. Its attributes, its accessors and the operations that
// look an attribute up by name lost it.
const names: Record<string, string> = { tail: "k\uD800", lone: "\uDC00", long: "a long property name \uD800 end", pair: "\uD83D\uDE00", plain: "plain" };
class Point { x = 1; }
const makers: Record<string, () => any> = {
  literal: () => ({ z: 0 }), empty: () => ({}), nullProto: () => Object.create(null), instance: () => new Point(),
  many: () => { const o: any = {}; for (let i = 0; i < 40; i++) o["f" + i] = i; return o; },
  parsed: () => JSON.parse('{"z":0}'),
};
const q = (v: any) => JSON.stringify(v) ?? String(v);
const attempt = (f: () => any) => { try { return q(f()); } catch (e: any) { return "throws " + e.name; } };
for (const m in makers) for (const n in names) {
  const k = names[n], make = makers[m];
  const line = (what: string, f: (o: any) => any) => console.log(m, n, what, attempt(() => f(make())));
  const only = (o: any) => Object.entries(o).filter((e) => e[0] === k);
  line("set", (o) => { o[k] = 1; return [o[k], k in o, Object.hasOwn(o, k), only(o), Object.keys(o).includes(k)]; });
  line("descriptor", (o) => { o[k] = 1; return [Object.getOwnPropertyDescriptor(o, k), o.propertyIsEnumerable ? o.propertyIsEnumerable(k) : 0]; });
  line("descriptors", (o) => { o[k] = 1; return (Object.getOwnPropertyDescriptors(o) as any)[k]; });
  line("assign", (o) => { o[k] = 1; const t: any = Object.assign({}, o); return [t[k], only(t), only({ ...o })]; });
  line("rest", (o) => { o[k] = 1; const { z, ...r } = o; return only(r); });
  line("computed rest", (o) => { o[k] = 1; const { [k]: v, ...r } = o; return [v, only(r)]; });
  line("define", (o) => { Object.defineProperty(o, k, { value: 2 }); return [o[k], Object.getOwnPropertyDescriptor(o, k), only(o), Object.keys(o).includes(k), only(Object.assign({}, o)), only({ ...o })]; });
  line("read-only", (o) => { Object.defineProperty(o, k, { value: 2, configurable: true }); try { o[k] = 3; } catch (e: any) { return [e.name, o[k]]; } return o[k]; });
  line("redefine", (o) => { Object.defineProperty(o, k, { value: 2 }); Object.defineProperty(o, k, { value: 3 }); return o[k]; });
  line("fixed delete", (o) => { Object.defineProperty(o, k, { value: 2 }); return [Reflect.deleteProperty(o, k), o[k]]; });
  line("getter", (o) => { let sum = 0; Object.defineProperty(o, k, { get() { return this === o ? "G" : "?"; }, set(v) { sum += v; }, enumerable: true, configurable: true }); o[k] = 5; return [o[k], sum, only(o), only({ ...o }), typeof Object.getOwnPropertyDescriptor(o, k)!.get, Reflect.get(o, k)]; });
  line("getter only", (o) => { Object.defineProperty(o, k, { get: () => 1, configurable: true }); try { o[k] = 5; } catch (e: any) { return [e.name, o[k], only(o)]; } return o[k]; });
  line("names", (o) => { Object.defineProperty(o, k, { get: () => 1, enumerable: true }); return Reflect.ownKeys(o).filter((x) => !/^(x|z|f\d+)$/.test(String(x))); });
  line("json hidden", (o) => { Object.defineProperty(o, k, { value: 1 }); return JSON.stringify(o).includes(JSON.stringify(k)); });
  line("to data", (o) => { Object.defineProperty(o, k, { get: () => 1, configurable: true }); Object.defineProperty(o, k, { value: 4 }); return Object.getOwnPropertyDescriptor(o, k); });
  line("inherited", (o) => { const p: any = {}; Object.defineProperty(p, k, { get() { return this.own; } }); const c = Object.create(p); c.own = 7; return [c[k], Object.hasOwn(c, k), k in c]; });
  line("json", (o) => { Object.defineProperty(o, k, { get: () => 1, enumerable: true }); return JSON.parse(JSON.stringify(o))[k]; });
  line("frozen", (o) => { o[k] = 1; Object.freeze(o); try { o[k] = 2; } catch (e: any) { return [e.name, o[k], Object.isFrozen(o), Object.getOwnPropertyDescriptor(o, k)]; } return o[k]; });
  line("sealed", (o) => { o[k] = 1; Object.seal(o); o[k] = 2; return [o[k], Object.isSealed(o), Object.isFrozen(o), Reflect.deleteProperty(o, k)]; });
  line("delete", (o) => { o[k] = 1; const r = delete o[k]; return [r, k in o, only(o)]; });
  line("delete getter", (o) => { Object.defineProperty(o, k, { get: () => 1, configurable: true }); const r = delete o[k]; return [r, k in o, o[k] ?? null]; });
  line("literal getter", () => { const l: any = { get [k]() { return 1; }, a: 2 }; return [l[k], only(l), Reflect.ownKeys(l).length]; });
  line("literal pair", () => { let sum = 0; const l: any = { get [k]() { return sum; }, set [k](v: number) { sum += v; } }; l[k] = 4; return [l[k], typeof Object.getOwnPropertyDescriptor(l, k)!.set]; });
  line("reflect", (o) => [Reflect.set(o, k, 5), Reflect.get(o, k), Reflect.has(o, k), Reflect.ownKeys(o).includes(k), Reflect.defineProperty(o, k, { value: 6, writable: false }), Reflect.set(o, k, 7), Reflect.getOwnPropertyDescriptor(o, k)]);
}

// A name made at run time, defined on two objects and on a third as a constant.
const made = "s" + String.fromCharCode(0xd800);
const first: any = {}, second: any = {}, third: any = {};
Object.defineProperty(first, made, { get: () => 1, enumerable: true });
Object.defineProperty(second, made, { get: () => 2, enumerable: true });
Object.defineProperty(third, "s\uD800", { get: () => 3, enumerable: true });
for (const o of [first, second, third]) console.log(q(Reflect.ownKeys(o)), o[made], o["s\uD800"], made in o, "s\uFFFD\uFFFD\uFFFD" in o);
