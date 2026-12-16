// A GET answered by writeHead(content-length) and end(string), and every way a
// handler steps off that shape before, between and after the two calls.
import { createServer } from "node:http";
import { connect } from "node:net";

const body = "hello";
const head = { "content-type": "text/plain", "content-length": "5" };
const later = (ms = 5) => new Promise<void>((r) => setTimeout(r, ms));
let previousFinish: unknown;

function show(res: any) {
  return [
    res.headersSent,
    res.writableEnded,
    res.writableFinished,
    res.finished,
    res.statusCode,
    res.statusMessage,
    res.destroyed,
    res.writable,
    res.closed,
  ].join(" ");
}

const cases: Record<string, (req: any, res: any, log: (s: string) => void) => void | Promise<void>> = {
  plain(_req, res, log) {
    log("ret " + (res.writeHead(200, head) === res) + " " + (res.end(body) === res));
    log(show(res));
  },
  unread(req, res, log) {
    const listener = res.listeners("finish")[0];
    log("listener " + typeof listener + " " + (listener === previousFinish));
    previousFinish = listener;
    res.on("finish", () => {
      log("finish " + req.readableFlowing);
      req.on("end", () => log("end"));
      req.on("resume", () => log("resume"));
    });
    res.on("close", () => log("response close"));
    res.writeHead(200, head);
    res.end(body);
  },
  overriddenRead(req, res, log) {
    const read = req.read;
    req.read = function (size: number) {
      log("read " + size);
      return read.call(this, size);
    };
    const resume = req.resume;
    req.resume = function () {
      log("resume called");
      return resume.call(this);
    };
    cases.unread(req, res, log);
  },
  pausedEmpty(req, res, log) {
    req.pause();
    cases.unread(req, res, log);
  },
  lookupBeforeArguments(_req, res, log) {
    const replacement = () => {
      log("replacement");
      return res;
    };
    const returned = res.writeHead(200, (res.writeHead = replacement, head));
    log("first " + (returned === res));
    res.end(body);
    res.writeHead();
  },
  events(_req, res, log) {
    for (const e of ["finish", "close"]) res.on(e, () => log(e + " " + show(res)));
    res.writeHead(200, head);
    res.end(body, () => log("end callback"));
  },
  async stateAfter(req, res, log) {
    res.writeHead(201, head);
    res.end(body);
    await later();
    log(show(res));
    log([req.complete, req.readableEnded, req.destroyed, req.closed, req.aborted].join(" "));
    log(JSON.stringify(req.headers) + " " + req.method + " " + req.url + " " + req.httpVersion);
    log("header " + res.getHeader("content-type") + " " + JSON.stringify(res.getHeaders()));
    log("text " + String(res._header).replace(/Date: [^\r]*/, "Date: X"));
  },
  async awaited(req, res, log) {
    await later();
    log(show(res) + " " + req.complete);
    res.writeHead(200, head);
    res.end(body, () => log("end callback"));
  },
  async peer(req, res, log) {
    const before = req.socket.remoteAddress;
    const port = typeof req.socket.remotePort;
    res.writeHead(200, head);
    res.end(body);
    log([before, port, res.req === req, req.socket === res.socket].join(" "));
  },
  headBetween(_req, res, log) {
    res.writeHead(200, head);
    log(show(res) + " " + res.hasHeader("content-length"));
    try {
      res.setHeader("x-late", "1");
    } catch (e: any) {
      log(e.code);
    }
    try {
      res.writeHead(201);
    } catch (e: any) {
      log(e.code);
    }
    res.end(body);
  },
  setHeaderFirst(_req, res) {
    res.setHeader("X-First", "1");
    res.writeHead(200, head);
    res.end(body);
  },
  writeThenEnd(_req, res, log) {
    res.writeHead(200, head);
    log("write " + res.write("he"));
    res.end("llo");
  },
  statusAfterHead(_req, res, log) {
    log("same " + (res.writeHead(201, head) === res));
    res.statusCode = 202;
    res.statusMessage = "Late";
    res.end(Buffer.from(body));
    log(show(res));
  },
  endBuffer(_req, res) {
    res.writeHead(200, head);
    res.end(Buffer.from(body));
  },
  flush(_req, res, log) {
    res.writeHead(200, head);
    res.flushHeaders();
    log(show(res));
    res.end(body);
  },
  numberHeader(_req, res) {
    res.writeHead(200, { "content-length": 5, "x-list": ["a", "b"] });
    res.end(body);
  },
  numericLength(_req, res, log) {
    res.on("finish", () => log("finish"));
    res.writeHead(200, { "Content-Length": 6, "x-test": "plain" });
    log("stored " + res.hasHeader("content-length"));
    res.end("h€é", () => log("end callback"));
  },
  numericZero(_req, res) {
    res.writeHead(200, { "content-length": 0 });
    res.end("");
  },
  largeString(_req, res) {
    res.writeHead(200, { "content-length": 1024 });
    res.end("a".repeat(1024));
  },
  arrayHead(_req, res) {
    res.writeHead(200, ["content-length", "5", "x-raw", "1"]);
    res.end(body);
  },
  reason(_req, res) {
    res.writeHead(200, "Fine", head);
    res.end(body);
  },
  statusMessage(_req, res) {
    res.statusMessage = "Mine";
    res.writeHead(200, head);
    res.end(body);
  },
  noDate(_req, res) {
    res.sendDate = false;
    res.writeHead(200, head);
    res.end(body);
  },
  badValue(_req, res, log) {
    try {
      res.writeHead(200, { "x-bad": "a\nb", "content-length": "5" });
    } catch (e: any) {
      log(e.code);
    }
    res.writeHead(200, head);
    res.end(body);
  },
  empty(_req, res) {
    res.writeHead(200, { "content-length": "0" });
    res.end("");
  },
  unicode(_req, res) {
    res.writeHead(200, { "content-length": "6" });
    res.end("h€é");
  },
  requestEvents(req, res, log) {
    for (const e of ["data", "end", "close", "aborted"]) req.on(e, () => log("req " + e));
    res.writeHead(200, head);
    res.end(body);
  },
  async requestIterate(req, res, log) {
    let n = 0;
    for await (const _ of req) n++;
    log("chunks " + n);
    res.writeHead(200, head);
    res.end(body);
  },
  ownKeys(req, res, log) {
    res.locals = { a: 1 };
    req.params = { b: 2 };
    res.writeHead(200, head);
    res.end(body, () => log("end callback " + show(res)));
    res.on("close", () => log("close " + res.locals.a + req.params.b));
  },
  ownKeysBetween(req, res, log) {
    res.writeHead(200, head);
    res.locals = { a: 1 };
    req.params = { b: 2 };
    res.end(body);
    log(show(res));
  },
  async otherPrototype(req, res, log) {
    Object.setPrototypeOf(res, Object.create(Object.getPrototypeOf(res), { tag: { value: "r" } }));
    Object.setPrototypeOf(req, Object.create(Object.getPrototypeOf(req), { tag: { value: "q" } }));
    res.writeHead(200, head);
    res.end(body);
    await later();
    log(res.tag + req.tag + " " + show(res) + " " + req.complete);
  },
  accessor(_req, res, log) {
    Object.defineProperty(res, "locals", { get: () => "got", configurable: true });
    res.writeHead(200, head);
    res.end(body);
    log(res.locals + " " + show(res));
  },
  deletedKey(req, res, log) {
    res.extra = 1;
    req.extra = 2;
    delete res.extra;
    res.writeHead(200, head);
    res.end(body);
    log([res.extra, req.extra].join(" "));
  },
  socketMembers(_req, res, log) {
    log([res.shouldKeepAlive, res.chunkedEncoding, res.useChunkedEncodingByDefault].join(" "));
    res.writeHead(200, head);
    log([res.shouldKeepAlive, res.chunkedEncoding, res.writableLength, res.writableHighWaterMark > 0].join(" "));
    res.end(body);
  },
};

const server = createServer((req, res) => {
  const name = req.url!.slice(1);
  const out = lines;
  const log = (s: string) => out.push(`  ${s}`);
  handlers.push(Promise.resolve(cases[name](req, res, log)));
});
let lines: string[] = [];
let handlers: Promise<void>[] = [];
await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
const port = (server.address() as any).port;

// Whether `wire` (latin1) holds `count` whole responses.
function whole(wire: string, count: number, bodyless: boolean): boolean {
  for (let at = 0; count > 0; count--) {
    const end = wire.indexOf("\r\n\r\n", at);
    if (end < 0) return false;
    const fields = wire.slice(at, end);
    at = end + 4;
    if (bodyless) continue;
    const length = /content-length: *(\d+)/i.exec(fields);
    if (length) {
      at += Number(length[1]);
      if (wire.length < at) return false;
    } else {
      const last = wire.indexOf("0\r\n\r\n", at);
      if (last < 0) return false;
      at = last + 5;
    }
  }
  return true;
}

async function exchange(request: string): Promise<string> {
  const socket = connect(port, "127.0.0.1");
  const chunks: Buffer[] = [];
  const count = request.split("Host: a").length - 1;
  handlers = [];
  socket.on("error", () => {});
  await new Promise<void>((done) => {
    socket.on("data", (d) => {
      chunks.push(d);
      if (whole(Buffer.concat(chunks).toString("latin1"), count, request.startsWith("HEAD"))) done();
    });
    socket.once("close", () => done());
    socket.write(request);
  });
  await Promise.all(handlers);
  await later(20); // the events that follow the last byte
  socket.destroy();
  return Buffer.concat(chunks).toString("utf8").replace(/Date: [^\r]*/g, "Date: X");
}

const get = (path: string, extra = "", verb = "GET", version = "1.1") =>
  `${verb} /${path} HTTP/${version}\r\nHost: a\r\n${extra}\r\n`;

for (const name of Object.keys(cases)) {
  lines = [];
  const wire = await exchange(get(name));
  console.log(name, JSON.stringify(wire));
  for (const line of lines) console.log(line);
}
for (const [label, request] of [
  ["HEAD", get("plain", "", "HEAD")],
  ["HTTP/1.0", get("plain", "", "GET", "1.0")],
  ["Connection: close", get("plain", "Connection: close\r\n")],
  ["unread body", get("unread", "Content-Length: 5\r\n", "POST") + "hello"],
  ["two requests", get("plain") + get("stateAfter")],
]) {
  lines = [];
  console.log(label, JSON.stringify(await exchange(request)));
  for (const line of lines) console.log(line);
}
server.close();
