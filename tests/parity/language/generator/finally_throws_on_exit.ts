// A finally that throws on return or break replaces that completion.
const log: string[] = [];
const show = (n: string, f: () => any) => { let r: any; try { r = JSON.stringify(f()); } catch (e: any) { r = "threw " + (e?.message ?? e); } console.log(n, r, log.join("|")); log.length = 0; };
const drain = (i: any) => { const o: any[] = []; for (let k = 0; k < 12; k++) { const r = i.next(); o.push([r.value, r.done]); if (r.done) break; } return o; };
function* a(): any { try { try { yield 1; return "r"; } finally { log.push("in"); throw new Error("f"); } } catch (e: any) { log.push("c"); yield "caught " + e.message; } }
show("return, throwing finally", () => drain(a()));
function* b(): any { for (const x of [1, 2]) { try { try { yield x; break; } finally { log.push("in"); throw new Error("f"); } } catch (e: any) { log.push("c"); yield "caught " + e.message; } } }
show("break, throwing finally", () => drain(b()));
const bad = { [Symbol.iterator]() { return { next: () => ({ value: 1, done: false }), return() { log.push("close"); throw new Error("close"); } }; } } as any;
function* c(): any { try { for (const x of bad) { yield x; break; } } catch (e: any) { log.push("c"); yield "caught " + e.message; } }
show("forof break close throws", () => drain(c()));
function* d(): any { try { for (const x of bad) { yield x; return 7; } } catch (e: any) { log.push("c"); yield "caught " + e.message; } }
show("forof return close throws", () => drain(d()));
async function p(): Promise<any> { try { for (const x of bad) { await x; break; } } catch (e: any) { log.push("c"); return "caught " + e.message; } }
async function p2(): Promise<any> { try { for (const x of bad) { await x; throw new Error("body"); } } catch (e: any) { log.push("c"); return "caught " + e.message; } }
async function p3(): Promise<any> { try { for (const x of bad) { await Promise.reject(new Error("rej")); } } catch (e: any) { log.push("c"); return "caught " + e.message; } }
async function p4(): Promise<any> { try { try { await 1; return "r"; } finally { log.push("in"); throw new Error("f"); } } catch (e: any) { log.push("c"); return "caught " + e.message; } }
(async () => { for (const [n, f] of Object.entries({ p, p2, p3, p4 })) { const r = await f().catch((e: any) => "rejected " + e.message); show(n, () => r); } })();
