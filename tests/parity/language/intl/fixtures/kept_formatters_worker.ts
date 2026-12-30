import { parentPort, workerData } from "node:worker_threads";

const { tag, currency } = workerData as { tag: string; currency: string };
const price = new Intl.NumberFormat(tag, { style: "currency", currency });
const day = new Intl.DateTimeFormat(tag, { dateStyle: "medium", timeZone: "UTC" });
const order = new Intl.Collator(tag);
const lines = new Set<string>();
for (let i = 0; i < 400; i++) {
  lines.add([
    price.format(1234.5), day.format(1.7e12), order.compare("ñu", "nz"),
    (0.5).toLocaleString(tag), "ö".localeCompare("z", tag),
  ].join(" "));
}
parentPort!.postMessage([...lines].join("\n"));
