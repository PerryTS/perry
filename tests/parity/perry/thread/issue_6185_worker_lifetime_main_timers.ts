// #6185 Tier 2 (end-to-end): owner-tagged cross-thread dispatch must not disturb any of the shipped
// `perry/thread` / timer behavior.
// Timers scheduled while worker agents are alive still belong to — and fire on — the main agent.
// The worker's own tick (had it run one) would skip them, and retiring the worker must not purge
// them: `retire_agent` keys on the owner tag, so only the worker's own entries go.
import { spawn, parallelMap } from "perry/thread";
async function main(): Promise<void> {
  const fired: string[] = [];
  setTimeout(() => fired.push("before-worker"), 30);

  // Workers come and go (each claims an agent, then retires it) while the
  // main agent's timers are pending.
  const doubled = parallelMap([1, 2, 3], (x: number) => x * 2);
  const sum = await spawn(() => 7 * 6);

  setTimeout(() => fired.push("after-worker"), 60);
  await new Promise<void>((r) => setTimeout(r, 200));

  console.log("map:" + doubled.join(","));
  console.log("spawn:" + sum);
  console.log("timers:" + fired.join(","));
}
main();
