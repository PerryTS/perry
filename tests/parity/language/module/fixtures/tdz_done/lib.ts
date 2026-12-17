// R-TDZ-DONE: lib imports dep, but no module loads lib back, so nothing
// outside lib runs while its body runs.
import { base } from "./dep.ts";

// A closure created before the declarators, run by a timer after the body.
const later = () => TABLE[0] + COUNT;
setTimeout(() => console.log("timer", later()), 0);

// A hoisted function called before the declarators: dead zone.
let early = "";
try {
  early = String(peekLet());
} catch (e) {
  early = (e as Error).constructor.name;
}

// A class instantiated before the declarators: dead zone in its method.
class Early {
  read(): number {
    return TABLE[1];
  }
}
let classEarly = "";
try {
  classEarly = String(new Early().read());
} catch (e) {
  classEarly = (e as Error).constructor.name;
}

export function peekLet(): number {
  return COUNT;
}

// Reached only from importers: runs after the whole body.
export function sum(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s += TABLE[i] + base;
  return s + helper();
}

function helper(): number {
  return COUNT * 2;
}

export function report(): string {
  return `early=${early} class=${classEarly} late=${new Early().read()}`;
}

export const TABLE = new Uint8Array([1, 2, 3, 4]);
export let COUNT = 7;
