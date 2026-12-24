// Negative-compile tests for #6185 (Tier-1 cross-heap containment in `perry/thread` worker
// closures).
// Primitive module globals (number, string) are plain 64-bit copies / immutable rooted data —
// reading them in a worker stays allowed.
import { parallelMap } from "perry/thread";
const factor = 3;
const label = "x";
const data = [1, 2, 3];
const out = parallelMap(data, (x: number) => x * factor);
console.log(label, out[0], out[1], out[2]);
