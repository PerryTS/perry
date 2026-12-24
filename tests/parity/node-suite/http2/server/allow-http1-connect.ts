// #17792: an HTTP/1.1 connection of an allowHTTP1 server has 'connect' and 'upgrade'.
import { readFileSync } from "node:fs";
import * as http2 from "node:http2";
import * as tls from "node:tls";

const fixtures = "tests/parity/node-suite/tls/fixtures/";
const key = readFileSync(`${fixtures}localhost-key.pem`);
const cert = readFileSync(`${fixtures}localhost-cert.pem`);
const server: any = http2.createSecureServer({ key, cert, allowHTTP1: true }, (req, res) => {
  console.log("request", req.method, req.url);
  res.end("plain");
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const say = (bytes: string) =>
  new Promise<string>((done) => {
    let all = "";
    const options = { host: "127.0.0.1", port: server.address().port, ca: cert, ALPNProtocols: ["http/1.1"] };
    const socket = tls.connect(options, () => socket.write(bytes));
    socket.on("data", (part) => (all += part));
    socket.on("error", () => {});
    socket.on("close", () => done(all));
  });
const connect = "CONNECT a.test:443 HTTP/1.1\r\nHost: a.test\r\n\r\n";
const upgrade = "GET /up HTTP/1.1\r\nHost: a.test\r\nConnection: Upgrade\r\nUpgrade: raw\r\n\r\n";

console.log("no listener", JSON.stringify(await say(connect)));
server.on("connect", (req: any, socket: any, head: any) => {
  console.log("connect", req.method, req.url, String(head));
  socket.end("HTTP/1.1 200 OK\r\n\r\ntunnel");
});
server.on("upgrade", (req: any, socket: any, head: any) => {
  console.log("upgrade", req.url, String(head));
  socket.end("HTTP/1.1 101 Switching Protocols\r\n\r\nraw");
});
console.log(JSON.stringify(await say(connect + "early")));
console.log(JSON.stringify(await say(upgrade + "early")));
process.exit(0);
