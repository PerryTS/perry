import { MessageChannel, Worker } from "node:worker_threads";

process.chdir("tests/parity/node-suite/worker_threads");
const worker = new Worker("./fixtures/transfer-list-detaches-worker.cjs");
const channel = new MessageChannel();

function probe(api: string, kind: string) {
  const indexed = new ArrayBuffer(8);
  const yielded = new ArrayBuffer(4);
  let reads = "";
  let list: any = [indexed];
  if (kind === "iterator") {
    list[Symbol.iterator] = function () {
      reads += "i";
      return [yielded].values();
    };
  }
  if (kind === "hole") list = [indexed, , yielded];
  if (kind === "getter" || kind === "grow") {
    Object.defineProperty(list, "0", {
      get() {
        reads += "g";
        if (kind === "grow") list.push(yielded);
        return indexed;
      },
    });
  }
  if (kind === "set") list = new Set([indexed]);
  if (kind === "options") list = { transfer: [indexed] };
  if (kind === "array-like") list = { 0: indexed, length: 1 };
  if (kind === "null") list = null;
  if (kind === "undefined") list = undefined;
  if (kind === "object") list = {};
  if (kind === "number") list = 2;

  let result = "ok";
  try {
    if (api === "worker") worker.postMessage(0, list);
    if (api === "port") channel.port1.postMessage(0, list);
    if (api === "constructor") {
      const w = new Worker("./fixtures/transfer-list-detaches-worker.cjs", { workerData: indexed, transferList: list });
      w.terminate();
    }
    if (api === "clone") structuredClone(0, { transfer: list });
    if (api === "clone-options") structuredClone(0, list);
    if (api === "port-options") channel.port1.postMessage(0, { transfer: list });
  } catch (e: any) {
    result = e.name + " " + e.code + " " + e.message;
  }
  console.log(api, kind, reads || "-", indexed.byteLength, yielded.byteLength, result);
}

for (const api of ["worker", "port", "constructor", "clone", "clone-options", "port-options"]) {
  for (const kind of [
    "array", "iterator", "hole", "getter", "grow", "set", "options",
    "array-like", "null", "undefined", "object", "number",
  ]) {
    probe(api, kind);
  }
}

// An ignored options object leaves a required port out of the list.
const required = new MessageChannel();
try {
  const w = new Worker("./fixtures/transfer-list-detaches-worker.cjs", {
    workerData: required.port1,
    transferList: { transfer: [required.port1] } as any,
  });
  w.terminate();
  console.log("missing port accepted");
} catch (e: any) {
  console.log("missing port", e.name, e.code, e.message);
}
required.port1.close();
required.port2.close();
channel.port1.close();
channel.port2.close();
worker.terminate();
