// A CommonJS module loader's switch, its cases in braces.
const events = require("node:events");
const { EventEmitter: E1 } = require("node:events");
const path = require("node:path");
const name = process.argv.length > 90 ? "node:os" : "node:util";
const { inspect } = require(name);
const e = new E1();
let got: any = null;
e.on("x", (v: any) => { got = v; });
e.emit("x", { p: 4 });
console.log(events.EventEmitter === E1, got.p, path.posix.join("a", "b"), inspect({ a: 1 }));
