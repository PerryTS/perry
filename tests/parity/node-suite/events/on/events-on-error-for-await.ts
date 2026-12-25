import { EventEmitter, on } from "node:events";

const ee = new EventEmitter();
const reason = new Error("loop");
const it = on(ee, "data");
ee.emit("data", "one");
ee.emit("error", reason);
try {
  for await (const args of it) {
    console.log("item", args[0]);
  }
} catch (err) {
  console.log("caught", err === reason);
}
console.log("listeners", ee.listenerCount("data"), ee.listenerCount("error"));
