// parity-env: PERRY_GC_SCHEDULE_SEED=41
// spawnSync validates its options bag field by field, and every field is a Get
// that can run a getter. A getter that allocates enough to collect moves the
// bag; the validator must read the next field from the moved bag, not from the
// address it held before the getter ran.
import { spawnSync } from "child_process";
let sink: any[] = [];
function churn(): void {
  for (let i = 0; i < 300; i++) sink.push({ a: i, b: [i, i + 1] });
  sink = [];
}
let total = 0;
for (let i = 0; i < 3; i++) {
  const r = spawnSync("echo", ["hi" + i], {
    encoding: "utf8",
    get cwd(): string {
      churn();
      return "/tmp";
    },
    get timeout(): number {
      churn();
      return 10000;
    },
  } as any);
  total += String(r.stdout).trim().length;
}
console.log(total);
