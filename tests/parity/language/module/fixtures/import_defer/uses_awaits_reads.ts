import { value as inner } from "./awaits_reads.ts";
import { log } from "./log.ts";
log.push("uses");
export const value = inner + 1;
