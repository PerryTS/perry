// A `then`, `catch` or `finally` handler that is not callable is ignored:
// the settled value or the rejection passes through.
const kinds: [string, any][] = [["object", {}], ["array", [1]], ["short", "ab"], ["string", "a longer string"], ["number", 5], ["fraction", 0.1], ["negative zero", -0], ["bigint", 5n], ["symbol", Symbol("s")], ["true", true], ["null", null], ["undefined", undefined], ["class", class { }], ["proxy", new Proxy(() => "p", {})], ["proxy object", new Proxy({}, {})], ["bound", ((x: any) => "b" + x).bind(null)], ["native", String], ["fn", (x: any) => "f" + x]];
const show = async (n: string, f: () => Promise<any>) => { try { console.log(n + " | " + String(await f())); } catch (e: any) { console.log(n + " | rejects " + (e && e.name ? e.name : String(e))); } };
const make: [string, () => Promise<any>][] = [["resolved", () => Promise.resolve(1)], ["rejected", () => Promise.reject(2)], ["pending", () => new Promise((r) => setTimeout(r, 1, 3))]];
const main = async () => {
  for (const [k, v] of kinds) for (const [m, p] of make) {
    await show(`${k}, ${m}, then`, () => p().then(v));
    await show(`${k}, ${m}, then both`, () => p().then(v, v));
    await show(`${k}, ${m}, catch`, () => p().catch(v));
    await show(`${k}, ${m}, finally`, () => p().finally(v));
    const a: any = p();
    await show(`${k}, ${m}, dynamic then`, () => a.then(v, v));
    await show(`${k}, ${m}, computed`, () => { const q: any = p(); return q["th" + "en"](v, v); });
    await show(`${k}, ${m}, call`, () => Promise.prototype.then.call(p(), v, v) as any);
    await show(`${k}, ${m}, dynamic catch`, () => { const q: any = p(); return q.catch(v); });
    await show(`${k}, ${m}, dynamic finally`, () => { const q: any = p(); return q.finally(v); });
  }
};
main();
