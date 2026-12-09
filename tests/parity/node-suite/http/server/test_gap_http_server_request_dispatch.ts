// S5: the server constructs the request and response it hands the handler (this = the server; res.req is the request).
import * as http from "node:http";
const server: any = http.createServer(function (this: any, req: any, res: any) {
  console.log("method", req.method, "url", req.url, "status", res.statusCode, "this", this === server, "same", res.req === req);
  res.end("ok");
});
server.listen(0, "127.0.0.1", () => {
  const port = server.address().port;
  http.get({ host: "127.0.0.1", port, path: "/a?b=1" }, (r: any) => {
    r.resume();
    r.on("end", () => { console.log("client", r.statusCode); server.close(); });
  });
});
