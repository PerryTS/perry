// parity-node-argv: --expose-gc
// A cleanup callback that throws: 'uncaughtException' sees the error right after that callback, the
// registry's remaining cells run in a later job behind the other pending registry, which is unaffected.
// A collector may keep a single object for one more cycle, so the program asks for most of the other
// registry's many cells before the resumed job, and for every cell in the end.
declare function gc(): void;
const N = 40;
const log: string[] = [];
process.on("uncaughtException", (e: any) => { log.push("uncaught:" + e.message); });
let throws = 1;
const r1 = new FinalizationRegistry<string>((_h) => {
  log.push("r1");
  if (throws > 0) { throws--; throw new Error("boom"); }
});
const r2 = new FinalizationRegistry<string>((_h) => { log.push("r2"); });
(function setup() {
  for (let i = 0; i < N; i++) r1.register({ i: i }, "a" + i);
  for (let i = 0; i < N; i++) r2.register({ i: i }, "b" + i);
})();
gc();
const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const count = (l: string[], h: string) => l.filter((s) => s === h).length;
(async () => {
  for (let i = 0; i < 40 && log.length < 2 * N + 1; i++) { await wait(5); gc(); }
  // Which registry runs first is the collector's.
  const thrown = log.indexOf("uncaught:boom");
  const resumed = log.indexOf("r1", thrown);
  console.log("right after the callback:", log[thrown - 1], count(log.slice(0, thrown), "r1"));
  console.log("r2 before resumed r1:", count(log.slice(0, resumed), "r2") >= N * 3 / 4);
  console.log("in the end:", count(log, "r1"), count(log, "r2"), log.length - 2 * N);
})();
