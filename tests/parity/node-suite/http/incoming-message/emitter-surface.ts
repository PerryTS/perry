// #10670: the rest of the EventEmitter / Readable surface of a client
// IncomingMessage reached through `any`: prepended and once listeners, their
// introspection, removeAllListeners, max listeners, isPaused, unshift, `this`
// in a listener, an unhandled 'error' emit and the 'unpipe' event.
import * as http from "node:http";
import { Writable } from "node:stream";

const members = [
  "prependListener",
  "prependOnceListener",
  "removeAllListeners",
  "listenerCount",
  "listeners",
  "rawListeners",
  "eventNames",
  "setMaxListeners",
  "getMaxListeners",
  "isPaused",
  "unshift",
];

function first(port: number, done: () => void): void {
  const get: any = (http as any).get;
  get(`http://127.0.0.1:${port}/`, (res: any) => {
    for (const name of members) console.log(name, typeof res[name], name in res);
    console.log("fresh eventNames", JSON.stringify(res.eventNames()));
    console.log("fresh end count", res.listenerCount("end"), res.listeners("end").length, typeof res.listeners("end")[0]);
    console.log("isPaused fresh", res.isPaused());

    const order: string[] = [];
    const a = function (this: any) { order.push("a:" + (this === res)); };
    const b = () => order.push("b");
    const c = () => order.push("c");
    res.on("x", a);
    console.log("prependListener returns res", res.prependListener("x", b) === res);
    res.prependOnceListener("x", c);
    console.log("count x", res.listenerCount("x"), res.listenerCount("x", c), res.listenerCount("x", a));
    const listed = res.listeners("x");
    console.log("listeners order", listed[0] === c, listed[1] === b, listed[2] === a);
    const raw = res.rawListeners("x");
    console.log("raw once wrapped", raw[0] !== c, raw[0].listener === c, raw[1] === b);
    res.on("y", b);
    console.log("names", JSON.stringify(res.eventNames()));
    console.log("emit x", res.emit("x"), res.emit("x"));
    console.log("order", order.join(","));
    console.log("removeAllListeners y", res.removeAllListeners("y") === res, res.listenerCount("y"));
    console.log("names after", JSON.stringify(res.eventNames()));

    console.log("max", res.getMaxListeners(), res.setMaxListeners(3) === res, res.getMaxListeners());
    for (const v of [-1, NaN, "3", undefined]) {
      try {
        res.setMaxListeners(v);
        console.log("setMaxListeners accepted", String(v));
      } catch (e: any) {
        console.log("setMaxListeners", String(v), e.name, e.code, e.message);
      }
    }

    try {
      res.emit("error", new Error("boom"));
    } catch (e: any) {
      console.log("emit error threw", e.message);
    }
    for (const v of ["str", undefined, { a: 1 }]) {
      try {
        res.emit("error", v);
      } catch (e: any) {
        console.log("emit error threw", e.code, e.message);
      }
    }
    res.on("error", function (this: any, e: any) { console.log("error listener", e.message, this === res); });
    console.log("emit error handled", res.emit("error", new Error("handled")));
    res.removeAllListeners("error");

    const sink: any = new Writable({ write(_c: any, _e: any, cb: any) { cb(); } });
    sink.on("unpipe", (src: any, info: any) => console.log("unpipe event", src === res, JSON.stringify(info)));
    res.pipe(sink);
    console.log("unpipe returns res", res.unpipe(sink) === res);
    console.log("isPaused after unpipe", res.isPaused());

    console.log("unshift", res.unshift(Buffer.from("pre-")));
    const got: string[] = [];
    res.on("data", function (this: any, d: any) { got.push(String(d) + (this === res ? "" : "!")); });
    console.log("isPaused after on data", res.isPaused());
    res.resume();
    console.log("isPaused after resume", res.isPaused());
    res.on("end", function (this: any) {
      console.log("end this is res", this === res);
      console.log("got", JSON.stringify(got.join("")));
      done();
    });
  });
}

function second(port: number, done: () => void): void {
  const get: any = (http as any).get;
  get(`http://127.0.0.1:${port}/`, (res: any) => {
    console.log("unshift strings", res.unshift("a"), res.unshift(Buffer.from("b")));
    res.setEncoding("hex");
    console.log("unshift hex", res.unshift("6869", "hex"));
    console.log("removeAllListeners()", res.removeAllListeners() === res, JSON.stringify(res.eventNames()), res.listenerCount("end"));
    const chunks: string[] = [];
    res.on("data", (d: any) => chunks.push(d));
    res.on("end", () => {
      console.log("data", JSON.stringify(chunks.join("")));
      res.on("error", (e: any) => console.log("error after end", e.code, e.message));
      res.on("close", () => {
        console.log("close");
        done();
      });
      console.log("unshift after end", res.unshift("z"));
    });
  });
}

const server = http.createServer((_req, res) => {
  res.end("body");
});
server.listen(0, "127.0.0.1", () => {
  const port = (server.address() as any).port;
  first(port, () => second(port, () => server.close()));
});
