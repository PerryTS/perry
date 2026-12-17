// A worker's native handles give their ids back when it exits, also in a
// program that imports node:net. With net in an archive of its own the program
// had two copies of the list of returned ids: the exiting worker filled one,
// the collector read the other, and the 26th worker ran out of ids
// (ERR_PERRY_HANDLE_IDS_EXHAUSTED).
import * as crypto from "node:crypto";
import * as net from "node:net";
import { isMainThread, parentPort, Worker } from "node:worker_threads";

const HANDLES = 10_000;
const ROUNDS = 30;

function round(): Promise<number> {
  return new Promise((resolve, reject) => {
    const worker = new Worker(new URL(import.meta.url));
    let made = 0;
    worker.on("message", (count: number) => { made = count; });
    worker.on("error", reject);
    worker.on("exit", () => resolve(made));
  });
}

async function main() {
  console.log("net", net.isIP("1.2.3.4"));
  let total = 0;
  for (let i = 0; i < ROUNDS; i++) {
    total += await round();
    let junk: unknown[] = [];
    for (let k = 0; k < 200_000; k++) junk.push({ k });
    junk = [];
  }
  console.log("handles", total);
}

if (isMainThread) {
  main();
} else {
  const keep: unknown[] = [];
  for (let i = 0; i < HANDLES; i++) keep.push(crypto.createSign("RSA-SHA256"));
  parentPort!.postMessage(keep.length);
}
