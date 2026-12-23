import http2 from "node:http2";

// The `this` of every listener and callback of a server stream and of the
// compat pair, each with on(), once() and an arrow function. A server is asked
// with a 'stream' listener, with a 'request' listener and with both. This is
// about receivers: a case leaves out the events that depend on how its stream
// ends ('finish' of a stream answered after its body was read, and what comes
// after close() and destroy()), and the bytes that a destroyed one had sent.
const own = { name: "module" };

type Tell = (event: string) => (...args: any[]) => void;
// `stream` is undefined on a server with a 'request' listener only, and
// `response` on one with a 'stream' listener only.
type Case = (stream: any, tell: Tell, response: any) => void;

const events = {
  stream: ["data", "end", "readable", "drain", "finish", "error", "close", "aborted", "timeout"],
  request: ["data", "end", "readable", "error", "close", "aborted", "timeout"],
  response: ["drain", "finish", "error", "close", "aborted", "timeout"],
};

const names = new Map<any, string>();
const show = (value: any): string => {
  if (value === undefined) return "undefined";
  if (value === own) return "module";
  return names.get(value) ?? (Array.isArray(value) ? "array" : typeof value);
};

// Every event prints once for each way to listen, in a sorted table: the order
// of the events is the subject of other cases.
let lines = new Set<string>();
const listen = (object: any, name: string, list: string[]) => {
  for (const event of list) {
    object.on(event, function (this: any) {
      lines.add(`${name} on ${event}: ${show(this)}`);
    });
    object.once(event, function (this: any) {
      lines.add(`${name} once ${event}: ${show(this)}`);
    });
    if (event === "error") continue;
    const arrows = function (this: any) {
      object.on(event, () => lines.add(`${name} arrow ${event}: ${show(this)}`));
    };
    arrows.call(own);
  }
};
const without = (list: string[], ...left: string[]) => list.filter((event) => !left.includes(event));

const listenAll = (stream: any, response: any, ...left: string[]) => {
  if (stream) listen(stream, "stream", without(events.stream, ...left));
  if (!response) return;
  listen(response.req, "request", without(events.request, ...left));
  listen(response, "response", events.response);
};

const cases: Record<string, Case> = {
  // The body flows, and the answer is larger than the write buffer.
  flow: (stream, tell, response) => {
    listenAll(stream, response, "readable", "finish");
    const writer = response ?? stream;
    if (!response) stream.respond();
    writer.write("x".repeat(200000), tell("write callback"));
    // The end callback of the pair has the stream, which this server lacks.
    writer.once("drain", () => (stream ? writer.end("y", tell("end callback")) : writer.end("y")));
  },
  // The body is read, and the end has no data.
  read: (stream, tell, response) => {
    const reader = response ? response.req : stream;
    listen(reader, response ? "request" : "stream", ["readable", "end", "close"]);
    reader.on("readable", () => {
      while (reader.read() !== null);
    });
    if (!response) stream.respond();
    reader.on("end", () => (response ?? stream).end());
  },
  close: (stream, tell, response) => {
    listenAll(stream, response, "readable", "data", "end", "aborted");
    if (stream) stream.close(8, tell("close callback"));
    else response.end();
  },
  destroy: (stream, tell, response) => {
    listenAll(stream, response, "readable", "data", "end", "aborted");
    if (!stream) return void response.end();
    stream.respond();
    stream.write("a", tell("first write callback"));
    stream.write("b", tell("second write callback"));
    stream.destroy(new Error("why"));
    stream.write("c", tell("late write callback"));
    stream.end(tell("late end callback"));
  },
  // The client resets the stream.
  reset: (stream, tell, response) => {
    listenAll(stream, response, "readable");
    if (response) response.flushHeaders();
    else stream.respond();
  },
  timeout: (stream, tell, response) => {
    if (stream) listen(stream, "stream", ["timeout"]);
    if (response) {
      listen(response.req, "request", ["timeout"]);
      listen(response, "response", ["timeout"]);
      response.setTimeout(10, stream && tell("response.setTimeout callback"));
      if (stream) response.req.setTimeout(10, tell("request.setTimeout callback"));
    } else {
      stream.setTimeout(10, tell("setTimeout callback"));
    }
    const writer = response ?? stream;
    writer.on("timeout", () => {
      if (!response && !stream.headersSent) stream.respond();
      writer.end();
    });
  },
  // The request ends by itself, and leaves the stream open.
  destroyRequest: (stream, tell, response) => {
    if (!response) return void stream.close(8);
    listen(response.req, "request", ["error", "close"]);
    response.req.destroy(new Error("why"));
    response.req.once("close", () => response.end());
  },
  // Repeated ends keep their callbacks.
  endAgain: (stream, tell, response) => {
    if (!stream) return void response.end();
    const writer = response ?? stream;
    writer.end("a", tell("first end callback"));
    writer.end(tell("second end callback"));
    writer.on("finish", () => writer.end(tell("late end callback")));
  },
  // The listeners answer through `this`.
  answer: (stream, tell, response) => {
    const reader = response ? response.req : stream;
    reader.resume();
    reader.on("end", function (this: any) {
      lines.add(`end listener: ${show(this)}`);
      if (response) return void response.write("x".repeat(200000));
      this.respond({ ":status": 201 });
      this.write("x".repeat(200000));
    });
    (response ?? stream).on("drain", function (this: any) {
      this.end("answer");
    });
  },
};

process.on("uncaughtException", (error: any) => lines.add(`uncaught ${error.message}`));
for (const kind of ["stream", "request", "both"]) {
  const server = http2.createServer();
  const run = (stream: any, response: any, name: string) => {
    names.clear();
    if (stream) names.set(stream, "stream");
    if (response) names.set(response.req, "request").set(response, "response");
    if (stream) stream.on("error", () => {});
    const tell: Tell = (event) =>
      function (this: any) {
        lines.add(`${event}: ${show(this)}`);
      };
    cases[name](stream, tell, response);
  };
  // Both are called for each request, this one first.
  let pair: any;
  if (kind !== "stream") {
    server.on("request", (req: any, res: any) => {
      pair = res;
      if (kind === "request") run(undefined, res, req.url.slice(1));
    });
  }
  if (kind !== "request") {
    server.on("stream", (stream: any, headers: any) => run(stream, pair, headers[":path"].slice(1)));
  }
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  for (const name of Object.keys(cases)) {
    lines = new Set();
    const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
    const request = client.request({ ":path": `/${name}`, ":method": "POST" });
    let size = 0;
    request.on("data", (chunk) => (size += chunk.length));
    request.on("error", () => {});
    const closed = new Promise((resolve) => request.on("close", resolve));
    request.on("response", () => name === "reset" && setTimeout(() => request.close(8), 20));
    request.end("body");
    await closed;
    await new Promise((resolve) => setTimeout(resolve, 30));
    for (const line of [...lines].sort()) console.log(kind, name, line);
    if (name !== "destroy") console.log(kind, name, "client", size);
    client.destroy();
  }
  server.close();
}
process.exit(0);
