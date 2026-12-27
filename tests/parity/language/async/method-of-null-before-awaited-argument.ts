// A method call on null throws before it evaluates an argument that suspends.
const t = (l: string, f: () => any) => { try { console.log(l, f()); } catch (e: any) { console.log(l, e.constructor.name, e.message); } };
const log: string[] = []; const f = async () => { log.push("f"); return 1; }; const fs = () => { log.push("fs"); return 1; };
const M: any = { n: null, u: undefined, o: {} };
async function ta(l: string, g: () => Promise<any>) { log.length = 0; try { console.log(l, await g()); } catch (e: any) { console.log(l, e.constructor.name, e.message); } console.log("  log", log.join()); }
await ta("nullx", async () => { const z = M.n; z.x(await f()); }); await ta("undefx", async () => { const z = M.u; z.x(await f()); });
await ta("objx", async () => { const z = M.o; z.x(await f()); }); await ta("null sync", async () => { const z = M.n; z.x(fs()); }); await ta("null elem", async () => { const z = M.n; const k = "x"; z[k](await f()); });
await ta("null opt", async () => { const z = M.n; return z?.x(await f()); }); await ta("null deep", async () => { const z = M.o; z.a.b(await f()); }); await ta("null two", async () => { const z = M.n; z.x(fs(), await f()); });
await ta("getter", async () => { const z: any = { get x() { log.push("get"); return (v: any) => v; } }; return z.x(await f()); });
await ta("changed", async () => { const z: any = { x: () => "old" }; return z.x((z.x = () => "new", await f())); }); await ta("this", async () => { const z: any = { v: 3, x(a: any) { return this.v + a; } }; return z.x(await f()); });
await ta("null new", async () => { const z = M.n; return new z.x(await f()); }); await ta("null spread", async () => { const z = M.n; return z.x(...[await f()]); });
function* gen(): any { const z = M.n; z.x(yield 1); } t("gen", () => { const g = gen(); const a = g.next(); return [a.value]; });
t("gen2", () => { const g = gen(); g.next(); return g.next(2); });
await ta("null set", async () => { const z = M.n; z.x = await f(); }); await ta("null tmpl", async () => { const z = M.n; return z.push(await f()); }); await ta("null toString", async () => { const z = M.n; return z.toString(await f()); });
export {};
