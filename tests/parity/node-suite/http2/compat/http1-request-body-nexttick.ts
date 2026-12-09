import { readFileSync } from "node:fs";
import * as http2 from "node:http2";
import * as https from "node:https";

// On an `allowHTTP1` request, a `process.nextTick` callback scheduled in the
// `'request'` handler or listener runs after the buffered body chunk is pushed,
// matching Node's parser delivery order before the nextTick checkpoint.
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

async function run(label: string, server: http2.Http2SecureServer) {
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = (server.address() as any).port;
  await send(port, "hello, nextTick");
  await new Promise<void>((resolve) => server.close(() => resolve()));
}

await run(
  "handler",
  http2.createSecureServer(
    { key, cert, allowHTTP1: true },
    checkNextTick("handler"),
  ),
);

const listened = http2.createSecureServer({ key, cert, allowHTTP1: true });
listened.on("request", checkNextTick("listener"));
await run("listener", listened);

// A constructor handler AND a `'request'` listener: Node emits `'request'` to
// both synchronously before the body is pushed, so the handler's tick sees the
// body too, not only the last callback's.
const both = http2.createSecureServer(
  { key, cert, allowHTTP1: true },
  checkNextTick("both handler"),
);
both.on("request", (req: any) => {
  let seen = "";
  req.on("data", (chunk: any) => (seen += chunk));
  process.nextTick(() => console.log("both listener", "nextTick:", JSON.stringify(seen)));
});
await run("both", both);
