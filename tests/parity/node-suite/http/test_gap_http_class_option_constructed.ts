// The server's IncomingMessage / ServerResponse options are constructed as node does: the classes' constructors run
// (super(socket) first: url "" / method null), then the parser's fields; the response class gets node's options.
import * as http from "node:http";

const seen: string[] = [];
class Req extends http.IncomingMessage {
  tag: string;
  constructor(socket: any) {
    super(socket);
    seen.push("req-ctor url=" + JSON.stringify((this as any).url) + " method=" + JSON.stringify((this as any).method));
    this.tag = "custom-req";
  }
}
class Res extends http.ServerResponse {
  kind: string;
  constructor(req: any, options: any) {
    super(req, options);
    seen.push("res-ctor req.tag=" + req.tag + " opts=" + JSON.stringify(options));
    this.kind = "custom-res";
  }
}

const server = http.createServer({ IncomingMessage: Req as any, ServerResponse: Res as any }, (req: any, res: any) => {
  seen.push("handler " + req.method + " " + req.url + " tag=" + req.tag + " kind=" + res.kind);
  seen.push("req instanceof Req " + (req instanceof Req) + " IM " + (req instanceof http.IncomingMessage));
  seen.push("res instanceof Res " + (res instanceof Res) + " SR " + (res instanceof http.ServerResponse));
  seen.push("req keys " + JSON.stringify(Object.keys(req).filter((k) => !k.startsWith("_"))));
  seen.push("hdr " + req.headers["x-a"] + " v=" + req.httpVersion);
  let body = "";
  req.on("data", (c: any) => { body += c; });
  req.on("end", () => {
    seen.push("body " + body);
    res.end("ok");
  });
});
server.listen(0, () => {
  const port = (server.address() as any).port;
  const r = http.request({ port, method: "POST", path: "/p?q=1", headers: { "x-a": "1" } }, (resp) => {
    let d = "";
    resp.on("data", (c) => { d += c; });
    resp.on("end", () => {
      seen.push("client got " + resp.statusCode + " " + d);
      for (const l of seen) console.log(l);
      server.close();
    });
  });
  r.end("hello");
});
