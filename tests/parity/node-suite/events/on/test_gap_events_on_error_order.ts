import { EventEmitter, on } from "node:events";

const ee = new EventEmitter();
ee.on("newListener", (name) => console.log("add", name));
ee.on("removeListener", (name) => console.log("remove", name));
const it = on(ee, "data", { close: ["end", "finish"] });
const pending = it.next();
console.log("return", (await it.return!()).done, (await pending).done);
console.log("listeners", ee.listenerCount("error"), ee.listenerCount("data"));
const late = new Error("late");
try {
  ee.emit("error", late);
} catch (err) {
  console.log("late", err === late);
}
console.log("next", (await it.next()).done);
