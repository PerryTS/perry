// The source of a for-in or for-of head is evaluated in a scope whose bindings
// are never initialized; a closure in a pattern reaches the pattern's later
// leaves.
function t(name: string, f: () => any) { let r; try { r = f(); } catch (e: any) { r = e.name + ': ' + e.message; } console.log(name, JSON.stringify(r)); }
const call = (f: any) => { try { return f(); } catch (e: any) { return e.name + ': ' + e.message; } };
t('in-closure', () => { let x: any = 'outer'; let save: any; const r: any[] = []; for (let x in (save = () => x, { a: 1 })) { r.push(x, call(save)); } r.push(call(save)); return r; });
t('in-closure-after', () => { let x: any = 'outer'; let save: any; for (let x in (save = () => x, { a: 1 })) {} return [call(save), x]; });
t('of-closure', () => { let x: any = 'outer'; let save: any; const r: any[] = []; for (let x of (save = () => x, ['a'])) { r.push(x, call(save)); } r.push(call(save)); return r; });
t('of-closure-iife', () => { let x: any = ['outer']; for (let x of (() => x)()) { return x; } });
t('in-closure-iife', () => { let x: any = { o: 1 }; for (let x in (() => x)()) { return x; } });
t('of-closure-pattern', () => { let x: any = 'outer'; let save: any; for (let [x] of (save = () => x, [['a']])) {} return call(save); });
t('of-closure-objpattern', () => { let x: any = 'outer'; let save: any; for (const { x } of (save = () => x, [{ x: 'a' }])) {} return call(save); });
t('in-map', () => { let k: any = 'outer'; const o: any = { a: 1 }; const r = []; for (const k in Object.fromEntries(Object.keys(o).map((k) => [k + k, 1]))) r.push(k); return r; });
t('of-map', () => { const r = []; for (const k of ['a'].map((k) => k + '!')) r.push(k); return r; });
t('of-map-outer', () => { let k: any = 'z'; const r = []; try { for (const k of ['a'].map((q) => q + k)) r.push(k); } catch (e: any) { r.push(e.message); } return r; });
t('of-body-closures', () => { const fs: any[] = []; for (const x of (fs.push(() => x), [1, 2, 3])) fs.push(() => x); return fs.map(call); });
t('in-body-closures', () => { const fs: any[] = []; for (const x in (fs.push(() => x), { a: 1, b: 2 })) fs.push(() => x); return fs.map(call); });
t('in-var', () => { var x: any = { a: 1 }; for (var x in x) {} return x; });
t('of-var-closure', () => { var x: any = 'o'; let s: any; for (var x of (s = () => x, ['a'] as any)) {} return s(); });
t('of-nested', () => { const x = [[1, 2]]; const r: any[] = []; for (const y of x) for (const x of y) r.push(x); return r; });
t('of-typeof', () => { for (const x of [typeof x]) return x; });
t('of-gen', () => { function* g(this: any): any { let x: any = 'o'; let s: any; for (const x of (s = () => x, [1])) yield x; yield call(s); } return [...g()]; });
let mx: any = 'outer', ms: any;
for (let mx in (ms = () => mx, { a: 1 })) { console.log('mod-in', mx, call(ms)); }
for (let mx of (ms = () => mx, ['q'])) { console.log('mod-of', mx, call(ms)); }
console.log(call(ms), mx);
try { for (const mx of mx) {} } catch (e: any) { console.log(e.message); }
try { for (const mx in mx) {} } catch (e: any) { console.log(e.message); }
(async () => {
  let x: any = 'outer', s: any; const r: any[] = [];
  for (const x of (s = () => x, [await 1, 2])) { await 0; r.push(x, call(s)); }
  for (const x in (s = () => x, { k: await 1 })) { await 0; r.push(x, call(s)); }
  for await (const x of (s = () => x, [5])) { r.push(x, call(s)); }
  console.log(JSON.stringify(r));
  try { for await (const x of x) {} } catch (e: any) { console.log(e.message); }
})();
t('head-fn-decl-inside', () => { const r: any[] = []; for (const x of [(() => { function x() { return 5 } return x() })()]) r.push(x); return r; });
t('head-param', () => { const r: any[] = []; for (const x of [1, 2].map(function (x) { return x * 2 })) r.push(x); return r; });
t('head-local', () => { const r: any[] = []; for (const x of [1, 2].map((q) => { const x = q + 1; return x })) r.push(x); return r; });
t('head-class-name', () => { const r: any[] = []; for (const x of [new (class x { v = 1 })()]) r.push(x.v); return r; });
t('head-method', () => { const r: any[] = []; for (const x of [{ m() { return x } }, 1]) r.push(typeof x === 'number' ? x : call((x as any).m)); return r; });
t('head-getter', () => { const r: any[] = []; for (const x of [{ get v() { return x } }]) r.push(call(() => (x as any).v)); return r; });
t('head-generator', () => { const r: any[] = []; for (const x of (function* () { yield 1; yield call(() => x) })()) r.push(x); return r; });
t('head-nested-closure', () => { let s: any; for (const x of (s = () => () => x, [1])) {} return call(s()); });
t('head-store', () => { let s: any; for (let x of (s = () => { x = 3 }, [1])) {} return call(s); });
t('head-typeof', () => { let s: any; for (let x of (s = () => typeof x, [1])) {} return call(s); });
t('head-class-member', () => { const x = 'outer'; let s: any; for (let x of (s = class { static m() { return x } }, [1])) {} return typeof s; });
t('head-mix', () => { let s: any; for (const { x, y } of (s = () => [call(() => x), call(() => y)], [{ x: 1, y: 2 }])) { if (x) break; } return s(); });
t('head-body-closure', () => { const fs: any[] = []; let s: any; for (const x of (s = () => x, [1, 2])) { fs.push(() => x); } return [fs.map(call), call(s)]; });
t('head-two-loops', () => { const r: any[] = []; for (const x of [1].map((x) => x + 1)) for (const y of [x].map((y) => y + x)) r.push(x, y); return r; });
t('head-loop-in-closure', () => { const r: any[] = []; for (const x of [1, 2]) { r.push((() => { const o: any[] = []; for (const x of [5]) o.push(x); return o; })()); r.push(x) } return r; });
t('destr-default-closure', () => { const { a = () => b, b, c = () => a } = { b: 1 } as any; return [a(), c() === a]; });
t('destr-array-closure', () => { const [a = () => b, b] = [undefined, 2] as any; return a(); });
t('destr-early-call', () => { const { a = (() => b)(), b } = { b: 1 } as any; return a; });
t('destr-nested', () => { if (true) { let { a = () => b, b } = { b: 1 } as any; b = 9; return a(); } });
t('destr-computed', () => { const { [((k: any) => (() => z, k))('q')]: v, z } = { q: 4, z: 5 } as any; return [v, z]; });
t('destr-loop', () => { const fs: any[] = []; for (const n of [1, 2]) { const { a = () => b, b } = { b: n } as any; fs.push(a); } return fs.map(call); });
t('extends-chain', () => { class A extends (A as any).B {} });
t('extends-call', () => { class A extends (A as any)() {} });
t('extends-nonnull', () => { class A extends A! {} });
t('extends-outer', () => { class A { v = 1 } { class B extends A {} return new B().v; } });
t('extends-shadow-param', () => { const mk = (Base: any) => { class Base2 extends Base {} return Base2 }; return typeof mk(Object); });
t('extends-same-prop', () => { const ns = { A: class { v = 7 } }; class A extends ns.A {} return new A().v; });
t('eval-lit', () => { if (Math.max(0)) (y as any); const r = eval('1 + 1'); let y = 1; return r + y; });
const { ma = () => mb, mb } = { mb: 3 } as any; console.log(ma());
const [na = () => nb, nb] = [undefined, 4] as any; console.log(na());
export class Q { static s = [1, 2].map((z) => { for (const z of [3].map((z) => z)) return z; return 0; }); }
console.log(JSON.stringify(Q.s));
