import { log } from "./log.ts";
log.push("throws");
throw { reason: "body" };
