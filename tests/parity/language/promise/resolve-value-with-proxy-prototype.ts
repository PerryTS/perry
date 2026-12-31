// IsPromise asks for the promise of the value itself. A value whose prototype
// is a proxy is no promise, and the proxy sees the read of `then` only, once
// the program has made an instance of a class that extends Promise. An error
// thrown there rejects; it does not leave the resolve function.
class A<T> extends Promise<T> {}
const keep = A.resolve(1);
const T = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, "throws", e?.name, e?.message); } };
const mk = (log: any[], bad = false) => Object.create(new Proxy({}, { get(t: any, k: any, r) { log.push(String(k)); if (bad) throw new RangeError("trap " + String(k)); return Reflect.get(t, k, r); }, has(t, k) { log.push("has " + String(k)); return k in t; } }));
const l1: any[] = [], l2: any[] = [], l3: any[] = [], l4: any[] = [], l5: any[] = [], l6: any[] = [];
T("new", () => { new Promise(r => r(mk(l1))); return l1; });
T("Promise.resolve", () => { Promise.resolve(mk(l2)); return l2; });
T("A.resolve", () => { (A as any).resolve(mk(l3)); return l3; });
T("clone", () => { structuredClone(mk(l4)); return l4; });
T("bad new", () => { new Promise(r => { try { r(mk(l5, true)); console.log("no throw"); } catch (e: any) { console.log("escaped", e.message); } }).catch(e => console.log("rej", e.message)); return l5; });
T("bad wr", () => { const w: any = Promise.withResolvers(); w.promise.then((v: any) => console.log("ok?", typeof v), (e: any) => console.log("rej wr", e.message)); w.resolve(mk(l6, true)); return l6; });
T("bad A.resolve", () => { (A as any).resolve(mk([], true)).catch((e: any) => console.log("rej A", e.message)); return "made"; });
T("bad Promise.resolve", () => { Promise.resolve(mk([], true)).catch((e: any) => console.log("rej P", e.message)); return "made"; });
T("bad clone", () => structuredClone(mk([], true)));
(async () => mk([], true))().catch((e: any) => console.log("rej async", e.message));
Promise.resolve(1).then(() => mk([], true)).catch((e: any) => console.log("rej then", e.message));
setTimeout(() => console.log("end"), 5);
