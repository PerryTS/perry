import { EventEmitter, getEventListeners, on } from "node:events";

const ee = new EventEmitter();
const errors = on(ee, "error");
const reason = new Error("data");
console.log("count", ee.listenerCount("error"));
ee.emit("error", reason);
console.log("value", (await errors.next()).value[0] === reason);
console.log("still", ee.listenerCount("error"));
await errors.return!();
console.log("returned", ee.listenerCount("error"));

const target = new EventTarget();
const ticks = on(target, "tick");
console.log("target", getEventListeners(target, "tick").length, getEventListeners(target, "error").length);
target.dispatchEvent(new Event("error"));
const tick = new Event("tick");
target.dispatchEvent(tick);
console.log("tick", (await ticks.next()).value[0] === tick);
await ticks.return!();
console.log("detached", getEventListeners(target, "tick").length);
