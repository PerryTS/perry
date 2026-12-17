// spawn() reads its args and every option through Gets that can run a getter,
// and builds the ChildProcess, its spawnargs and its pipe sockets with
// allocations. A getter that allocates enough to collect moves the option bag,
// the args list and the signal; the runtime must read each from its root, not
// from the address it held before the getter ran.
import { spawn } from "node:child_process";

let sink: any[] = [];
function churn(): void {
  for (let i = 0; i < 100000; i++) sink.push({ a: i, b: [i] });
  sink = [];
}

function run(i: number): Promise<void> {
  return new Promise((resolve) => {
    const ac = new AbortController();
    const args: string[] = ["-c", "", "arg" + i];
    Object.defineProperty(args, 1, {
      enumerable: true,
      get() {
        churn();
        return "echo $CPROOT_X; pwd";
      },
    });
    const child = spawn("/bin/sh", args, {
      get cwd(): string {
        churn();
        return "/tmp";
      },
      get env(): any {
        churn();
        return { CPROOT_X: "x" + i, PATH: process.env.PATH };
      },
      get stdio(): any {
        churn();
        return ["pipe", "pipe", "pipe"];
      },
      get signal(): any {
        churn();
        return ac.signal;
      },
      get killSignal(): string {
        churn();
        return "SIGTERM";
      },
      get argv0(): string {
        churn();
        return "sh" + i;
      },
    } as any);
    churn();
    let out = "";
    child.stdout!.on("data", (d: any) => (out += d));
    child.on("close", (code: any, sig: any) => {
      churn();
      console.log(i, JSON.stringify(child.spawnargs), child.spawnfile, JSON.stringify(out), code, sig);
      resolve();
    });
  });
}

(async () => {
  for (let i = 0; i < 3; i++) await run(i);
})();
