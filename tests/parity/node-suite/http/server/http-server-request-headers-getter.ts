// S5: req.headers is the getter-made dictionary of the request (one object per message).
import * as http from "node:http";
const server: any = http.createServer((req: any, res: any) => {
  const h = req.headers;
  console.log("headers", typeof h, h["user-agent"], h === req.headers, typeof h.host);
  res.end("ok");
});
server.listen(0, "127.0.0.1", () => {
  const port = server.address().port;
  http.get({ host: "127.0.0.1", port, path: "/h", headers: { "User-Agent": "parity-agent" } }, (r: any) => {
    r.resume();
    r.on("end", () => { console.log("client", r.statusCode); server.close(); });
  });
});
