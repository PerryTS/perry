// A module that declares its own Set, Map and Date beside the builtin ones.
class Set<T> {
  items: T[] = [];
  constructor(xs: T[] = []) { for (const x of xs) this.add(x); }
  add(x: T) { if (!this.items.includes(x)) this.items.push(x); return this; }
  has(x: T) { return this.items.includes(x); }
  delete(x: T) { const i = this.items.indexOf(x); if (i >= 0) this.items.splice(i, 1); return "own" + i; }
  forEach(f: (x: T) => void) { for (const x of this.items) f(x); }
  get size() { return this.items.length + 1000; }
  onlyOwn(x: number) { return "onlyOwn" + x; }
}
class Map {
  k: any[] = []; v: any[] = [];
  get(x: any) { return "own:" + this.v[this.k.indexOf(x)]; }
  set(x: any, y: any) { this.k.push(x); this.v.push(y); return this; }
  has(x: any) { return this.k.includes(x); }
  delete(x: any) { return "own" + this.k.indexOf(x); }
  forEach(f: any) { this.v.forEach((y, i) => f(y, this.k[i])); }
  get size() { return this.k.length + 1000; }
  onlyOwn(x: any) { return "onlyOwn" + x; }
}
class Date { tag = 7; getTime() { return "own" + this.tag; } toISOString() { return "owniso"; } setHours(x: number) { return "ownhours" + x; } }
const kind = (f: () => any) => { try { return String(f()); } catch (e: any) { return e.constructor.name; } };

// The builtin made through globalThis, and through structuredClone.
const s = new globalThis.Set([1]);
console.log(s.has(1), s.has(2), s.add(2) === s, s.has(2), s.size, s.delete(1), s.has(1), s.size);
let n = 0; s.add(5); s.forEach((x) => { n += x; }); for (const x of s) n += x * 10; console.log(n, [...s].join(), [...s.values()].join());
const m = structuredClone(new globalThis.Map([[1, 2], [3, 4]]));
console.log(m.get(1), m.get(9), m.set(5, 6) === m, m.get(5), m.has(5), m.size, m.delete(1), m.has(1), m.size);
n = 0; m.forEach((v, k) => { n += v * 10 + k; }); for (const [k, v] of m) n += k * v; console.log(n, [...m.keys()].join(), [...m].join("|"));
const own = new Set([1]); console.log(own.has(1), own.add(3) === own, own.delete(1), own.size, own.onlyOwn(4)); own.forEach((x) => console.log(x));
const om = new Map().set(1, 2); console.log(om.get(1), om.has(1), om.size, om.delete(1), om.onlyOwn(4)); om.forEach((v: any, k: any) => console.log(v, k));
console.log(kind(() => (s as any).onlyOwn(1)), kind(() => (own as any).values()), kind(() => (m as any).onlyOwn(1)), kind(() => (om as any).entries()));

// Both kinds through one parameter, one variable and one field, in both orders.
function useSet(n: string, s: Set<number>, x: number) {
  const o: any[] = [];
  console.log(n, s.has(x), s.add(x + 1) === s, s.has(x + 1), s.size, s.delete(x), s.has(x), s.size);
  s.forEach((y) => { o.push(y); });
  console.log(n, o.join(), kind(() => [...(s as any)].join()), kind(() => s.onlyOwn(3)), kind(() => [...(s as any).values()].join()));
}
function useMap(n: string, m: Map, x: number) {
  const o: any[] = [];
  console.log(n, m.has(x), m.get(x), m.set(x + 1, 5) === m, m.get(x + 1), m.size, m.delete(x), m.has(x), m.size);
  m.forEach((v: any, k: any) => { o.push(k + "=" + v); });
  console.log(n, o.join(), kind(() => [...(m as any)].join("|")), kind(() => m.onlyOwn(3)));
}
useSet("own", new Set([1]), 1); useSet("real", new globalThis.Set([1]) as any, 1); useSet("own again", new Set([1]), 1);
useMap("real map", new globalThis.Map([[1, 2]]) as any, 1); useMap("own map", new Map().set(1, 2), 1); useMap("real map again", new globalThis.Map([[1, 2]]) as any, 1);
let v: any = new globalThis.Set([1, 2]); console.log(v.has(2), v.size, v.delete(2)); v = new Set([1, 2]); console.log(v.has(2), v.size, v.delete(2));
let w: Set<number> = new Set([1]); console.log(w.has(1), w.add(2).size); w = new globalThis.Set([1]) as any; console.log(w.has(1), w.add(2).size, w.delete(1)); w.forEach((x) => console.log(x));
for (const e of [new Set([3]), new globalThis.Set([3]), new Set([4])] as Set<number>[]) console.log(e.has(3), e.add(6).size, e.delete(3));
class Box { s: Set<number>; constructor(s: Set<number>) { this.s = s; } go(x: number) { return [this.s.has(x), this.s.add(x).has(x), this.s.size].join(); } }
console.log(new Box(new globalThis.Set([1]) as any).go(2), new Box(new Set([1])).go(2));

// A call straight on the `new` of a program class Date is that class's method.
const d = new globalThis.Date(5); console.log(d.getTime(), d.toISOString(), new globalThis.Date(6).getTime());
console.log(new Date().getTime(), new Date().toISOString(), new Date().setHours(3)); const od = new Date(); console.log(od.getTime(), od.setHours(4));
function time(x: Date) { return x.getTime(); } console.log(time(od), time(d as any), time(new Date()), kind(() => (new Date() as any).getFullYear()));
export {};
