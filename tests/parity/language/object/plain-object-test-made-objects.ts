class C { q: any; constructor(q: any) { this.q = q; } }
function walk(o: any): string { let s = ""; if (o && Object.getPrototypeOf(o) === Object.prototype) { for (const k in o) s += k + "=" + typeof o[k] + ":" + String(o.q) + ";"; } return s; }
// objects other operations make
const mk = (p: any, q: any) => { const r = Object.create(p); r.q = q; return r; };
const all: any[] = [mk(Object.prototype, 1), mk(null, 2), mk(C.prototype, 3), mk({ z: 1 }, 4), JSON.parse('{"q":5}'),
  structuredClone(new C(6)), { ...new C(7) }, Object.assign({}, new C(8)), Object.fromEntries([["q", 9]]),
  { __proto__: Object.prototype, q: 10 }, { __proto__: C.prototype, q: 11 }, new Object(), Object(new C(12)),
  (function (..._: any[]) { return arguments; })(13), "abc".match(/(?<q>b)/)!.groups, new Map([[1, 2]]), new Date(0), /a/, new Error("e"), Promise.resolve(1)];
console.log(all.map(walk).join("|"));
