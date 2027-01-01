import { EventEmitter } from "node:events";
import Emitter from "node:events";
import { Readable, Writable, Duplex, Transform, PassThrough } from "node:stream";
import { AsyncResource, AsyncLocalStorage } from "node:async_hooks";
import http from "node:http";
import { Agent } from "node:http";
import { Server } from "node:net";
import { Gzip } from "node:zlib";

export class NamedEmitter extends EventEmitter { own() { return 1; } }
export class DefaultEmitter extends Emitter { own() { return 1; } }
export class CtorEmitter extends EventEmitter {
  constructor(a, b) { super({ captureRejections: true }); this.sum = a + b; }
}
export class TwoLevels extends NamedEmitter { more() { return 2; } }
export const InConst = class extends EventEmitter { own() { return 1; } };
export class Read extends Readable { _read() { this.push(null); } }
export class CtorRead extends Readable {
  constructor(options) { super(options); this.kept = options.highWaterMark; }
}
export class Write extends Writable { _write(chunk, encoding, done) { done(); } }
export class Two extends Duplex {}
export class Change extends Transform {}
export class Pass extends PassThrough {}
export class Resource extends AsyncResource {
  constructor() { super("resource"); }
}
export class Store extends AsyncLocalStorage {}
export class HttpAgent extends Agent {}
export class CtorAgent extends http.Agent {
  constructor(options) { super(options); this.own = "agent"; }
}
export class HttpServer extends http.Server {}
export class NetServer extends Server {}
export class Zip extends Gzip {}

const inside = new NamedEmitter();
let heard = "";
inside.on("event", (value) => { heard += value; });
inside.emit("event", "inside");
export const fromInside = [heard, typeof new TwoLevels().on, typeof new HttpServer().on].join();
export default class extends EventEmitter { own() { return "default"; } }
