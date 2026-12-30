// parity-node-argv: --expose-gc
// Formatters are kept per thread: each writes its own locale while others run.
import { Worker } from "node:worker_threads";

const price = new Intl.NumberFormat("en-GB", { style: "currency", currency: "GBP" });
const tags: [string, string][] = [["es", "EUR"], ["sv", "SEK"], ["de-DE", "USD"], ["ja", "JPY"]];
const found = await Promise.all(tags.map(([tag, currency]) => new Promise<string>((resolve, reject) => {
  const worker = new Worker(new URL("./fixtures/kept_formatters_worker.ts", import.meta.url), {
    workerData: { tag, currency },
  });
  worker.on("message", resolve);
  worker.on("error", reject);
})));
found.forEach((lines, at) => console.log(tags[at][0], lines));
(globalThis as any).gc();
console.log(price.format(1234.5), "ö".localeCompare("z", "sv"));
