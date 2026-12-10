// Regression test for #5131: a `node:http` server that consumes the request body (`req.on('data')`
// + `req.on('end')`) on a request that actually carries a body segfaulted (SIGSEGV / exit 139).
import http from "node:http";
const server = http.createServer((req, res) => {
  let body = "";
  req.on("data", (c) => (body += c));
  req.on("end", () => { res.writeHead(200); res.end("len:" + body.length); });
});
server.listen(0, () => {
  const port = (server.address() as { port: number }).port;
  const r = http.request({ port, method: "POST" }, (res) => {
    let d = ""; res.on("data", (c) => (d += c));
    res.on("end", () => { console.log(d); server.close(); });
  });
  r.write("payload-bytes");
  r.end();
});
