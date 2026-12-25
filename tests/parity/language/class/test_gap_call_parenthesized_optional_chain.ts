// `(o?.m)(x)` (ECMA-262 13.2.9.2, 13.3.6.2): the parentheses end the chain, not the reference, so the call has
// `this` = the object. A chain that stopped gives undefined, whose call throws after the arguments ran.
const log: any[] = [];
const k: any = "m";
const o: any = {
  n: 7,
  m(...v: any[]) { return this ? this.n + ":" + v : "no this"; },
  t(s: any, ...v: any[]) { return this ? this.n + ":" + s.join("|") + s.raw.length + v : "no this"; },
  a: { n: 8, m(...v: any[]) { return this ? this.n + ":" + v : "no this"; } },
  get g() { log.push("get"); return this.m; },
};
const nu: any = null, un: any = undefined;
function name(f: any): any { try { return f(); } catch (e: any) { return e.name; } }
function calls(o: any): any[] {
  return [
    () => (o?.m)(1), () => (o?.m)?.(1), () => (o?.a.m)(1), () => (o?.a?.m)(1), () => (o?.[k])(1), () => (o?.a[k])(1), () => (o?.a?.[k])?.(1),
    () => ((o?.m))(1), () => (o?.m as any)(1), () => (o?.m)!(1), () => ((o?.a.m) as any)?.(1), () => (o?.m)(...[1, 2], 3), () => (o?.t)`a${1}b`,
    () => (o?.g)(1), () => (o?.nope)(1), () => (o?.nope)?.(1), () => (0, o?.m)(1), () => (o?.m).call({ n: 9 }, 1), () => (o?.m).n,
  ];
}
for (const v of [o, null, undefined]) console.log(calls(v).map((f) => String(name(f))).join(" "));
console.log(log.join(), name(() => (nu?.m)(log.push("argument"))), name(() => (un?.a.m)`x${log.push("part")}`), log.join());
let n = 0;
const next = () => (n++, o);
console.log((next()?.m)(1), n, (next()?.a.m)(1), n, (next()?.[(n++, "m")])(1), n, (next()?.a?.m)?.(1), n);
async function later(): Promise<any> { return (o?.m)(await 3) + (await (o?.a.m)(await 4)); }
function* steps(): any { return (o?.m)(yield 1); }
const it = steps(); it.next();
console.log(await later(), it.next(9).value);
class K {
  #n = 3;
  #p(...v: any[]) { return "p" + v + this.#n; }
  #f: any = function (this: any, v: any) { return v + (this instanceof K); };
  o: any;
  a(z: any): any { return [name(() => (z?.#p)(1)), name(() => (z?.#f)(2)), name(() => (z?.#p)?.(4)), name(() => (z?.#p)`x${5}`), name(() => (z?.#p)(...[6, 7])), name(() => (z?.o.#p)(8)), name(() => (z?.o?.#f)(9))].join(); }
}
const x: any = new K(); x.o = new K();
console.log(x.a(x)); console.log(x.a(null)); console.log(x.a({ o: 1 }));
const map: any = new Map([[1, 2]]), text: string = "abc", list: number[] = [1, 2];
console.log((map?.get)(1), (text?.indexOf)("b"), (list?.push)(3), list.length, (list?.map)((v: any) => v + 1).join(), (JSON?.stringify)({ a: 1 }));
export {};
