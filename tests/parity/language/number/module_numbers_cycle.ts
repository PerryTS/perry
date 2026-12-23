// R-NUM-GLOBAL: an import cycle reads the bindings before this module has started.
import { bDone } from "./fixtures/module_numbers_cycle_b.ts";
export var x = 5;
export let y = 1;
export function getX() { return x + 1; }
export function getY() { return y + 1; }
console.log("a:", getX(), getY(), bDone + 1);
