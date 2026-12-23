export let n = 7;
export var v = 3;
export function step() { n++; v += 2; return n + 1; }
export function probe() { return n + v; }
export function early() { return late + 1; }
export let first = "";
try { first = String(early()); } catch (e: any) { first = e.constructor.name; }
let late = 5;
export function lateNow() { return late + 1; }
