// sizes: 100 500
// operation: one https request on a new connection, a full handshake
// peer: https-close
import { createServer } from "node:https";
import { CERT, KEY } from "../../tests/parity/node-suite/async_hooks/providers/fixtures/tls-credentials.js";
const N = Number(process.argv[2] ?? 1);
let n = 0;
const s = createServer({ key: KEY, cert: CERT }, (_req, res) => {
  res.writeHead(200, { "content-type": "text/plain" }); res.end("hello world");
  if (++n === N) setTimeout(() => process.exit(0), 50);
});
s.listen(Number(process.argv[3]), "127.0.0.1", () => console.log("up"));
