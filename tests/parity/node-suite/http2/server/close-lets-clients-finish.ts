// server.close() cuts neither a TLS handshake nor a response under way.
import * as http2 from "node:http2";
import { readFileSync } from "node:fs";
import * as net from "node:net";

const fixture = "tests/parity/node-suite/tls/fixtures/localhost-";
const secure = http2.createSecureServer({
  key: readFileSync(fixture + "key.pem"),
  cert: readFileSync(fixture + "cert.pem"),
  handshakeTimeout: 400,
});
secure.on("tlsClientError", (error: any) => console.log("tlsClientError", error.code));
secure.listen(0, "127.0.0.1", () => {
  const socket = net.connect((secure.address() as any).port, "127.0.0.1");
  socket.on("error", () => {});
  socket.on("connect", () => setTimeout(() => {
    const start = Date.now();
    secure.close(() => {
      console.log("closed", Date.now() - start > 150 ? "after the timeout" : "at once");
      respond();
    });
  }, 50));
});

function respond() {
  const server = http2.createServer();
  server.on("stream", (stream) => {
    stream.respond();
    stream.write("first ");
    server.close(() => console.log("server close"));
    setTimeout(() => stream.end("last"), 50);
  });
  server.listen(0, "127.0.0.1", () => {
    const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
    client.once("goaway", (code) => console.log("goaway", code));
    client.on("close", () => console.log("client close"));
    const req = client.request({ ":path": "/" });
    let body = "";
    req.on("data", (chunk) => { body += chunk; });
    req.on("close", () => console.log("body", body, req.rstCode));
  });
}
