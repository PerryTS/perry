import { EventEmitter, on } from "node:events";

const ee = new EventEmitter();
const reason = new Error("pending");
console.log("before", ee.listenerCount("error"));
const it = on(ee, "data");
console.log("during", ee.listenerCount("error"), it[Symbol.asyncIterator]() === it);
const first = it.next();
const second = it.next();
console.log("emit", ee.emit("error", reason, "ignored"));
console.log("after", ee.listenerCount("data"), ee.listenerCount("error"));
try {
  await first;
} catch (err) {
  console.log("first", err === reason);
}
console.log("second", (await second).done);
console.log("next", (await it.next()).done);

ee.on("error", (e) => console.log("other", e === reason));
const another = on(ee, "data");
console.log("shared", ee.listenerCount("error"));
ee.emit("error", reason);
try {
  await another.next();
} catch (err) {
  console.log("shared rejection", err === reason);
}
console.log("remaining", ee.listenerCount("error"));
