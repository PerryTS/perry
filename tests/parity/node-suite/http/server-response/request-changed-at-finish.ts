// The server drains an unread request when its response finishes. A 'finish'
// listener of the program runs after that, while the request's 'end' is still
// queued, and may put data back into the request or destroy it.
import { createServer } from "node:http";
import { connect } from "node:net";

type Log = (s: string) => void;
const after = (n: number, f: () => void) => (n === 0 ? f() : setImmediate(() => after(n - 1, f)));

const cases: Record<string, (req: any, log: Log) => void> = {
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
const server = createServer((req, res) => {
  const mine = log;
  const run = cases[req.url!.slice(1)];
  for (const event of ["end", "close", "aborted"]) req.on(event, () => mine(event));
  req.on("error", (e: any) => mine("error " + e.message));
  res.on("finish", () => {
    mine("finish " + req.readableFlowing);
    run(req, mine);
  });
  res.writeHead(200, { "content-length": 2 });
  res.end("ok");
});
server.on("clientError", (_e, socket) => socket.destroy());

await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
const port = (server.address() as any).port;

for (const [verb, body] of [["GET", ""], ["POST", "hello"]]) {
  // A buffered body flows at finish, so only a request without one can take
  // data back.
  const names = Object.keys(cases).filter((name) => !body || !name.startsWith("unshift"));
  for (const name of names) {
    const lines: string[] = [];
    log = (s) => lines.push(s);
    const socket = connect(port, "127.0.0.1");
    socket.on("error", () => {});
    await new Promise<void>((done) => {
      socket.once("data", () => done());
      socket.once("close", () => done());
      const length = body ? `Content-Length: ${body.length}\r\n` : "";
      socket.write(`${verb} /${name} HTTP/1.1\r\nHost: a\r\n${length}\r\n${body}`);
    });
    await new Promise((r) => setTimeout(r, 30));
    console.log(verb, name, JSON.stringify(lines));
    socket.destroy();
  }
}
server.close(() => console.log("closed"));
