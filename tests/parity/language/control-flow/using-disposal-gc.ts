// Disposal of `using` and `await using` resources keeps the pending
// completion, the disposers and the errors, however much a disposer allocates.
let sink = 0;
function churn(): void { let keep: any[] = []; for (let i = 0; i < 60000; i++) { keep.push({ i, s: "s" + i, a: [i, i + 1] }); if (keep.length > 500) { sink += keep.length; keep = []; } } sink += keep.length; }
const mk = (n: number): any => ({ again: n + 1, s: "re" + n, deep: { list: [n, "x" + n] } });
const D = (Symbol as any).dispose; const AD = (Symbol as any).asyncDispose;
const res = (log: any[], id: any, thrown?: any): any => ({ [D]() { churn(); log.push(id); if (thrown) throw thrown; } });
const ares = (log: any[], id: any, thrown?: any): any => ({ async [AD]() { churn(); await null; churn(); log.push(id); if (thrown) throw thrown; } });
const show = (e: any): any => e && e.constructor && e.constructor.name === "SuppressedError" ? { sup: [show(e.error), show(e.suppressed)] } : e;
function run(name: string, f: (log: any[]) => any): void { const out: any[] = []; for (let n = 0; n < 3; n++) { const log: any[] = []; let r: any; try { r = f(log); churn(); r = ["value", r]; } catch (e: any) { churn(); r = ["threw", show(e)]; } out.push([r, log]); } console.log(name, JSON.stringify(out)); }
async function arun(name: string, f: (log: any[]) => Promise<any>): Promise<void> { const out: any[] = []; for (let n = 0; n < 3; n++) { const log: any[] = []; let r: any; try { r = await f(log); churn(); r = ["value", r]; } catch (e: any) { churn(); r = ["threw", show(e)]; } out.push([r, log]); } console.log(name, JSON.stringify(out)); }
run("using, body throws", (log) => { using a = res(log, mk(1)); throw mk(2); });
run("using, body returns", (log) => { using a = res(log, mk(1)); return mk(3); });
run("using, two resources, body throws", (log) => { using a = res(log, mk(1)); using b = res(log, mk(2)); throw mk(4); });
run("using, disposer throws over body", (log) => { using a = res(log, 1, mk(5)); throw mk(6); });
run("using, two disposers throw", (log) => { using a = res(log, 1, mk(5)); using b = res(log, 2, mk(7)); throw mk(6); });
run("using, disposer throws over return", (log) => { using a = res(log, 1, mk(5)); return mk(6); });
run("using in a loop, break and continue", (log) => { const r: any[] = []; for (let k = 0; k < 3; k++) { using a = res(log, mk(k)); r.push(mk(k)); if (k < 1) continue; if (k === 1) break; } return r; });
run("DisposableStack", (log) => { const s = new (globalThis as any).DisposableStack(); s.defer(() => { churn(); log.push(mk(1)); }); s.adopt(mk(9), (v: any) => { churn(); log.push(v); }); s.use(res(log, mk(2))); s.dispose(); });
run("DisposableStack, getter for the method", (log) => { const s = new (globalThis as any).DisposableStack(); for (let k = 0; k < 20; k++) { const r: any = { k, get [D]() { churn(); return function (this: any) { log.push(this.k); }; } }; s.use(r); } s.dispose(); });
run("DisposableStack, a disposer throws", (log) => { const s = new (globalThis as any).DisposableStack(); s.defer(() => { churn(); throw mk(8); }); s.dispose(); });
run("SuppressedError keeps its errors", () => { const out: any[] = []; for (let k = 0; k < 300; k++) { const e = new (globalThis as any).SuppressedError(mk(k), mk(k + 1), "m" + k); out.push([e.error.again, e.suppressed.deep.list[1], e.message]); } return out; });
(async () => {
  await arun("await using, body throws", async (log) => { await using a = ares(log, mk(1)); throw mk(2); });
  await arun("await using, body returns", async (log) => { await using a = ares(log, mk(1)); return mk(3); });
  await arun("await using, disposer throws over body", async (log) => { await using a = ares(log, 1, mk(5)); await using b = ares(log, 2, mk(7)); throw mk(6); });
  await arun("using in async, body throws", async (log) => { await null; using a = res(log, mk(1)); await null; throw mk(2); });
  // The disposers do not suspend here: the resources and the adopted value are
  // what is held across them.
  await arun("AsyncDisposableStack", async (log) => { const s = new (globalThis as any).AsyncDisposableStack(); s.defer(() => { churn(); log.push(mk(1)); }); s.adopt(mk(9), (v: any) => { churn(); log.push(v); }); s.use(res(log, mk(2))); await s.disposeAsync(); });
})();
