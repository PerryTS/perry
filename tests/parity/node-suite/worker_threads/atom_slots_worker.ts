// SEEDLINK S1: only the first agent claims the driver's atom slot image; a
// worker births a table of its own with the same program names and interns
// its own run-time atoms (computed and JSON keys) there. Both agents see the
// same keys, the main agent before and after the worker ran.
import { Worker, isMainThread, parentPort } from "node:worker_threads";
const work = (tag: string) => {
    const o: Record<string, number> = {};
    for (let i = 0; i < 5000; i++) o[tag + "_" + i] = i;
    const parsed = JSON.parse("{" + Array.from({ length: 3000 }, (_, i) => `"wj_${i}":${i}`).join(",") + "}");
    const lit = { length: 2, name: "x" };
    return {
        keys: Object.keys(o).length,
        last: o[tag + "_4999"],
        json: Object.keys(parsed).length + ":" + parsed.wj_2999,
        lit: Object.keys(lit).join(",") + ":" + (lit as any)["len" + "gth"],
    };
};
if (isMainThread) {
    const before = work("main");
    const w = new Worker(new URL(import.meta.url));
    await new Promise<void>((resolve) => {
        w.on("message", (m: any) => {
            console.log("main", JSON.stringify(before));
            console.log("worker", JSON.stringify(m));
            console.log("main again", JSON.stringify(work("main")));
            w.terminate().then(() => resolve());
        });
    });
} else {
    parentPort!.postMessage(work("wrk"));
}
