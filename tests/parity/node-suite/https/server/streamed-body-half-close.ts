// The last bytes of a streamed request body arrive in one read with the peer's close_notify: the
// handler still receives the whole body and its response still goes out, over https and over an
// HTTP/1.1 connection of an `allowHTTP1` http2 server.
import { readFileSync } from "node:fs";
import { createServer } from "node:https";
import { createSecureServer } from "node:http2";
import { connect } from "node:tls";

const cert = readFileSync("tests/parity/node-suite/tls/fixtures/localhost-cert.pem");
const key = readFileSync("tests/parity/node-suite/tls/fixtures/localhost-key.pem");

function handler(req: any, res: any) {
  let total = 0;
  req.on("data", (c: Buffer) => { total += c.length; });
  req.on("end", () => res.end(`total=${total}`));
}

async function run(name: string, server: any, size: number) {
  let started = () => {};
  const dispatched = new Promise<void>((r) => { started = r; });
  server.on("request", () => started());
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
  const socket = connect({
    port: server.address().port, host: "127.0.0.1", rejectUnauthorized: false, allowHalfOpen: true,
  });
  let text = "";
  socket.on("data", (d) => { text += d; });
  const closed = new Promise<void>((r) => socket.on("close", () => r()));
  socket.write(`POST / HTTP/1.1\r\nHost: x\r\nContent-Length: ${size + 2}\r\n\r\nab`);
  await dispatched;
  socket.end(Buffer.alloc(size, 0x61));
  await closed;
  server.close();
  console.log(`${name} ${size}: ${text.slice(9, 12)} ${text.split("\r\n\r\n")[1]}`);
}

for (const size of [5, 40000]) {
  await run("https", createServer({ key, cert }, handler), size);
  await run("allowHTTP1", createSecureServer({ allowHTTP1: true, key, cert }, handler), size);
}
