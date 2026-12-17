// fork() reads its args and every option through Gets that can run a getter,
// and builds the ChildProcess, its spawnargs, its channel and its pipe sockets
// with allocations. A getter that allocates enough to collect moves the option
// bag, the args list, the stdio list and the signal. execPath is /bin/echo, so
// the child prints its argv (execArgv, module, args) and exits.
import { fork } from "node:child_process";

let sink: any[] = [];
function churn(): void {
  for (let i = 0; i < 100000; i++) sink.push({ a: i, b: [i] });
  sink = [];
}

function run(i: number): Promise<void> {
  return new Promise((resolve) => {
    const ac = new AbortController();
    const args: string[] = ["a" + i, ""];
    Object.defineProperty(args, 1, {
      enumerable: true,
      get() {
        churn();
        return "b" + i;
      },
    });
    const child = fork("mod.js", args, {
      execPath: "/bin/echo",
      get execArgv(): string[] {
        churn();
        return ["--x" + i];
      },
      get cwd(): string {
        churn();
        return "/tmp";
      },
      get env(): any {
        churn();
        return { PATH: process.env.PATH };
      },
      get stdio(): any {
        churn();
        return ["pipe", "pipe", "pipe", "ipc"];
      },
      get signal(): any {
        churn();
        return ac.signal;
      },
      get killSignal(): string {
        churn();
        return "SIGTERM";
      },
    } as any);
    churn();
    let out = "";
    child.stdout!.on("data", (d: any) => (out += d));
    child.on("exit", (code: any, sig: any) => {
      churn();
      console.log(i, "exit", code, sig, JSON.stringify(child.spawnargs.slice(1)));
    });
    child.on("close", () => {
      console.log(i, "close", JSON.stringify(out));
      resolve();
    });
  });
}

(async () => {
  for (let i = 0; i < 3; i++) await run(i);
})();
