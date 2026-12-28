// parity-env: PERRY_GC_SCHEDULE_SEED=41 PERRY_GC_SCHEDULE_ALLOC_KB=0
// one pattern per function: each function holds exactly one step site
let G: any, H: any;
const o: any = {}, arr: any[] = [];
let returns = 0;
const box = (n: number) => ({ n, pad: "p" + n });
function* gen(): any { yield box(1); yield box(2); }
function* tail(): any { try { yield box(3); yield box(4); } finally { returns++; } }
function* del(): any { yield* tail(); }
const iter = () => ({ i: 0, [Symbol.iterator]() { return this; }, next() { return { done: false, value: box(++this.i) }; }, return() { returns++; return {}; } });
class P { #p: any = null; static #s: any; set(): any { [this.#p] = gen(); return this.#p; } st(): any { [P.#s] = tail(); return P.#s; } rest(): any { [...this.#p] = gen(); return this.#p; } }
const cases: Record<string, () => any> = {
  module() { [G] = gen(); return G; },
  moduleTail() { [G] = tail(); return G; },
  moduleDelegate() { [G] = del(); return G; },
  moduleIter() { [G] = iter(); return G; },
  hole() { [, G] = gen(); return G; },
  onlyHole() { let r: any; [,] = gen(); return r ?? "none"; },
  empty() { [] = tail(); return "none"; },
  field() { [o.x] = gen(); return o.x; },
  computed() { [o["k" + arr.length]] = gen(); return o["k" + arr.length]; },
  element() { [arr[0]] = gen(); return arr[0]; },
  captured() { let c: any; const f = () => { [c] = gen(); }; f(); return c; },
  local() { let l: any; [l] = gen(); return l; },
  constLocal() { const [l] = gen(); return l; },
  letTail() { let [l] = tail(); return l; },
  dflt() { [G = box(9)] = gen(); return G; },
  dfltUsed() { function* e(): any { yield undefined; } [G = box(9)] = e(); return G; },
  nested() { function* e(): any { yield gen(); } [[G]] = e(); return G; },
  nestedObject() { [{ n: G, ...H }] = gen(); return [G, H]; },
  objectFromStep() { ({ a: [G] } = { a: gen() }); return G; },
  rest() { [...G] = gen(); return G; },
  headRest() { [G, ...H] = gen(); return [G, H]; },
  privateField() { return new P().set(); },
  privateStatic() { return new P().st(); },
  privateRest() { return new P().rest(); },
  param() { const f = ([a]: any) => a; return f(gen()); },
  paramDefault() { const f = ([a] = gen()) => a; return f(); },
  forOf() { let s = 0; for (const v of gen()) s += v.n; return s; },
  forOfHead() { function* e(): any { yield gen(); yield tail(); } let s = 0; for (const [v] of e()) s += v.n; return s; },
  forOfModule() { function* e(): any { yield gen(); } for ([G] of e()); return G; },
  forOfBreak() { for (const v of tail()) return v; },
  spread() { return [...gen()]; },
  swap() { let a: any, b: any; [a, b] = gen(); [a, b] = [b, a]; return [a, b]; },
  inTry() { try { [G] = gen(); throw box(5); } catch (e) { return [G, e]; } },
  throwing() { function* e(): any { throw box(6); } try { [G] = e(); } catch (e) { return e; } },
  setter() { const s = { v: null as any, set w(x: any) { this.v = [x, box(7)]; } }; [s.w] = gen(); return s.v; },
  map() { const [[k, v]] = new Map([[box(1), box(2)]]); return [k, v]; },
  inGenerator() { function* e(): any { let a: any; [a] = gen(); yield a; [G] = tail(); yield G; } return [...e()]; },
};
async function* agen(): any { yield box(1); await null; yield box(2); }
const later: Record<string, () => Promise<any>> = {
  async forAwait() { let s = 0; for await (const v of agen()) s += v.n; return s; },
  async forAwaitPattern() { async function* e(): any { yield gen(); yield gen(); } let s = 0; for await ([G] of e()) s += G.n; return s; },
  async afterAwait() { await null; let a: any; [a] = gen(); await null; [G] = tail(); return [a, G]; },
  async awaitTarget() { [o[await "q"]] = gen(); return o.q; },
  async awaitDefault() { function* e(): any { yield undefined; } [G = await box(8)] = e(); return G; },
  async inAsyncGenerator() { async function* e(): any { let a: any; [a] = gen(); yield a; [G] = gen(); yield G; } const r: any[] = []; for await (const v of e()) r.push(v); return r; },
};
for (let round = 0; round < 3; round++) for (const [k, f] of Object.entries(cases)) console.log(k, JSON.stringify(f()), returns);
for (const [k, f] of Object.entries(later)) console.log(k, JSON.stringify(await f()), returns);
export {};
