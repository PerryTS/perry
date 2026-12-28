// parity-env: PERRY_GC_SCHEDULE_SEED=41
// The sync child_process forms check and copy the argument list one element
// at a time, and an element can be an accessor. Each getter here allocates
// enough to collect, so the argument array and the options move between two
// elements.
import { execFileSync, spawnSync } from "child_process";
let sink: any[] = [];
function churn(): void {
  for (let i = 0; i < 300; i++) sink[i] = { a: i, b: [i, i + 1] };
  sink = [];
}
function args(i: number): string[] {
  const list: any[] = ["first", "second", "third" + i, "fourth" + i];
  for (const at of [0, 1]) {
    Object.defineProperty(list, at, {
      enumerable: true,
      configurable: true,
      get() {
        churn();
        return "got" + at + i;
      },
    });
  }
  return list;
}
for (let i = 0; i < 2; i++) {
  console.log(String(spawnSync("echo", args(i), { encoding: "utf8" }).stdout).trim());
  console.log(String(execFileSync("echo", args(i), { encoding: "utf8" })).trim());
}
