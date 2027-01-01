// A tls server honours the option; tls.connect does not read it.
import { readFileSync } from "node:fs";
import net from "node:net";
import tls from "node:tls";
import { once } from "node:events";

const fixtures = "tests/parity/node-suite/tls/fixtures/";
const key = readFileSync(`${fixtures}localhost-key.pem`);
const cert = readFileSync(`${fixtures}localhost-cert.pem`);
const loopback: any = new net.BlockList();
loopback.addAddress("127.0.0.1");

async function visit(label: string, options: any, ready?: (server: any) => void) {
  const events: string[] = [];
  const server: any = tls.createServer({ key, cert, ...options }, (socket) => {
    events.push("secureConnection");
    socket.on("error", () => {});
    socket.end("hello");
  });
  server.on("tlsClientError", () => events.push("tlsClientError"));
  server.on("drop", () => events.push("drop"));
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  ready?.(server);
  const socket = tls.connect({
    port: server.address().port,
    host: "127.0.0.1",
    rejectUnauthorized: false,
    blockList: loopback,
  } as any);
  let text = "";
  socket.on("data", (chunk) => (text += chunk));
  socket.on("error", () => {});
  await new Promise((done) => socket.on("close", done));
  console.log(label, events.join() || "no event", JSON.stringify(text));
  server.close();
  return server;
}

const server = await visit("refused", { blockList: loopback });
console.log(server.blockList === loopback);
await visit("allowed", { blockList: new net.BlockList() });
await visit("list after listen", {}, (it) => (it.blockList = loopback));
await visit("maxConnections comes first", { blockList: loopback }, (it) => (it.maxConnections = 0));
