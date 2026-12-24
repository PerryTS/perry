// Each worker has its own namespace objects: a member replaced in one realm stays built in in the others.
import { Worker, isMainThread, parentPort, workerData } from "node:worker_threads"; import path from "node:path";
const N: any = { path, process, B: Buffer };
if (isMainThread) {
  const jn = path.join; (path as any).join = () => "main only"; const out: string[] = []; let left = 2;
  for (const id of [1, 2]) { const w = new Worker(new URL(import.meta.url), { workerData: id }); w.on("message", (m) => out.push(m)); w.on("exit", () => { if (--left === 0) { out.sort(); console.log(out.join("|"), N.path.join("a"), jn("a", "b")); } }); }
} else {
  const id = workerData; let ok = true; const j = path.join;
  if (id === 2) (path as any).join = () => "two only";
  for (let i = 0; i < 2000; i++) { if (N.path.join("a" + i, "b") !== (id === 2 ? "two only" : "a" + i + "/b") || j("x", "" + i) !== "x/" + i || N.B.concat([Buffer.from("" + i)]).toString() !== "" + i || typeof N.process.uptime() !== "number") ok = false; }
  parentPort!.postMessage("w" + id + " " + ok);
}
