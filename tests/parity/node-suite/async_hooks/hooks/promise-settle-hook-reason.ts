import { createHook } from "node:async_hooks";

// Rejecting an ordinary promise runs the promiseResolve hook. What the hook
// allocates must not disturb the reason that the reactions get.
let kept: unknown[] = [];
let calls = 0;
const allocating = createHook({
  promiseResolve() {
    calls++;
    const round: unknown[] = [];
    for (let i = 0; i < 64; i++) round.push({ i, text: "hook" + i, list: [i, calls] });
    kept.push(round);
    if (kept.length > 32) kept = [];
  },
});

const COUNT = 256;
const wrong: string[] = [];
let rejected = 0;
let fulfilled = 0;
allocating.enable();
for (let round = 0; round < 8; round++) {
  const jobs: {
    i: number;
    reason: { id: number; text: string };
    settle: () => void;
    result: Promise<unknown>;
  }[] = [];
  for (let i = 0; i < COUNT; i++) {
    const reason = { id: round * COUNT + i, text: "reason " + i };
    let settle = () => {};
    const result = new Promise<unknown>((resolve, reject) => {
      settle = i % 2 === 1 ? () => reject(reason) : () => resolve(reason);
    });
    jobs.push({ i, reason, settle, result });
  }
  const all = Promise.allSettled(jobs.map((job) => job.result));
  for (const job of jobs) job.settle();
  const settled = await all;
  for (const { i, reason } of jobs) {
    const result = settled[i];
    let actual: any;
    if (result.status === "rejected") {
      rejected++;
      actual = result.reason;
    } else {
      fulfilled++;
      actual = result.value;
    }
    if (actual !== reason || actual.id !== round * COUNT + i || actual.text !== "reason " + i) {
      wrong.push(result.status + " " + round + " " + i);
    }
  }
}
allocating.disable();
console.log("loop", fulfilled, rejected, "wrong", wrong.length, wrong.slice(0, 5).join("; "));
console.log("hook ran", calls >= 8 * COUNT);
