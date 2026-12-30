// sizes: 2000 10000
// operation: one request with a body of 100 KB in
// peer: upload
import { createServer } from "node:http";
const N = Number(process.argv[2] ?? 1);
let n = 0;
const s = createServer((req, res) => {
  let bytes = 0;
  req.on("data", (c: Buffer) => { bytes += c.length; });
  req.on("end", () => {
    res.end("bytes " + bytes);
    if (++n === N) setTimeout(() => process.exit(0), 50);
  });
});
s.listen(Number(process.argv[3]), "127.0.0.1", () => console.log("up"));
