// Every way out of a try inside another try runs its finally once.
const log: string[] = [];
const show = (n: string, f: () => any) => { let r: any; try { r = JSON.stringify(f()); } catch (e: any) { r = "threw " + (e?.message ?? e); } console.log(n, r, log.join("|")); log.length = 0; };
const drain = (i: any) => { const o: any[] = []; for (let k = 0; k < 12; k++) { const r = i.next(); o.push([r.value, r.done]); if (r.done) break; } return o; };
function* a(): any { try { try { yield 1; return "r"; } finally { log.push("in"); } } finally { log.push("out"); } }
show("return thru", () => drain(a()));
function* b(): any { for (let n = 0; n < 3; n++) { try { try { yield n; if (n === 1) break; if (n === 0) continue; } finally { log.push("in" + n); } } catch (e) { log.push("never"); } log.push("tail" + n); } return "end"; }
show("break/continue", () => drain(b()));
function* c(): any { try { try { yield 1; } finally { return "fin"; } } finally { log.push("out"); } }
show("return in finally", () => drain(c())); { const i = c(); i.next(); show("return in finally, return()", () => i.return(5)); show("next", () => i.next()); } { const i = c(); i.next(); show("return in finally, throw()", () => i.throw(new Error("x"))); }
function* d(): any { outer: for (let n = 0; n < 3; n++) { for (const x of [1, 2]) { try { try { yield [n, x]; if (n === 0) continue outer; if (n === 1) break outer; } finally { log.push("in" + n + x); } } finally { log.push("out" + n + x); } } } return "end"; }
show("labeled", () => drain(d()));
function* e(): any { try { try { throw new Error("t"); } finally { log.push("in"); } } catch (e: any) { yield "caught " + e.message; } }
show("throw in first state", () => drain(e()));
function* f(): any { try { try { yield 1; } finally { log.push("in"); throw new Error("f"); } } catch (e: any) { log.push("c"); yield "caught " + e.message; } return "end"; }
{ const i = f(); i.next(); show("f return", () => i.return(5)); show("f next", () => i.next()); show("f next", () => i.next()); }
{ const i = f(); i.next(); show("f throw", () => i.throw(new Error("x"))); show("f next", () => i.next()); }
show("f drain", () => drain(f()));
function* g(): any { for (let n = 0; n < 2; n++) { try { try { yield n; } finally { if (n === 0) throw new Error("f" + n); log.push("n" + n); } } catch (e: any) { log.push(e.message); } } }
{ const i = g(); i.next(); show("g return", () => i.return(5)); show("g return", () => i.return(6)); show("g next", () => i.next()); }
function* h(): any { try { try { try { yield 1; } finally { log.push("1"); throw new Error("f1"); } } finally { log.push("2"); throw new Error("f2"); } } catch (e: any) { yield e.message; } }
{ const i = h(); i.next(); show("h return", () => i.return(5)); }
function* m(): any { try { try { yield 1; } finally { log.push("in"); } } catch (e) { log.push("never"); } yield "no"; }
{ const i = m(); i.next(); show("m return", () => i.return(5)); show("m next", () => i.next()); }
function* q(): any { const fns: any[] = []; for (let n = 0; n < 3; n++) { try { try { let k = n * 2; fns.push(() => k); yield n; } finally { let z = n; fns.push(() => z); } } catch (e) {} } return fns.map((x) => x()); }
show("closures", () => drain(q()));
function* w(): any { try { while (true) { try { yield 1; break; } finally { log.push("w"); continue; } } } finally { log.push("out"); } }
{ const i = w(); i.next(); show("continue in finally, return()", () => i.return(5)); show("w next", () => i.next()); }
function* sw(): any { for (const x of [1, 2, 3]) { try { switch (x) { case 1: try { yield "a"; break; } finally { log.push("s1"); } case 2: try { yield "b"; continue; } finally { log.push("s2"); } default: yield "d"; } } catch (e) {} log.push("t" + x); } }
show("switch", () => drain(sw()));
async function as1(): Promise<any> { try { try { await 1; return "r"; } finally { log.push("in"); } } finally { log.push("out"); } }
async function as2(): Promise<any> { for (const x of [1, 2]) { try { try { await x; if (x === 1) continue; return x; } finally { log.push("in" + x); } } catch (e) {} } }
async function* ag(): any { try { try { yield 1; return "r"; } finally { log.push("in"); } } finally { log.push("out"); } }
(async () => { const r = await as1(); show("as1", () => r); const r2 = await as2(); show("as2", () => r2);
 { const i = ag(); await i.next(); const r = await i.next(); show("ag next", () => r); } { const i = ag(); await i.next(); const r = await i.return(5); show("ag return", () => r); const r2 = await i.next(); show("ag next", () => r2); } })();

