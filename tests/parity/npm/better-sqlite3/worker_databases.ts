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
  // with an iteration left half way, over rows or over the groups of an
  // aggregate that calls JS. The committed row stays.
  const dir = mkdtempSync(join(tmpdir(), "worker-databases-"));
  for (const iterates of [false, true, "aggregate"]) {
    for (const end of ["return", "exit", "throw", "terminate"]) {
      const file = join(dir, `${end}-${iterates}.db`);
      console.log(end, iterates, await run({ lock: file, iterates, end }));
      const again = new Database(file, { timeout: 0 });
      again.exec("BEGIN EXCLUSIVE; INSERT INTO t VALUES (2); COMMIT");
      console.log(again.prepare("SELECT x FROM t").all());
      again.close();
    }
  }

  // So do they when the worker ends while a SQL function runs.
  for (const inside of ["get", "all", "run", "iterate", "aggregate", "write"]) {
    for (const end of ["exit", "terminate"]) {
      const file = join(dir, `inside-${inside}-${end}.db`);
      console.log(inside, end, await run({ lock: file, inside, end }));
      const again = new Database(file, { timeout: 0 });
      again.exec("BEGIN EXCLUSIVE; INSERT INTO t VALUES (2); COMMIT");
      console.log(again.prepare("SELECT x FROM t").all());
      again.close();
    }
  }

  // Outside a transaction the statement that was running is undone, also when
  // the database has a virtual table with statements of its own.
  for (const partly of ["UPDATE t SET x = last(x)", "INSERT INTO words SELECT last(x) FROM t", "logger", "plan"]) {
    for (const end of ["exit", "terminate"]) {
      const file = join(dir, `partly-${end}-${partly.slice(0, 6)}.db`);
      console.log(partly, end, await run({ partly, lock: file, end }));
      const again = new Database(file, { timeout: 0 });
      again.exec("BEGIN EXCLUSIVE; INSERT INTO t VALUES (9); COMMIT");
      console.log(again.prepare("SELECT x FROM t").pluck().all(), again.prepare("SELECT w FROM words").pluck().all());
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
} else if (workerData.partly) {
  const last = (x: number) => {
    if (x < 3) return x + 100;
    parentPort!.postMessage("inside");
    if (workerData.end === "exit") process.exit(3);
    for (;;);
  };
  const logger = workerData.partly === "logger";
  const verbose = (sql: string) => void (logger && sql === "SELECT 3" && last(3));
  const db = new Database(workerData.lock, { verbose });
  db.exec("CREATE TABLE t (x); INSERT INTO t VALUES (1), (2), (3), (4); CREATE VIRTUAL TABLE words USING fts5(w)");
  db.exec("INSERT INTO words VALUES ('kept')");
  db.function("last", { deterministic: true }, last);
  if (workerData.partly === "plan") {
    db.exec("CREATE INDEX by_x ON t (x); ANALYZE; BEGIN IMMEDIATE; UPDATE t SET x = 0");
    db.prepare("SELECT x FROM t WHERE x = last(3)");
  }
  db.exec(logger ? "SELECT 3" : workerData.partly);
} else {
  const db = new Database(workerData.lock);
  db.exec("CREATE TABLE t (x); INSERT INTO t VALUES (0); BEGIN EXCLUSIVE; INSERT INTO t VALUES (1)");
  if (workerData.iterates === true) db.prepare("SELECT x FROM t").iterate().next();
  if (workerData.iterates === "aggregate") {
    db.aggregate("total", {
      start: () => [0],
      step: (sum: number[], x: number) => [sum[0] + x],
      inverse: (sum: number[], x: number) => [sum[0] - x],
      result: (sum: number[]) => sum[0],
    });
    db.prepare("SELECT total(x) OVER (PARTITION BY x) FROM t").iterate().next();
    db.prepare("SELECT total(x) FROM t GROUP BY x").iterate().next();
  }
  parentPort!.postMessage("locked");
  if (workerData.inside) {
    const last = () => {
      if (workerData.end === "exit") process.exit(3);
      for (;;);
    };
    db.function("last", last);
    db.aggregate("last_sum", { start: 0, step: last });
    db.prepare("SELECT x FROM t").all();
    if (workerData.inside === "get") db.prepare("SELECT last()").get();
    if (workerData.inside === "all") db.prepare("SELECT x, last() FROM t ORDER BY x DESC").all();
    if (workerData.inside === "run") db.prepare("INSERT INTO t SELECT last() FROM t").run();
    if (workerData.inside === "iterate") db.prepare("SELECT x, last() FROM t").iterate().next();
    if (workerData.inside === "aggregate") db.prepare("SELECT last_sum() FROM t GROUP BY x").all();
    if (workerData.inside === "write") db.exec("UPDATE t SET x = last()");
  }
  if (workerData.end === "exit") process.exit(3);
  if (workerData.end === "throw") throw new Error("ended");
  if (workerData.end === "terminate") setInterval(() => {}, 1000);
}
