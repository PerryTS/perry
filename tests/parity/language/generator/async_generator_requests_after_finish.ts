// next(), return() and throw() on an async generator that has finished, was
// finished by return(), or never started: no handler of its body runs again.
const show = async (n: string, p: () => Promise<any>) => { try { console.log(n, JSON.stringify(await p())); } catch (e: any) { console.log(n, "rejects", e?.message ?? e); } };
async function* a(): any { try { yield 1; } catch (e: any) { console.log("caught", e); yield 2; } }
async function* b(): any { try { yield 1; } finally { console.log("finally"); } }
async function* c(): any { yield 1; try { yield 2; } catch (e) { console.log("caught c", e); } finally { await 0; console.log("finally c"); } }
async function* d(): any { for (let i = 0; i < 2; i++) { try { yield i; } catch (e) { console.log("caught d", e); } } }
function* s(): any { try { yield 1; } catch (e) { console.log("sync caught", e); yield 2; } }
(async () => {
  for (const [n, f] of Object.entries({ a, b, c, d })) {
    let it = f(); for (let r = await it.next(); !r.done; r = await it.next());
    await show(n + " finished throw", () => it.throw("x")); await show(n + " then next", () => it.next()); await show(n + " then return", () => it.return(7)); await show(n + " throw again", () => it.throw("y"));
    it = f(); await it.next(); await show(n + " return", () => it.return(5)); await show(n + " returned throw", () => it.throw("x")); await show(n + " next", () => it.next());
    it = f(); await show(n + " unstarted throw", () => it.throw("x")); await show(n + " next", () => it.next()); await show(n + " throw", () => it.throw("z"));
    it = f(); await it.next(); const all = [it.next(), it.next(), it.next(), it.throw("q")]; console.log(n, "queued", JSON.stringify(await Promise.allSettled(all)));
  }
  const g = s(); g.next(); g.next(); try { g.throw("x"); } catch (e) { console.log("sync", e); }
})();
