import { OPEN_KEY } from "./open_key.ts";
console.log("open_user.ts runs");
export function openRead(o: any): any { return OPEN_KEY + o[OPEN_KEY]; }
