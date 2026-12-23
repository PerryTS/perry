import { readFileSync } from "node:fs";
import * as https from "node:https";
import * as tls from "node:tls";

// The Agent's ALPNProtocols replaces the request's, an empty list included.
// Node speaks HTTP/1.1 whatever protocol the server selects.
const fixture = (name: string) => readFileSync(`tests/parity/node-suite/tls/fixtures/${name}`);
const key = fixture("localhost-key.pem");
const cert = fixture("localhost-cert.pem");
const server = tls.createServer({ key, cert, ALPNProtocols: ["h2", "http/1.1"] }, (socket) => {
  socket.once("data", (head) => {
    console.log("server:", socket.alpnProtocol, String(head).split("\r\n")[0]);
    socket.end("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
  });
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", () => resolve()));

const none = undefined;
for (const [own, asked] of [
  [none, none],
  [none, []],
  [none, ["h2"]],
  [[], ["h2"]],
  [["h2"], []],
  [["http/1.1"], ["h2"]],
] as any[]) {
  const agent = new https.Agent({ ca: cert, ...(own && { ALPNProtocols: own }) });
  await new Promise<void>((resolve) => {
    const req = https.get({
      agent,
      host: "127.0.0.1",
      port: (server.address() as any).port,
      ...(asked && { ALPNProtocols: asked }),
    }, (res) => {
      console.log("client:", own, asked, res.statusCode, (req.socket as any).alpnProtocol);
      res.resume();
      res.on("end", resolve);
    });
    req.on("error", (error: any) => {
      console.log("client:", own, asked, error.code);
      resolve();
    });
  });
  agent.destroy();
}
server.close();
