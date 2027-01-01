// http2 servers honour the option, and so does a cleartext client.
import { readFileSync } from "node:fs";
import http2 from "node:http2";
import net from "node:net";
import { once } from "node:events";

const fixtures = "tests/parity/node-suite/tls/fixtures/";
const key = readFileSync(`${fixtures}localhost-key.pem`);
const cert = readFileSync(`${fixtures}localhost-cert.pem`);
const loopback = new net.BlockList();
loopback.addSubnet("127.0.0.0", 8);
loopback.addAddress("::1", "ipv6");

async function request(session: http2.ClientHttp2Session) {
  const closed = new Promise<void>((done) => session.on("close", () => done()));
  const failed = new Promise<string>((done) =>
    session.on("error", (error: any) => done(`${error.code} ${error.message}`)),
  );
  const stream = session.request({ ":path": "/" });
  stream.on("error", () => {});
  stream.resume();
  const answered = new Promise<string>((done) => stream.on("response", (head) => done(`status ${head[":status"]}`)));
  const result = await Promise.race([answered, failed]);
  session.close();
  session.destroy();
  await closed;
  return result;
}

const open: any = http2.createServer((_request, response) => void response.end("hello"));
open.listen(0, "127.0.0.1");
await once(open, "listening");
let sessions = 0;
open.on("session", () => sessions++);
const port = open.address().port;
console.log("client", await request(http2.connect(`http://127.0.0.1:${port}`, { blockList: loopback } as any)), sessions);
const late = new net.BlockList();
const session = http2.connect(`http://127.0.0.1:${port}`, { blockList: late } as any);
late.addAddress("127.0.0.1");
console.log("rule after connect", await request(session), sessions);
const named = http2.connect(`http://localhost:${port}`, { blockList: loopback } as any);
console.log("name", (await request(named)).split(" ")[0], sessions);
console.log("allowed", await request(http2.connect(`http://127.0.0.1:${port}`, { blockList: new net.BlockList() } as any)), sessions);
open.close();

for (const [label, make] of [
  ["cleartext", (options: any) => http2.createServer(options)],
  ["secure", (options: any) => http2.createSecureServer({ key, cert, ...options })],
] as const) {
  const server: any = make({ blockList: loopback });
  let seen = 0;
  for (const name of ["session", "connection", "secureConnection", "tlsClientError", "drop"]) server.on(name, () => seen++);
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const socket = net.connect(server.address().port, "127.0.0.1");
  let bytes = 0;
  socket.on("data", (chunk) => (bytes += chunk.length));
  socket.on("error", () => {});
  await new Promise((done) => socket.on("close", done));
  console.log(label, seen, bytes, server.blockList === loopback);
  server.close();
}
