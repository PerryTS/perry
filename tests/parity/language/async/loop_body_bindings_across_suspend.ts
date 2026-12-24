// A binding of a loop body is a new one in every iteration, also when a closure
// or a class captures it and the body suspends. Each case keeps the closures of
// all iterations, runs the first one after a suspension of a later iteration,
// and prints what every iteration sees.
const tick = () => new Promise<void>((r) => setTimeout(r, 0));
const show = (name: string, v: unknown) => console.log(name, JSON.stringify(v));
type F = () => unknown;

async function forOfPush() {
  const fns: F[] = [], after: string[] = [];
  for (const a of [1, 2, 3]) { const log: string[] = []; fns.push(() => log.push("l" + a)); await tick(); fns[0](); after.push(log.join()); fns.push(() => log); }
  return [after, fns.filter((_, i) => i % 2).map((f) => f())];
}
async function forIn() {
  const fns: F[] = [], after: string[] = [];
  for (const k in { a: 1, b: 2, c: 3 }) { const log: string[] = []; fns.push(() => log.push(k)); await tick(); fns[0](); after.push(log.join()); }
  return after;
}
async function forLet() {
  const fns: F[] = [], after: unknown[] = [];
  for (let i = 0; i < 3; i++) { let s = new Set<number>(); fns.push(() => s.add(i)); await tick(); fns[0](); after.push([...s]); }
  return after;
}
async function whileLoop() {
  const fns: F[] = [], after: unknown[] = []; let n = 0;
  while (n < 3) { const q = [n, n + 1]; const m = n; fns.push(() => q.pop()); await tick(); fns[0](); after.push([m, q.length]); n++; }
  return after;
}
async function doWhile() {
  const fns: F[] = [], after: unknown[] = []; let n = 0;
  do { const q = [n, n + 1]; fns.push(() => q.shift()); await tick(); fns[0](); after.push(q.length); n++; } while (n < 3);
  return after;
}
async function others() {
  const fns: F[] = [], after: unknown[] = [];
  for (const a of [1, 2, 3]) {
    const u: number[] = [], sp = [1, 2, 3, 4], cw = [1, 2, 3, 4], ps: number[] = [], so = [3, 1, 2], fl = [0, 0];
    fns.push(() => { u.unshift(a); sp.splice(0, 1); cw.copyWithin(0, 2); ps.push(...[a, a]); so.sort(); so.reverse(); fl.fill(a); });
    await tick(); fns[0]();
    after.push([u, sp, cw, ps, so, fl].map((x) => x.slice()));
  }
  return after;
}
async function reassigned() {
  const fns: F[] = [], after: unknown[] = [];
  for (const a of [1, 2, 3]) { let log = ["x"]; fns.push(() => { log.push("l" + a); log = log.concat("c"); return log.length; }); await tick(); fns[0](); after.push(log.join()); log.push("z"); fns.push(() => { log.pop(); return log.join(); }); }
  return [after, fns.map((f) => f())];
}
async function destructured() {
  const fns: F[] = [], after: unknown[] = [];
  for (const { a, l } of [{ a: 1, l: [1] }, { a: 2, l: [2] }]) { const [p, ...rest] = [a, a, a]; const { q = [a] } = {} as any; fns.push(() => { l.push(a); rest.push(p); q.push(p); }); await tick(); fns[0](); after.push([l.slice(), rest.slice(), q.slice()]); }
  return after;
}
async function map() {
  const fns: F[] = [], after: unknown[] = [];
  for (const a of [1, 2, 3]) { const m = new Map<string, number>(); const o: any = {}; const arr: number[] = []; fns.push(() => { m.set("k" + a, a); o["k" + a] = a; arr[arr.length] = a; arr.length = arr.length; delete o.zz; }); await tick(); fns[0](); after.push([[...m], { ...o }, arr.slice()]); }
  return after;
}
async function classDecl() {
  const out: any[] = [], after: unknown[] = [];
  for (const a of [1, 2, 3]) { const log: number[] = []; let n = 0; class C { hit() { log.push(a); n += a; return log.length; } static s() { return n; } } out.push(C); await tick(); new out[0]().hit(); after.push([log.slice(), n, C.s(), out[0].s()]); }
  return after;
}
async function classExpr() {
  const out: any[] = [], after: unknown[] = [];
  for (const a of [1, 2, 3]) { const log: number[] = []; const C = class { hit() { log.push(a); } get g() { return log.length; } }; const c = new C(); out.push(c); await tick(); out[0].hit(); after.push([log.slice(), c.g, out[0].g]); }
  return after;
}
async function fnDecl() {
  const out: any[] = [], after: unknown[] = [];
  for (const a of [1, 2, 3]) { out.push(add); const log: number[] = []; let n = 0; function add() { log.push(a); n++; return n; } await tick(); out[0](); after.push([log.slice(), n]); }
  return after;
}
async function objMethods() {
  const out: any[] = [], after: unknown[] = [];
  for (const a of [1, 2, 3]) { const log: number[] = []; let v = a; out.push({ add() { log.push(a); }, get v() { return v; }, set v(x) { v = x; } }); await tick(); out[0].add(); out[0].v += 10; after.push([log.slice(), v]); }
  return [after, out.map((o) => o.v)];
}
async function labels() {
  const fns: F[] = [], after: unknown[] = [];
  outer: for (const a of [1, 2, 3]) { const lo: string[] = []; for (const b of [1, 2, 3]) { const li: string[] = []; fns.push(() => { lo.push("o" + a + b); li.push("i" + a + b); }); await tick(); fns[0](); after.push([a, b, lo.join(), li.join()]); if (b === a) continue outer; if (a === 3) break outer; } }
  return after;
}
async function forAwait() {
  const fns: F[] = [], after: unknown[] = [];
  async function* g() { yield 1; yield 2; yield 3; }
  for await (const a of g()) { const log: number[] = []; fns.push(() => log.push(a)); await tick(); fns[0](); after.push(log.slice()); }
  for await (const a of g()) { const log: number[] = []; fns.push(() => log.push(a)); fns[3]?.(); after.push(log.slice()); }
  return after;
}
async function tryFinally() {
  const fns: F[] = [], after: unknown[] = [];
  for (const a of [1, 2, 3]) { const log: string[] = []; try { const inn: string[] = []; fns.push(() => { log.push("t" + a); inn.push("i" + a); }); await tick(); fns[0](); if (a === 2) throw [a]; after.push(inn.slice()); } catch (e: any) { fns.push(() => e.push(9)); await tick(); after.push(["c", ...e]); } finally { const f: string[] = []; fns.push(() => f.push("f")); await tick(); after.push([log.slice(), f.slice()]); } }
  return after;
}
async function swtch() {
  const fns: F[] = [], after: unknown[] = [];
  for (const a of [1, 2, 3]) { switch (a) { case 1: case 3: { const l: number[] = []; fns.push(() => l.push(a)); await tick(); fns[0](); after.push(l.slice()); break; } default: const k: number[] = []; fns.push(() => k.push(a)); await tick(); fns[0](); after.push(k.slice()); } }
  return after;
}
async function late() {
  const fns: F[] = [];
  for (const a of [1, 2, 3]) { const log: number[] = [a]; await tick(); fns.push(() => log.push(a) && log); await tick(); log.push(0); }
  return fns.map((f) => f());
}
async function initAwait() {
  const fns: F[] = [], after: unknown[] = [];
  for (const a of [1, 2, 3]) { const log = await Promise.resolve([a]); let n = await a; fns.push(() => { log.push(a); n += 10; }); await tick(); fns[0](); after.push([log.slice(), n]); }
  return after;
}
function* gen() {
  const fns: F[] = [];
  for (const a of [1, 2, 3]) { const log: number[] = []; let n = 0; fns.push(() => { log.push(a); n++; }); yield 0; fns[0](); yield [log.slice(), n]; }
}
async function* agen() {
  const fns: F[] = [];
  for (const a of [1, 2, 3]) { const log: number[] = []; fns.push(() => log.push(a)); yield 0; await tick(); fns[0](); yield log.slice(); }
}
async function counterWritten() {
  const fns: F[] = [];
  for (let i = 0; i < 4; i++) { fns.push(() => i++); await tick(); }
  const r = fns.map((f) => f());
  return [r, fns.map((f) => f())];
}
async function counterBody() {
  const fns: F[] = [], after: unknown[] = [];
  for (let i = 0, l: number[] = []; i < 3; i++) { const inc = () => { i += 1; l.push(i); }; fns.push(() => [i, l.length]); await tick(); if (i === 0) inc(); after.push(i); }
  return [after, fns.map((f) => f())];
}
async function nestedFn() {
  const fns: F[] = [], after: unknown[] = [];
  for (const a of [1, 2, 3]) { const log: number[] = []; let n = 0; fns.push(() => [1].forEach(() => { log.push(a); n++; })); await tick(); fns[0](); after.push([log.slice(), n]); }
  return after;
}
async function awaitInCond() {
  const fns: F[] = [], after: unknown[] = []; let n = 0;
  while (await Promise.resolve(n < 3)) { const l: number[] = []; fns.push(() => l.push(1)); n++; await tick(); fns[0](); after.push(l.slice()); }
  return after;
}
async function blockNest() {
  const fns: F[] = [], after: unknown[] = [];
  for (const a of [1, 2, 3]) { { const l: number[] = []; if (a) { let m: number[] = [a]; fns.push(() => { l.push(a); m.push(a); }); await tick(); fns[0](); after.push([l.slice(), m.slice()]); } } }
  return after;
}
async function undef() {
  const fns: F[] = [], after: unknown[] = [];
  for (const a of [1, 2, 3]) { let l: number[]; const set = () => { l = [a]; }; if (a === 1) set(); await tick(); after.push(l! === undefined ? "u" : l!); fns.push(set); }
  return after;
}
const arrow = async () => { const fns: F[] = [], after: unknown[] = []; for (const a of [1, 2, 3]) { const l: number[] = []; fns.push(() => l.push(a)); await tick(); fns[0](); after.push(l.slice()); } return after; };
class K { async m() { const fns: F[] = [], after: unknown[] = []; for (const a of [1, 2, 3]) { const l: number[] = []; fns.push(() => { l.push(a); return this; }); await tick(); fns[0](); after.push(l.slice()); } return after; } }
async function varOne() { const fns: F[] = []; for (const a of [1, 2, 3]) { var l: number[] = []; fns.push(() => l.push(a)); await tick(); } fns.forEach((f) => f()); return l!; }

const mk = (f: any) => { const r: any = [1]; r.f = f; return r; };
async function ro() { const o: any[] = [], after: any[] = []; for (const a of [1, 2, 3]) { const h = mk(() => h[0] + a); o.push(h); await tick(); after.push([h.f(), o[0].f(), o[0] === h]); } return after; }
async function ro2() { const o: any[] = [], after: any[] = []; for (const a of [1, 2, 3]) { const h = mk(() => h); o.push(h); await tick(); after.push([h.f() === h, o[0].f() === h, o[0].f() === o[0]]); } return after; }
async function rw() { const o: any[] = [], after: any[] = []; for (const a of [1, 2, 3]) { const h: any = mk(() => h.push(a)); o.push(h); await tick(); o[0].f(); after.push(h.slice()); } return after; }
async function rwArr() { const o: any[] = [], after: any[] = []; for (const a of [1, 2, 3]) { const h: any[] = [() => h.push(a)]; o.push(h); await tick(); o[0][0](); after.push(h.length); } return after; }
async function rwLet() { const o: any[] = [], after: any[] = []; for (const a of [1, 2, 3]) { let h: any[] = [() => { h.push(a); h = h.slice(); }]; o.push(h); await tick(); o[0][0](); after.push(h.length); } return after; }
async function fwd() { const o: any[] = [], after: any[] = []; for (const a of [1, 2, 3]) { const f = () => log.push(a); o.push(f); const log: number[] = []; await tick(); o[0](); after.push(log.length); } return after; }
async function fwdAwait() { const o: any[] = [], after: any[] = []; for (const a of [1, 2, 3]) { const f = () => { n++; log.push(a); }; o.push(f); const log: number[] = await Promise.resolve([]); let n = await 0; await tick(); o[0](); after.push([log.length, n]); } return after; }
async function fwdDead() { const o: any[] = [], after: any[] = []; for (const a of [1, 2]) { const f = () => log.push(a); try { f(); } catch (e: any) { after.push(e.name); } await tick(); const log: number[] = []; f(); after.push(log.length); } return after; }
async function fin() { const o: any[] = [], after: any[] = []; for (const a of [1, 2, 3, 4]) { try { if (a % 2) continue; await tick(); if (a === 4) break; } finally { const l: number[] = []; let n = 0; o.push(() => { l.push(a); n++; }); await tick(); o[0](); after.push([a, l.slice(), n]); } } return after; }
async function finRet() { const o: any[] = [], after: any[] = []; for (const a of [1, 2, 3, 4]) { const r = await (async () => { for (const b of [1, 2]) { try { if (b === 2) return 5; } finally { const l: number[] = []; o.push(() => l.push(a)); await tick(); o[0](); after.push([a, b, l.slice()]); } } })(); after.push(r); } return after; }
async function usingLoop() { const o: any[] = [], after: any[] = []; for (const a of [1, 2, 3]) { await using r = { l: [] as number[], async [Symbol.asyncDispose]() { await tick(); after.push(["d", a, this.l.length]); } }; const l: number[] = []; let n = 0; o.push(() => { r.l.push(a); l.push(a); n += 1; }); await tick(); o[0](); after.push([l.slice(), n]); } return after; }
async function whileCond() { const o: any[] = [], after: any[] = []; for (const a of [1, 2, 3]) { const l: number[] = []; let i = 0; while ((o.push(() => l.push(a)), i++ < 1)) await tick(); o[0](); after.push(l.length); } return after; }
async function twoClosures() { const o: any[] = [], after: any[] = []; for (const a of [1, 2, 3]) { const l: number[] = []; const add = () => { for (let i = 0; i < 100; i++) l.push(a); }; const len = () => l.length; o.push(add, len); await tick(); add(); l.push(0); o[0](); after.push([l.length, len(), o[1](), l === l]); } return after; }
async function ret() { const o: any[] = []; for (const a of [1, 2, 3]) { const s = new Set<number>(), l: number[] = []; let r: any[] = []; o.push(() => [s.add(a) === s, l.push(a, a), l.push(...[a, a]), l.unshift(a), l.splice(0, 1), l.copyWithin(0, 1) === l, l.pop(), l.shift(), l.length, r.push(1, 2), r.push(...[4]), (r = r.concat(1)).length, r.unshift(3), r.splice(1, 2, 7, 8), r.splice(4), r.copyWithin(0, 1, 2) === r, r.pop(), r.shift(), r]); await tick(); l.push(a); } return o.map((f) => f()); }
async function awaitArg() { const o: any[] = [], after: any[] = []; for (const a of [1, 2, 3]) { const l: any[] = []; let r: any[] = []; o.push(() => { l.push("x"); r.push("y"); r = r.slice(); }); l.push(await Promise.resolve(a), 5); r.push(await Promise.resolve(a)); await tick(); o[0](); l.push(...(await Promise.resolve([a]))); r.push(...(await Promise.resolve([a]))); after.push([l.slice(), r.slice()]); } return after; }
async function awaitWrite() { const o: any[] = [], after: any[] = []; for (const a of [1, 2, 3]) { let n: any; const { x, y = await Promise.resolve(a) } = await Promise.resolve({ x: a } as any); let z = x; let q = (await Promise.resolve(a)) + 1; o.push(() => { n = [n, a]; z += 10; q += 10; }); n = await Promise.resolve(a); await tick(); o[0](); n = [n, await Promise.resolve(z)]; after.push([JSON.stringify(n), y, z, q]); } return after; }
async function defaults() { const o: any[] = [], after: any[] = []; for (const a of [1, 2, 3]) { const l: number[] = []; o.push((x = l.push(a)) => x); await tick(); o[0](); after.push(l.length); } return after; }
async function gens() { const o: any[] = [], after: any[] = []; for (const a of [1, 2, 3]) { const l: number[] = []; o.push(function* () { l.push(a); yield l.length; }); await tick(); [...o[0]()]; after.push(l.length); } return after; }
async function doContinue() { const o: any[] = [], after: any[] = []; let i = 0; do { const l: number[] = []; o.push(() => l.push(1)); await tick(); o[0](); after.push(l.length); if (i === 1) continue; } while (++i < 4); return after; }
async function ctorCall() { const o: any[] = [], after: any[] = []; for (const a of [1, 2, 3]) { const l: number[] = []; let n = 0; const e = new Proxy({}, { get: () => { l.push(a); return ++n; } }) as any; o.push(e); await tick(); o[0].x; after.push([l.length, n]); } return after; }
// A `finally` body is copied to every jump that leaves its `try`.
async function finInner() { const after: any[] = []; const run = async (m: number) => { const o: F[] = []; try { if (m === 1) return "r"; await tick(); if (m === 2) throw 1; } catch { return "c"; } finally { for (const a of [1, 2, 3]) { const l: number[] = []; let n = 0; o.push(() => { l.push(a); n++; }); await tick(); o[0](); after.push([m, a, l.slice(), n]); } } }; for (const m of [0, 1, 2]) after.push(await run(m)); return after; }
async function finNested() { const o: F[] = [], after: any[] = []; outer: for (const a of [1, 2, 3, 4]) { for (const b of [1, 2]) { try { if (a === 2) continue outer; if (b === 2) break; if (a === 4) break outer; } finally { const l: number[] = [a]; let n = b; o.push(() => { l.push(b); n = n + 1; l.pop(); l.unshift(0); }); await tick(); o[0](); after.push([a, b, l.slice(), n]); } } } return after; }
function* finGen() { const o: F[] = []; for (const a of [1, 2, 3]) { try { if (a < 3) continue; } finally { const l: number[] = []; o.push(() => l.push(a)); yield 0; o[0](); yield l.slice(); } } }
async function vars() { const o: F[] = []; for (const a of [1, 2, 3]) { try { if (a < 3) continue; } finally { var l: number[] = [], v = a; var v = a + 1; o.push(() => { l.push(a); v++; return [l.length, v]; }); await tick(); } } return [o.map((f) => f()), l!, v!]; }
async function varHead() { const o: F[] = []; for (var i = 0; i < 3; i++) { var x = [i]; var x = [i, i]; o.push(() => { x.push(9); return [i, x.length]; }); await tick(); } return o.map((f) => f()); }
async function varParam(p: any, q: any) { const o: F[] = []; for (const a of [1, 2]) { var p: any = [a]; o.push(() => p.push(q)); await tick(); } o.forEach((f) => f()); return p; }
// The jump sits in an inner loop: its copy is inside two loops that declare the binding.
async function finInnerJump() { const o: F[] = [], after: any[] = []; outer: for (const a of [1, 2, 3, 4]) { try { for (const b of [1, 2]) { if (a === 2) continue outer; if (a === 4) break outer; } } finally { let n = a * 10; const l = [a], k = a; o.push(() => [++n, l.push(n), k]); await tick(); n++; after.push([n, l.length]); } } return [after, o.map((f) => f())]; }
async function finInnerReturn() { const o: F[] = []; const run = async () => { for (const a of [1, 2, 3]) { try { for (const b of [1, 2]) { if (a === 3) return; } } finally { let n = a * 10; o.push(() => ++n); await tick(); } } }; await run(); return o.map((f) => f()); }
async function finInnerSync() { const o: F[] = []; outer: for (const a of [1, 2, 3, 4]) { try { await tick(); for (const b of [1, 2]) { if (a % 2) continue outer; } } finally { let [n, m] = [a, a * 2]; o.push(() => [++n, m]); n += 10; } await tick(); } return o.map((f) => f()); }
async function finRead() { const o: F[] = [], after: any[] = []; for (const a of [1, 2, 3]) { try { if (a % 2) continue; } finally { const c = { a }; const p = a * 2; o.push(() => c.a + p); await tick(); after.push(c.a + p, o[0]()); } } return after; }

const cases = {  forOfPush, forIn, forLet, whileLoop, doWhile, others, reassigned, destructured, map, classDecl, classExpr, fnDecl, objMethods, labels, forAwait, tryFinally, swtch, late, initAwait, counterWritten, counterBody, nestedFn, awaitInCond, blockNest, undef, arrow, method: () => new K().m(), varOne, ro, ro2, rw, rwArr, rwLet, fwd, fwdAwait, fwdDead, fin, finRet, usingLoop, whileCond, twoClosures, ret, awaitArg, awaitWrite, defaults, gens, doContinue, ctorCall, finInner, finNested, vars, varHead, finRead, finInnerJump, finInnerReturn, finInnerSync, varParam: () => varParam(0, 5) };
for (const [n, f] of Object.entries(cases)) show(n, await f());
show("finGen", [...finGen()].filter((x) => x));
show("gen", [...gen()].filter((x) => x));
{ const r: unknown[] = []; for await (const x of agen()) if (x) r.push(x); show("agen", r); }

// The same at the top level of a module.
const fns: (() => unknown)[] = [], after: unknown[] = [];
for (const a of [1, 2, 3]) { const log: number[] = []; let n = 0; const o = { l: [] as number[] }; fns.push(() => { log.push(a); n++; o.l.push(a); }); await tick(); fns[0](); after.push([log.slice(), n, o.l.slice()]); }
for (let i = 0; i < 3; i++) { const q = [i]; class C { static p() { q.push(i); } } fns.push(C.p); await tick(); fns[3](); after.push(q.slice()); }
let w = 0;
while (w < 3) { const q = new Set<number>(); const j = w; function add() { q.add(j); } fns.push(add); await tick(); fns[6](); after.push([...q]); w++; }
do { const { x, y } = { x: [w], y: w }; fns.push(() => x.push(y)); await tick(); fns[9](); after.push(x.slice()); w++; } while (w < 6);
for (const k in { a: 1, b: 1 }) { try { const l: string[] = []; fns.push(() => l.push(k)); await tick(); fns[12](); after.push(l.slice()); } finally { const l: string[] = []; fns.push(() => l.push(k)); await tick(); fns[13](); after.push(l.slice()); } }
console.log(JSON.stringify(after));

export {};
