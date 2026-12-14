import { readFileSync } from "node:fs";
import * as https from "node:https";

// The request body reaches the server's `req` stream: `'data'` and `'end'`
// fire for a POST body and for an empty GET, from the `createServer` handler
// and from a `'request'` listener.
const key = readFileSync(
  "tests/parity/node-suite/tls/fixtures/localhost-key.pem",
);
const cert = readFileSync(
  "tests/parity/node-suite/tls/fixtures/localhost-cert.pem",
);

const echo = (label: string) => (req: any, res: any) => {
  let body = "";
  req.setEncoding("utf8");
  req.on("data", (chunk: string) => body += chunk);
  req.on("end", () => {
    console.log(label, "end:", req.method, JSON.stringify(body), req.complete);
    res.end(`${req.method}:${body}`);
  });
};

function send(port: number, method: string, body?: string): Promise<void> {
  return new Promise((resolve) => {
    const req = https.request({
      ca: cert,
      host: "127.0.0.1",
      method,
      path: "/",
      port,
    }, (res) => {
      let text = "";
      res.setEncoding("utf8");
      res.on("data", (chunk) => text += chunk);
      res.on("end", () => {
        console.log("response:", res.statusCode, text);
        resolve();
      });
    });
    req.on("error", (error) => {
      console.log("error:", (error as any).code);
      resolve();
    });
    req.end(body);
  });
}

async function run(label: string, server: https.Server) {
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = (server.address() as any).port;
  await send(port, "POST", "hello, body");
  await send(port, "GET");
  await new Promise<void>((resolve) => server.close(() => resolve()));
  console.log(label, "closed");
}

await run("handler", https.createServer({ key, cert }, echo("handler")));
const listened = https.createServer({ key, cert });
listened.on("request", echo("listener"));
await run("listener", listened);
