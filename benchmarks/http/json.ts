// sizes: 1000 6000
// operation: one request with 8 KB of JSON in and out
// peer: json
import { createServer } from "node:http";
const N = Number(process.argv[2] ?? 1);
let n = 0;
const s = createServer((req, res) => {
  const parts: Buffer[] = [];
  req.on("data", (c: Buffer) => parts.push(c));
  req.on("end", () => {
    const v = JSON.parse(Buffer.concat(parts).toString("utf8"));
    v.count = v.items.length;
    const body = JSON.stringify(v);
    res.writeHead(200, { "content-type": "application/json", "content-length": Buffer.byteLength(body) }); res.end(body);
    if (++n === N) setTimeout(() => process.exit(0), 50);
  });
});
s.listen(Number(process.argv[3]), "127.0.0.1", () => console.log("up"));
