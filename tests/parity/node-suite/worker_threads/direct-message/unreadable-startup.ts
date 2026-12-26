import { MessageChannel, Worker, isMainThread, postMessageToThread } from "node:worker_threads";

if (isMainThread) {
  const buffer = new ArrayBuffer(4, { maxByteLength: 8 });
  const workerData = {
    view: new Uint8Array(buffer, 0, 4),
    get shrink() { buffer.resize(0); return 0; },
  };
  const worker = new Worker(import.meta.filename, { workerData, transferList: [buffer] });
  worker.on("online", () => console.log("online"));
  worker.on("exit", (code) => console.log("exit", code));
  const next = new ArrayBuffer(4);
  postMessageToThread(worker.threadId, next, [next], 100).catch((error) => {
    console.log(error.code, buffer.detached, next.detached);
    // A worker without a data port discards the transfer before termination.
    const { port1, port2 } = new MessageChannel();
    port1.once("close", () => worker.terminate());
    worker.postMessage(port2, [port2]);
  });
} else {
  console.log("worker ran");
}
