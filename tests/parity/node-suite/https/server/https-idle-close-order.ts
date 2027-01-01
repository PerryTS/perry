import { readFileSync } from "node:fs";
import * as https from "node:https";
import * as net from "node:net";
import * as tls from "node:tls";

const key = readFileSync("tests/parity/node-suite/tls/fixtures/localhost-key.pem");
const cert = readFileSync("tests/parity/node-suite/tls/fixtures/localhost-cert.pem");
const server = https.createServer({ key, cert }, (req, res) => res.end("ok"));
const path = (process.platform === "win32" ? "\\\\.\\pipe\\" : "") + "https-close-" + process.pid + ".sock";
server.on("close", () => console.log("close"));
server.listen(path, () => {
  const socket = net.connect(path, () => {
    const client = tls.connect({ socket, ca: cert, servername: "localhost" }, () => {
      client.write("GET / HTTP/1.1\r\nHost: localhost\r\nConnection: keep-alive\r\n\r\n");
    });
    client.once("data", () => {
      console.log("idle", (server as any)._connections);
      server.close();
      console.log("returned", (server as any)._connections);
      client.destroy();
      Promise.resolve().then(() => console.log("promise"));
      setImmediate(() => console.log("immediate"));
    });
  });
});
