// R-CLASS-KEYS-IMAGE: a worker agent links the same image key lists as the
// main agent, so a literal built in the worker (and its key-reordered twin)
// has the same keys and order as in the main thread, and round-trips.
import { Worker, isMainThread, parentPort } from "node:worker_threads";
const build = () => ({ id: 1, label: "l", tags: ["t"] });
const twin = () => ({ tags: ["t"], label: "l", id: 1 });
if (isMainThread) {
    const main = build();
    const w = new Worker(new URL(import.meta.url));
    await new Promise<void>((resolve) => {
        w.on("message", (m: any) => {
            console.log("main", Object.keys(main).join(","), Object.keys(twin()).join(","));
            console.log("worker", m.keys, m.twin, JSON.stringify(m.obj), Object.keys(m.obj).join(","));
            w.terminate().then(() => resolve());
        });
    });
} else {
    const o = build();
    parentPort!.postMessage({ keys: Object.keys(o).join(","), twin: Object.keys(twin()).join(","), obj: o });
}
