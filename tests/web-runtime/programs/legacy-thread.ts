// #15233: perry/thread runs on the web runtime. Node has no perry/thread, so
// the test holds the expected output.
import { parallelMap, spawn } from "perry/thread";
const mapped = parallelMap([1, 2, 3, 4], (x: number) => [x, x * 2].map(v => v + 1).join("-"));
console.log(JSON.stringify(mapped));
spawn(() => ({ a: [1, 2].length, s: "ok".toUpperCase() })).then(v => console.log(JSON.stringify(v)));
