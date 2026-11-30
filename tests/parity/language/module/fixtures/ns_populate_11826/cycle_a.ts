// Entered first, but its dependency cycle_b evaluates before its body.
import { readLater } from "./cycle_b.ts";
console.log("a body start");
export let LA = 1;
export const CA = "ca";
console.log("a body end", readLater());
