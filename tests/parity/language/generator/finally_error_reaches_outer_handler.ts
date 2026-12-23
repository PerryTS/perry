// An error thrown by a finally block, or by closing an iterator, belongs to the
// enclosing handlers of the generator, whichever completion runs the finally.
const log: string[] = [];
const show = (n: string, f: () => any) => { let r: any; try { r = JSON.stringify(f()); } catch (e: any) { r = "threw " + (e?.message ?? e); } console.log(n, r, log.join("|")); log.length = 0; };
function* a() { try { try { yield 1; } finally { log.push("in"); throw new Error("f"); } } catch (e: any) { log.push("c"); yield "caught " + e.message; } return "end"; }
{ const i = a(); i.next(); show("a return", () => i.return(5 as any)); show("a next", () => i.next()); show("a next", () => i.next()); }
{ const i = a(); i.next(); show("a throw", () => i.throw(new Error("x"))); show("a next", () => i.next()); }
function* b() { try { try { yield 1; } finally { log.push("in"); throw new Error("f"); } } finally { log.push("out"); } }
{ const i = b(); i.next(); show("b return", () => i.return(5 as any)); show("b next", () => i.next()); }
{ const i = b(); i.next(); show("b throw", () => i.throw(new Error("x"))); }
const bad = { [Symbol.iterator]() { return { next: () => ({ value: 1, done: false }), return() { log.push("close"); throw new Error("close"); } }; } } as any;
function* c() { try { for (const x of bad) yield x; } catch (e: any) { log.push("c"); yield "caught " + e.message; } return "end"; }
{ const i = c(); i.next(); show("c return", () => i.return(5 as any)); show("c next", () => i.next()); }
{ const i = c(); i.next(); show("c throw", () => i.throw(new Error("x"))); }
function* d() { try { const [x, y] = [yield 1, 2]; for (const q of bad) { try { yield q; } finally { log.push("body"); } } } catch (e: any) { return "caught " + e.message; } finally { log.push("out"); } }
{ const i = d(); i.next(); i.next(); show("d return", () => i.return(5 as any)); }
function* e() { try { try { yield 1; throw new Error("body"); } finally { log.push("in"); throw new Error("f"); } } catch (e: any) { yield "caught " + e.message; } }
{ const i = e(); i.next(); show("e next", () => i.next()); }
function* f() { try { try { yield 1; } finally { log.push("in"); yield "fin"; throw new Error("f"); } } catch (e: any) { yield "caught " + e.message; } }
{ const i = f(); i.next(); show("f return", () => i.return(5 as any)); show("f next", () => i.next()); }
function* g() { for (let n = 0; n < 2; n++) { try { try { yield n; } finally { if (n === 0) throw new Error("f" + n); log.push("n" + n); } } catch (e: any) { log.push(e.message); } } }
{ const i = g(); i.next(); show("g return", () => i.return(5 as any)); show("g return", () => i.return(6 as any)); }
function* h() { try { try { try { yield 1; } finally { log.push("1"); throw new Error("f1"); } } finally { log.push("2"); throw new Error("f2"); } } catch (e: any) { yield e.message; } }
{ const i = h(); i.next(); show("h return", () => i.return(5 as any)); }
function* k() { try { try { yield 1; } finally { log.push("in"); } } finally { log.push("out"); } }
{ const i = k(); i.next(); show("k return", () => i.return(5 as any)); }
function* l() { try { try { yield 1; } finally { return "inner"; } } finally { log.push("out"); } }
{ const i = l(); i.next(); show("l return", () => i.return(5 as any)); }
function* m() { try { try { yield 1; } finally { log.push("in"); } } catch (e) { log.push("never"); } yield "no"; }
{ const i = m(); i.next(); show("m return", () => i.return(5 as any)); show("m next", () => i.next()); }
async function p(kind: string) { try { try { await Promise.reject(new Error("x")); } finally { log.push("in"); if (kind === "t") throw new Error("f"); } } catch (e: any) { return "caught " + e.message; } }
async function p2() { try { try { await 1; throw new Error("x"); } finally { log.push("in"); throw new Error("f"); } } catch (e: any) { return "caught " + e.message; } }
async function* ag() { try { try { yield 1; } finally { log.push("in"); throw new Error("f"); } } catch (e: any) { yield "caught " + e.message; } }
async function* ag2() { try { for (const x of bad) yield x; } catch (e: any) { yield "caught " + e.message; } }
(async () => {
  for (const [n, q] of [["p", () => p("")], ["p t", () => p("t")], ["p2", p2]] as any) { const r = await q().catch((e: any) => "rejected " + e.message); show(n, () => r); }
  for (const [n, q] of [["ag", ag], ["ag2", ag2]] as any) for (const op of ["return", "throw"]) { const i = q(); await i.next(); const r = await i[op](new Error("arg")).catch((e: any) => "rejected " + e.message); show(n + " " + op, () => r); const r2 = await i.next().catch((e: any) => "rejected " + e.message); show(n + " next", () => r2); }
})();
