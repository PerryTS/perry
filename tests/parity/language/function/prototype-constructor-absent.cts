// A generator's prototype object has no own `constructor` (ECMA-262 27.3.4.3,
// 27.4.4.3); arrows, async functions and methods have no `prototype`.
function* G(n: any) { yield n; }
async function* AG(n: any) { yield n; }
for (const g of [G, AG] as any[]) {
  console.log(Object.getOwnPropertyNames(g.prototype).length, g.prototype.constructor === g, typeof g.prototype.constructor);
}
const arrow: any = (n: any) => n;
const asyncArrow: any = async (n: any) => n;
async function af(n: any) { return n; }
const o: any = { m(n: any) { return n; } };
class C { m(n: any) { return n; } static s(n: any) { return n; } }
function P(n: any) {}
for (const f of [arrow, asyncArrow, af, o.m, (C.prototype as any).m, C.s, P.bind(null)] as any[]) {
  console.log(f.name, f.prototype, 'prototype' in f);
  try { new f.prototype.constructor(1); } catch (e: any) { console.log(e.name); }
}
console.log(C.prototype.constructor === C, new (C as any).prototype.constructor().m(4) + 1);
