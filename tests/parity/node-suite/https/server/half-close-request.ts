import { readFileSync } from "node:fs";
import * as https from "node:https";
import * as tls from "node:tls";

// A client that sends its whole request and half-closes (`end(request)`)
// still gets the response its handler writes synchronously: Node runs the
// handler as it parses the request, before it reads the EOF behind it. A
// handler that answers later finds the request aborted and the connection
// ended, so that client reads nothing.
const key = readFileSync(
  "tests/parity/node-suite/tls/fixtures/localhost-key.pem",
);
const cert = readFileSync(
  "tests/parity/node-suite/tls/fixtures/localhost-cert.pem",
);

const REQUEST =
  "POST /x HTTP/1.1\r\nHost: localhost\r\nContent-Length: 5\r\n\r\nhello";

function probe(label: string, handler: (req: any, res: any) => void) {
  return new Promise<void>((resolve) => {
    const server = https.createServer({ key, cert }, handler);
    server.listen(0, "127.0.0.1", () => {
      const port = (server.address() as any).port;
      let received = "";
      const socket = tls.connect(
        { port, host: "127.0.0.1", ca: cert, servername: "localhost" },
        () => socket.end(REQUEST),
      );
      socket.setEncoding("utf8");
      socket.on("data", (chunk: string) => received += chunk);
      socket.on("error", (error: any) => console.log(label, "error:", error.code));
      socket.on("close", () => {
        const head = received.split("\r\n")[0];
        const body = received.slice(received.indexOf("\r\n\r\n") + 4);
        console.log(label, "status:", JSON.stringify(head), "body:", JSON.stringify(received ? body : ""));
        server.close(() => resolve());
      });
    });
  });
}

await probe("sync", (req, res) => res.end(`${req.method} ${req.url}`));
await probe("later", (req, res) => {
  req.on("aborted", () => console.log("later aborted"));
  setTimeout(() => res.end("late"), 50);
});
