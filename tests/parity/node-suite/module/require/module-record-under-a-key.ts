// The `require` of a `Module` record, read under a run-time key.
import { Module } from "node:module";
const record: any = new Module("/parity/main.js");
const load = (id: string) => record[["re", "quire"].join("")](id);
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
