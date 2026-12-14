// parity-node-argv: --expose-gc
// unregister of a cell whose callback already ran returns false.
declare function gc(): void;
const token = { token: true };
let calls = 0;
const reg = new FinalizationRegistry<number>((_h) => { calls++; });
(function setup() { reg.register({ x: 1 }, 7, token); })();
gc();
const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
(async () => {
  for (let i = 0; i < 5; i++) { await wait(20); gc(); }
  console.log("calls " + calls + " unregister " + reg.unregister(token));
})();
