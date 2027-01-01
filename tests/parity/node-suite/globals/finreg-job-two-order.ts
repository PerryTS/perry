// parity-node-argv: --expose-gc
// Two registries with pending cells: one registry's callbacks run back to back, then the microtasks
// they queued, then the other registry's job. A collector may keep a single object for one more
// cycle, which gives that cell a later job of its own; every job has the same order.
declare function gc(): void;
const N = 40;
const log: string[] = [];
const mk = (name: string) => new FinalizationRegistry<string>((_h) => {
  log.push(name);
  Promise.resolve().then(() => log.push("m" + name));
});
const r1 = mk("a");
const r2 = mk("b");
(function setup() {
  for (let i = 0; i < N; i++) {
    r1.register({ i: i }, "x" + i);
    r2.register({ i: i }, "y" + i);
  }
})();
gc();
const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
(async () => {
  for (let i = 0; i < 40 && log.length < 4 * N; i++) { await wait(5); gc(); }
  await wait(5);
  // One job is n callbacks of one registry, then their n microtasks.
  let at = 0, ordered = true;
  const run = (s: string) => { let n = 0; while (log[at] === s) { at++; n++; } return n; };
  const jobs: [string, number][] = [];
  while (ordered && at < log.length) {
    const name = log[at];
    const cb = run(name), micro = run("m" + name);
    ordered = name.length === 1 && cb === micro;
    jobs.push([name, cb]);
  }
  console.log("every job in order:", ordered);
  console.log("callbacks:", log.filter((s) => s === "a").length, log.filter((s) => s === "b").length);
  // Which registry runs first is the collector's.
  console.log("two registries first:", jobs[0][0] !== jobs[1][0], jobs[0][1] >= N * 3 / 4, jobs[1][1] >= N * 3 / 4);
})();
