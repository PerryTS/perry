// No name of the module or of its loader is written in the program.
const name = ["ev", "ents"].join("");
const loader = ["getBuiltin", "Module"].join("");
const events: any = (process as any)[loader](name);
const emitter = new events.EventEmitter();
emitter.on("a", (value: number) => console.log("a", value));
emitter.emit("a", 1);
console.log(events === events.EventEmitter, events.listenerCount(emitter, "a"));
console.log(events.getMaxListeners(emitter), events.getEventListeners(emitter, "a").length);
class Own extends events {}
console.log(new (Own as any)() instanceof events, typeof events.EventEmitterAsyncResource);
