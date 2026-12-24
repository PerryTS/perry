// Negative-compile tests for #6185 (Tier-1 cross-heap containment in `perry/thread` worker
// closures).
// The documented workaround: bind the module global to a function-scope local so the closure
// captures it and the value is deep-copied.
import { parallelMap } from "perry/thread";
const config = { threshold: 5 };
const data = [1, 2, 3];
function run(): number[] {
  const threshold = config.threshold;
  return parallelMap(data, (x: number) => x * threshold);
}
console.log(run());
