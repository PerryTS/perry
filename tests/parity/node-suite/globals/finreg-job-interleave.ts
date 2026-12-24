// parity-node-argv: --expose-gc
// Promise jobs and nextTick callbacks queued by one cleanup callback run only after the registry's
// whole cleanup job: the callbacks of one registry run back to back.
declare function gc(): void;
const log: string[] = [];
const reg = new FinalizationRegistry<string>((h) => {
  log.push("cb");
  Promise.resolve().then(() => log.push("micro"));
  process.nextTick(() => log.push("tick"));
});
(function setup() {
  for (let i = 0; i < 3; i++) reg.register({ i: i }, "h" + i);
})();
gc();
const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
(async () => {
  for (let i = 0; i < 5; i++) { await wait(20); gc(); }
  console.log(log.join(","));
})();
