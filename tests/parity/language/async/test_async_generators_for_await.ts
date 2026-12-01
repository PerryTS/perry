const log: string[] = [];
async function* g(n: number) {
  const a = await Promise.resolve(n);
  const sent: any = yield a;
  log.push("sent " + sent);
  try { yield Promise.resolve(2); } finally { await null; log.push("fin"); }
  return 5;
}
async function* caught() {
  try { yield await Promise.reject(new Error("in")); } catch (e: any) { yield "caught " + e.message; }
  throw new Error("out");
}
async function* delegating() { const r: any = yield* g(7); yield "r" + r; yield* [8, Promise.resolve(9)]; }
async function* overAsync() { for await (const x of g(1)) { if (x === 2) break; yield x; } yield "after"; }
class Src {
  n = 2;
  async *[Symbol.asyncIterator]() { for (let i = 0; i < this.n; i++) yield i; }
  async *twice(this: any) { yield this.n; yield this.n * 2; }
}
async function collect(it: any): Promise<string> {
  const out: any[] = [];
  for await (const x of it) out.push(x);
  return out.join();
}
async function manual(): Promise<string> {
  const it: any = g(1);
  const a = await it.next("ignored"), b = await it.next("hi"), c = await it.next(), d = await it.next();
  return JSON.stringify([a, b, c, d]);
}
async function early(): Promise<string> {
  const it: any = g(3);
  await it.next(); await it.next();
  const r = await it.return(Promise.resolve("bye"));
  const after = await it.next();
  const fresh: any = g(1);
  let threw = "";
  try { await fresh.throw(new Error("t0")); } catch (e: any) { threw = e.message; }
  return JSON.stringify([r, after, threw, await fresh.next()]);
}
async function queued(): Promise<string> {
  const it: any = g(4);
  const rs = await Promise.all([it.next(), it.next(1), it.return("x"), it.next(), it.next()]);
  return JSON.stringify(rs);
}
async function errors(): Promise<string> {
  const out: string[] = [];
  try { for await (const x of caught()) out.push(String(x)); } catch (e: any) { out.push("threw " + e.message); }
  try { for await (const x of [1, Promise.reject(new Error("rej"))]) out.push(String(x)); } catch (e: any) { out.push("threw " + e.message); }
  try { for await (const x of 5 as any) out.push(String(x)); } catch (e: any) { out.push(e instanceof TypeError ? "TypeError" : "other"); }
  try { for await (const x of { [Symbol.asyncIterator]() { return { next() { return 1; } }; } } as any) out.push(String(x)); } catch (e: any) { out.push(e instanceof TypeError ? "TypeError" : "other"); }
  return out.join("|");
}
async function custom(): Promise<string> {
  let closed = 0; const out: any[] = [];
  const src: any = { [Symbol.asyncIterator]() { let i = 0; return { async next() { return { value: i++, done: i > 4 }; }, return() { closed++; return Promise.resolve({}); } }; } };
  for await (const x of src) { if (x === 1) continue; if (x === 3) break; out.push(x); }
  for await (const { a, b = 2 } of [{ a: 1 }, Promise.resolve({ a: 3, b: 4 })] as any) out.push(a + ":" + b);
  return out.join() + " closed " + closed;
}
async function returning(): Promise<any> { for await (const x of g(1)) return "ret " + x; }
async function brand(): Promise<string> {
  const it: any = g(1);
  return [Object.prototype.toString.call(it), typeof it.next, it.next() instanceof Promise, it instanceof Object].join();
}
function* sync() { try { yield 1; yield Promise.resolve(2); } finally { log.push("syncfin"); } }
async function syncgen(): Promise<string> { const o: any[] = []; for await (const x of sync() as any) { o.push(x); if (x === 2) break; } return o.join(); }
async function label(): Promise<string> { const o: any[] = []; outer: for (let k = 1; k < 3; k++) { for await (const x of g(k)) { if (x === 2) continue outer; o.push(k + "/" + x); } } return o.join(); }
const anon = async function* (x: number) { yield x; yield x + 1; };
async function main() {
  const runs: [string, () => Promise<any>][] = [
    ["collect", () => collect(g(1))], ["delegating", () => collect(delegating())], ["overAsync", () => collect(overAsync())],
    ["class", () => collect(new Src())], ["method", () => collect(new Src().twice())], ["sync", () => collect([1, Promise.resolve(2)])],
    ["string", () => collect("ab")], ["set", () => collect(new Set([3, 4]))], ["anon", () => collect(anon(5))],
    ["manual", manual], ["early", early], ["queued", queued], ["errors", errors], ["custom", custom], ["returning", returning],
    ["brand", brand], ["syncgen", syncgen], ["label", label],
  ];
  for (let i = 0; i < runs.length; i++) {
    log.length = 0;
    let r: any;
    try { r = await runs[i][1](); } catch (e: any) { r = "THREW " + e.message; }
    console.log(runs[i][0], r, log.join(";"));
  }
}
main();
