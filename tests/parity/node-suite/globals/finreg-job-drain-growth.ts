// parity-node-argv: --expose-gc
// A cleanup callback registers new objects that die at once, frees kept targets, and collects: the
// cells that die during the drain run in the same drain, before the microtask it queued. A collector
// may keep a single object for one more cycle, so the program asks for most of many cells in that
// drain, and for every cell in the end.
declare function gc(): void;
const N = 40;
const log: string[] = [];
let keep: object[] | null = [];
let first = true;
function registerLate() {
  for (let i = 0; i < N; i++) reg.register({ late: i }, "late");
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
  for (let i = 0; i < N; i++) reg.register({ i: i }, "dead");
  for (let i = 0; i < N; i++) { const o = { k: i }; keep!.push(o); reg.register(o, "kept"); }
})();
gc();
const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const count = (l: string[], h: string) => l.filter((s) => s === h).length;
(async () => {
  for (let i = 0; i < 40 && log.length < 3 * N + 1; i++) { await wait(5); gc(); }
  // Which cell runs first and in what order the rest run is the collector's.
  const drain = log.slice(0, log.indexOf("micro"));
  for (const h of ["dead", "kept", "late"]) {
    console.log(h, "in the drain:", count(drain, h) >= N * 3 / 4, "in the end:", count(log, h));
  }
})();
