// parity-node-argv: --expose-gc
// Two registries with pending cells: one registry's callbacks run back to back, then the microtasks
// they queued, then the other registry's job.
declare function gc(): void;
const log: string[] = [];
const mk = (name: string) => new FinalizationRegistry<string>((_h) => {
  log.push(name);
  Promise.resolve().then(() => log.push("m" + name));
});
const r1 = mk("a");
const r2 = mk("b");
(function setup() {
  for (let i = 0; i < 3; i++) {
    r1.register({ i: i }, "x" + i);
    r2.register({ i: i }, "y" + i);
  }
})();
gc();
const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
(async () => {
  for (let i = 0; i < 5; i++) { await wait(20); gc(); }
  // Which registry runs first is the collector's: name them F (first) and S (second).
  const first = log[0];
  console.log(log.map((s) => (s.endsWith(first) ? s.slice(0, -1) + "F" : s.slice(0, -1) + "S")).join(","));
})();
