import { box } from "./box.ts";
import tool from "./tool.cjs";
export function around(o: any): any { box.v = "around"; return tool.label + " " + o.k; }
