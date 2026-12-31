import "./imports_awaits_inner.ts";
import { value as inner } from "./awaits.ts";
import { log } from "./log.ts";
log.push("imports-awaits");
export const value = "read " + inner;
