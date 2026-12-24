// A 'finish' listener that allocates enough to collect garbage must not cost
// the response its 'close', which is queued after that listener returns.
import { Agent, createServer, get } from "node:http";

const REQUESTS = 100;
const keep: any[] = [];
let closes = 0;
let wrong = 0;

const server = createServer((req, res) => {
  res.on("finish", () => {
    let batch: any[] = [];
    for (let i = 0; i < 60000; i++) {
      batch.push({ i, s: "v" + i, a: [i] });
      if (batch.length > 500) batch = [];
    }
    keep[closes % 8] = batch;
  });
  res.on("close", function (this: any) {
    closes++;
    if (this !== res) wrong++;
    if (closes === REQUESTS) done();
  });
  res.end(req.url);
});

let done = () => {};
const allClosed = new Promise<string>((r) => {
  const timer = setTimeout(() => r("lost"), 5000);
  done = () => {
    clearTimeout(timer);
    r("all");
  };
});

await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
const port = (server.address() as any).port;
const agent = new Agent({ keepAlive: true, maxSockets: 4 });
let answered = 0;
await Promise.all(
  Array.from({ length: REQUESTS }, (_, i) =>
    new Promise<void>((resolve, reject) => {
      get({ port, host: "127.0.0.1", agent, path: "/" + i }, (res) => {
        let body = "";
        res.on("data", (d) => (body += d));
        res.on("end", () => {
          if (body === "/" + i) answered++;
          resolve();
        });
      }).on("error", reject);
    }),
  ),
);
console.log("closed", await allClosed, closes, "wrong", wrong, "answered", answered);
agent.destroy();
server.closeAllConnections();
server.close();
