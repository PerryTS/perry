// mock.timers belongs to the thread that enabled it: two workers mock their
// clocks at the same time, each with its own time and its own queue, while the
// main thread keeps the real ones.
import { mock } from "node:test";
import { isMainThread, parentPort, Worker, workerData } from "node:worker_threads";

function rounds(start: number): string {
  const wrong: string[] = [];
  for (let round = 0; round < 200; round++) {
    const fired: string[] = [];
    const now = start + round;
    mock.timers.enable({ apis: ["setTimeout", "setInterval", "Date"], now });
    setTimeout((name: string) => fired.push(name + (Date.now() - now)), 50, "timeout");
    const each = setInterval(() => fired.push("interval" + (Date.now() - now)), 20);
    mock.timers.tick(20);
    mock.timers.tick(20);
    clearInterval(each);
    mock.timers.tick(10);
    if (Date.now() !== now + 50) wrong.push("clock " + round);
    mock.timers.reset();
    const got = fired.join(",");
    if (got !== "interval20,interval40,timeout50") wrong.push(round + ":" + got);
  }
  return wrong.length === 0 ? "ok" : wrong.slice(0, 3).join(" ");
}

if (isMainThread) {
  const lines: string[] = [];
  const workers = [1000, 5000000].map((start) => new Worker(new URL(import.meta.url), { workerData: start }));
  let ready = 0;
  let running = workers.length;
  let real = 0;
  let mocked = 0;
  const beat = setInterval(() => {
    real++;
    if (Date.now() < 1e12) mocked++;
  }, 1);
  for (const worker of workers) {
    worker.on("error", (error: Error) => lines.push("error: " + error.message));
    worker.on("message", (message: string) => {
      if (message !== "ready") lines.push(message);
      else if (++ready === workers.length) for (const each of workers) each.postMessage("go");
    });
    worker.on("exit", () => {
      if (--running > 0) return;
      clearInterval(beat);
      console.log(lines.sort().join("\n"));
      console.log("main: " + (real > 0) + " " + mocked);
    });
  }
} else {
  parentPort!.once("message", () => {
    parentPort!.postMessage(workerData + ": " + rounds(workerData));
    parentPort!.close();
  });
  parentPort!.postMessage("ready");
}
