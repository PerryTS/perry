// R-ALL-SLOT: the continuation after Promise.all sees the AsyncLocalStorage
// context of the code that awaited it; an async generator awaiting a promise
// that Promise.all already holds; promise hooks enabled while elements are
// parked; allSettled / any / race over the same pending elements; many
// Promise.all calls whose elements settle across collections.
import { AsyncLocalStorage, createHook } from "node:async_hooks";

const log: string[] = [];
const say = (s: string) => log.push(s);

function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const wait = () => new Promise((r) => setTimeout(r, 5));
const als = new AsyncLocalStorage<string>();

async function alsContext() {
  const d = deferred<number>();
  const e = deferred<number>();
  const runs: Promise<void>[] = [];
  runs.push(
    als.run("ctx-A", async () => {
      const v = await Promise.all([d.promise, e.promise]);
      say("A sees " + als.getStore() + " " + v);
    }),
  );
  runs.push(
    als.run("ctx-B", async () => {
      const all = Promise.all([e.promise]);
      all.then(() => say("B then sees " + als.getStore()));
      await all;
      say("B sees " + als.getStore());
    }),
  );
  als.run("ctx-R", () => {
    d.resolve(1);
    e.resolve(2);
  });
  await Promise.all(runs);
  say("outside " + als.getStore());
  await wait();
  say("--");
}

async function asyncGeneratorAwaitsElement() {
  const d = deferred<number>();
  async function* g() {
    const v = yield d.promise;
    say("generator resumed with " + v);
    return 9;
  }
  const it = g();
  const all = Promise.all([d.promise, 2]);
  const first = it.next();
  all.then((v) => say("all " + v));
  first.then((r) => say("gen first " + JSON.stringify(r)));
  d.resolve(1);
  await all;
  await first;
  say("gen second " + JSON.stringify(await it.next("x")));
  await wait();
  say("--");
}

async function hooksEnabledWhileParked() {
  let resolves = 0;
  const d = deferred<number>();
  const all = Promise.all([d.promise, deferred<void>().promise.then(() => 0), 3]);
  const hook = createHook({ promiseResolve() { resolves++; } }).enable();
  const e = deferred<number>();
  const all2 = Promise.all([e.promise, 4]);
  d.resolve(1);
  e.resolve(2);
  all2.then((v) => say("all2 under hooks " + v));
  await all2;
  hook.disable();
  say("hook saw resolves " + (resolves > 0));
  all.then(() => say("never"));
  await wait();
  say("--");
}

async function otherCombinators() {
  const a = deferred<number>();
  const b = deferred<number>();
  const c = deferred<number>();
  Promise.allSettled([a.promise, b.promise, 3]).then((v) => say("allSettled " + JSON.stringify(v)));
  Promise.any([b.promise, c.promise]).then(
    (v) => say("any " + v),
    (e) => say("any rejected " + e.errors.length),
  );
  Promise.race([c.promise, a.promise]).then(
    (v) => say("race " + v),
    (e) => say("race rejected " + e),
  );
  Promise.all([a.promise, b.promise]).then(
    (v) => say("all " + v),
    (e) => say("all rejected " + e),
  );
  b.reject("Bx");
  c.reject("Cx");
  a.resolve(1);
  await wait();
  say("--");
}

async function acrossCollections() {
  let total = 0;
  for (let round = 0; round < 30; round++) {
    const ds = Array.from({ length: 50 }, () => deferred<number>());
    const alls = [];
    for (let k = 0; k < 10; k++) {
      alls.push(Promise.all(ds.slice(k * 5, k * 5 + 5).map((d) => d.promise)));
    }
    let junk: number[][] = [];
    ds.forEach((d, i) => {
      for (let j = 0; j < 20; j++) junk.push(new Array(64).fill(i + j));
      d.resolve(i);
      if (i % 7 === 0) junk = [];
    });
    for (const r of await Promise.all(alls)) total += r.reduce((x, y) => x + y, 0);
  }
  say("across collections total " + total);
  say("--");
}

async function main() {
  await alsContext();
  await asyncGeneratorAwaitsElement();
  await hooksEnabledWhileParked();
  await otherCombinators();
  await acrossCollections();
  console.log(log.join("\n"));
}

main();
