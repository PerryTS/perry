// parity-node-argv: --expose-gc
// A cleanup callback throws and the uncaughtException listener throws too: node does not report the
// listener's error to the listener again; the process ends with exit code 7 and the listener's error.
declare function gc(): void;
let seen = 0;
process.on("uncaughtException", (e: any) => {
  seen++;
  console.log("listener " + seen + ": " + e.message);
  throw new Error("again");
});
const r = new FinalizationRegistry<string>((h) => {
  console.log("cleanup " + h);
  throw new Error("boom");
});
(function setup() {
  r.register({ i: 0 }, "a0");
})();
gc();
const wait = (ms: number) => new Promise<void>((res) => setTimeout(res, ms));
(async () => {
  for (let i = 0; i < 5; i++) { await wait(20); gc(); }
  console.log("not reached");
})();
