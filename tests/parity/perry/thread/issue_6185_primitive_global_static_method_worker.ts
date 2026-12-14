// Negative-compile tests for #6185 (Tier-1 cross-heap containment in `perry/thread` worker
// closures).
// Primitive module globals stay allowed from a static-method worker closure too (the static-method
// FnCtx now has the type info to tell the difference, rather than allowing everything by
// ignorance).
import { parallelMap } from "perry/thread";
const factor = 4;
class Jobs {
  static run(data: number[]): number[] {
    return parallelMap(data, (x: number) => x * factor);
  }
}
console.log(Jobs.run([1, 2, 3]));
