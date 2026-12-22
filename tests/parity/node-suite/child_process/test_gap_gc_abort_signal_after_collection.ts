// The AbortSignal passed to spawn/fork is recorded on the live child
// and the abort listener is installed on it. Both happen after allocations and
// a killSignal Get (a getter here) that can collect and move the fresh signal;
// the record and the listener must name the moved signal, so an abort fired
// after more collections still kills the child.
import { spawn, fork } from "node:child_process";

let sink: any[] = [];
function churn(): void {
  for (let i = 0; i < 100000; i++) sink.push({ a: i, b: [i] });
  sink = [];
}

function opts(ac: AbortController): any {
  return {
    signal: ac.signal,
    get killSignal(): string {
      churn();
      return "SIGKILL";
    },
  };
}

function spawnCase(): Promise<void> {
  return new Promise((resolve) => {
    const ac = new AbortController();
    const child = spawn("sleep", ["30"], opts(ac));
    child.on("error", (e: any) => console.log("spawn error", e.name, e.code));
    child.on("close", (code: any, sig: any) => {
      console.log("spawn close", code, sig, child.killed);
      resolve();
    });
    setTimeout(() => {
      churn();
      churn();
      ac.abort();
    }, 50);
  });
}

function forkCase(): Promise<void> {
  return new Promise((resolve) => {
    const ac = new AbortController();
    const o = opts(ac);
    o.execPath = "/bin/sleep";
    o.execArgv = [];
    o.silent = true;
    const child = fork("30", [], o);
    child.on("error", (e: any) => console.log("fork error", e.name, e.code));
    child.on("close", (code: any, sig: any) => {
      console.log("fork close", code, sig, child.killed);
      resolve();
    });
    setTimeout(() => {
      churn();
      churn();
      ac.abort();
    }, 50);
  });
}

(async () => {
  await spawnCase();
  await forkCase();
})();
