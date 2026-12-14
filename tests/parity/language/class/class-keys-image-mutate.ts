// R-SEED-IMAGE write audit under a scheduled moving GC: shapes whose key lists
// are image constants (class fields, literals) are extended with run-time keys
// (heap strings, Symbols, accessors), have keys deleted and attributes
// redefined, in an allocating loop; every object is read back afterwards. The
// image list cells must stay untouched, so a fresh object of the seeded shape
// still reports the seeded keys and order.
class Pair { left = 0; right = ""; }
const lit3 = (i: number) => ({ alpha: i, beta: "b" + i, gamma: [i] });
const keysOf = (o: any) => Object.keys(o).join(",");
const symsOf = (o: any) => Object.getOwnPropertySymbols(o).map((s) => String(s.description)).join(",");
const descOf = (o: any) =>
  Reflect.ownKeys(o).map((k) => {
    const d = Object.getOwnPropertyDescriptor(o, k)!;
    return String(typeof k === "symbol" ? k.description : k) + ":" + (d.writable ? "w" : "") + (d.enumerable ? "e" : "") + (d.configurable ? "c" : "") + (d.get ? "g" : "");
  }).join(" ");
const sym = Symbol("tag");
const sym2 = Symbol("tag2");
let keep: any = null;
const objs: any[] = [];
for (let i = 0; i < 300000; i++) {
  keep = { v: i, next: i % 64 === 0 ? null : keep, s: "s" + i };
  if (i % 30000 === 10) {
    const rk = "rt" + i + "x" + (i * 7);
    const p: any = new Pair();
    p.left = i; p.right = "r" + i;
    p[rk] = i; p[sym] = "sym" + i; p["k" + (i % 3)] = [i];
    Object.defineProperty(p, "acc" + i, { get() { return i; }, enumerable: true, configurable: true });
    const l: any = lit3(i);
    l[sym2] = i; l["extra" + i] = "e" + i;
    delete l.beta;
    Object.defineProperty(l, "alpha", { writable: false, enumerable: false });
    const q: any = lit3(i + 1);
    Object.freeze(q);
    objs.push(p, l, q);
  }
}
const out: string[] = [];
for (const o of objs) out.push([keysOf(o), symsOf(o), descOf(o), JSON.stringify(o)].join(" | "));
// A fresh object of each seeded shape still has exactly the seeded keys.
out.push(keysOf(new Pair()), descOf(new Pair()), keysOf(lit3(0)), descOf(lit3(0)), symsOf(new Pair()));
out.push(String(Object.isFrozen(objs[2])), String((objs[1] as any).alpha), String(keep.v));
for (const l of out) console.log(l);
