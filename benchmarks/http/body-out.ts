// sizes: 500 3000
// operation: one request with a body of 1 MB out
// peer: large
import { createServer } from "node:http";
const N = Number(process.argv[2] ?? 1);
const body = Buffer.alloc(1 << 20, "a line of the answer\n");
let n = 0;
const s = createServer((_req, res) => {
  res.writeHead(200, { "content-type": "text/plain", "content-length": body.length }); res.end(body);
  if (++n === N) res.on("close", () => setTimeout(() => process.exit(0), 50));
});
s.listen(Number(process.argv[3]), "127.0.0.1", () => console.log("up"));
