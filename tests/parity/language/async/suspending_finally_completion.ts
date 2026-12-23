// A `finally` that suspends finishes the completion it was entered with, not
// one that another `finally` of the function left behind or still holds.
const run = async (name: string, f: () => any) => { try { console.log(name, JSON.stringify(await f())); } catch (e: any) { console.log(name, "REJECT", e.message ?? e); } };
const w = (v: any) => new Promise((r) => setTimeout(() => r(v), 1));
const all = (it: Iterator<any>) => { const out: any[] = []; try { for (let r = it.next(); ; r = it.next()) { out.push(r.value); if (r.done) break; } } catch (e: any) { out.push("throws " + (e.message ?? e)); } return out; };
(async () => {
  await run("throwing finally, caught", async () => { try { try { await Promise.reject(new Error("x")); } finally { throw new Error("f"); } } catch {} try { await 1; } finally { await 2; } return "done"; });
  await run("suspending finally throws, caught", async () => { try { try { throw new Error("x"); } finally { await w(0); throw new Error("f"); } } catch {} try { await 1; } finally { await 2; } return "done"; });
  await run("return replaced by a throw", async () => { try { try { return "value"; } finally { await 0; throw new Error("release"); } } catch {} try { await 1; } finally { await 2; } return "fallback"; });
  await run("retry", async () => { const log: any[] = []; for (let i = 0; i < 3; i++) { try { try { await w(1); throw new Error("busy" + i); } finally { await 0; if (i < 2) throw new Error("rel" + i); } } catch (e: any) { log.push(e.message); } try { await 1; } finally { await 2; } } return log; });
  await run("break out of finally", async () => { for (;;) { try { throw new Error("x"); } finally { await 0; break; } } try { await 1; } finally { await 2; } return "done"; });
  await run("continue out of finally", async () => { let n = 0; while (n < 3) { try { n++; throw new Error("x"); } finally { await 0; continue; } } try { await 1; } finally { await 2; } return n; });
  await run("catch inside a finally", async () => { const log: any[] = []; try { try { throw new Error("A"); } finally { try { await 1; throw new Error("B"); } catch (e: any) { log.push(e.message); } await 2; log.push("rest"); } } catch (e: any) { log.push(e.message); } return log; });
  await run("finally inside a finally", async () => { const log: any[] = []; try { try { throw new Error("A"); } finally { try { await 1; log.push("in"); } finally { await 2; log.push("inner"); } log.push("rest"); } } catch (e: any) { log.push(e.message); } return log; });
  await run("return through a nested finally", async () => { const log: any[] = []; const f = async () => { try { return "A"; } finally { try { await 1; } finally { await 2; log.push("inner"); } log.push("rest"); } }; return [await f(), log]; });
  await run("throw caught inside, return kept", async () => { const log: any[] = []; const f = async () => { try { return "A"; } finally { try { try { throw new Error("B"); } finally { await 1; log.push("b"); } } catch (e: any) { log.push(e.message); } await 3; log.push("rest"); } }; return [await f(), log]; });
  await run("three deep", async () => { const log: any[] = []; try { try { throw new Error("A"); } finally { try { throw new Error("B"); } catch { try { await 1; } finally { try { await 2; } finally { await 3; log.push(3); } log.push(2); } log.push(1); } finally { await 4; log.push(4); } log.push(5); } } catch (e: any) { log.push(e.message); } return log; });
  await run("nested throw replaces", async () => { try { throw new Error("A"); } finally { try { await 1; throw new Error("B"); } finally { await 2; } } });
  await run("return in catch", async () => { const log: any[] = []; const f = async () => { try { try { throw new Error("x"); } finally { await 0; throw new Error("y"); } } catch { try { return "r"; } finally { await 1; log.push("c"); } } }; return [await f(), log]; });
  function* g(): any { try { try { yield 1; } finally { yield 2; throw new Error("f"); } } catch {} try { yield 3; } finally { yield 4; } return "done"; }
  console.log("generator", all(g()));
  { const it = g(); it.next(); console.log("generator return", it.return("r"), all(it)); }
  { const it = g(); it.next(); console.log("generator throw", it.throw(new Error("t")), all(it)); }
  function* h(): any { try { yield 1; } finally { try { yield 2; } finally { yield 3; } yield 4; } }
  { const it = h(); it.next(); console.log("nested return", it.return("r"), all(it)); }
  { const it = h(); it.next(); try { const first = it.throw(new Error("t")); console.log("nested throw", first, all(it)); } catch (x: any) { console.log("escaped", x.message); } }
  { const it = h(); it.next(); it.return("r"); console.log("return twice", it.return("s"), all(it)); }
  async function* ag(): any { try { try { yield 1; } finally { await 0; throw new Error("f"); } } catch {} try { yield 3; } finally { await 4; } }
  { const out: any[] = []; for await (const v of ag()) out.push(v); console.log("async generator", out); }
})();
