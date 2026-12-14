// parity-node-argv: --expose-gc
// A cleanup callback that unregisters the other still-queued cells: their callbacks must not run.
declare function gc(): void;
let calls = 0;
const tokens: object[] = [];
const reg = new FinalizationRegistry<number>((_h) => {
  calls++;
  let removed = 0;
  for (const t of tokens) if (reg.unregister(t)) removed++;
  console.log("callback removed " + removed);
});
(function setup() {
  for (let i = 0; i < 4; i++) {
    const t = { t: i };
    tokens.push(t);
    reg.register({ i: i }, i, t);
  }
})();
gc();
const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
(async () => {
  for (let i = 0; i < 5; i++) { await wait(20); gc(); }
  console.log("calls " + calls);
})();
