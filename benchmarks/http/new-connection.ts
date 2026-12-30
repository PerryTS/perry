// sizes: 500 3000
// operation: one request on a new connection
// peer: close
import { createServer } from "node:http";
const N = Number(process.argv[2] ?? 1);
let n = 0;
const s = createServer((_req, res) => {
  res.writeHead(200, { "content-type": "text/plain" }); res.end("hello world");
  if (++n === N) setTimeout(() => process.exit(0), 50);
});
s.listen(Number(process.argv[3]), "127.0.0.1", () => console.log("up"));
