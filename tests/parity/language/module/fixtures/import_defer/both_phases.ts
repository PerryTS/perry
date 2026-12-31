import defer * as both from "./last.ts";
import "./plain.ts";
import { value } from "./last.ts";
import { log } from "./log.ts";
log.push("both-phases");
export const same = (both as any).value === value;
