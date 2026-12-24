// execFile() validates its args (each element a Get), then reads every option
// through Gets that can run a getter, and keeps its callback until the child
// closes. A getter that allocates enough to collect moves the args list, the
// option bag and the callback; the runtime must read each from its root.
import { execFile } from "node:child_process";

let sink: any[] = [];
function churn(): void {
  for (let i = 0; i < 100000; i++) sink.push({ a: i, b: [i] });
  sink = [];
}

function run(i: number): Promise<void> {
  return new Promise((resolve) => {
    const ac = new AbortController();
    const args: string[] = ["-c", ""];
    Object.defineProperty(args, 1, {
      enumerable: true,
      get() {
        churn();
        return "echo $CPROOT_X; pwd";
      },
    });
    execFile(
      "/bin/sh",
      args,
      {
        get cwd(): string {
          churn();
          return "/tmp";
        },
        get env(): any {
          churn();
          return { CPROOT_X: "y" + i, PATH: process.env.PATH };
        },
        get encoding(): string {
          churn();
          return "utf8";
        },
        get timeout(): number {
          churn();
          return 20000;
        },
        get maxBuffer(): number {
          churn();
          return 1 << 20;
        },
        get signal(): any {
          churn();
          return ac.signal;
        },
        get killSignal(): string {
          churn();
          return "SIGTERM";
        },
      } as any,
      (err: any, stdout: any, stderr: any) => {
        churn();
        console.log(i, err === null, JSON.stringify(stdout), JSON.stringify(stderr));
        resolve();
      },
    );
    churn();
  });
}

(async () => {
  for (let i = 0; i < 3; i++) await run(i);
})();
