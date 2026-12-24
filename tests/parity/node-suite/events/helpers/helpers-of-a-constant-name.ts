// The helpers of `events` when a loader names the module by a constant without
// the `node:` prefix. No other module is named: any would link the helpers.
export {};
const name = "events";
for (const events of [process.getBuiltinModule("events"), process.getBuiltinModule(name)] as any[]) {
  const emitter = new events.EventEmitter();
  emitter.on("a", () => {});
  console.log(events.listenerCount(emitter, "a"), events.getEventListeners(emitter, "a").length);
  const ready = events.once(emitter, "ready");
  emitter.emit("ready", 7);
  console.log(await ready);
}
