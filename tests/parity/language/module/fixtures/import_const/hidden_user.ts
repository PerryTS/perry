import { HIDDEN_KEY } from "./hidden_key.ts";
console.log("hidden_user.ts runs", HIDDEN_KEY);
export function hiddenRead(o: any): any { return HIDDEN_KEY + o[HIDDEN_KEY]; }
