import { readFileSync } from "node:fs";
import * as http2 from "node:http2";
import * as https from "node:https";

// An HTTP/1.1 connection an `allowHTTP1` server handed off (a client that
// offers no ALPN, as `https.request` does by default) belongs to the HTTP/1
// side: `server.close()` during its response stops listening and lets the
// response finish, as Node's does; it does not destroy the socket. The close
// callback is awaited after the response, so the case does not depend on
// which of the two the loop reports first.
const key = readFileSync(
  "tests/parity/node-suite/tls/fixtures/localhost-key.pem",
);
const cert = readFileSync(
  "tests/parity/node-suite/tls/fixtures/localhost-cert.pem",
);

let closed!: () => void;
const serverClosed = new Promise<void>((resolve) => (closed = resolve));

const server = http2.createSecureServer(
  { key, cert, allowHTTP1: true },
  (req: any, res: any) => {
    res.writeHead(200, { "content-type": "text/plain" });
    res.write("first,");
    server.close(() => closed());
    setTimeout(() => res.end("second"), 50);
  },
);

await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as any).port;
await new Promise<void>((resolve) => {
  const req = https.request(
    { ca: cert, host: "127.0.0.1", path: "/", port, agent: false },
    (res) => {
      let text = "";
      res.setEncoding("utf8");
      res.on("data", (chunk) => (text += chunk));
      res.on("end", () => {
        console.log("response:", res.statusCode, text);
        resolve();
      });
      res.on("error", (error: any) => {
        console.log("response error:", error.code);
        resolve();
      });
    },
  );
  req.on("error", (error: any) => {
    console.log("request error:", error.code);
    resolve();
  });
  req.end();
});
await serverClosed;
console.log("server closed");
