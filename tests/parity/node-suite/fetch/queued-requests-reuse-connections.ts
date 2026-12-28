// More requests at once than a pool has connections: those that wait go out on
// the kept connections, each once.
import * as http from "node:http";
import { once } from "node:events";

let connections = 0;
let requests = 0;
const server = http.createServer((req, res) => { requests++; res.end(req.url); });
server.on("connection", () => { connections++; });
await once(server.listen(0, "127.0.0.1"), "listening");
const base = `http://127.0.0.1:${(server.address() as any).port}`;

let next = 0;
let right = 0;
await Promise.all(Array.from({ length: 50 }, async () => {
  while (next < 500) {
    const path = `/${next++}`;
    if (await (await fetch(base + path)).text() === path) right++;
  }
}));
console.log(right, requests, connections < 200);
server.close();
