// R-ALL-SLOT: rejection through the element reaction slot. The first
// rejection settles the result; later rejections and fulfillments of the
// other elements still run their jobs and are ignored. An element handed to
// Promise.all counts as handled (no unhandledRejection for it); an unhandled
// result promise is reported once.

const log: string[] = [];
const say = (s: string) => log.push(s);

process.on("unhandledRejection", (reason: any) => {
  say("unhandledRejection " + (reason && reason.message ? reason.message : String(reason)));
});
process.on("rejectionHandled", () => say("rejectionHandled"));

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

const wait = () => new Promise((r) => setTimeout(r, 5));

async function firstRejects() {
  const a = deferred<number>();
  const b = deferred<number>();
  const c = deferred<number>();
  const all = Promise.all([a.promise, b.promise, c.promise]);
  all.then(
    (v) => say("fulfilled?? " + v),
    (e) => say("rejected " + e.message),
  );
  a.promise.then((v) => say("a then " + v));
  b.promise.catch((e) => say("b catch " + e.message));
  ticks("r", 6);
  b.reject(new Error("B"));
  a.resolve(1);
  c.reject(new Error("C"));
  await wait();
  say("--");
}

async function elementsCountAsHandled() {
  // Rejected elements given only to Promise.all: their rejections are
  // handled by the combinator; the result promise has a catch.
  const a = deferred<number>();
  const b = deferred<number>();
  Promise.all([a.promise, b.promise]).catch((e) => say("caught " + e.message));
  a.reject(new Error("A1"));
  b.reject(new Error("B1"));
  await wait();
  say("--");
}

async function unhandledResult() {
  const a = deferred<number>();
  Promise.all([a.promise, 2]);
  a.reject(new Error("only-result-unhandled"));
  await wait();
  say("--");
}

async function lateHandler() {
  const a = deferred<number>();
  const all = Promise.all([a.promise]);
  a.reject(new Error("late"));
  await wait();
  all.catch((e) => say("late catch " + e.message));
  await wait();
  say("--");
}

async function rejectWithAwaiters() {
  const a = deferred<number>();
  const all = Promise.all([a.promise, deferred<number>().promise]);
  const w = (async () => {
    try {
      await a.promise;
    } catch (e: any) {
      say("awaiter caught " + e.message);
    }
  })();
  all.catch((e) => say("all caught " + e.message));
  ticks("q", 4);
  a.reject(new Error("X"));
  await w;
  await wait();
  say("--");
}

async function main() {
  await firstRejects();
  await elementsCountAsHandled();
  await unhandledResult();
  await lateHandler();
  await rejectWithAwaiters();
  console.log(log.join("\n"));
}

main();
