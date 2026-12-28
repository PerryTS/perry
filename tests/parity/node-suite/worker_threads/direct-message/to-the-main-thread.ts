// A worker posts to thread 0.
import { Worker, isMainThread, threadId, postMessageToThread, parentPort, workerData } from "node:worker_threads";
import process from "node:process";
if (isMainThread) {
  process.on("workerMessage", (m: any, src: number) => { console.log("main got", JSON.stringify(m), src); if (m === "throw") throw new Error("listener"); });
  const w = new Worker(new URL(import.meta.url), { workerData: { n: 1 } });
  w.on("message", (m) => console.log("result", JSON.stringify(m)));
  w.on("exit", (c) => console.log("exit", c));
} else {
  const out: any[] = []; const alive = setInterval(() => {}, 1000);
  const t = async (n: string, f: () => any) => { try { out.push([n, "ok", (await f()) === undefined]); } catch (e: any) { out.push([n, e.code, e.message]); } };
  await t("post", () => postMessageToThread(0, { a: [1, "x"] }));
  await t("post2", () => postMessageToThread(0, "two", 1000));
  await t("self", () => postMessageToThread(threadId, "x"));
  await t("none", () => postMessageToThread(99, "x"));
  await t("transfer", () => { const b = new ArrayBuffer(4); return postMessageToThread(0, b.byteLength, [b]); });
  parentPort!.postMessage(out); clearInterval(alive);
}
