// Negative-compile tests for #6185 (Tier-1 cross-heap containment in `perry/thread` worker
// closures).
// `await spawn(...)` in the ENCLOSING scope is the documented usage — the await is outside the
// worker body and must not trip the check.
import { spawn } from "perry/thread";
async function main(): Promise<void> {
  const result = await spawn(() => {
    let sum = 0;
    for (let i = 1; i <= 100; i++) sum += i;
    return sum;
  });
  console.log("spawn_result:" + result);
}
main();
