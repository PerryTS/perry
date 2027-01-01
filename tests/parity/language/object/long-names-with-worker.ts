// A name longer than 64 bytes is found by a text made at run time in a worker and beside it.
import { Worker, isMainThread, parentPort, workerData } from "node:worker_threads";
import { fileURLToPath } from "node:url";
const late = (s: string): string => Array.from(s).reverse().reverse().join("");
const name = "aNameInTheWorker_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefg";
const look = (): unknown[] => {
  const literal: any = { "aNameInTheWorker_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefg": 1 }, stored: any = {};
  const first = literal[late(name)];
  stored[late(name)] = 2;
  return [first, late(name) in literal, Object.hasOwn(literal, late(name)), stored["aNameInTheWorker_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefg"], stored[name]];
};
if (isMainThread) {
  console.log("main", look().join());
  const worker = new Worker(fileURLToPath(import.meta.url), { workerData: { "aNameInTheWorker_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefg": 3 } });
  worker.on("message", (m: any) => console.log("worker", m.seen.join(), m[late("answer_" + name)]));
  worker.on("error", (e) => console.log("error", e.message));
  worker.on("exit", (code) => console.log("exit", code, look().join()));
} else {
  const answer: any = { seen: [...look(), workerData[late(name)]] };
  answer["answer_" + name] = 4;
  parentPort!.postMessage(answer);
}
