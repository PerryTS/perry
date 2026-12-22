// Evaluates before owner's body: every read of C here is in its dead zone.
import { C } from "./owner.ts";
import * as nsO from "./owner.ts";
import { ns } from "./outer.ts";
const left = () => {
  console.log("left operand");
  return {};
};
const reads: [string, () => unknown][] = [
  ["instanceof", () => left() instanceof C],
  ["optional namespace", () => typeof (nsO as any)?.C],
  ["re-exported namespace", () => typeof ns.C],
];
for (const [k, f] of reads) {
  try {
    console.log(k, f());
  } catch (e: any) {
    console.log(k, e.constructor.name + ": " + e.message);
  }
}
// Runs after owner's body: the guard passes and the class answers.
export function isC(v: unknown) {
  return (left(), v) instanceof C;
}
