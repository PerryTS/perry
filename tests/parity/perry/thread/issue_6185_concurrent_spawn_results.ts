// #6185 Tier 2 (end-to-end): owner-tagged cross-thread dispatch must not disturb any of the shipped
// `perry/thread` / timer behavior.
// Many concurrent `spawn`s settle in the right order with the right values — the owner-filtered
// drain is an order-preserving partition, not a `swap_remove` filter (which would shuffle the
// settle order).
import { spawn } from "perry/thread";
async function main(): Promise<void> {
  const jobs = [1, 2, 3, 4, 5, 6, 7, 8].map((n) =>
    spawn(() => {
      let acc = 0;
      for (let i = 0; i < 1000; i++) acc += n;
      return acc;
    })
  );
  const results = await Promise.all(jobs);
  console.log(results.join(","));
}
main();
