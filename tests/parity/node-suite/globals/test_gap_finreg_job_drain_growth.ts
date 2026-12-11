// parity-node-argv: --expose-gc
// A cleanup callback registers a new object that dies at once, frees a kept target, and collects:
// the cells that die during the drain run in the same drain, before the microtask it queued.
declare function gc(): void;
const log: string[] = [];
let keep: object | null = { k: 1 };
let first = true;
function registerLate() {
  reg.register({ late: 1 }, "late");
}
const reg = new FinalizationRegistry<string>((h) => {
  log.push(h);
  if (first) {
    first = false;
    registerLate();
    keep = null;
    gc();
    Promise.resolve().then(() => log.push("micro"));
  }
});
(function setup() {
  for (let i = 0; i < 2; i++) reg.register({ i: i }, "d" + i);
  reg.register(keep!, "kept");
})();
gc();
const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
(async () => {
  for (let i = 0; i < 5; i++) { await wait(20); gc(); }
  // Which cell runs first and in what order the rest run is the collector's; print the drain as a set.
  const at = log.indexOf("micro");
  console.log("drain " + log.slice(0, at).sort().join(","));
  console.log("after " + log.slice(at + 1).sort().join(","));
})();
