// SEEDLINK S3: plain literal seeds' records are born from the image rows in
// every agent. A worker births its own records under the same static ids;
// objects of those layouts read, write, grow, enumerate and cross agents by
// value the same way in both, before and after the worker ran.
// The worker also collects: seed-shaped objects it allocates are kept
// across forced collections in that agent (moving ones under
// PERRY_GC_FORCE_EVACUATE), traced through the records the worker birthed.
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
const gc = (globalThis as any).gc;
const collected = (tag: string) => {
    const kept: { alpha: number; beta: string; gamma: boolean }[] = [];
    for (let i = 0; i < 3000; i++) {
        const o = { alpha: i, beta: tag + "-" + i, gamma: i % 3 === 0 };
        if (i % 300 === 0) kept.push(o);
    }
    const nested = { alpha: 7, beta: "n" + tag, gamma: false, list: kept.slice(0, 2) };
    if (typeof gc === "function") gc();
    for (let r = 0; r < 4; r++) {
        let junk: any = null;
        for (let i = 0; i < 20000; i++) junk = { alpha: i, beta: "j" + i, gamma: junk === null };
        if (typeof gc === "function") gc();
        kept.push({ alpha: junk.alpha + r, beta: junk.beta, gamma: junk.gamma });
    }
    return kept.map((o) => o.alpha + ":" + o.beta + ":" + o.gamma).join(",") + "|" + JSON.stringify(nested);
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
    const result: any = work("wrk");
    result.gc = collected("wrk");
    parentPort!.postMessage(result);
}
