import "./awaits_dep.ts";
import { log } from "./log.ts";
log.push("awaits-start");
await Promise.resolve();
log.push("awaits-end");
export const value = "awaits value";
