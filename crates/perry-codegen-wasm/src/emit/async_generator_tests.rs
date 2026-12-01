//! `for await` and async generators on the web target.

use super::run_web_source;

// Async generators (declared, anonymous, class members) and `for await` over them, sync
// iterables and custom async iterables. Expected output is Node's.
#[test]
fn async_generators_and_for_await_match_node() {
    assert_eq!(
        run_web_source(
            r#"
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
"#
        ),
        "collect 1,2 sent undefined;fin\ndelegating 7,2,r5,8,9 sent undefined;fin\noverAsync 1,after sent undefined;fin\nclass 0,1 \nmethod 2,4 \nsync 1,2 \nstring a,b \nset 3,4 \nanon 5,6 \nmanual [{\"value\":1,\"done\":false},{\"value\":2,\"done\":false},{\"value\":5,\"done\":true},{\"done\":true}] sent hi;fin\nearly [{\"value\":\"bye\",\"done\":true},{\"done\":true},\"t0\",{\"done\":true}] sent undefined;fin\nqueued [{\"value\":4,\"done\":false},{\"value\":2,\"done\":false},{\"value\":\"x\",\"done\":true},{\"done\":true},{\"done\":true}] sent 1;fin\nerrors caught in|threw out|1|threw rej|TypeError|TypeError \ncustom 0,2,1:2,3:4 closed 1 \nreturning ret 1 \nbrand [object AsyncGenerator],function,true,true \nsyncgen 1,2 syncfin\nlabel 1/1 sent undefined;fin"
    );
}

// Each suspension takes the microtasks it takes in Node, `yield*` and a yielding `finally`
// hand on values and completions, and a body keeps its captures, `this` and parameters.
// Expected output is Node's.
#[test]
fn async_generator_steps_keep_nodes_order() {
    assert_eq!(
        run_web_source(
            r#"
const log: string[] = [];
async function tick(n: string, k: number) { for (let i = 0; i < k; i++) { await null; log.push(n + i); } }
async function* two() { yield 1; yield 2; }
async function use() { for await (const x of two()) log.push("x" + x); log.push("end"); }
async function useArr() { for await (const x of [1, 2]) log.push("a" + x); log.push("aend"); }
async function rejd() { const it: any = (async function* () { throw new Error("q"); })(); try { await it.next(); } catch (e: any) { log.push("c" + e.message); } }
async function ret() { const it: any = two(); await it.next(); await it.return(9); log.push("ret"); }
async function brk() { for await (const x of two()) { break; } log.push("brk"); }
async function brkArr() { for await (const x of [1, 2]) { break; } log.push("brkArr"); }
async function orders(f: () => Promise<any>): Promise<string> { log.length = 0; const a = f(), b = tick("t", 14); await a; await b; return log.join(" "); }
async function* inner() { try { const a: any = yield "i1"; log.push("got " + a); yield "i2"; } catch (e: any) { log.push("ic " + e.message); yield "ic"; } finally { log.push("if"); } return "ir"; }
async function* outer() { const r: any = yield* inner(); log.push("r " + r); yield "o"; }
async function deleg(): Promise<string> {
  log.length = 0;
  const a: any = outer(); const out: any[] = [];
  out.push(await a.next(), await a.next("S"), await a.next(), await a.next(), await a.next());
  return JSON.stringify(out) + log.join(";");
}
async function* closures(n: number) { const fs: any[] = []; for (let i = 0; i < n; i++) { fs.push(() => i * 10); yield fs[i](); } let t = 0; [1, 2].forEach((x) => { t += x; }); yield t; }
async function* yf() { try { yield 1; yield 2; } finally { yield "f1"; await null; yield "f2"; } }
async function finals(): Promise<string> { const it: any = yf(); const o = [await it.next(), await it.return("z"), await it.next(), await it.next(), await it.next()]; return JSON.stringify(o); }
class C { p = 3; x = 1; async *m(k = 2) { yield this.x; yield this.p + k; yield* this.n(); } async *n() { yield "n" + this.x; } }
const obj: any = { v: 5, async *go() { yield this.v; }, async *[Symbol.asyncIterator]() { yield "oi"; } };
async function col(s: any): Promise<string> { const o: any[] = []; for await (const x of s) o.push(x); return o.join(); }
async function* params({ a }: any, ...rest: number[]) { yield a; yield rest.length; }
async function* awaitsIn() { const r = [await 1, await Promise.resolve(2)]; const o = { k: await 3 }; yield r.join() + o.k + (await 4); if (await true) yield "t"; while (await false) {} yield `${await 5}`; }
async function* many() { let i = 0; while (true) { if (i > 300) return; yield i++; } }
async function sum(): Promise<number> { let s = 0; for await (const x of many()) s += x; return s; }
async function nested(): Promise<string> { const o: any[] = []; for await (const a of two()) for await (const b of two()) o.push(a + "" + b); return o.join(); }
async function tr(): Promise<string> { try { for await (const x of two()) { throw new Error("body" + x); } } catch (e: any) { return e.message; } finally { log.push("trf"); } return "no"; }
async function m2() {
  const os = [use, useArr, rejd, ret, brk, brkArr];
  for (let i = 0; i < os.length; i++) console.log(i, await orders(os[i]));
  console.log(await deleg());
  console.log(await col(closures(3)), await finals(), await col(new C().m()), await col(new C().m(7)), await col(obj.go()), await col(obj));
  console.log(await col(params({ a: 1 }, 2, 3)), await col(awaitsIn()), await sum(), await nested(), await tr());
  try { params(null); console.log("no throw"); } catch (e) { console.log("sync throw", e instanceof TypeError); }
}
m2().catch((e: any) => console.log("FAIL", e.message));
"#
        ),
        "0 t0 x1 t1 t2 x2 t3 end t4 t5 t6 t7 t8 t9 t10 t11 t12 t13\n1 t0 a1 t1 t2 a2 t3 t4 aend t5 t6 t7 t8 t9 t10 t11 t12 t13\n2 cq t0 t1 t2 t3 t4 t5 t6 t7 t8 t9 t10 t11 t12 t13\n3 t0 t1 t2 ret t3 t4 t5 t6 t7 t8 t9 t10 t11 t12 t13\n4 t0 t1 t2 brk t3 t4 t5 t6 t7 t8 t9 t10 t11 t12 t13\n5 t0 t1 brkArr t2 t3 t4 t5 t6 t7 t8 t9 t10 t11 t12 t13\n[{\"value\":\"i1\",\"done\":false},{\"value\":\"i2\",\"done\":false},{\"value\":\"o\",\"done\":false},{\"done\":true},{\"done\":true}]got S;if;r ir\n0,10,20,3 [{\"value\":1,\"done\":false},{\"value\":\"f1\",\"done\":false},{\"value\":\"f2\",\"done\":false},{\"value\":\"z\",\"done\":true},{\"done\":true}] 1,5,n1 1,10,n1 5 oi\n1,2 1,234,t,5 45150 11,12,21,22 body1\nsync throw true"
    );
}

// An async arrow's body is compiled to WASM, which cannot suspend, and neither can a
// `yield*` handing `return` to its delegate: both throw instead of running on with a
// promise in place of its result.
#[test]
fn async_iteration_that_cannot_suspend_throws() {
    assert_eq!(
        run_web_source(
            r#"
async function* two() { yield 1; yield 2; }
async function* outer() { yield* two(); }
const arrow = async () => { for await (const x of two()) console.log(x); };
try { arrow(); } catch (e: any) { console.log(e.message); }
async function main() {
  const it: any = outer();
  await it.next();
  try { await it.return(1); } catch (e: any) { console.log(e.message); }
}
main();
"#
        ),
        "for await needs an async function declaration or an async generator on the web target\nyield* cannot forward return() or throw() to an async delegate on the web target"
    );
}
