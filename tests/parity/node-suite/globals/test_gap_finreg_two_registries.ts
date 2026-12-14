// parity-node-argv: --expose-gc
// The same object registered in two registries: each registry delivers its own cell once.
declare function gc(): void;
const log: string[] = [];
const r1 = new FinalizationRegistry<string>((h) => { log.push("r1:" + h); });
const r2 = new FinalizationRegistry<string>((h) => { log.push("r2:" + h); });
(function setup() {
  for (let i = 0; i < 3; i++) {
    const o = { i: i };
    r1.register(o, "x" + i);
    r2.register(o, "y" + i);
  }
})();
gc();
const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
(async () => {
  for (let i = 0; i < 5; i++) { await wait(20); gc(); }
  log.sort();
  console.log(log.join(","));
})();
