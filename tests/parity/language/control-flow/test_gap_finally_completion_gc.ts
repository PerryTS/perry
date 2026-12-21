// A completion value (a thrown value, a returned value, a generator's
// return/throw argument) that is held while user code runs stays the same
// object, however much that code allocates.

let sink = 0;
function churn(): number {
  let keep: any[] = [];
  for (let i = 0; i < 60000; i++) {
    keep.push({ i, s: "s" + i, a: [i, i + 1] });
    if (keep.length > 500) {
      sink += keep.length;
      keep = [];
    }
  }
  sink += keep.length;
  return 1;
}
const mk = (n: number): any => ({ again: n + 1, s: "re" + n, deep: { list: [n, "x" + n] } });
const want = (n: number): string => JSON.stringify(mk(n));
let bad = 0;
let rows = 0;
function row(name: string, f: (n: number) => any, expect: (n: number) => string): void {
  let wrong = 0;
  let first = "";
  for (let n = 0; n < 4; n++) {
    let got: string;
    try {
      const v = f(n);
      got = typeof v === "string" ? v : JSON.stringify(v);
    } catch (e: any) {
      got = "threw " + (e instanceof Error ? e.name + ": " + e.message : JSON.stringify(e));
    }
    if (got !== expect(n)) {
      wrong++;
      first = first || got;
    }
  }
  rows++;
  if (wrong) bad++;
  console.log(name, wrong === 0 ? "ok" : "WRONG " + wrong + " " + String(first).slice(0, 160));
}
function caught(f: () => any): any {
  let got: any = "nothing thrown";
  try {
    f();
  } catch (e: any) {
    got = e;
  }
  churn();
  return got;
}

// --- a pending throw across a finally
row("throw, try+finally", (n) => caught(() => { try { throw mk(n); } finally { churn(); } }), want);
row("throw, catch+finally", (n) => caught(() => { try { throw 1; } catch { throw mk(n); } finally { churn(); } }), want);
function thrower(n: number): never { throw mk(n); }
row("throw from a callee", (n) => caught(() => { try { thrower(n); } finally { churn(); } }), want);
row("throw a string", (n) => caught(() => { try { throw "str" + n + "ing".repeat(3); } finally { churn(); } }), (n) => "str" + n + "inginging");
row("throw a closure", (n) => caught(() => { try { throw () => mk(n); } finally { churn(); } })(), want);
row("throw an error", (n) => { const e = caught(() => { try { throw new TypeError("e" + n); } finally { churn(); } }); return e.name + e.message; }, (n) => "TypeErrore" + n);
row("nested finallys", (n) => caught(() => { try { try { try { throw mk(n); } finally { churn(); } } finally { churn(); } } finally { churn(); } }), want);
row("a finally with its own pending throw", (n) => {
  const seen: any[] = [];
  const outer = caught(() => {
    try { throw mk(n); } finally {
      try { try { throw mk(n + 10); } finally { churn(); } } catch (e: any) { seen.push(e); }
      churn();
    }
  });
  return JSON.stringify([outer, seen[0]]);
}, (n) => JSON.stringify([mk(n), mk(n + 10)]));
row("throw in a finally replaces", (n) => caught(() => { try { throw mk(n + 5); } finally { churn(); throw mk(n); } }), want);
row("replaced throw through an outer finally", (n) => caught(() => { try { try { throw mk(n + 5); } finally { churn(); throw mk(n); } } finally { churn(); } }), want);
function finReturn(n: number): any { try { throw mk(n + 5); } finally { churn(); return mk(n); } }
row("return in a finally drops the throw", (n) => { const v = finReturn(n); churn(); return v; }, want);
row("break in a finally drops the throw", (n) => { const o = mk(n); for (let k = 0; k < 3; k++) { try { throw mk(k); } finally { churn(); break; } } churn(); return o; }, want);
row("continue in a finally drops the throw", (n) => {
  const got: any[] = [];
  for (let k = 0; k < 3; k++) { try { got.push(mk(n + k)); throw mk(99); } finally { churn(); continue; } }
  return caught(() => { try { throw got; } finally { churn(); } });
}, (n) => JSON.stringify([mk(n), mk(n + 1), mk(n + 2)]));
row("a loop that drops some throws and keeps one", (n) => caught(() => {
  for (let k = 0; ; k++) { try { throw mk(n + k); } finally { churn(); if (k < 2) continue; } }
}), (n) => want(n + 2));
class Ctor { v: any; constructor(n: number) { try { this.v = mk(n); if (n >= 0) throw mk(n); } finally { churn(); } } }
row("throw in a constructor", (n) => caught(() => new Ctor(n)), want);
class CtorRet { constructor(n: number) { try { return mk(n); } finally { churn(); } } }
row("return in a constructor", (n) => new CtorRet(n), want);

// --- a returned value across a finally
function retObj(n: number): any { try { return mk(n); } finally { churn(); } }
function retStr(n: number): any { try { return "r" + n + "-".repeat(9); } finally { churn(); } }
function retCatch(n: number): any { try { throw mk(n); } catch (e: any) { return e; } finally { churn(); } }
function retNested(n: number): any { try { try { return mk(n); } finally { churn(); } } finally { churn(); } }
function retOver(n: number): any { try { return mk(n + 3); } finally { churn(); return mk(n); } }
row("return object", retObj, want);
row("return string", retStr, (n) => "r" + n + "---------");
row("return the caught value", retCatch, want);
row("return, nested finallys", retNested, want);
row("return overridden", retOver, want);

// --- iterator close
function iter(count: number, onReturn: () => any): any {
  return { [Symbol.iterator]() { let i = 0; return { next() { return { value: mk(i), done: i++ >= count }; }, return() { onReturn(); return {}; } }; } };
}
const close = () => { churn(); };
row("for-of, body throws", (n) => caught(() => { for (const x of iter(5, close)) { if (x) throw mk(n); } }), want);
row("for-of, body throws, return() throws too", (n) => caught(() => { for (const x of iter(5, () => { churn(); throw mk(77); })) { if (x) throw mk(n); } }), want);
row("for-of, break, return() throws", (n) => caught(() => { for (const x of iter(5, () => { churn(); throw mk(n); })) { if (x) break; } }), want);
function forOfRet(n: number): any { for (const x of iter(5, close)) { if (x) return mk(n); } }
row("for-of, body returns", forOfRet, want);
function forOfRetEl(n: number): any { for (const x of iter(9, close)) { if (x.again === n + 1) return x; } }
row("for-of, returns the element", forOfRetEl, want);
row("for-of over a generator with a finally", (n) => { function* g(): any { try { yield 1; yield 2; } finally { churn(); } } return caught(() => { for (const x of g()) { if (x) throw mk(n); } }); }, want);
row("array destructuring, default throws", (n) => caught(() => { const [a, b = 1] = iter(5, close); const f = (): any => { throw mk(n); }; const [c = f()] = { [Symbol.iterator]: () => ({ next: () => ({ value: undefined, done: false }), return: () => { churn(); return {}; } }) } as any; return [a, b, c]; }), want);
row("array destructuring, target throws", (n) => caught(() => { const o: any = { set p(v: any) { throw mk(n); } }; [o.p] = iter(5, close); }), want);
row("array destructuring keeps its values", (n) => { const [a, b] = iter(5, close); return [a, b, n]; }, (n) => JSON.stringify([mk(0), mk(1), n]));
row("parameter destructuring, default throws", (n) => caught(() => { const f = ([a = ((): any => { throw mk(n); })()]: any) => a; f({ [Symbol.iterator]: () => ({ next: () => ({ value: undefined, done: false }), return: () => { churn(); return {}; } }) }); }), want);
row("Array.from, map function throws", (n) => caught(() => Array.from(iter(5, close), () => { throw mk(n); })), want);
row("Map constructor, bad entry", (n) => { const e = caught(() => new Map({ [Symbol.iterator]: () => ({ next: () => ({ value: n + 1, done: false }), return: () => { churn(); return {}; } }) } as any)); return e.name; }, () => "TypeError");
row("Map constructor, adder throws", (n) => { class M extends Map { set(): any { throw mk(n); } } return caught(() => new M({ [Symbol.iterator]: () => ({ next: () => ({ value: [1, 2], done: false }), return: () => { churn(); return {}; } }) } as any)); }, want);
row("Set constructor, adder throws", (n) => { class S extends Set { add(): any { throw mk(n); } } return caught(() => new S(iter(5, close))); }, want);
row("WeakMap constructor, adder throws", (n) => { class M extends WeakMap { set(): any { throw mk(n); } } return caught(() => new M({ [Symbol.iterator]: () => ({ next: () => ({ value: [{}, 2], done: false }), return: () => { churn(); return {}; } }) } as any)); }, want);
row("WeakMap constructor, bad entry", (n) => { const e = caught(() => new WeakMap({ [Symbol.iterator]: () => ({ next: () => ({ value: "v" + n, done: false }), return: () => { churn(); return {}; } }) } as any)); return e.name; }, () => "TypeError");
row("WeakSet constructor, adder throws", (n) => { class S extends WeakSet { add(): any { throw mk(n); } } return caught(() => new S(iter(5, close))); }, want);
// The adder and the entry's getters allocate too: the iterator that is closed,
// the entry, the key and the value are the live ones after them.
const closed: any[] = [];
function tagged(n: number, value: any, count: number): any {
  let i = 0;
  const it: any = { tag: mk(n), next() { return { value, done: i++ >= count }; }, return(this: any) { churn(); closed.push(this === it, this.tag); return {}; } };
  return { [Symbol.iterator]: () => it };
}
function closing(n: number, f: () => any): any { closed.length = 0; return JSON.stringify([caught(f), closed]); }
const wantClosed = (n: number): string => JSON.stringify([mk(n + 1), [true, mk(n)]]);
const getters = (n: number): any => ({ get 0() { churn(); return mk(n); }, get 1() { churn(); return mk(n + 1); } });
row("Map constructor, adder allocates and throws", (n) => { class M extends Map { set(): any { churn(); throw mk(n + 1); } } return closing(n, () => new M(tagged(n, [1, 2], 5))); }, wantClosed);
row("Set constructor, adder allocates and throws", (n) => { class S extends Set { add(): any { churn(); throw mk(n + 1); } } return closing(n, () => new S(tagged(n, 1, 5))); }, wantClosed);
row("WeakMap constructor, adder allocates and throws", (n) => { class M extends WeakMap { set(): any { churn(); throw mk(n + 1); } } return closing(n, () => new M(tagged(n, [{}, 2], 5))); }, wantClosed);
row("WeakSet constructor, adder allocates and throws", (n) => { class S extends WeakSet { add(): any { churn(); throw mk(n + 1); } } return closing(n, () => new S(tagged(n, {}, 5))); }, wantClosed);
row("Map constructor, entry getter allocates and throws", (n) => closing(n, () => new Map(tagged(n, { 0: 1, get 1() { churn(); throw mk(n + 1); } }, 5))), wantClosed);
row("Map constructor, entry getters allocate", (n) => [...new Map(tagged(n, getters(n), 1))][0], (n) => JSON.stringify([mk(n), mk(n + 1)]));
row("WeakMap constructor, entry getters allocate", (n) => { let seen: any; class M extends WeakMap { set(k: any, v: any): any { churn(); seen = [k, v]; return super.set(k, v); } } const m = new M(tagged(n, getters(n), 1)); return [seen, m.get(seen[0])]; }, (n) => JSON.stringify([[mk(n), mk(n + 1)], mk(n + 1)]));
row("for-of, body throws, the live iterator is closed", (n) => closing(n, () => { for (const x of tagged(n, 1, 5)) { churn(); if (x) throw mk(n + 1); } }), wantClosed);
row("Intl.ListFormat, bad element", (n) => { const e = caught(() => new Intl.ListFormat("en").format({ [Symbol.iterator]: () => { let i = 0; return { next: () => { churn(); return { value: i++ < 2 ? "a" + i : n, done: false }; }, return: () => { churn(); return {}; } }; } } as any)); return e.name; }, () => "TypeError");
row("Object.fromEntries, key throws", (n) => caught(() => Object.fromEntries({ [Symbol.iterator]: () => { let i = 0; return { next: () => ({ value: [{ toString() { throw mk(n); } }, 2], done: i++ > 2 }), return: () => { churn(); return {}; } }; } } as any)), want);
row("iterator helper, callback throws", (n) => caught(() => { function* g(): any { try { yield 1; yield 2; } finally { churn(); } } (g() as any).map(() => { throw mk(n); }).next(); }), want);
row("iterator helper forEach, callback throws", (n) => caught(() => { function* g(): any { try { yield 1; yield 2; } finally { churn(); } } (g() as any).forEach(() => { throw mk(n); }); }), want);
row("iterator helper find returns the element", (n) => { function* g(): any { try { yield mk(n); yield 2; } finally { churn(); } } return (g() as any).find((x: any) => x.again === n + 1); }, want);
row("iterator helper reduce, callback throws", (n) => caught(() => { function* g(): any { try { yield 1; yield 2; } finally { churn(); } } (g() as any).reduce(() => { throw mk(n); }, 0); }), want);
row("iterator helper flatMap, callback throws", (n) => caught(() => { function* g(): any { try { yield 1; yield 2; } finally { churn(); } } (g() as any).flatMap(() => { throw mk(n); }).next(); }), want);

// --- generators
function* g1(n: number): any { try { yield 1; } finally { churn(); } }
function* g2(n: number): any { try { yield 1; } finally { churn(); yield "in finally"; churn(); } }
function* g3(n: number): any { try { try { yield 1; } finally { churn(); } } finally { churn(); } }
function* g4(n: number): any { try { yield 1; throw mk(n); } finally { churn(); } }
function* g5(n: number): any { try { yield 1; return mk(n); } finally { churn(); } }
function* g6(n: number): any { try { yield 1; return mk(n); } finally { churn(); yield 2; churn(); } }
function* g7(n: number): any { yield* g1(n); }
function* g8(n: number): any { try { throw mk(n); } catch (e: any) { yield 1; churn(); throw e; } finally { churn(); } }
function* g9(n: number): any { try { yield 1; } finally { churn(); yield mk(n + 7); churn(); yield "again" + n; churn(); } }
row("gen.return(v)", (n) => { const g = g1(n); g.next(); return g.return(mk(n)).value; }, want);
row("gen.return(v), nested finallys", (n) => { const g = g3(n); g.next(); return g.return(mk(n)).value; }, want);
row("gen.return(v), yielding finally", (n) => { const g = g2(n); g.next(); g.return(mk(n)); churn(); return g.next().value; }, want);
row("gen.return(v) through yield*", (n) => { const g = g7(n); g.next(); return g.return(mk(n)).value; }, want);
row("gen.throw(e)", (n) => { const g = g1(n); g.next(); return caught(() => g.throw(mk(n))); }, want);
row("gen.throw(e), nested finallys", (n) => { const g = g3(n); g.next(); return caught(() => g.throw(mk(n))); }, want);
row("gen.throw(e), yielding finally", (n) => { const g = g2(n); g.next(); g.throw(mk(n)); churn(); return caught(() => g.next()); }, want);
row("gen.throw(e) through yield*", (n) => { const g = g7(n); g.next(); return caught(() => g.throw(mk(n))); }, want);
row("throw in a generator body", (n) => { const g = g4(n); g.next(); return caught(() => g.next()); }, want);
row("return in a generator body", (n) => { const g = g5(n); g.next(); return g.next().value; }, want);
row("return in a generator body, yielding finally", (n) => { const g = g6(n); g.next(); g.next(); churn(); return g.next().value; }, want);
row("rethrow in a generator catch", (n) => { const g = g8(n); g.next(); return caught(() => g.next()); }, want);
// The finally yields twice and allocates around each yield: the pending return
// value / throw is held across both suspensions, and so is the value it yields.
row("gen.return(v), finally yields twice and allocates", (n) => { const g = g9(n); g.next(); const a = g.return(mk(n)); churn(); const b = g.next(); churn(); const c = g.next(); churn(); return [a.value, b.value, c.value, c.done]; }, (n) => JSON.stringify([mk(n + 7), "again" + n, mk(n), true]));
row("gen.throw(e), finally yields twice and allocates", (n) => { const g = g9(n); g.next(); const a = g.throw(mk(n)); churn(); const b = g.next(); churn(); return [a.value, b.value, caught(() => g.next())]; }, (n) => JSON.stringify([mk(n + 7), "again" + n, mk(n)]));

// --- async functions and async generators
async function arow(name: string, f: (n: number) => Promise<any>, expect: (n: number) => string): Promise<void> {
  const out: any[] = [];
  for (let n = 0; n < 4; n++) {
    try { out.push(await f(n)); } catch (e: any) { out.push(e); }
  }
  churn();
  row(name, (n) => out[n], expect);
}
const tick = () => new Promise<void>((r) => setTimeout(r, 0));
async function a1(n: number): Promise<any> { try { await null; throw mk(n); } finally { churn(); } }
async function a2(n: number): Promise<any> { try { await null; throw mk(n); } finally { churn(); await tick(); churn(); } }
async function a3(n: number): Promise<any> { try { await null; return mk(n); } finally { churn(); } }
async function a4(n: number): Promise<any> { try { await null; return mk(n); } finally { churn(); await tick(); churn(); } }
async function a5(n: number): Promise<any> { try { await Promise.reject(mk(n)); } finally { churn(); } }
async function a6(n: number): Promise<any> { try { try { await Promise.reject(mk(n)); } finally { churn(); await tick(); } } finally { churn(); } }
async function a7(n: number): Promise<any> { try { throw mk(n); } finally { churn(); } }
async function a8(n: number): Promise<any> { try { await Promise.reject(1); } catch { throw mk(n); } finally { churn(); await tick(); churn(); } }
function aiter(onReturn: () => any): any { return { [Symbol.asyncIterator]() { let i = 0; return { async next() { return { value: mk(i++), done: false }; }, async return() { onReturn(); await tick(); onReturn(); return {}; } }; } }; }
async function a9(n: number): Promise<any> { for await (const x of aiter(close)) { if (x) throw mk(n); } }
async function a10(n: number): Promise<any> { for await (const x of aiter(close)) { if (x) return mk(n); } }
async function* ag(): any { try { yield 1; } finally { churn(); await tick(); churn(); } }
async function a11(n: number): Promise<any> { const g = ag(); await g.next(); return (await g.return(mk(n))).value; }
async function a12(n: number): Promise<any> { const g = ag(); await g.next(); await g.throw(mk(n)); }
async function a13(n: number): Promise<any> { for (const x of iter(5, close)) { await null; if (x) throw mk(n); } }
async function main(): Promise<void> {
  await arow("async throw", a1, want);
  await arow("async throw, awaiting finally", a2, want);
  await arow("async return", a3, want);
  await arow("async return, awaiting finally", a4, want);
  await arow("async rejected await", a5, want);
  await arow("async rejected await, nested finallys", a6, want);
  await arow("async throw before any await", a7, want);
  await arow("async catch throws, awaiting finally", a8, want);
  await arow("for await, body throws", a9, want);
  await arow("for await, body returns", a10, want);
  await arow("async gen.return(v)", a11, want);
  await arow("async gen.throw(e)", a12, want);
  await arow("for-of in async, body throws", a13, want);
  console.log("rows", rows, "wrong", bad);
}
main();
