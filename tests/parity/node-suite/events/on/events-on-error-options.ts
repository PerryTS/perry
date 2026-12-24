import { EventEmitter, getEventListeners, on } from "node:events";

const ee = new EventEmitter();
const ac = new AbortController();
const options = { signal: ac.signal, close: ["end"] };
function counts(label: string) {
  console.log(label, ee.listenerCount("data"), ee.listenerCount("error"),
              ee.listenerCount("end"), getEventListeners(ac.signal, "abort").length);
}

const returned = on(ee, "data", options);
counts("during");
await returned.return!();
counts("return");
const closed = on(ee, "data", options);
const waiting = closed.next();
ee.emit("end");
counts("close");
console.log("closed", (await waiting).done);
const failed = on(ee, "data", options);
const reason = new Error("boom");
ee.emit("error", reason);
counts("error");
try {
  await failed.next();
} catch (err) {
  console.log("caught", err === reason);
}
const aborted = on(ee, "data", options);
const first = aborted.next();
const second = aborted.next();
ac.abort();
counts("abort");
try {
  await first;
} catch (err: any) {
  console.log("first", err.name, err.code);
}
console.log("second", (await second).done);
console.log("next", (await aborted.next()).done);
console.log("previous", (await failed.next()).done);

// Both handlers see this emission. The error handler was installed first.
const both = on(ee, "data", { close: ["error"] });
const pull = both.next();
console.log("both", ee.listenerCount("error"));
ee.emit("error", reason);
try {
  await pull;
} catch (err) {
  console.log("error before close", err === reason);
}
console.log("ended", (await both.next()).done, ee.listenerCount("error"));
