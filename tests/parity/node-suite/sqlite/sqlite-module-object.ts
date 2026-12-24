// The object `require("node:sqlite")` and `require("node:punycode")` return:
// one per process, the default export of the module's namespace, an extensible
// object without a `default` of its own.
import sqlite from "node:sqlite";
import * as sqliteNamespace from "node:sqlite";
import punycode from "node:punycode";
import * as punycodeNamespace from "node:punycode";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const absent: string = ["no", "Such", "Export"].join("");

for (const [name, byDefault, namespace] of [
  ["node:sqlite", sqlite, sqliteNamespace],
  ["node:punycode", punycode, punycodeNamespace],
] as [string, any, any][]) {
  const required = require(name);
  console.log(name, required === byDefault, required === require(name));
  console.log(required === (process as any).getBuiltinModule(name));
  console.log(namespace.default === required, namespace === required);
  console.log("default" in required, required.default, "default" in namespace);
  console.log(Object.getPrototypeOf(namespace));
  console.log(required[absent], namespace[absent], typeof required.then);
  required.added = { value: name };
  if (required.added) console.log(byDefault.added.value, namespace.added);
  delete required.added;
  console.log("added" in required);
}

let db: any;
let opened = 0;
function database(): any {
  if (!db) {
    db = new sqlite.DatabaseSync(":memory:");
    opened++;
  }
  return db;
}
let seen: any;
database().function("note", (x: number) => {
  seen = { x };
  return x + 1;
});
console.log(database().prepare("select note(4) as y").get().y, opened);
if (seen) console.log("seen", seen.x);
