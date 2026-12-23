import { box } from "./box.ts";
export function after(o: any): any { box.v = "named"; return "after " + o.k; }
export const label = "label";
