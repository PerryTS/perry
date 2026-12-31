import { log } from "./log.ts";
log.push("other-start");
await Promise.resolve();
log.push("other-end");
