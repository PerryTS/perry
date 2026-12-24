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
    worker.on("message", (message) => (answer = message));
    worker.on("error", (error: any) => (answer = `error ${error.message}`));
    worker.on("exit", (code) => resolve(`${answer}, exit ${code}`));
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

  // The write lock of a worker's database ends with the worker.
  const dir = mkdtempSync(join(tmpdir(), "worker-databases-"));
  const file = join(dir, "a.db");
  console.log(await run({ lock: file }));
  const again = new Database(file, { timeout: 0 });
  again.exec("INSERT INTO t VALUES (2)");
  console.log(again.prepare("SELECT x FROM t").all());
  again.close();
  rmSync(dir, { recursive: true });
} else if (workerData.log) {
  parentPort!.postMessage(log(workerData.log));
} else if (workerData.open) {
  const text = "w".repeat(30);
  new Database(":memory:", { verbose: () => text.length });
  parentPort!.postMessage("open");
} else {
  const db = new Database(workerData.lock);
  db.exec("CREATE TABLE t (x); BEGIN EXCLUSIVE; INSERT INTO t VALUES (1)");
  parentPort!.postMessage("locked");
}
