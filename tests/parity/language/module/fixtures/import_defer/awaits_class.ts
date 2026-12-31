import { Late } from "../../import-defer-class-cycle.ts";
import { log } from "./log.ts";
await 0;
try {
  log.push("class=" + Late.tag);
} catch (e) {
  log.push((e as Error).name + ": " + (e as Error).message);
}
export const tag = () => "tag=" + Late.tag;
