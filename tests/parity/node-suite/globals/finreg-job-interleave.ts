// parity-node-argv: --expose-gc
// Promise jobs and nextTick callbacks queued by one cleanup callback run only after the registry's
// whole cleanup job: the callbacks of one registry run back to back. A collector may keep a single
// object for one more cycle, which gives that cell a job of its own; every job has the same order.
declare function gc(): void;
const N = 40;
const log: string[] = [];
const reg = new FinalizationRegistry<string>((h) => {
  log.push("cb");
  Promise.resolve().then(() => log.push("micro"));
  process.nextTick(() => log.push("tick"));
});
(function setup() {
  for (let i = 0; i < N; i++) reg.register({ i: i }, "h" + i);
})();
gc();
const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
(async () => {
  for (let i = 0; i < 40 && log.length < 3 * N; i++) { await wait(5); gc(); }
  await wait(5);
  // One job is n callbacks, then their n ticks, then their n promise jobs.
  let at = 0, ordered = true;
  const run = (s: string) => { let n = 0; while (log[at] === s) { at++; n++; } return n; };
  const jobs: number[] = [];
  while (ordered && at < log.length) {
    const cb = run("cb"), tick = run("tick"), micro = run("micro");
    ordered = cb > 0 && cb === tick && cb === micro;
    jobs.push(cb);
  }
  console.log("every job in order:", ordered);
  console.log("callbacks:", log.filter((s) => s === "cb").length);
  console.log("most of them in the first job:", jobs[0] >= N * 3 / 4);
})();
