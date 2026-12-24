// The helpers of `events` when only a run-time string names the module. The
// name comes from an array join, and no import or literal mentions it.
import { createRequire } from "node:module";

const name = ["ev", "ents"].join("");
const check = async (label: string, events: any) => {
  const emitter = new events.EventEmitter();
  const listener = () => {};
  emitter.on("a", listener);
  console.log(label, events.listenerCount(emitter, "a"), events.getEventListeners(emitter, "a")[0] === listener);
  events.setMaxListeners(5, emitter);
  console.log(events.getMaxListeners(emitter), emitter.getMaxListeners());

  const ready = events.once(emitter, "ready");
  emitter.emit("ready", 7, 8);
  console.log(await ready);
  const failed = events.once(emitter, "never");
  emitter.emit("error", new Error("stop"));
  console.log(await failed.catch((error: Error) => error.message));

  const items = events.on(emitter, "item");
  emitter.emit("item", 1);
  console.log((await items.next()).value);
  await items.return();
  console.log(emitter.listenerCount("item"));

  const { listenerCount } = events;
  console.log(listenerCount(emitter, "a"));
};

await check("getBuiltinModule", process.getBuiltinModule(name));
await check("createRequire", createRequire(import.meta.url)(name));
const loaded: any = await import(name);
await check("import", loaded.default ?? loaded);
