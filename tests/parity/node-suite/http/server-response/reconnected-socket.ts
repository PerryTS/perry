// A handler destroys its connection and reconnects the same socket elsewhere:
// the response still belongs to the connection that closed.
import { createServer } from "node:http";
import { connect, createServer as createPeer } from "node:net";

const log = (s: string) => console.log(s);
const later = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
let received = "";
const peer = createPeer((c) => {
  c.on("data", (d) => (received += d));
  c.on("error", () => {});
});
const server = createServer(async (req, res) => {
  const socket: any = req.socket;
  res.on("close", () => log("res close " + res.destroyed));
  req.on("aborted", () => log("req aborted"));
  req.on("close", () => log("req close"));
  socket.destroy();
  socket.connect((peer.address() as any).port, "127.0.0.1");
  await later(50);
  log("late " + [res.writableEnded, res.destroyed, req.aborted].join(" "));
  res.writeHead(200, { "content-length": "1" });
  res.end("x");
  await later(50);
  log("peer got " + JSON.stringify(received));
  process.exit(0);
});
await new Promise<void>((r) => peer.listen(0, "127.0.0.1", () => r()));
await new Promise<void>((r) => server.listen(0, "127.0.0.1", () => r()));
const client = connect((server.address() as any).port, "127.0.0.1");
client.on("error", () => {});
client.write("GET / HTTP/1.1\r\nHost: a\r\n\r\n");
