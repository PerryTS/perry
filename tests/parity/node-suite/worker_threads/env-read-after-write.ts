// Each thread reads its own environment, and with SHARE_ENV the writes of the
// other one, however often the same names were read before.
import { fileURLToPath } from "node:url";
import { isMainThread, parentPort, SHARE_ENV, Worker, workerData } from "node:worker_threads";

const key = (name: string) => name.split("").join("");
const read = () => [process.env.WAR_A, process.env.WAR_B, process.env.WAR_SET];
const file = fileURLToPath(import.meta.url);

if (!isMainThread) {
  if (workerData === "echo") {
    parentPort!.on("message", (m) => {
      if (m === "end") return parentPort!.close();
      process.env.WAR_A = String(Number(process.env.WAR_A) + 1);
      parentPort!.postMessage(process.env.WAR_A);
    });
    parentPort!.postMessage(process.env.WAR_A);
  } else {
    const before = read();
    process.env[key("WAR_A")] = "worker";
    process.env[key("WAR_B")] = "new";
    const after = read();
    delete process.env.WAR_SET;
    parentPort!.postMessage([before, after, read()]);
  }
} else {
  const run = (options: object) =>
    new Promise((resolve, reject) => {
      let got: unknown;
      const w = new Worker(file, options);
      w.on("message", (m) => (got = m));
      w.on("error", reject);
      w.on("exit", () => resolve(got));
    });
  const show = (name: string, got: unknown) => console.log(name, JSON.stringify(got), JSON.stringify(read()));

  process.env[key("WAR_A")] = "main";
  process.env[key("WAR_SET")] = "outer";
  delete process.env.WAR_B;
  show("start", null);
  show("copied", await run({ workerData: "once" }));
  show("given", await run({ workerData: "once", env: { WAR_A: "given" } }));
  show("shared", await run({ workerData: "once", env: SHARE_ENV }));

  process.env[key("WAR_A")] = "0";
  const seen: unknown[] = [];
  await new Promise<void>((done) => {
    const w = new Worker(file, { workerData: "echo", env: SHARE_ENV });
    w.on("message", (m) => {
      seen.push([m, process.env.WAR_A]);
      if (seen.length === 40) return w.postMessage("end");
      process.env.WAR_A = String(Number(process.env.WAR_A) + 1);
      w.postMessage("go");
    });
    w.on("exit", () => done());
  });
  console.log("turns", JSON.stringify(seen));
}
