// The same string literals, used as values and as keys by several threads at
// once: each thread sees the text that the source has.
import { fileURLToPath } from "node:url";
import { isMainThread, parentPort, Worker, workerData } from "node:worker_threads";

const kind = (i: number) => {
  switch (i & 3) {
    case 0:
      return "first kind, longer than a short string";
    case 1:
      return "zwei";
    case 2:
      return "第三";
    default:
      return "";
  }
};
const work = (n: number) => {
  const byKey: Record<string, number> = { alpha: 0, "beta gamma": 0 };
  const map = new Map<string, number>([["alpha", 0], ["第三", 0]]);
  let same = 0;
  for (let i = 0; i < n; i++) {
    byKey[i & 1 ? "alpha" : "beta gamma"]++;
    const k = kind(i);
    if (map.has(k)) map.set(k, map.get(k)! + 1);
    if (k === "zwei" || k === "first kind, longer than a short string") same++;
  }
  return JSON.stringify([byKey, [...map], same, kind(0) + kind(1) + kind(2) + kind(3)]);
};

if (!isMainThread) {
  parentPort!.postMessage(`${workerData} ${work(20000)}`);
} else {
  const lines: string[] = [];
  const done = [1, 2, 3, 4].map(
    (n) =>
      new Promise<void>((resolve, reject) => {
        const w = new Worker(fileURLToPath(import.meta.url), { workerData: `worker ${n}` });
        w.on("message", (m: string) => lines.push(m));
        w.on("error", reject);
        w.on("exit", () => resolve());
      }),
  );
  console.log("main", work(20000));
  await Promise.all(done);
  console.log(lines.sort().join("\n"));
}
