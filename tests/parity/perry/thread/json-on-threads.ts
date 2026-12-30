// JSON.parse on the threads of `perry/thread` over many rounds.
import { parallelMap, spawn } from "perry/thread";

function work(id: number): string {
  let wrong = 0;
  let first = "";
  for (let round = 0; round < 20; round++) {
    const parsed: any = JSON.parse(`{"address":"x","family":"y","k${round}":${round}}`);
    const keys = Object.keys(parsed).join();
    if (keys !== `address,family,k${round}` || parsed.address !== "x") {
      wrong++;
      first ||= keys;
    }
    const filler: string[] = [];
    for (let i = 0; i < 100000; i++) filler.push("filler " + i);
  }
  return `${id}: ${wrong} wrong ${first}`;
}

console.log("main", work(0));
console.log("spawn", await spawn(() => work(1)));
console.log("parallelMap", parallelMap([2, 3, 4], (id: number) => work(id)).join("; "));
