// #6185 Tier 2 (end-to-end): owner-tagged cross-thread dispatch must not disturb any of the shipped
// `perry/thread` / timer behavior.
// `spawn`'s completion still resolves on the agent that spawned it. This is the queue whose drain
// was previously unconditional: the result is tagged with the *spawning* agent (captured on the
// spawning thread, not inside the worker), so the main thread — and only the main thread — settles ...
import { spawn } from "perry/thread";
async function main(): Promise<void> {
  const result = await spawn(() => {
    let sum = 0;
    for (let i = 1; i <= 100; i++) sum += i;
    return sum;
  });
  console.log("spawn:" + result);
}
main();
