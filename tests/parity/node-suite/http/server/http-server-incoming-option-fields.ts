// S5: an IncomingMessage option class is what the server constructs: its own fields reach the handler.
import * as http from "node:http";
class Req extends http.IncomingMessage {
  mine: any;
  constructor(socket: any) { super(socket); this.mine = 1; }
}
const server: any = http.createServer({ IncomingMessage: Req }, (req: any, res: any) => {
  console.log("req", req instanceof Req, req.mine, req.url, req.method);
  res.end("ok");
});
server.listen(0, "127.0.0.1", () => {
  const port = server.address().port;
  http.get({ host: "127.0.0.1", port, path: "/opt" }, (r: any) => {
    r.resume();
    r.on("end", () => { console.log("client", r.statusCode); server.close(); });
  });
});
