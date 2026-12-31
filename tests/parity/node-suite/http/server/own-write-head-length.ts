import * as http from "node:http";
import * as net from "node:net";

// `end(body)` that sends the head by itself knows the length of the body, also
// when it has to call a `writeHead` of the program for the head.
class Own extends http.ServerResponse {
  writeHead(...args: any[]) {
    return (super.writeHead as any)(...args);
  }
}
const wrap = (response: any, before?: (this: any) => void) => {
  const own = response.writeHead;
  response.writeHead = function (this: any, ...args: any[]) {
    before?.call(this);
    return own.apply(this, args);
  };
};
const BODY = "h\u00e9llo";
const routes: Record<string, (response: any) => void> = {
  "/end": (r) => r.end(BODY),
  "/buffer": (r) => r.end(Buffer.from(BODY)),
  "/latin1": (r) => r.end(BODY, "latin1"),
  "/empty": (r) => r.end(),
  "/header": (r) => {
    wrap(r, function () {
      this.setHeader("x-a", "1");
    });
    r.setHeader("x-b", "2");
    r.end(BODY);
  },
  "/own-length": (r) => {
    wrap(r, function () {
      this.setHeader("Content-Length", 6);
    });
    r.end(BODY);
  },
  "/removed": (r) => {
    wrap(r, function () {
      this.removeHeader("content-length");
    });
    r.end(BODY);
  },
  "/chunked": (r) => {
    wrap(r, function () {
      this.setHeader("Transfer-Encoding", "chunked");
    });
    r.end(BODY);
  },
  "/204": (r) => {
    r.statusCode = 204;
    r.end(BODY);
  },
  "/304": (r) => {
    r.statusCode = 304;
    r.end();
  },
  "/explicit": (r) => {
    r.writeHead(200, { "x-e": "1" });
    r.end(BODY);
  },
  "/write": (r) => {
    r.write(BODY);
    r.end(BODY);
  },
  "/flushed": (r) => {
    r.flushHeaders();
    r.end(BODY);
  },
  "/inside": (r) => {
    wrap(r, function () {
      console.log("inside", this._contentLength, this.headersSent);
    });
    r.end(BODY);
  },
};

function ask(port: number, path: string, method: string, version: string): Promise<string> {
  return new Promise((done) => {
    const socket = net.connect(port, "127.0.0.1", () => {
      socket.write(`${method} ${path} HTTP/${version}\r\nHost: x\r\nConnection: close\r\n\r\n`);
    });
    let text = "";
    socket.setEncoding("latin1");
    socket.on("data", (data) => (text += data));
    socket.on("close", () => done(text.replace(/Date: [^\r]*\r\n/, "")));
  });
}

for (const subclass of [false, true]) {
  const server = http.createServer(subclass ? { ServerResponse: Own as any } : {}, (request, response) => {
    if (!subclass) wrap(response);
    routes[request.url!](response);
  });
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
  const port = (server.address() as net.AddressInfo).port;
  for (const path of Object.keys(routes)) {
    for (const [method, version] of [["GET", "1.1"], ["HEAD", "1.1"], ["GET", "1.0"]]) {
      console.log(path, method, version, JSON.stringify(await ask(port, path, method, version)));
    }
  }
  server.close();
}
