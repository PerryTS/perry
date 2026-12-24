// #17688: a throw while the server pushes a request's body stops the parser
// of the connection, also when the body came with the head and the listener
// runs in the tick that starts the stream.
import http from "node:http";
import net from "node:net";

let log: string[] = [];
process.on("uncaughtException", (error: any) => log.push("uncaught " + error.message));

const post = (length: number) => `POST /a HTTP/1.1\r\nHost: a\r\nContent-Length: ${length}\r\n\r\n`;
const next = "GET /b HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n";
const fail = (what: string) => {
  throw new Error(what);
};

const run = (label: string, listen: (req: any) => void, packets: string[]) =>
  new Promise<void>((done) => {
    log = [];
    const server = http.createServer((req, res) => {
      log.push("request " + req.url);
      if (req.url === "/a") listen(req);
      res.end("ok");
    });
    server.on("clientError", (error: any, socket) => {
      log.push(["clientError", error.code, error.message, error.rawPacket?.length].join(" "));
      socket.destroy();
    });
    server.listen(0, "127.0.0.1", async () => {
      const client = net.connect((server.address() as any).port, "127.0.0.1");
      let received = "";
      let closed = false;
      client.on("data", (chunk) => (received += chunk));
      client.on("error", () => {});
      client.on("close", () => {
        closed = true;
        console.log(label + ":", log.join(", "), "| answers", received.split("HTTP/1.1 200").length - 1);
        server.close(() => done());
      });
      for (const packet of packets) {
        if (!closed) client.write(packet);
        await new Promise((resolve) => setTimeout(resolve, 60));
      }
      setTimeout(() => client.destroy(), 100);
    });
  });

const listeners: [string, (req: any) => void][] = [
  ["data", (req) => req.on("data", () => fail("data"))],
  ["readable", (req) => req.on("readable", () => fail("readable"))],
  ["nextTick", (req) => (req.resume(), process.nextTick(() => fail("tick")))],
  ["end", (req) => (req.resume(), req.on("end", () => fail("end")))],
  ["queueMicrotask", (req) => (req.resume(), queueMicrotask(() => fail("job")))],
  ["setImmediate", (req) => (req.resume(), setImmediate(() => fail("immediate")))],
];
for (const [name, listen] of listeners) {
  await run(name + ", whole body", listen, [post(3) + "abc", next]);
  await run(name + ", half the body", listen, [post(6) + "abc", "def", next]);
}
await run("data, pipelined", listeners[0][1], [post(3) + "abc" + next, next]);
// A tick of a timer that comes due while a listener is busy is none of the
// connection's business: the rest of the body and the next request arrive.
const busy = (req: any) =>
  req.on("data", () => {
    const start = Date.now();
    setTimeout(() => process.nextTick(() => fail("unrelated")), 1);
    while (Date.now() - start < 10);
  });
await run("timer's tick, whole body", busy, [post(3) + "abc", next]);
await run("timer's tick, half the body", busy, [post(6) + "abc", "def", next]);
await run("no throw", (req) => req.resume(), [post(3) + "abc", next]);
process.exit(0);
