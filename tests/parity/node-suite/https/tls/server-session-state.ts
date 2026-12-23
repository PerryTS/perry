import { readFileSync } from "node:fs";
import * as https from "node:https";

const key = readFileSync("tests/parity/node-suite/tls/fixtures/localhost-key.pem");
const cert = readFileSync("tests/parity/node-suite/tls/fixtures/localhost-cert.pem");
const server = https.createServer({ key, cert }, (req, res) => {
  const socket: any = req.socket;
  console.log("server:", socket.servername, socket.alpnProtocol, socket.isSessionReused());
  res.end();
});

function request(agent: https.Agent, options: any) {
  return new Promise<void>((resolve, reject) => {
    const req = https.get({
      agent,
      host: "127.0.0.1",
      port: (server.address() as any).port,
      ...options,
    }, (res) => {
      const socket: any = req.socket;
      console.log("client:", socket.alpnProtocol, socket.isSessionReused());
      res.resume();
      res.on("end", resolve);
    });
    req.on("error", reject);
  });
}

server.listen(0, "127.0.0.1", async () => {
  const first = new https.Agent({ ca: cert });
  const second = new https.Agent({ ca: cert });
  // An IP address sends no SNI, and no ALPNProtocols offers none.
  await request(first, {});
  await request(second, {});
  await request(first, { servername: "localhost", ALPNProtocols: ["h2", "http/1.1"] });
  first.destroy();
  second.destroy();
  server.close();
});
