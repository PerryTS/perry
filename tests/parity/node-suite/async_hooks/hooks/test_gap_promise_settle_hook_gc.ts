import { createHook } from "node:async_hooks";
import { promiseHooks } from "node:v8";

// Settling a promise runs the promiseResolve and settled hooks before its
// reactions are queued. What a hook allocates must not disturb the promise or
// the value or reason that the reactions get.
let kept: unknown[] = [];
let calls = 0;
function allocate() {
  calls++;
  const round: unknown[] = [];
  for (let i = 0; i < 64; i++) round.push({ i, text: "hook" + i, list: [i, calls] });
  kept.push(round);
  if (kept.length > 32) kept = [];
}

const asyncHook = createHook({ promiseResolve: allocate });
const hooks: Record<string, () => () => void> = {
  promiseResolve() {
    asyncHook.enable();
    return () => asyncHook.disable();
  },
  settled() {
    return promiseHooks.onSettled(allocate);
  },
  both() {
    asyncHook.enable();
    const stop = promiseHooks.onSettled(allocate);
    return () => {
      stop();
      asyncHook.disable();
    };
  },
};

const COUNT = 256;
const ROUNDS = 2;
type Result = { id: number; text: string };
type Job = { i: number; expected: Result; settle: () => void; promise: Promise<Result> };

function makeJobs(round: number): Job[] {
  const jobs: Job[] = [];
  for (let i = 0; i < COUNT; i++) {
    const expected = { id: round * COUNT + i, text: "result " + i };
    let settle = () => {};
    const promise = new Promise<Result>((resolve, reject) => {
      settle = i % 2 === 1 ? () => reject(expected) : () => resolve(expected);
    });
    jobs.push({ i, expected, settle, promise });
  }
  return jobs;
}

type Attach = (job: Job, seen: (value: unknown) => void) => void;
const reactions: Record<string, Attach> = {
  then(job, seen) {
    job.promise.then(seen, seen);
  },
  twoThens(job, seen) {
    job.promise.then(() => {}, () => {});
    job.promise.then(seen, seen);
  },
  finally(job, seen) {
    job.promise.finally(() => {}).then(seen, seen);
  },
  async await(job, seen) {
    try {
      seen(await job.promise);
    } catch (reason) {
      seen(reason);
    }
  },
  all(job, seen) {
    Promise.all([job.promise]).then(([value]) => seen(value), seen);
  },
  allSettled(job, seen) {
    Promise.allSettled([job.promise]).then(([result]) =>
      seen(result.status === "fulfilled" ? result.value : result.reason),
    );
  },
};

async function run(hook: string, bornBefore: boolean, reaction: string) {
  const wrong: string[] = [];
  let ran = 0;
  for (let round = 0; round < ROUNDS; round++) {
    let stop = bornBefore ? () => {} : hooks[hook]();
    const jobs = makeJobs(round);
    const seen: unknown[] = [];
    for (const job of jobs) {
      reactions[reaction](job, (value) => {
        ran++;
        seen[job.i] = value;
      });
    }
    if (bornBefore) stop = hooks[hook]();
    for (const job of jobs) job.settle();
    for (let turn = 0; turn < 4; turn++) await new Promise((resolve) => setImmediate(resolve));
    stop();
    for (const { i, expected } of jobs) {
      const actual = seen[i] as Result;
      if (actual !== expected || actual.id !== round * COUNT + i || actual.text !== "result " + i) {
        wrong.push(round + ":" + i);
      }
    }
  }
  console.log(
    hook,
    bornBefore ? "before" : "after",
    reaction,
    "ran",
    ran,
    "wrong",
    wrong.length,
    wrong.slice(0, 5).join(" "),
  );
}

for (const hook of Object.keys(hooks)) {
  for (const bornBefore of [true, false]) {
    for (const reaction of Object.keys(reactions)) await run(hook, bornBefore, reaction);
  }
}
console.log("hook ran", calls >= 36 * ROUNDS * COUNT);

// The same through Promise.allSettled over all of them, no turn in between.
for (const hook of Object.keys(hooks)) {
  const stop = hooks[hook]();
  let wrong = 0;
  for (let round = 0; round < 8; round++) {
    const jobs = makeJobs(round);
    const all = Promise.allSettled(jobs.map((job) => job.promise));
    for (const job of jobs) job.settle();
    const settled = await all;
    for (const { i, expected } of jobs) {
      const result = settled[i];
      const actual = result.status === "fulfilled" ? result.value : result.reason;
      if (actual !== expected || actual.text !== "result " + i) wrong++;
    }
  }
  stop();
  console.log(hook, "allSettled wrong", wrong);
}

// Two hooks: the second one sees the same id as the first.
const first: number[] = [];
const second: number[] = [];
const one = createHook({ promiseResolve(id) { first.push(id); allocate(); } }).enable();
const two = createHook({ promiseResolve(id) { second.push(id); } }).enable();
for (const job of makeJobs(0)) {
  job.promise.catch(() => {});
  job.settle();
}
two.disable();
one.disable();
console.log("ids", first.length === second.length, first.every((id, i) => id === second[i]));

// Promise.reject creates and settles in one step.
const stop = hooks.both();
let wrong = 0;
for (let i = 0; i < 2048; i++) {
  const reason = { id: i, text: "reason " + i };
  const promise = Promise.reject(reason);
  await promise.catch((actual) => {
    if (actual !== reason || actual.text !== "reason " + i) wrong++;
  });
}
stop();
console.log("Promise.reject wrong", wrong);
