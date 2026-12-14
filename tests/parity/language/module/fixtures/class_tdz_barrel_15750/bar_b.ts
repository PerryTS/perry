// Evaluates before bar_a's and bar_d's bodies, through the barrel.
import { C, D, nsA } from "./bar_index.ts";
import * as all from "./bar_index.ts";
const reads: [string, () => unknown][] = [
  ["export from", () => typeof C],
  ["export star", () => typeof D],
  ["export star as", () => typeof nsA.C],
  ["barrel namespace", () => typeof (all as any).C],
  ["new through barrel", () => new C()],
];
for (const [k, f] of reads) {
  try {
    console.log(k, f());
  } catch (e: any) {
    console.log(k, e.constructor.name + ": " + e.message);
  }
}
