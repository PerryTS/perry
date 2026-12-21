// `res.destroy()` in a handler closes the response and its request, and the
// server can then close: the process exits once every exchange is over.
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { connect, type AddressInfo } from "node:net";

type Log = (line: string) => void;
const later = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const head = { "content-length": "5" };

const cases: Record<string, (req: IncomingMessage, res: ServerResponse, log: Log) => void> = {
  untouched(_req, res) {
    res.destroy();
  },
  afterWriteHead(_req, res) {
    res.writeHead(200, head);
    res.destroy();
  },
  afterFlushHeaders(_req, res) {
    res.writeHead(200, head);
    res.flushHeaders();
    res.destroy();
  },
  afterWrite(_req, res) {
    res.writeHead(200, head);
    res.write("ab");
    res.destroy();
  },
  onALaterTick(_req, res) {
    res.writeHead(200, head);
    setTimeout(() => res.destroy(), 10);
  },
  twice(_req, res, log) {
    res.destroy();
    log("same object " + (res.destroy() === res));
  },
  writeAfterwards(_req, res, log) {
    res.on("error", (e: any) => log("error " + e.code));
    res.destroy();
    res.write("x", (e: any) => log("write " + (e && e.code)));
  },
  socketInstead(req) {
    req.socket.destroy();
  },
};

for (const name of Object.keys(cases)) {
  const lines: string[] = [];
  const log: Log = (line) => lines.push(line);
  const server = createServer((req, res) => {
    req.on("close", () => log(`request close destroyed=${req.destroyed}`));
    res.on("finish", () => log("response finish"));
    res.on("close", () => log(`response close destroyed=${res.destroyed} ended=${res.writableEnded}`));
    cases[name](req, res, log);
  });
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
  const client = connect((server.address() as AddressInfo).port, "127.0.0.1");
  client.on("error", () => {});
  client.resume();
  const gone = new Promise<void>((r) => client.once("close", () => r()));
  client.write("GET / HTTP/1.1\r\nHost: a\r\n\r\n");
  await gone;
  await later(20);
  const closed = new Promise<string>((r) => server.close(() => r("server closed")));
  log(await closed);
  console.log(`${name}:`);
  for (const line of lines) console.log(`  ${line}`);
}
