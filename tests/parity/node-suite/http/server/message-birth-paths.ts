// One request/response pair per exchange, whichever way the server's message
// classes are chosen, and node's fields on a patched prototype.
import http from "node:http";
import net from "node:net";

const built: string[] = [];
class Req extends http.IncomingMessage {
  constructor(socket: any) {
    super(socket);
    built.push("req");
  }
}
class Res extends http.ServerResponse {
  constructor(req: any, options: any) {
    super(req, options);
    built.push("res:" + Object.keys(options).join(","));
  }
}

// Raw, pipelined: two requests in one write, answered in order.
function exchange(server: http.Server, requests: string): Promise<string> {
  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      const socket = net.connect((server.address() as any).port, "127.0.0.1");
      let text = "";
      socket.setEncoding("latin1");
      socket.on("data", (chunk) => (text += chunk));
      socket.on("close", () => server.close(() => resolve(text.replace(/Date: [^\r]*/g, "Date: X"))));
      socket.write(requests);
    });
  });
}
const get = (path: string, close = false) =>
  `GET ${path} HTTP/1.1\r\nHost: x\r\n${close ? "Connection: close\r\n" : ""}\r\n`;

const describe = (req: any, res: any) => ({
  req: [req instanceof http.IncomingMessage, req.constructor.name, req.method, req.url, req.httpVersion, req.rawHeaders.length],
  res: [res instanceof http.ServerResponse, res.constructor.name, res.req === req],
  limit: res._maxRequestsPerSocket,
  finishListeners: res.listenerCount("finish"),
  message: Object.hasOwn(res, "statusMessage"),
});

async function main() {
  const served: http.IncomingMessage[] = [];
  const plain = http.createServer((req, res) => {
    console.log(describe(req, res));
    res.writeHead(201, { "content-length": "2" });
    const head = (res as any)._header;
    res.end("ok");
    console.log(res.statusMessage, head === (res as any)._header, Object.keys(res).slice(-3));
    // `_eventsCount` is created by the first listener, after the constructor's keys.
    console.log(Object.keys(res).indexOf("_eventsCount"), (res as any)._eventsCount);
    console.log(Object.keys(req).indexOf("_eventsCount"), Object.keys(req).indexOf("_maxListeners"));
    served.push(req);
  });
  console.log(await exchange(plain, get("/a") + get("/b", true)));
  // A request keeps its head after its exchange.
  for (const req of served) console.log(req.url, req.method, req.headers, req.rawHeaders);

  const custom = http.createServer({ IncomingMessage: Req, ServerResponse: Res } as any, (req, res) => {
    console.log(describe(req, res));
    res.writeHead(200, { "content-length": "6" });
    res.end("custom");
  });
  console.log(await exchange(custom, get("/c") + get("/d", true)));
  console.log(built);

  const seen: unknown[] = [];
  Object.defineProperty(http.ServerResponse.prototype, "statusMessage", {
    configurable: true,
    get() { return (this as any).hidden; },
    set(value) { seen.push(value); (this as any).hidden = value; },
  });
  const patched = http.createServer((req, res) => {
    res.writeHead(202, { "content-length": "0" });
    res.end();
    console.log(Object.hasOwn(res, "statusMessage"));
  });
  console.log(await exchange(patched, get("/f", true)));
  console.log(seen);
}
main();
