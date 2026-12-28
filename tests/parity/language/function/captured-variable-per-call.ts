// A captured variable belongs to one call of the function that declares it
// (ECMA-262 10.2.1.1 step 7, 9.1.2.4): the closures of one call share it, the
// closures of another call have their own.
class P { k = "p"; n = 1; }
class Q { n = 2; k = "q"; extra = true; }

function box(): any { let c: any; return (v?: any) => { if (v !== undefined) c = v; return c; }; }
const arrow = (): any => { let c: any = null; return (v?: any) => { if (v !== undefined) c = v; return c; }; };
for (const mk of [box, arrow]) {
  const a = mk(), b = mk(), e = mk();
  a("x"); b(new Q());
  console.log("A_" + a(), "B_" + b().k, b().n, String(e()));
  a(new P()); console.log(a().k, a().n, b().k);
}
{ const a = box(), b = box(); a("x"); b(new Q()); console.log("k_" + a(), b().k, typeof a(), typeof b()); }
{ const a = arrow(), b = arrow(); a(7); console.log(a() + 1, b()); b("s"); console.log(a() + 1, b() + 1); }

function prop(): any {
  let min: any, max: any;
  const f: any = (...p: any[]) => (max !== undefined && p.length > max ? p.slice(0, max) : min !== undefined && p.length < min ? "few" : p);
  f.set = (...p: any[]) => { if (p.length === 1) min = max = p[0]; else [min, max] = p; return f; };
  return f;
}
const free = prop(), one = prop().set(1), pair = prop().set(1, 2);
console.log(free(1, 2, 3).length, one(1, 2, 3).length, pair(1, 2, 3).length, one(), free().length);

let saved: any; const reg: any = {}; const list: any[] = [];
function leak(): any { let c: any; const w = (v: any) => { c = v; }; saved = w; reg.w = w; list.push(w); return () => c; }
const l1 = leak(); saved(new P()); console.log(l1().k);
const l2 = leak(); reg.w(new Q()); console.log(l1().k, l2().k);
list[0]("first"); console.log(l1(), l2().k);

function nest(): any { let c: any; return () => { let d: any; return (v?: any) => { if (v !== undefined) { d = c; c = v; } return [c, d]; }; }; }
const n1 = nest(), n2 = nest(), x = n1(), y = n1(), z = n2();
x("x1"); y("y1"); console.log(x().join(), y().join(), z().length, z()[0]);

function pairOf(): any { let c: any; return { get: () => c, set: (v: any) => { c = v; } }; }
const p1 = pairOf(), p2 = pairOf(); p1.set("one"); p2.set(new Q()); console.log("g_" + p1.get(), p2.get().k);

function gen(): any { let c: any; const f: any = () => c; f.g = function* (v: any) { yield 1; c = v; }; return f; }
const g1 = gen(), g2 = gen(); for (const _ of g1.g("g1")) ; for (const _ of g2.g(new P())) ; console.log(g1() + "!", g2().k);

function cls(): any { let c: any; const f: any = () => c; f.W = class { set(v: any) { c = v; } }; return f; }
const c1 = cls(), c2 = cls(); new c1.W().set("c1"); new c2.W().set(new Q()); console.log(c1() + "!", c2().k);

function rec(n: number, up?: any): any { let c: any; const f = (v?: any) => { if (v !== undefined) c = v; return c; }; if (up) up("from" + n); if (n > 0) rec(n - 1, f); return f; }
console.log(rec(2)(), String(rec(0)()));

function loop(): any { const fs: any[] = []; var s: any; for (let i = 0; i < 2; i++) { let c: any; fs.push((v?: any) => { if (v !== undefined) { c = v; s = v; } return [c, s]; }); } return (k: number) => fs[k]; }
const w1 = loop(), w2 = loop(); w1(0)("a"); w1(1)("b"); console.log(w1(0)().join(), w1(1)().join(), w2(0)().length, String(w2(0)()[1]));

const many = [1, 2, 3].map(() => box()); many[0]("m0"); many[1](new P()); console.log(many[0](), many[1]().k, String(many[2]()));
async function am(): Promise<any> { let c: any; return async (v?: any) => { await 0; if (v !== undefined) c = v; return c; }; }
(async () => { const a = await am(), b = await am(); await a("async"); await b(new Q()); console.log(await a(), (await b()).k); })();
async function* agen(x: any): any { let c: any; await null; yield x; await 1; c = x; yield c; }
async function* cnt(): any { let i = 0; while (i < 3) { await null; yield i++; } }
setTimeout(async () => {
  for await (const m of agen(new P())) console.log(m.k + 1);
  for await (const m of agen(new Q())) console.log(m.k + 1);
  for await (const m of cnt()) console.log(m + 1);
  const it = agen("z"); console.log((await it.next()).value + "!", (await it.next()).value + "?", (await it.next()).done);
}, 20);
