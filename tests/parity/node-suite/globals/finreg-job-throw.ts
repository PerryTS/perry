// parity-node-argv: --expose-gc
// A cleanup callback that throws: 'uncaughtException' sees the error right after that callback, the
// registry's remaining cells run in a later job behind the other pending registry, which is unaffected.
declare function gc(): void;
const log: string[] = [];
process.on("uncaughtException", (e: any) => { log.push("uncaught:" + e.message); });
let throws = 1;
const r1 = new FinalizationRegistry<string>((_h) => {
  log.push("r1");
  if (throws > 0) { throws--; throw new Error("boom"); }
});
const r2 = new FinalizationRegistry<string>((_h) => { log.push("r2"); });
(function setup() {
  for (let i = 0; i < 3; i++) r1.register({ i: i }, "a" + i);
  for (let i = 0; i < 2; i++) r2.register({ i: i }, "b" + i);
})();
gc();
const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
(async () => {
  for (let i = 0; i < 5; i++) { await wait(20); gc(); }
  // Which registry runs first is the collector's; print the order without r2, then where r2 ran.
  console.log(log.filter((s) => s !== "r2").join(","));
  const resumed = log.indexOf("r1", log.indexOf("uncaught:boom"));
  console.log("r2 " + log.filter((s) => s === "r2").length + " before resumed r1 " + (log.lastIndexOf("r2") < resumed));
})();
