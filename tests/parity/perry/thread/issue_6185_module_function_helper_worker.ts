// Negative-compile tests for #6185 (Tier-1 cross-heap containment in `perry/thread` worker
// closures).
// Module-level `function` declarations are static code, not heap closure objects — calling them
// from a worker stays allowed (docs' spawn-multiple pattern).
import { parallelMap } from "perry/thread";
function double(x: number): number { return x * 2; }
const data = [1, 2, 3];
const out = parallelMap(data, (x: number) => double(x));
console.log(out);
