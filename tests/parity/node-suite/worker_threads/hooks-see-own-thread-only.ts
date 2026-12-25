// createHook and v8.promiseHooks belong to the thread that enabled them: two
// workers that run the same hooks at the same time each see their own
// resources and promises, and nothing of the other's.
import { AsyncResource, asyncWrapProviders, createHook, executionAsyncResource } from "node:async_hooks";
import { promiseHooks } from "node:v8";
import { isMainThread, parentPort, Worker, workerData } from "node:worker_threads";

function resources(tag: string): string {
  const seen: { n: number; names: string[] } = { n: 0, names: [] };
  const hook = createHook({
    init(_id: number, type: string) {
      if (!type.startsWith("OWN")) return;
      seen.n++;
      seen.names.push(type + ":" + tag);
    },
  });
  hook.enable();
  for (let i = 0; i < 4000; i++) new AsyncResource("OWN" + i);
  hook.disable();
  const inOrder = seen.names.every((name, i) => name === "OWN" + i + ":" + tag);
  return seen.n + " " + inOrder;
}

async function destroyed(tag: string): Promise<string> {
  const mine = new Set<number>();
  const other: string[] = [];
  let hits = 0;
  const hook = createHook({
    init(id: number, type: string) {
      if (type === tag) mine.add(id);
      else if (type.startsWith("w")) other.push(type);
    },
    destroy(id: number) {
      if (mine.delete(id)) hits++;
    },
  });
  hook.enable();
  for (let round = 0; round < 20; round++) {
    for (let i = 0; i < 100; i++) new AsyncResource(tag).emitDestroy();
    await new Promise<void>((resolve) => setImmediate(resolve));
  }
  hook.disable();
  return hits + " " + mine.size + " " + other.length;
}

async function promises(tag: string): Promise<string> {
  const seen: string[] = [];
  const stop = promiseHooks.onInit(() => {
    if (seen.length < 100000) seen.push(tag + seen.length);
  });
  for (let i = 0; i < 2000; i++) await Promise.resolve(i);
  stop();
  const count = seen.length;
  await Promise.resolve();
  return (count >= 2000) + " " + seen.every((name, i) => name === tag + i) + " " + (seen.length === count);
}

if (isMainThread) {
  const lines: string[] = [];
  const workers = ["w0", "w1"].map((tag) => new Worker(new URL(import.meta.url), { workerData: tag }));
  let ready = 0;
  let running = workers.length;
  for (const worker of workers) {
    worker.on("message", (message: string) => {
      if (message !== "ready") lines.push(message);
      else if (++ready === workers.length) for (const each of workers) each.postMessage("go");
    });
    worker.on("exit", () => {
      if (--running === 0) console.log(lines.sort().join("\n"));
    });
  }
} else {
  const tag: string = workerData;
  parentPort!.once("message", async () => {
    const top = executionAsyncResource() as { tag?: string };
    top.tag = tag;
    const lines = [resources(tag), await destroyed(tag), await promises(tag), typeof asyncWrapProviders.TCPWRAP, top.tag];
    parentPort!.postMessage(tag + ": " + lines.join(" | "));
    parentPort!.close();
  });
  parentPort!.postMessage("ready");
}
