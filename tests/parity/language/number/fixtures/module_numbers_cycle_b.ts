import { getX, getY } from "../module_numbers_cycle.ts";
export let seen = "";
console.log("b:", getX(), typeof getX());
try { console.log("b:", getY()); } catch (e: any) { console.log("b:", e.constructor.name); }
export const bDone = 1;
