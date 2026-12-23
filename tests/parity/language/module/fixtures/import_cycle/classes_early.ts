import * as L from "./classes_late.ts";
export const kept: any[] = [];
export function look(tag: string, o: any) {
  const p = Object.getPrototypeOf(o);
  console.log(tag, JSON.stringify(o), Object.keys(o).join(), "a" in o, Object.getOwnPropertyNames(p).join(), o.constructor.name, o.toString());
  console.log(o);
}
export function round(tag: string) {
  for (let i = 1; i < 4; i++) {
    const c = L.methods(i);
    c.next(); c.twice = c.twice + 4;
    console.log(tag, "methods", c.n, c.next(), c.twice, JSON.stringify(c), Object.keys(c).join(), "next" in c);
    console.log(tag, "privates", JSON.stringify(L.privates(i)));
    console.log(tag, "statics", JSON.stringify(L.statics(i)));
    console.log(tag, "expression", JSON.stringify(L.expression(i)));
    console.log(tag, "derived", JSON.stringify(L.derived(i)));
    console.log(tag, "builtin", JSON.stringify(L.builtin(i)));
    const p: any = L.plain(i);
    look(tag + " plain", p);
    const key = i > 5 ? "zz" : "b";
    console.log(tag, "read", p.a, p.b, p[key], { ...p }, Object.entries(p).join("|"));
    p.extra = i; delete p.a; look(tag + " grown", p);
    look(tag + " literal", L.literal(i));
    const f = L.closure(i); f.inc();
    console.log(tag, "closure", f.inc(), f.get(), Object.keys(f).join());
    console.log(tag, "generic", JSON.stringify(L.generic(i)));
    console.log(tag, "computed", JSON.stringify(L.computed("m" + i, i)));
    look(tag + " wide", L.wide(i));
    try { const d = L.makeDeclared(i); console.log(tag, "declared", JSON.stringify(d), d.show()); } catch (e: any) { console.log(tag, "declared", e.name, e.message); }
    kept.push(c, p, L.plain(i * 10), L.derived(i)[0]);
  }
}
round("before");
