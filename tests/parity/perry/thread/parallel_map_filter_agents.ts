// #6185 Tier 2 (end-to-end): owner-tagged cross-thread dispatch must not disturb any of the shipped
// `perry/thread` / timer behavior.
// `parallelMap` / `parallelFilter` workers each claim (and retire) their own agent. Their results
// must be unaffected and order-preserved.
import { parallelMap, parallelFilter } from "perry/thread";
const nums = [1, 2, 3, 4, 5, 6, 7, 8];
const doubled = parallelMap(nums, (x: number) => x * 2);
const evens = parallelFilter(nums, (x: number) => x % 2 === 0);
console.log("map:" + doubled.join(","));
console.log("filter:" + evens.join(","));
