// sizes: 1000 8000
// operation: one request with 40 headers in and 20 out
// peer: headers
import { createServer } from "node:http";
const N = Number(process.argv[2] ?? 1);
let n = 0;
const s = createServer((req, res) => {
  let len = 0;
  for (const name in req.headers) len += String(req.headers[name]).length;
  for (let i = 0; i < 20; i++) res.setHeader("x-answer-" + i, "value " + i);
  res.end(len > 400 ? "hello world" : "few");
  if (++n === N) setTimeout(() => process.exit(0), 50);
});
s.listen(Number(process.argv[3]), "127.0.0.1", () => console.log("up"));
