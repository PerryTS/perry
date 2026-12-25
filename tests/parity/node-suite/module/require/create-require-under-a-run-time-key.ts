// `createRequire` of a namespace that is read under a run-time key.
import * as mods from "node:module";
const read = (object: any, key: string) => object[key];
const load = read(mods, ["create", "Require"].join(""))(import.meta.url);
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
