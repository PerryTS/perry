import { Worker, isMainThread, parentPort } from "node:worker_threads";

if (isMainThread) {
  const worker = new Worker(import.meta.filename);
  worker.on("message", (result) => {
    if (result !== "ready") {
      console.log(result);
      worker.terminate();
      return;
    }
    for (let i = 0; i < 2; i++) {
      const b = new ArrayBuffer(4, { maxByteLength: 8 });
      const view = new Uint8Array(b, 0, 4);
      worker.postMessage({ view, get shrink() { b.resize(0); return 0; } }, [b]);
    }
    worker.postMessage("ok");
    worker.postMessage("end");
  });
} else {
  const seen: string[] = [];
  self.onmessageerror = (event) => {
    seen.push(`${event.type}:${event.data.name}:${event.ports.length}:${event.target === self}`);
    if (seen.length === 1) {
      // The second failed read must leave this listener for "ok".
      self.addEventListener("message", (e) => seen.push("once:" + e.data), { once: true });
      self.onmessage = (e) => {
        seen.push("message:" + e.data);
        if (e.data === "end") parentPort!.postMessage(seen.join(" "));
      };
    }
  };
  parentPort!.postMessage("ready");
}
