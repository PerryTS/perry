// A program store to a global function's binding is what a bare `typeof`
// and a bare call of that name see (fetch, structuredClone, atob, btoa).
const g: any = globalThis;
console.log(typeof fetch, typeof structuredClone, typeof atob, typeof btoa);
g.fetch = 0;
console.log(typeof fetch, typeof g.fetch);
try { (fetch as any)("http://x"); } catch (e: any) { console.log(e instanceof TypeError); }
g.btoa = (s: string) => "B:" + s;
g.atob = (s: string) => "A:" + s;
console.log(btoa("x"), atob("y"), typeof btoa);
Object.defineProperty(globalThis, "structuredClone", { value: (v: any) => ["sc", v], writable: true, configurable: true });
console.log(typeof structuredClone, JSON.stringify(structuredClone(1)));
g.fetch = (u: string) => "mine:" + u;
console.log(typeof fetch, (fetch as any)("u"));
