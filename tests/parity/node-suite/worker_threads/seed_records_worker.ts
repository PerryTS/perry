// SEEDLINK S3: plain literal seeds' records are born from the image rows in
// every agent. A worker births its own records under the same static ids;
// objects of those layouts read, write, grow, enumerate and cross agents by
// value the same way in both, before and after the worker ran.
import { Worker, isMainThread, parentPort } from "node:worker_threads";
const work = (tag: string) => {
    const a = { alpha: 1, beta: "b", gamma: true };
    const b = { alpha: 2, beta: "c", gamma: false };
    const out: string[] = [];
    for (let i = 0; i < 2000; i++) {
        const o = i % 2 ? { alpha: i, beta: tag, gamma: i > 10 } : { ...a, alpha: i };
        if (i % 500 === 0) out.push(JSON.stringify(o));
    }
    const grown: any = { alpha: 3, beta: "d", gamma: null };
    grown.delta = [1, 2];
    delete grown.beta;
    const point = { x: 1.5, y: -2 };
    point.x += point.y;
    return {
        keys: Object.keys(a).join(",") + "|" + Object.keys(grown).join(","),
        same: Object.keys(a).join() === Object.keys(b).join(),
        vals: a.alpha + b.alpha + ":" + a.beta + b.beta + ":" + (a.gamma && !b.gamma),
        point: point.x + "," + point.y,
        out,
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
