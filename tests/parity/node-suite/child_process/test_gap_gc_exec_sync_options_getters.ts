// The sync child_process forms read their options one Get at a time, before
// and after building the command. Each getter here allocates enough to
// collect, so the options, the `env` object, its key list and the arguments
// all move between two reads.
import { execFileSync, execSync, spawnSync } from "child_process";
let sink: any[] = [];
function churn(): void {
  for (let i = 0; i < 300; i++) sink[i] = { a: i, b: [i, i + 1] };
  sink = [];
}
function options(i: number): any {
  return {
    get encoding(): string {
      churn();
      return "utf8";
    },
    get cwd(): string {
      churn();
      return "/tmp";
    },
    get env(): any {
      churn();
      return {
        PATH: "/usr/bin:/bin",
        get FIRST(): string {
          churn();
          return "one" + i;
        },
        get SECOND(): string {
          churn();
          return "two" + i;
        },
      };
    },
    get stdio(): any {
      churn();
      return ["pipe", "pipe", "pipe"];
    },
    get timeout(): number {
      churn();
      return 20000;
    },
    get maxBuffer(): number {
      churn();
      return 100000;
    },
  };
}
const script = 'echo "$FIRST $SECOND $PWD"';
for (let i = 0; i < 2; i++) {
  console.log(String(execSync(script, options(i))).trim());
  console.log(String(execFileSync("sh", ["-c", script + i], options(i))).trim());
  console.log(String(spawnSync("sh", ["-c", script + i], options(i)).stdout).trim());
}
