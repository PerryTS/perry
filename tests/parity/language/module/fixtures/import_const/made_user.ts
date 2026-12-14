import { MADE_KEY } from "./made_key.ts";
export function madeRead(o: any): any { return MADE_KEY + o[MADE_KEY]; }
