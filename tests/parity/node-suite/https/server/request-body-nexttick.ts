import { readFileSync } from "node:fs";
import * as https from "node:https";

// Node emits `'request'` to the `createServer` handler and every listener
// synchronously, then the parser pushes the body: a `process.nextTick`
// callback scheduled by any of them sees the body.
const key = readFileSync(
  "tests/parity/node-suite/tls/fixtures/localhost-key.pem",
);
const cert = readFileSync(
  "tests/parity/node-suite/tls/fixtures/localhost-cert.pem",
);

const checkNextTick = (label: string) => (req: any, res: any) => {
  let body = "";
  let ended = false;
  req.setEncoding("utf8");
  req.on("data", (chunk: string) => {
    body += chunk;
  });
  req.on("end", () => {
    ended = true;
    console.log(label, "end:", JSON.stringify(body), req.complete);
    res.end(body);
  });
  process.nextTick(() => {
    console.log(label, "nextTick:", JSON.stringify(body), ended, req.complete);
  });
};

function send(port: number, body: string): Promise<void> {
  return new Promise((resolve) => {
    const req = https.request(
      {
        ca: cert,
        host: "127.0.0.1",
        method: "POST",
        path: "/",
        port,
      },
      (res) => {
        let text = "";
        res.setEncoding("utf8");
        res.on("data", (chunk) => (text += chunk));
        res.on("end", () => {
          console.log("response:", res.statusCode, text);
          resolve();
        });
      },
    );
    req.end(body);
  });
}

async function run(server: https.Server) {
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = (server.address() as any).port;
  await send(port, "hello, nextTick");
  await new Promise<void>((resolve) => server.close(() => resolve()));
}

await run(https.createServer({ key, cert }, checkNextTick("handler")));

const listened = https.createServer({ key, cert });
listened.on("request", checkNextTick("listener"));
await run(listened);

const both = https.createServer({ key, cert }, checkNextTick("both handler"));
both.on("request", (req: any) => {
  let seen = "";
  req.on("data", (chunk: any) => (seen += chunk));
  process.nextTick(() =>
    console.log("both listener", "nextTick:", JSON.stringify(seen))
  );
});
await run(both);
