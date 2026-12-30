// `req.on` is `Stream.prototype.on.call(this, ev, fn)`: a program that replaces
// either part sees its own function called, and gets the old behavior back.
import * as http from "node:http";
import { Readable, Stream } from "node:stream";
import { EventEmitter } from "node:events";

const log: string[] = [];
const proto = Stream.prototype as any;
const emitter = EventEmitter.prototype as any;

function body(req: http.IncomingMessage, name: string, done: () => void) {
  let text = "";
  const same = req.on("data", (chunk) => (text += chunk)) === req;
  req.on("end", () => {
    log.push(`${name}: ${text} ${same} data=${req.listenerCount("data")} end=${req.listenerCount("end")}`);
    done();
  });
}

const steps: Record<string, (req: http.IncomingMessage, done: () => void) => void> = {
  plain: (req, done) => body(req, "plain", done),
  "own on of Stream.prototype": (req, done) => {
    const had = Object.getOwnPropertyDescriptor(proto, "on");
    const before = proto.on;
    proto.on = function (this: any, ev: string, fn: any) {
      log.push(`replaced on: ${ev} ${this === req} ${arguments.length}`);
      return before.call(this, ev, fn);
    };
    body(req, "own on", done);
    if (had) Object.defineProperty(proto, "on", had);
    else delete proto.on;
  },
  "own on of EventEmitter.prototype": (req, done) => {
    const before = emitter.on;
    emitter.on = function (this: any, ev: string, fn: any) {
      log.push(`replaced emitter on: ${ev}`);
      return before.call(this, ev, fn);
    };
    body(req, "emitter on", done);
    emitter.on = before;
  },
  "own call": (req, done) => {
    const on = proto.on;
    on.call = function (self: any, ev: string, fn: any) {
      log.push(`replaced call: ${ev} ${self === req} ${this === on}`);
      return Reflect.apply(on, self, [ev, fn]);
    };
    body(req, "own call", done);
    delete on.call;
  },
  "other result": (req, done) => {
    const before = proto.on;
    const had = Object.getOwnPropertyDescriptor(proto, "on");
    proto.on = function (this: any, ev: string, fn: any) {
      before.call(this, ev, fn);
      return "mine";
    };
    log.push(`other result: ${String(req.on("close", () => {}))}`);
    if (had) Object.defineProperty(proto, "on", had);
    else delete proto.on;
    body(req, "after", done);
  },
  errors: (req, done) => {
    for (const bad of [undefined, null, 1, "f", {}]) {
      try {
        req.on("data", bad as any);
        log.push("no error");
      } catch (e: any) {
        log.push(`${e.name} ${e.code}`);
      }
    }
    log.push(`flowing ${req.readableFlowing}`);
    body(req, "errors", done);
  },
};

// Without a request: a Readable takes the same way.
const r = new Readable({ read() {} });
const seen: string[] = [];
r.on("newListener", (ev) => seen.push(String(ev)));
r.on("data", () => {});
r.on("data", () => {});
r.on(Symbol.for("s"), () => {});
log.push(`readable: ${seen.join()} ${r.listenerCount("data")} ${r.readableFlowing}`);

const names = Object.keys(steps);
const server = http.createServer((req, res) => {
  steps[decodeURIComponent(req.url!.slice(1))](req, () => res.end("ok"));
});
server.listen(0, "127.0.0.1", () => {
  const { port } = server.address() as any;
  const next = (i: number) => {
    if (i === names.length) {
      server.close();
      for (const line of log) console.log(line);
      return;
    }
    const path = "/" + encodeURIComponent(names[i]);
    const headers = { "content-length": 4 };
    const req = http.request({ port, host: "127.0.0.1", path, method: "POST", headers }, (res) => {
      res.resume();
      res.on("end", () => next(i + 1));
    });
    req.end("body");
  };
  next(0);
});
