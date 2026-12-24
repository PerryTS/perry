// The server drains an unread request when its response finishes. A 'finish'
// listener of the program runs after that, while the request's 'end' is still
// queued, and may put data back into the request or destroy it.
import { createServer, IncomingMessage } from "node:http";
import { connect } from "node:net";

type Log = (s: string) => void;
const after = (n: number, f: () => void) => (n === 0 ? f() : setImmediate(() => after(n - 1, f)));

// The request stays node's own under a derived class, a replaced prototype (as
// Express does) and a deleted key.
class DerivedRequest extends IncomingMessage {
  tag = "derived";
}
const appRequest = Object.create(IncomingMessage.prototype);
const kinds: Record<string, (req: any) => void> = {
  plain() {},
  derived() {},
  replacedPrototype: (req) => Object.setPrototypeOf(req, appRequest),
  deletedKey(req) {
    delete req.client;
  },
};

const cases: Record<string, (req: any, log: Log) => void> = {
  untouched() {},
  resume: (req) => req.resume(),
  listenForData: (req, log) => req.on("data", (d: Buffer) => log("data " + d)),
  resumeOnNextTick(req) {
    process.nextTick(() => req.resume());
  },
  resumeThenPause(req) {
    req.resume();
    req.pause();
  },
  resumeThenDestroy(req) {
    req.resume();
    req.destroy();
  },
  unshift(req, log) {
    req.unshift("back");
    log("length " + req.readableLength);
    after(3, () => log("later " + req.readableLength + " " + req.readableEnded));
  },
  unshiftThenRead(req, log) {
    req.unshift(Buffer.from("back"));
    after(3, () => {
      log("read " + req.read());
      after(3, () => log("ended " + req.readableEnded));
    });
  },
  unshiftThenListen(req, log) {
    req.unshift("back");
    req.on("data", (d: Buffer) => log("data " + d));
  },
  unshiftOnNextTick(req, log) {
    process.nextTick(() => {
      try {
        log("unshift " + req.unshift("late"));
      } catch (e: any) {
        log("throws " + e.code);
      }
    });
  },
  destroy(req, log) {
    req.destroy();
    log("destroyed " + req.destroyed + " " + req.readableEnded);
  },
  destroyWithError(req, log) {
    req.destroy(new Error("stop"));
    log("destroyed " + req.destroyed + " " + req.readableEnded);
  },
  unshiftThenDestroy(req, log) {
    req.unshift("back");
    req.destroy();
    log("length " + req.readableLength);
  },
  destroyOnNextTick(req, log) {
    process.nextTick(() => {
      req.destroy();
      log("destroyed " + req.destroyed + " " + req.readableEnded);
    });
  },
};

let log: Log = () => {};
const handler = (req: any, res: any) => {
  const mine = log;
  const [, kind, name] = req.url.split("/");
  const run = cases[name];
  kinds[kind](req);
  for (const event of ["resume", "end", "close", "aborted"]) req.on(event, () => mine(event));
  req.on("error", (e: any) => mine("error " + e.message));
  res.on("finish", () => {
    mine("finish " + req.readableFlowing);
    run(req, mine);
    after(3, () => mine("read " + req.readableDidRead + " flowing " + req.readableFlowing));
  });
  res.writeHead(200, { "content-length": 2 });
  res.end("ok");
};
const plainServer = createServer(handler);
const derivedServer = createServer({ IncomingMessage: DerivedRequest } as any, handler);
for (const server of [plainServer, derivedServer]) {
  server.on("clientError", (_e, socket) => socket.destroy());
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", () => r()));
}

for (const [verb, body] of [["GET", ""], ["POST", "hello"]]) {
  // A buffered body flows at finish, so only a request without one can take
  // data back, start to flow later or pause again.
  const names = Object.keys(cases).filter((name) => !body || !/^(unshift|listen|resumeOn|resumeThenPause)/.test(name));
  for (const kind of Object.keys(kinds)) for (const name of names) {
    const { port } = (kind === "derived" ? derivedServer : plainServer).address() as any;
    const lines: string[] = [];
    log = (s) => lines.push(s);
    const socket = connect(port, "127.0.0.1");
    socket.on("error", () => {});
    await new Promise<void>((done) => {
      socket.once("data", () => done());
      socket.once("close", () => done());
      const length = body ? `Content-Length: ${body.length}\r\n` : "";
      socket.write(`${verb} /${kind}/${name} HTTP/1.1\r\nHost: a\r\n${length}\r\n${body}`);
    });
    await new Promise((r) => setTimeout(r, 30));
    console.log(verb, kind, name, JSON.stringify(lines));
    socket.destroy();
  }
}
plainServer.close(() => derivedServer.close(() => console.log("closed")));
