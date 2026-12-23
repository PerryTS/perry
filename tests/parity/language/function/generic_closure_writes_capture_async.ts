// As generic_closure_writes_capture, for async functions, generators and promise executors.
function deferred<T>() {
  let resolve!: (v: T) => void; let reject!: (e: unknown) => void; let made = 0;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; made++; });
  return { promise, resolve, reject, made };
}
async function each<T>(xs: T[], f: (x: T) => Promise<void>): Promise<any> {
  let n = 0; let v: any = 0;
  await Promise.all(xs.map(async (x) => { await f(x); n++; v = x; }));
  return [n, v];
}
async function seq<T>(xs: T[]): Promise<any> { let v: any = 0; const f = async (x: T) => { await null; v = x; }; for (const x of xs) await f(x); return v; }
function* gen<T>(xs: T[]): Generator<any> { let v: any = 0; let n = 0; const f = (x: T) => { v = x; n++; }; for (const x of xs) { f(x); yield [n, v]; } return v; }
async function* agen<T>(xs: T[]): AsyncGenerator<any> { let v: any = 0; const f = (x: T) => { v = x; }; for (const x of xs) { f(x); yield v; } }
function inner<T>(xs: T[]): any { let v: any = 0; const g = function* () { for (const x of xs) { v = x; yield 1; } }; let n = 0; for (const k of g()) n += k; return [n, v]; }
async function main() {
  const a = deferred<string>(), b = deferred<number>();
  const w = Promise.all([a.promise, b.promise]);
  a.resolve("text"); b.resolve(4);
  const [s, n] = await w;
  console.log("deferred", s + 1, n + 1, a.made, b.made);
  const c = deferred<number>(); c.reject("bad");
  console.log("rejected", await c.promise.catch((e) => e));
  console.log("each", await each<number>([1, 2], async () => {}), await each<string>(["a"], async () => {}));
  console.log("seq", await seq<number>([1, 2]), await seq<string>(["a", "b"]));
  console.log("gen", [...gen<number>([1, 2])], [...gen<string>(["a"])]);
  const out: any[] = []; for await (const v of agen<number>([1, 2])) out.push(v); for await (const v of agen<string>(["a"])) out.push(v);
  console.log("agen", out);
  console.log("inner", inner<number>([1, 2]), inner<string>(["a"]));
}
main();
