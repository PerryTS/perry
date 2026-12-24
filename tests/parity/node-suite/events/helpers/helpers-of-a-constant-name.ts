// The helpers of `events` when a loader names the module by a constant without
// the `node:` prefix, and nothing imports it.
import { createRequire } from "node:module";

const name = "events";
for (const events of [process.getBuiltinModule("events"), process.getBuiltinModule(name), createRequire(import.meta.url)(name)] as any[]) {
  const emitter = new events.EventEmitter();
  emitter.on("a", () => {});
  console.log(events.listenerCount(emitter, "a"), events.getEventListeners(emitter, "a").length);
  const ready = events.once(emitter, "ready");
  emitter.emit("ready", 7);
  console.log(await ready);
}
