// `require("node:timers").promises` is the object `require("node:timers/promises")`
// returns, under both the prefixed and the bare specifier (#16344).
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const timers = require("node:timers");
const bare = require("timers");
const timersPromises = require("node:timers/promises");

console.log("require type:", typeof timers.promises);
console.log("require === timers/promises:", timers.promises === timersPromises);
console.log("bare and prefixed agree:", bare.promises === timers.promises);
console.log("keys include promises:", Object.keys(timers).includes("promises"));
console.log("setTimeout resolves:", await timers.promises.setTimeout(1, "value"));
