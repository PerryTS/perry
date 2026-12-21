import { EventEmitter, on } from "node:events";

const ee = new EventEmitter();
const it = on(ee, "data");
const reason = { message: "queued" };
ee.emit("data", 1, 2);
ee.emit("data", 3);
ee.emit("error", reason);
console.log("after", ee.listenerCount("error"), ee.emit("data", 4));
console.log("first", (await it.next()).value.join(","));
console.log("second", (await it.next()).value.join(","));
try {
  await it.next();
} catch (err) {
  console.log("queued", err === reason);
}
console.log("done", (await it.next()).done);

// Node tests a stored reason for truthiness, but rejects a waiter unconditionally.
const stored = on(ee, "data");
ee.emit("error", 0);
console.log("zero", (await stored.next()).done);
const waiting = on(ee, "data");
const pending = waiting.next();
ee.emit("error", 0);
try {
  await pending;
} catch (err) {
  console.log("pending", err === 0);
}
console.log("finished", (await waiting.next()).done);
