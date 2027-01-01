// parity-node-argv: --expose-gc
// Things a weak table knows, dropped when they are old: a WeakRef, a FinalizationRegistry, a
// v8.Serializer, and the entries of a WeakMap that still gets new ones and whose values name
// their keys. A full collection frees them, so the heap does not grow with their number.
import v8 from "node:v8";

const full = (globalThis as { gc?: () => void }).gc;

async function bounded(name: string, make: (i: number) => object) {
  let before = 0;
  let held: object[] = [];
  for (let round = 0; round < 60; round++) {
    const next: object[] = [];
    for (let i = 0; i < 500; i++) next.push(make(i));
    full?.();
    held = next;
    // A WeakRef keeps its target to the end of the job.
    await new Promise((resolve) => setTimeout(resolve, 0));
    if (round === 9) before = process.memoryUsage().heapUsed;
  }
  const grown = process.memoryUsage().heapUsed - before;
  console.log(name, held.length, "bounded", grown < 700_000);
}

await bounded("WeakRef", (i) => new WeakRef({ i }));
const target = {};
await bounded("FinalizationRegistry", (i) => {
  const registry = new FinalizationRegistry(() => {});
  registry.register(target, i);
  return registry;
});
const map = new WeakMap<object, object>();
await bounded("WeakMap", (i) => {
  const key = { i };
  map.set(key, { key });
  return key;
});
await bounded("Serializer", () => {
  const serializer = new v8.Serializer();
  serializer.writeValue(1);
  return serializer;
});
