// A program that was started with an ignored signal (`nohup`) starts its
// children with the default one, however it starts them.
import { exec, execFile, fork, spawn, spawnSync } from "node:child_process";
import cluster from "node:cluster";
import { once } from "node:events";

const node = /node(\.exe)?$/.test(process.execPath);
const self = node ? [...process.execArgv, process.argv[1]] : [];
const suicide = "kill -HUP $$; echo survived";

if (process.env.IGNORED_ROLE === "idle") {
  process.send!("ready");
  setInterval(() => {}, 1000);
} else if (cluster.isWorker) {
  setInterval(() => {}, 1000);
} else if (process.env.IGNORED_ROLE === "parent") {
  const show = (how: string, code: unknown, signal: unknown) => console.log(how, code, signal);
  const child = spawn("sleep", ["20"]);
  child.kill("SIGHUP");
  show("spawn", ...((await once(child, "close")) as [unknown, unknown]));
  const detached = spawn("sleep", ["20"], { detached: true, stdio: ["ignore", "pipe", "pipe", "pipe"] });
  detached.kill("SIGHUP");
  show("detached", ...((await once(detached, "close")) as [unknown, unknown]));
  const sync = spawnSync("/bin/sh", ["-c", suicide]);
  show("spawnSync", sync.status, sync.signal);
  await new Promise<void>((done) => exec(suicide, (error, stdout) => {
    show("exec", error?.signal, JSON.stringify(stdout));
    done();
  }));
  await new Promise<void>((done) => execFile("/bin/sh", ["-c", suicide], (error, stdout) => {
    show("execFile", error?.signal, JSON.stringify(stdout));
    done();
  }));
  const forked = fork(process.argv[1], [], { env: { ...process.env, IGNORED_ROLE: "idle" } });
  await once(forked, "message");
  forked.kill("SIGHUP");
  show("fork", ...((await once(forked, "exit")) as [unknown, unknown]));
  const worker = cluster.fork();
  await once(worker, "online");
  worker.process.kill("SIGHUP");
  show("cluster", ...((await once(worker, "exit")) as [unknown, unknown]));
} else {
  const run = spawnSync("/bin/sh", ["-c", 'trap "" HUP; exec "$@"', "sh", process.execPath, ...self], {
    env: { ...process.env, IGNORED_ROLE: "parent" },
    encoding: "utf8",
    timeout: 15000,
  });
  console.log(run.status, run.signal, run.stdout, run.stderr);
}
