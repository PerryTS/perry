import { EventEmitter, on } from "node:events";

const ee = new EventEmitter();
const it = on(ee, "data");
const reason = new TypeError("thrown");
try {
  it.throw!("bad");
} catch (err: any) {
  console.log("invalid", err.name, err.code, ee.listenerCount("error"));
}
ee.emit("data", 7);
console.log("throw", it.throw!(reason));
console.log("after", ee.listenerCount("data"), ee.listenerCount("error"));
console.log("queued", (await it.next()).value[0]);
try {
  await it.next();
} catch (err) {
  console.log("caught", err === reason);
}
console.log("done", (await it.next()).done);
const next = on(ee, "data");
const pending = next.next();
next.throw!(reason);
try {
  await pending;
} catch (err) {
  console.log("waiting", err === reason);
}
console.log("finished", (await next.next()).done);
