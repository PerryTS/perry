import { box } from "./box.ts";
export function late(o: any): any { box.v = "late"; return "late " + o.k; }
export function mark(x: any) { box.v = x; }
