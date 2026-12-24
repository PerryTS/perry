// Each entry into a catch clause creates new bindings, also when the clause
// (or its try) suspends: a closure made in one entry keeps that entry's value.
type R = any[];
const read = (r: R) => r.map((f) => f());
const end = (g: any): any => { let s = g.next(); while (!s.done) s = g.next(); return s.value; };
function* param(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { throw { k }; } catch (e: any) { r.push(() => e); yield e.k; } } return read(r); }
function* paramAfter(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { throw { k }; } catch (e: any) { yield e.k; r.push(() => e); } } return read(r); }
function* yieldInTry(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { yield k; throw { k }; } catch (e: any) { r.push(() => e); } } return read(r); }
function* yieldInFinally(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { throw { k }; } catch (e: any) { r.push(() => e); } finally { yield k; } } return read(r); }
function* reassigned(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { throw { k }; } catch (e: any) { r.push(() => e); yield 0; e = { w: k }; yield 1; } } return read(r); }
function* closureWrites(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { throw k; } catch (e: any) { const inc = () => { e = e + 10; return e; }; yield 0; inc(); r.push(() => [e, inc()]); yield e; } } return [read(r), read(r)]; }
function* objPattern(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { throw { k, q: [k, k * 2] }; } catch ({ k: a, q: [, b], z = a + 1 }: any) { r.push(() => [a, b, z]); yield a; } } return read(r); }
function* arrPattern(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { throw [k, k + 1, k + 2]; } catch ([a, ...rest]: any) { r.push(() => [a, rest]); yield a; } } return read(r); }
function* patternWritten(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { throw { a: k }; } catch ({ a }: any) { r.push(() => a); yield a; a = a + 100; } } return read(r); }
function* innerLet(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { throw k; } catch (e: any) { let v = e * 2; const c = [e]; r.push(() => [v, c]); yield v; v += 100; } } return read(r); }
function* innerFunction(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { throw k; } catch (e: any) { function get() { return e; } r.push(get); yield e; } } return read(r); }
function* innerFunctionLet(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { throw k; } catch { const v = k * 3; function get() { return v; } yield v; r.push(get); } } return read(r); }
function* innerClass(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { throw k; } catch (e: any) { class C { v() { return e; } static s = e * 5; } r.push(() => [new C().v(), C.s]); yield e; } } return read(r); }
function* nested(): any { const r: R = []; for (let k = 0; k < 2; k++) { try { throw "o" + k; } catch (e: any) { for (let j = 0; j < 2; j++) { try { throw "i" + k + j; } catch (f: any) { r.push(() => e + f); yield f; } } } } return read(r); }
function* shadow(): any { const r: R = []; for (let k = 0; k < 3; k++) { const e = "outer" + k; try { throw k; } catch (e: any) { r.push(() => e); yield e; } r.push(() => e); } return read(r); }
function* whileLoop(): any { const r: R = []; let k = 0; while (k < 3) { try { throw k; } catch (e: any) { r.push(() => e); yield e; if (e === 1) { k++; continue; } } k++; } return read(r); }
function* doLoop(): any { const r: R = []; let k = 0; do { try { throw k; } catch (e: any) { r.push(() => e); yield e; } } while (++k < 3); return read(r); }
function* forOf(): any { const r: R = []; for (const k of [5, 6, 7]) { try { throw k; } catch (e: any) { r.push(() => e + k); yield e; } } return read(r); }
function* labeled(): any { const r: R = []; outer: for (let k = 0; k < 3; k++) { for (;;) { try { throw k; } catch (e: any) { r.push(() => e); yield e; continue outer; } } } return read(r); }
function* rethrown(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { try { throw { k }; } catch (e: any) { r.push(() => e); yield 0; throw e; } } catch (e2: any) { r.push(() => e2); yield 1; } } return [read(r), r[0]() === r[1](), r[2]() === r[3]()]; }
function* shared(): any { const r: R = []; for (let k = 0; k < 2; k++) { try { throw k; } catch (e: any) { r.push(() => e, () => (e += 10)); yield e; } } const a = read(r); return [a, read(r)]; }
function* thrownIn(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { yield k; } catch (e: any) { r.push(() => e); yield "c" + e; } } return read(r); }
function* labeledTry(): any { const r: R = []; for (let k = 0; k < 3; k++) { l: try { throw k; } catch (e: any) { r.push(() => e); yield e; if (e < 5) break l; r.push(null); } } return read(r); }
function* single(): any { let f: any; try { throw 1; } catch (e: any) { f = () => e; yield 0; e = 2; } return f(); }
function* varInCatch(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { throw k; } catch (e: any) { var v = e; r.push(() => v); yield e; } } return read(r); }
for (const [n, g] of Object.entries({ param, paramAfter, yieldInTry, yieldInFinally, reassigned, closureWrites, objPattern, arrPattern, patternWritten, innerLet, innerFunction, innerFunctionLet, innerClass, nested, shadow, whileLoop, doLoop, forOf, labeled, rethrown, shared, labeledTry, single, varInCatch })) console.log(n, JSON.stringify(end((g as any)())));
{ const g = thrownIn(); let s = g.next(); let i = 0; while (!s.done) s = typeof s.value === "number" ? g.throw("t" + i++) : g.next(); console.log("thrownIn", JSON.stringify(s.value)); }
class K { *m(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { throw k; } catch (e: any) { r.push(() => [e, this instanceof K]); yield e; } } return read(r); } async n(): Promise<any> { const r: R = []; for (let k = 0; k < 3; k++) { try { throw k; } catch (e: any) { r.push(() => [e, this instanceof K]); await e; } } return read(r); } }
console.log("method", JSON.stringify(end(new K().m())));
async function aParam(): Promise<any> { const r: R = []; for (let k = 0; k < 3; k++) { try { throw { k }; } catch (e: any) { r.push(() => e); await null; } } return read(r); }
async function aRejected(): Promise<any> { const r: R = []; for (let k = 0; k < 3; k++) { try { await Promise.reject(k); } catch (e: any) { r.push(() => e); } } return read(r); }
async function aWritten(): Promise<any> { const r: R = []; for (let k = 0; k < 3; k++) { try { await Promise.reject(k); } catch (e: any) { r.push(() => e); await null; e += 50; } } return read(r); }
async function aPattern(): Promise<any> { const r: R = []; for (let k = 0; k < 3; k++) { try { throw { a: k, b: [k] }; } catch ({ a, b: [c] }: any) { r.push(() => [a, c]); await null; } } return read(r); }
const aArrow = async (): Promise<any> => { const r: R = []; for (let k = 0; k < 3; k++) { try { throw k; } catch (e: any) { r.push(() => e); await null; } } return read(r); };
async function* aGen(): any { const r: R = []; for (let k = 0; k < 3; k++) { try { throw k; } catch (e: any) { r.push(() => e); await null; yield e; } } yield read(r); }
async function aFinally(): Promise<any> { const r: R = []; for (let k = 0; k < 3; k++) { try { await Promise.reject(k); } catch (e: any) { r.push(() => e); } finally { await null; } } return read(r); }
(async () => {
  for (const [n, f] of Object.entries({ aParam, aRejected, aWritten, aPattern, aArrow, aFinally })) console.log(n, JSON.stringify(await (f as any)()));
  let last: any; for await (const v of aGen()) last = v; console.log("aGen", JSON.stringify(last));
  console.log("aMethod", JSON.stringify(await new K().n()));
})();
