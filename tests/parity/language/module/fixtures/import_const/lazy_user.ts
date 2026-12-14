import { ARGS, LIMIT } from "./keys.ts";
console.log("lazy_user.ts runs");
export function lazyRead(o: any): any { return o[ARGS] + LIMIT; }
