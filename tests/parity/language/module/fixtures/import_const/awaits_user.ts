import { AFTER } from "./awaits.ts";
console.log("awaits_user.ts", AFTER);
export function readAfter(o: any): any { return o[AFTER]; }
