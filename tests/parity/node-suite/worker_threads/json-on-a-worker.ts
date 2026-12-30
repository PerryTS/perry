// JSON.parse, JSON.stringify and JSON.rawJSON on a Worker over many rounds,
// alone and beside the main thread.
import { isMainThread, parentPort, Worker } from "node:worker_threads";

const churn = () => {
  const filler: string[] = [];
  for (let i = 0; i < 100000; i++) filler.push("filler " + i);
  return filler.length;
};

function work(who: string) {
  const wrong: string[] = [];
  for (let round = 0; round < 20; round++) {
    const parsed: any = JSON.parse(`{"address":"x","family":{"name":"y"},"k${round}":${round}}`);
    const text = JSON.stringify({ parsed, raw: (JSON as any).rawJSON("1") });
    const expected = `{"parsed":{"address":"x","family":{"name":"y"},"k${round}":${round}},"raw":1}`;
    if (text !== expected || parsed.address !== "x" || parsed.family.name !== "y") wrong.push(text);
    churn();
  }
  return `${who}: ${wrong.length} wrong ${wrong[0] ?? ""}`;
}

if (isMainThread) {
  const run = () => {
    const worker = new Worker(new URL(import.meta.url));
    return new Promise((done) => worker.on("message", done)).finally(() => worker.terminate());
  };
  console.log(work("main"));
  console.log("alone,", await run());
  const both = [run(), run()];
  console.log(work("main beside workers"));
  for (const result of await Promise.all(both)) console.log("beside,", result);
} else {
  parentPort!.postMessage(work("worker"));
}
