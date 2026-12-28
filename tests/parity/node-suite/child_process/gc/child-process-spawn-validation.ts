// parity-env: PERRY_GC_SCHEDULE_SEED=41
// `new ChildProcess().spawn(options)` checks `file`, then `args`. A `file`
// getter that collects moves the options before `args` is read.
import { ChildProcess } from "child_process";
let sink: any[] = [];
function churn(): void {
  for (let i = 0; i < 300; i++) sink[i] = { a: i, b: [i, i + 1] };
  sink = [];
}
let codes = "";
for (let i = 0; i < 3; i++) {
  try {
    (new (ChildProcess as any)() as any).spawn({
      get file(): string {
        churn();
        return "echo";
      },
      get args(): any {
        churn();
        return i;
      },
    });
    codes += "none ";
  } catch (e: any) {
    codes += e.code + " ";
  }
}
console.log(codes.trim());
