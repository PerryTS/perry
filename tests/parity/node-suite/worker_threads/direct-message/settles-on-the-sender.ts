import { Worker, isMainThread, postMessageToThread, parentPort, workerData, threadId } from "node:worker_threads";
// Every promise of a worker settles on its own thread, whichever way it settles.
const lines: string[] = [];
if (isMainThread) {
  const deaf = new Worker(import.meta.filename, { workerData: { role: "deaf" } });
  const sink = new Worker(import.meta.filename, { workerData: { role: "sink" } });
  await Promise.all([deaf, sink].map((w) => new Promise<void>((ready) => w.once("message", () => ready()))));
  {
    const a = new Worker(import.meta.filename, { workerData: { role: "a", deaf: deaf.threadId, sink: sink.threadId } });
    const b = new Worker(import.meta.filename, { workerData: { role: "b", deaf: deaf.threadId, sink: sink.threadId } });
    let left = 2;
    for (const w of [a, b]) {
      w.on("message", (m) => { lines.push(m); });
      w.on("error", (e) => { lines.push("error " + e); });
      w.on("exit", () => { if (--left === 0) { lines.sort(); console.log(lines.join("\n")); deaf.terminate(); sink.terminate(); } });
    }
  }
} else if (workerData.role === "deaf") {
  parentPort!.on("message", () => {});
  parentPort!.postMessage("ready");
} else if (workerData.role === "sink") {
  process.on("workerMessage", (v) => { if (v === "slow") { const t = Date.now(); while (Date.now() - t < 150) {} } });
  parentPort!.on("message", () => {});
  parentPort!.postMessage("ready");
} else {
  const own = threadId;
  const keep = setInterval(() => {}, 20);
  const settle = (label: string, p: Promise<any>) =>
    p.then(() => "ok", (e) => e.code).then((r) => parentPort!.postMessage(`${workerData.role} ${label} ${r} ${parentPort !== null && own === threadId}`));
  const big = { text: "t".repeat(2000), list: Array.from({ length: 50 }, (_, i) => ({ i })) };
  await settle("answered", postMessageToThread(workerData.sink, big));
  await settle("with a deadline", postMessageToThread(workerData.sink, big, [], 5000));
  await settle("no listener", postMessageToThread(workerData.deaf, big));
  await settle("no thread", postMessageToThread(9999, big));
  await settle("itself", postMessageToThread(threadId, big));
  if (workerData.role === "a") await settle("late", postMessageToThread(workerData.sink, "slow", [], 20));
  await Promise.all(Array.from({ length: 20 }, (_, i) => settle("many " + i, postMessageToThread(workerData.sink, i))));
  clearInterval(keep);
}
