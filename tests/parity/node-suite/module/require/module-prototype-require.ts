// `Module.prototype.require` of the default export, called on a plain record.
import Module from "node:module";
const require_ = (Module as any).prototype.require;
const load = (id: string) => require_.call(new Module("/parity/main.js"), id);
const name = (id: string) => ["node", id].join(":"); // only a run-time string names the module
const EventEmitter = load(name("events"));
console.log(typeof EventEmitter.once, typeof EventEmitter.on, EventEmitter === EventEmitter.EventEmitter);
const emitter = new EventEmitter();
emitter.on("greet", (who: string) => console.log("hello", who));
emitter.emit("greet", "world");
const stream = load(name("stream"));
console.log(typeof stream.Readable.from, stream.prototype instanceof EventEmitter);
stream.Readable.from(["x", "y"]).on("data", (chunk: string) => console.log(chunk));
const http = load(name("http"));
console.log(typeof http.IncomingMessage, typeof http.ServerResponse);
