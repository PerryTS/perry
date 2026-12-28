// Node writes these functions as methods: none has a `prototype`.
import * as events from "node:events";
import * as os from "node:os";
import * as path from "node:path";
import * as util from "node:util";
const groups: Record<string, [any, string[]]> = {
  path: [path, ["join", "basename", "resolve", "parse"]],
  os: [os, ["type"]],
  types: [util.types, ["isDate", "isMap"]],
  events: [events, ["once"]],
};
for (const [group, [module, names]] of Object.entries(groups)) {
  for (const name of names) {
    const fn = module[name];
    console.log(group, name, typeof fn, fn.prototype, "prototype" in fn, Object.getOwnPropertyNames(fn).join());
  }
}
try {
  new (path as any).join("a");
} catch (error: any) {
  console.log(error.name, error.message);
}
console.log(typeof (events.EventEmitter as any).prototype, typeof (util.inherits as any).prototype);
