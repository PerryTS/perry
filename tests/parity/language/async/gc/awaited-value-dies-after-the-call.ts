// parity-node-argv: --expose-gc
// An async function that has returned must not keep the last value it awaited.
// The step closure of the call holds the cells of its activation, so a table that keeps the
// closure keeps the value too. A stale stack word may keep one object for one more collection,
// so the program allows several and counts most of the objects, not all.
declare function gc(): void;
const COUNT = 50;
let dropped = 0;
const registry = new FinalizationRegistry<number>(() => { dropped++; });
function tick(): Promise<void> { return new Promise<void>(resolve => setTimeout(resolve, 1)); }
function make(id: number): Promise<object> {
  return new Promise<object>(resolve => {
    setTimeout(() => { const made = { id }; registry.register(made, id); resolve(made); }, 0);
  });
}
async function awaited(): Promise<void> { await make(1); }
async function main(): Promise<void> {
  for (let i = 0; i < COUNT; i++) await awaited();
  const outer = { id: 2 };
  for (let i = 0; i < COUNT; i++) await (async () => { await make(outer.id); })();
  for (let i = 0; i < 4; i++) { gc(); await tick(); }
  console.log("dropped", dropped >= 2 * COUNT - 5);
}
main();
