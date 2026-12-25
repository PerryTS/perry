// A database that a worker opens keeps its `verbose` function while the worker
// allocates, and is closed when the worker ends without `close()`.
import { Worker, isMainThread, parentPort, workerData } from "node:worker_threads";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import Database from "better-sqlite3";

const allocate = (rounds: number) => {
  let kept = 0;
  for (let round = 0; round < rounds; round++) {
    const rows: any[] = [];
    for (let i = 0; i < 20_000; i++) rows.push({ i, s: "x" + i, f: () => i });
    kept += rows.length;
  }
  return kept;
};

function log(tag: string) {
  let seen = 0;
  let wrong = 0;
  const text = tag + "-".repeat(40);
  const verbose = (sql: any) => {
    seen++;
    if (text !== tag + "-".repeat(40) || typeof sql !== "string") wrong++;
  };
  const db = new Database(":memory:", { verbose });
  for (let round = 0; round < 60; round++) {
    allocate(1);
    db.exec("SELECT " + round);
  }
  return `${tag}: seen ${seen} wrong ${wrong}`;
}

const run = (job: any) =>
  new Promise<string>((resolve) => {
    const worker = new Worker(new URL(import.meta.url), { workerData: job });
    let answer = "no answer";
    let failure = "";
    worker.on("message", (message) => {
      answer = message;
      if (job.end === "terminate") worker.terminate();
    });
    worker.on("error", (error: any) => (failure = `, error ${error.message}`));
    worker.on("exit", (code) => resolve(`${answer}${failure}, exit ${code}`));
  });

if (isMainThread) {
  console.log(log("main"));
  console.log(await run({ log: "worker" }));

  // The main thread's collections do not touch what an ended worker kept.
  let seen = 0;
  const db = new Database(":memory:", { verbose: () => seen++ });
  for (let i = 0; i < 5; i++) {
    await run({ open: true });
    allocate(30);
    db.exec("SELECT 1");
  }
  console.log("main after workers:", seen);

  // The locks of a worker's database end with the worker, however it ends and
  // with an iteration left half way. The committed row stays.
  const dir = mkdtempSync(join(tmpdir(), "worker-databases-"));
  for (const iterates of [false, true]) {
    for (const end of ["return", "exit", "throw", "terminate"]) {
      const file = join(dir, `${end}-${iterates}.db`);
      console.log(end, iterates, await run({ lock: file, iterates, end }));
      const again = new Database(file, { timeout: 0 });
      again.exec("BEGIN EXCLUSIVE; INSERT INTO t VALUES (2); COMMIT");
      console.log(again.prepare("SELECT x FROM t").all());
      again.close();
    }
  }
  rmSync(dir, { recursive: true });
} else if (workerData.log) {
  parentPort!.postMessage(log(workerData.log));
} else if (workerData.open) {
  const text = "w".repeat(30);
  new Database(":memory:", { verbose: () => text.length });
  parentPort!.postMessage("open");
} else {
  const db = new Database(workerData.lock);
  db.exec("CREATE TABLE t (x); INSERT INTO t VALUES (0); BEGIN EXCLUSIVE; INSERT INTO t VALUES (1)");
  if (workerData.iterates) db.prepare("SELECT x FROM t").iterate().next();
  parentPort!.postMessage("locked");
  if (workerData.end === "exit") process.exit(3);
  if (workerData.end === "throw") throw new Error("ended");
  if (workerData.end === "terminate") setInterval(() => {}, 1000);
}
