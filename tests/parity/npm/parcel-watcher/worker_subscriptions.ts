// The callback of a subscription runs on the thread that subscribed, however
// much either thread allocates, and a worker that ends stops its watchers.
import { subscribe } from "@parcel/watcher";
import { mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Worker, isMainThread, parentPort, threadId } from "node:worker_threads";

const allocate = (rounds: number) => {
  for (let round = 0; round < rounds; round++) {
    const rows: any[] = [];
    for (let i = 0; i < 20_000; i++) rows.push({ i, s: "x" + i, f: () => i });
    if (rows.length !== 20_000) throw new Error("allocate");
  }
};
const directory = () => realpathSync(mkdtempSync(join(tmpdir(), "watch-worker-")));

/** Write files until each was reported, and say what the callback saw. */
async function watch(name: string) {
  const dir = directory();
  const thread = threadId;
  const text = name + "-".repeat(40);
  let wrong = 0;
  let last = "";
  let reported = () => {};
  const subscription = await subscribe(dir, (error, events) => {
    if (error || threadId !== thread || text !== name + "-".repeat(40)) wrong++;
    if (events.some((event) => event.path === last)) reported();
  });
  for (let i = 0; i < 10; i++) {
    allocate(5);
    last = join(dir, "file" + i);
    const seen = new Promise<void>((resolve) => (reported = resolve));
    writeFileSync(last, "x");
    await seen;
  }
  await subscription.unsubscribe();
  rmSync(dir, { recursive: true });
  return `${name}: wrong ${wrong}`;
}

const run = (workerData: string) =>
  new Promise<string>((resolve) => {
    const worker = new Worker(new URL(import.meta.url), { argv: [workerData] });
    let answer = "no answer";
    worker.on("message", (message) => (answer = message));
    worker.on("error", (error: any) => (answer = `error ${error.message}`));
    worker.on("exit", (code) => resolve(`${answer}, exit ${code}`));
  });

if (isMainThread) {
  console.log(await watch("main"));
  const both = [watch("main"), run("watch")];
  console.log((await Promise.all(both)).join(" | "));
  // A subscription that is left when its worker ends keeps nothing running.
  console.log(await run("leave"));
  allocate(30);
} else if (process.argv[2] === "watch") {
  parentPort!.postMessage(await watch("worker"));
} else {
  const dir = directory();
  await subscribe(dir, () => {});
  parentPort!.postMessage("left");
  process.exit(0);
}
