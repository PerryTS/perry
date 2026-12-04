// Holds cycle_a's namespace as a value before cycle_a's body has run.
import * as nsA from "./cycle_a.ts";
console.log("b body");
const held: any = nsA;
try {
  console.log(held.LA);
} catch (e: any) {
  console.log(e.constructor.name + ": " + e.message);
}
export function readLater(): string {
  return held.LA + ":" + held.CA;
}
