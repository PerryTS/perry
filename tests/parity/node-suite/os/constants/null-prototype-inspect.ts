// #17145: os.constants and fs.constants tables print as null-prototype objects and have no string form.
import * as os from "node:os";
import * as fs from "node:fs";
import * as util from "node:util";

console.log(os.constants.priority);
console.log(util.inspect(os.constants.dlopen));
console.log(util.inspect(os.constants.signals).split("\n").slice(0, 3).join("\n"));
console.log(util.inspect(fs.constants).split("\n")[0]);
for (const [name, table] of [
  ["priority", os.constants.priority],
  ["signals", os.constants.signals],
  ["os", os.constants],
  ["fs", fs.constants],
] as const) {
  try {
    console.log(name, String(table));
  } catch (e) {
    console.log(name, "threw", (e as Error).name);
  }
}
