// worker_threads.postMessageToThread(threadId, value, transferList) detaches
// the buffer of every view of a transferred buffer (sizes below and above 4096
// bytes, literal loop bounds).
import { Worker, postMessageToThread } from "node:worker_threads";

function to_thread_64(id: number): Promise<unknown> {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  const p = postMessageToThread(id, 0, [sub.buffer]);
  let sum = 0;
  let undef = 0;
  for (let i = 0; i < 64; i++) {
    const v = ta[i];
    if (v === undefined) undef++;
    else sum += v;
  }
  for (let i = 0; i < 64; i++) ta[i] = 9;
  let sum2 = 0;
  let undef2 = 0;
  for (let i = 0; i < 64; i++) {
    const v = ta[i];
    if (v === undefined) undef2++;
    else sum2 += v;
  }
  console.log("to-thread", 64, ta.length, sum, undef, sum2, undef2);
  return p;
}

function to_thread_8192(id: number): Promise<unknown> {
  const ta = new Uint8Array(8192);
  for (let i = 0; i < 8192; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  const p = postMessageToThread(id, 0, [sub.buffer]);
  let sum = 0;
  let undef = 0;
  for (let i = 0; i < 8192; i++) {
    const v = ta[i];
    if (v === undefined) undef++;
    else sum += v;
  }
  for (let i = 0; i < 8192; i++) ta[i] = 9;
  let sum2 = 0;
  let undef2 = 0;
  for (let i = 0; i < 8192; i++) {
    const v = ta[i];
    if (v === undefined) undef2++;
    else sum2 += v;
  }
  console.log("to-thread", 8192, ta.length, sum, undef, sum2, undef2);
  return p;
}

process.chdir("tests/parity/node-suite/worker_threads/direct-message");

const w = new Worker("./fixtures/transfer-list-detaches-worker.cjs");
const ps = [to_thread_64(w.threadId), to_thread_8192(w.threadId)];
Promise.all(ps.map((p) => p.catch(() => {}))).then(() => w.terminate());
