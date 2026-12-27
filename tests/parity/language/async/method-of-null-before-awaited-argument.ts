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
// The same for a receiver whose declared type picks the operation, and for one that changes meanwhile.
const N: any = null, U: any = undefined;
class Typed { static list: number[] = N; #own: number[] = N; set: Set<number> = N; async own() { this.#own.push(await f()); } async field() { this.set.add(await f()); } }
await ta("array push", async () => { const z: number[] = N; z.push(await f()); }); await ta("array undefined", async () => { const z: number[] = U; z.push(1, await f()); }); await ta("array spread", async () => { const z: number[] = N; z.push(...[await f()]); });
await ta("array map", async () => { const z: number[] = N; return z.map(await f() as any); }); await ta("array indexOf", async () => { const z: number[] | null = N; return z!.indexOf(await f()); }); await ta("array splice", async () => { const z: number[] = N; z.splice(await f(), 1); });
await ta("map set", async () => { const z: Map<string, number> = N; z.set("a", await f()); }); await ta("map get", async () => { const z: Map<number, number> = U; return z.get(await f()); }); await ta("set add", async () => { const z: Set<number> = N; z.add(await f()); }); await ta("date", async () => { const z: Date = N; z.setTime(await f()); });
await ta("static", async () => { Typed.list.push(await f()); }); await ta("private", () => new Typed().own()); await ta("field", () => new Typed().field()); await ta("typed opt", async () => { const z: number[] = N, m: Map<number, number> = N; return [z?.push(await f()), m?.get(await f())]; });
await ta("array changed", async () => { let z = [1]; const old = z; z.push(await (async () => { z = [9]; return 2; })()); return [z, old]; }); await ta("array cleared", async () => { let z = [1]; const old = z; z.push(await (async () => { z = N; return 2; })()); return [z, old]; });
await ta("splice changed", async () => { let z = [1, 2]; const old = z; z.splice(await (async () => { z = [9]; return 0; })(), 1); return [z, old]; }); await ta("set changed", async () => { let z = new Set([1]); const old = z; z.add(await (async () => { z = new Set([9]); return 2; })()); return [z, old]; }); await ta("array late", async () => { let z: number[] = N; z.push(await (async () => { log.push("late"); z = [1]; return 2; })()); return z; });
await ta("var early", async () => { z.push(await f()); var z = [1]; return z; }); await ta("array works", async () => { const z: number[] = []; z.push(await f()); z.push(5, await f()); return [z, z.indexOf(await f())]; });
function* list(z: number[]): any { z.push(yield 1); return z; } function* map(z: Map<number, number>): any { z.set(1, yield 1); return z; }
t("gen array", () => list(N).next()); t("gen map", () => map(N).next()); t("gen works", () => { const g = list([1]); g.next(); return g.next(2); });
export {};
