// #16109: importing built-ins that never compile a pattern links no Unicode
// property tables; a plain ASCII RegExp still runs on the engine alone.
import { EventEmitter } from "node:events";
import * as os from "node:os";
import { format } from "node:util";
import { createHash } from "node:crypto";
const emitter = new EventEmitter();
let total = 0;
emitter.on("value", (value: number) => { total += value; });
emitter.emit("value", 7);
console.log(format("%d %s", total, typeof os.EOL));
console.log(createHash("sha256").update("x").digest("hex").length);
console.log(/a+b/.test("xaab"));
