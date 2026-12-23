// The program's Set and Map come from one module, the builtin ones from another.
import { Map, Set } from "./own.ts";
import { realMap, realSet, shared } from "./real.ts";
const kind = (f: () => any) => { try { return String(f()); } catch (e: any) { return e.constructor.name; } };
function useSet(n: string, s: Set, x: number) {
  const o: any[] = [];
  console.log(n, s.has(x), s.add(x + 1) === s, s.has(x + 1), s.size, s.delete(x), s.has(x), s.size);
  s.forEach((y) => { o.push(y); });
  console.log(n, o.join(), kind(() => [...(s as any)].join()), kind(() => s.onlyOwn(3)), kind(() => [...(s as any).values()].join()));
}
function useMap(n: string, m: Map<number, number>, x: number) {
  const o: any[] = [];
  console.log(n, m.has(x), m.get(x), m.set(x + 1, 5) === m, m.get(x + 1), m.size, m.delete(x), m.has(x), m.size);
  m.forEach((v, k) => { o.push(k + "=" + v); });
  console.log(n, o.join(), kind(() => [...(m as any)].join("|")), kind(() => m.onlyOwn(3)), kind(() => [...(m as any).keys()].join()));
}
useSet("own", new Set([1]), 1); useSet("returned", realSet([1]) as any, 1); useSet("shared", shared as any, 7);
useMap("returned map", realMap([[1, 2]]) as any, 1); useMap("own map", new Map<number, number>().set(1, 2), 1);
const r = realSet([1, 2]); console.log(r.has(2), r.add(3).size, r.delete(1), [...r].join()); for (const x of r) console.log(x);
const m = realMap([[1, 2]]); console.log(m.get(1), m.set(3, 4).size, m.has(3), m.delete(1), [...m].join("|"));
class Holder {
  s: Set; m = new Map<number, number>();
  constructor(s: Set) { this.s = s; }
  go(x: number) { return [this.s.has(x), this.s.add(x).has(x), this.s.size, this.m.set(1, x).get(1), this.m.size].join(); }
}
console.log(new Holder(new Set([1])).go(2), new Holder(realSet([1]) as any).go(2));
