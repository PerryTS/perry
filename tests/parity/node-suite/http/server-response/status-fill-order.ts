import * as http from "node:http";
import { Readable } from "node:stream";

// Own-key order after optional members are filled in either order: node
// appends each created key, so the order is the order of the stores.
const statusKeys = (res: object) =>
  Object.keys(res).filter((k) => k.startsWith("status")).join(",");

function noop() {}
const inOrder: any = new Readable();
inOrder._read = noop;
inOrder._destroy = noop;
const outOfOrder: any = new Readable();
outOfOrder._destroy = noop;
outOfOrder._read = noop;
console.log("readable in order", Object.keys(inOrder).join(","));
console.log("readable out of order", Object.keys(outOfOrder).join(","));
outOfOrder._read = function read() {};
console.log("rewrite keeps order", Object.keys(outOfOrder).join(","), outOfOrder._read.name);

let seen = 0;
const server = http.createServer((_req, res: any) => {
  console.log("before", seen, statusKeys(res), res.statusCode, res.statusMessage);
  if (seen % 2 === 0) {
    res.statusCode = 201;
    res.statusMessage = "Made";
  } else {
    res.statusMessage = "Fine";
    res.statusCode = 202;
  }
  console.log("after", seen, statusKeys(res), res.statusCode, res.statusMessage);
  if (seen === 2) {
    delete res.statusCode;
    console.log("deleted", statusKeys(res), res.statusCode);
    res.statusCode = 203;
    console.log("re-added", statusKeys(res), res.statusCode);
  }
  seen++;
  res.end("ok");
  console.log("ended", statusKeys(res));
});

server.listen(0, "127.0.0.1", async () => {
  const port = (server.address() as any).port;
  const agent = new http.Agent({ keepAlive: true, maxSockets: 1 });
  for (let i = 0; i < 3; i++) {
    await new Promise<void>((done) => {
      http.get({ port, host: "127.0.0.1", path: "/", agent }, (r) => {
        console.log("client", r.statusCode, r.statusMessage);
        r.resume();
        r.on("end", () => done());
      });
    });
  }
  agent.destroy();
  server.close();
});
