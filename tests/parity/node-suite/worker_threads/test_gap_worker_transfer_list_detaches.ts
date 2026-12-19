// Worker.prototype.postMessage(value, transferList) detaches the buffer of
// every view of a transferred buffer, however the list is given: an Array, the
// options form, a Set, the options form holding a Set, a generator, an Array
// whose @@iterator was replaced (the list is read through @@iterator). Sizes
// below and above 4096 bytes, literal loop bounds.
import { Worker } from "node:worker_threads";

function worker_list_64(w: Worker): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  w.postMessage(0, [sub.buffer]);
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
  console.log("worker-list", 64, ta.length, sum, undef, sum2, undef2);
}

function worker_option_64(w: Worker): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  w.postMessage(0, { transfer: [sub.buffer] });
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
  console.log("worker-option", 64, ta.length, sum, undef, sum2, undef2);
}

function worker_set_64(w: Worker): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  w.postMessage(0, new Set([sub.buffer]) as any);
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
  console.log("worker-set", 64, ta.length, sum, undef, sum2, undef2);
}

function worker_set_option_64(w: Worker): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  w.postMessage(0, { transfer: new Set([sub.buffer]) } as any);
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
  console.log("worker-set-option", 64, ta.length, sum, undef, sum2, undef2);
}

function worker_generator_64(w: Worker): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  w.postMessage(0, (function* () { yield sub.buffer; })() as any);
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
  console.log("worker-generator", 64, ta.length, sum, undef, sum2, undef2);
}

function worker_replaced_iterator_64(w: Worker): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  // Node reads an Array by index, so the Array holds the buffer as well.
  const list: any = [sub.buffer];
  list[Symbol.iterator] = function* () { yield sub.buffer; };
  w.postMessage(0, list);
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
  console.log("worker-replaced-iterator", 64, ta.length, sum, undef, sum2, undef2);
}

function worker_list_8192(w: Worker): void {
  const ta = new Uint8Array(8192);
  for (let i = 0; i < 8192; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  w.postMessage(0, [sub.buffer]);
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
  console.log("worker-list", 8192, ta.length, sum, undef, sum2, undef2);
}

function worker_set_8192(w: Worker): void {
  const ta = new Uint8Array(8192);
  for (let i = 0; i < 8192; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  w.postMessage(0, new Set([sub.buffer]) as any);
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
  console.log("worker-set", 8192, ta.length, sum, undef, sum2, undef2);
}

process.chdir("tests/parity/node-suite/worker_threads");

const w = new Worker("./fixtures/transfer-list-detaches-worker.cjs");
worker_list_64(w);
worker_option_64(w);
worker_set_64(w);
worker_set_option_64(w);
worker_generator_64(w);
worker_replaced_iterator_64(w);
worker_list_8192(w);
worker_set_8192(w);
w.postMessage("done");
w.on("message", () => w.terminate());
