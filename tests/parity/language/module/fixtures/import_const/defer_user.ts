import { DEFER_KEY } from "./defer_key.ts";
console.log("defer_user.ts runs");
export function deferRead(o: any): any { return o[DEFER_KEY] + DEFER_KEY; }
