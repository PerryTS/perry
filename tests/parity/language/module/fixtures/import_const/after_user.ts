import { AFTER_KEY } from "./after_key.ts";
console.log("after_user.ts runs", AFTER_KEY);
export function afterRead(o: any): any { return AFTER_KEY + " " + o[AFTER_KEY]; }
