// Holds star_a's namespace, with its `X` entry, before star_a's body ran.
import * as nsA from "./star_a.ts";
const held: any = nsA;
console.log("b sees X:", typeof held.X);
export function later(): string {
  return typeof held.X + " " + held.X.XV;
}
