// R-ALL-SLOT: a pending native element of Promise.all keeps its element
// reaction in the element promise's own reaction slot. These cases pin the
// job order that slot must reproduce: settled, pending and mixed elements
// against independent microtasks and process.nextTick, reactions registered
// before and after the Promise.all call on the same element, the same element
// twice, one element shared by several Promise.all calls, awaiting an element
// after Promise.all took it, and the empty iterable.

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

function ticks(label: string, n: number) {
  let i = 0;
  const step = () => {
    say(label + i);
    if (++i < n) Promise.resolve().then(step);
  };
  Promise.resolve().then(step);
}

async function settledMixed() {
  const d = deferred<number>();
  process.nextTick(() => say("nextTick-1"));
  ticks("t", 6);
  const all = Promise.all([1, Promise.resolve(2), d.promise, Promise.resolve(4)]);
  all.then((v) => say("all " + JSON.stringify(v)));
  Promise.resolve().then(() => {
    say("resolve d");
    d.resolve(3);
  });
  await all;
  await new Promise((r) => setTimeout(r, 0));
  say("--");
}

async function pendingOnly() {
  const a = deferred<string>();
  const b = deferred<string>();
  const c = deferred<string>();
  const all = Promise.all([a.promise, b.promise, c.promise]);
  all.then((v) => say("all " + v.join(",")));
  ticks("u", 8);
  b.resolve("B");
  process.nextTick(() => {
    say("tick resolve c");
    c.resolve("C");
  });
  setTimeout(() => {
    say("timer resolve a");
    a.resolve("A");
  }, 0);
  await all;
  await new Promise((r) => setTimeout(r, 0));
  say("--");
}

async function priorAndLaterReactions() {
  const d = deferred<number>();
  d.promise.then((v) => say("before-1 " + v));
  d.promise.then((v) => say("before-2 " + v));
  const all = Promise.all([d.promise]);
  d.promise.then((v) => say("after-1 " + v));
  all.then((v) => say("all " + v));
  d.promise.then((v) => say("after-2 " + v));
  d.resolve(7);
  await all;
  await null;
  await null;

  // Slot first taken by Promise.all, then a .then, then await.
  const e = deferred<number>();
  const all2 = Promise.all([e.promise, 5]);
  all2.then((v) => say("all2 " + v));
  e.promise.then((v) => say("then-after " + v));
  const w = (async () => {
    const v = await e.promise;
    say("await-after " + v);
  })();
  e.promise.finally(() => say("finally-after"));
  ticks("v", 5);
  e.resolve(9);
  await Promise.all([all2, w]);
  await new Promise((r) => setTimeout(r, 0));
  say("--");
}

async function sameAndShared() {
  const d = deferred<string>();
  const twice = Promise.all([d.promise, d.promise, "x", d.promise]);
  twice.then((v) => say("twice " + v.join("")));
  const s1 = Promise.all([d.promise]);
  s1.then((v) => say("shared-1 " + v));
  d.promise.then((v) => say("plain " + v));
  const s2 = Promise.all([d.promise, Promise.resolve("y")]);
  s2.then((v) => say("shared-2 " + v.join("")));
  ticks("w", 6);
  d.resolve("p");
  await Promise.all([twice, s1, s2]);

  // Many calls sharing one pending input, then each awaited in order.
  const shared = deferred<number>();
  const calls: Promise<number[]>[] = [];
  for (let i = 0; i < 20; i++) calls.push(Promise.all([shared.promise, i]));
  calls.forEach((c, i) => c.then(() => i % 5 === 0 && say("call " + i)));
  shared.resolve(1);
  const sums = (await Promise.all(calls)).map((v) => v[0] + v[1]);
  say("sums " + sums.join(","));
  await new Promise((r) => setTimeout(r, 0));
  say("--");
}

async function emptyAndNested() {
  ticks("e", 4);
  Promise.all([]).then((v) => say("empty " + JSON.stringify(v)));
  Promise.all(new Set()).then((v) => say("empty set " + JSON.stringify(v)));
  const d = deferred<number>();
  const inner = Promise.all([d.promise]);
  const outer = Promise.all([inner, Promise.all([inner])]);
  outer.then((v) => say("nested " + JSON.stringify(v)));
  d.resolve(1);
  await outer;
  await new Promise((r) => setTimeout(r, 0));
  say("--");
}

async function asyncCallElements() {
  // Elements that are async-function result promises (pending at the call).
  const gate = deferred<void>();
  async function leaf(i: number) {
    await gate.promise;
    if (i === 2) await null;
    return i * 10;
  }
  const all = Promise.all([leaf(0), leaf(1), leaf(2), leaf(3)]);
  all.then((v) => say("leafs " + v));
  ticks("l", 8);
  gate.resolve();
  await all;
  await new Promise((r) => setTimeout(r, 0));
  say("--");
}

async function main() {
  await settledMixed();
  await pendingOnly();
  await priorAndLaterReactions();
  await sameAndShared();
  await emptyAndNested();
  await asyncCallElements();
  console.log(log.join("\n"));
}

main();
