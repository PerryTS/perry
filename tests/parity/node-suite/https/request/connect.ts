// #17792: a CONNECT through the https client, to an https server.
import { readFileSync } from "node:fs";
import * as https from "node:https";

const fixtures = "tests/parity/node-suite/tls/fixtures/";
const key = readFileSync(`${fixtures}localhost-key.pem`);
const cert = readFileSync(`${fixtures}localhost-cert.pem`);
const server = https.createServer({ key, cert }, (req, res) => res.end(`plain ${req.method}`));
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as any;
const ask = (path: string) =>
  new Promise<void>((done) => {
    const req = https.request({ host: "127.0.0.1", port, ca: cert, method: "CONNECT", path });
    req.on("response", () => console.log("response"));
    req.on("error", (error: any) => (console.log("error", error.message, error.code), done()));
    req.on("connect", (res, socket: any, head) => {
      console.log("client", res.statusCode, String(head), socket.encrypted, socket === req.socket);
      let text = "";
      socket.on("data", (part: any) => (text += part));
      socket.on("close", () => (console.log("tunnel", text), done()));
      socket.write("hello");
    });
    req.end();
  });
await ask("localhost:443");
// The certificate answers for the name in Host.
await ask("a.test:443");
server.on("connect", (req, socket: any, head) => {
  console.log("server", req.url, req.headers.host, head.length, socket.encrypted);
  socket.write("HTTP/1.1 200 OK\r\n\r\nfirst");
  socket.on("data", (part: any) => socket.end(` got ${part}`));
});
await ask("localhost:443");
process.exit(0);
