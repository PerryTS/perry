import http from "node:http";
import net from "node:net";

// A throw out of a server's listener is an uncaught exception: with a process
// listener the server keeps serving, and only the parser of that connection
// stops.
process.on("uncaughtException", (error: any) => console.log("caught", error.message));

const get = (path: string) => `GET ${path} HTTP/1.1\r\nHost: a\r\n\r\n`;

function exchange(label: string, server: http.Server, chunks: string[]): Promise<void> {
  return new Promise((done) => {
    let peer: net.Socket | undefined;
    server.on("connection", (socket) => (peer = socket));
    server.listen(0, () => {
      let got = "";
      const socket = net.connect((server.address() as any).port, "127.0.0.1");
      socket.on("data", (chunk) => (got += chunk));
      socket.on("error", () => {});
      chunks.forEach((chunk, i) => setTimeout(() => socket.write(chunk), i * 80));
      setTimeout(
        () => {
          const lines = got.split("\r\n").filter((line) => !/^(Date|Content-Length):/.test(line));
          console.log(label, JSON.stringify(lines));
          socket.destroy();
          server.close(() => done());
          // An upgraded socket is no longer the server's to close.
          peer?.destroy();
          server.closeAllConnections();
        },
        chunks.length * 80 + 120,
      );
    });
  });
}

const handler: http.RequestListener = (req, res) => {
  console.log("request", req.url);
  if (req.url === "/ok") return void res.end("ok");
  if (req.url === "/answered") res.end("answered");
  if (req.url === "/started") res.write("started");
  if (req.url === "/late") setTimeout(() => res.end("late"), 20);
  if (req.url === "/tick") {
    process.nextTick(() => {
      res.end("tick");
      throw new Error("in a tick");
    });
    return;
  }
  throw new Error("in " + req.url);
};
const server = () => http.createServer(handler);

await exchange("unanswered", server(), [get("/throw")]);
await exchange("answered", server(), [get("/answered"), get("/ok")]);
await exchange("started", server(), [get("/started")]);
await exchange("late", server(), [get("/late"), get("/ok")]);
await exchange("pipelined", server(), [get("/answered") + get("/ok")]);
await exchange("tick", server(), [get("/tick"), get("/ok")]);

// The connections of one server are independent.
const shared = server();
await new Promise<void>((done) => shared.listen(0, done));
const fetchPath = (path: string) =>
  new Promise<string>((done) => {
    const port = (shared.address() as any).port;
    const request = http.get({ port, path, agent: false }, (res) => {
      let body = "";
      res.on("data", (chunk) => (body += chunk));
      res.on("end", () => done(body));
    });
    request.on("error", () => done("no answer"));
    request.setTimeout(150, () => request.destroy());
  });
console.log(await fetchPath("/throw"), await fetchPath("/ok"));
await new Promise((done) => shared.close(done));

const withClientError = server().on("clientError", (error: any, socket) => {
  console.log("clientError", error.code, error.message);
  socket.end("refused");
});
await exchange("client error", withClientError, [get("/throw"), get("/ok")]);

const body = http.createServer((req, res) => {
  req.on("data", (chunk) => {
    throw new Error("on " + chunk);
  });
  req.on("end", () => console.log("end"));
});
const post = "POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 6\r\n\r\n";
await exchange("body", body, [post, "abc", "def"]);
body.on("clientError", (error: any, socket) => {
  console.log("clientError", error.code, error.message);
  socket.destroy();
});
await exchange("body client error", body, [post, "abc", "def"]);

const events = () => http.createServer((req, res) => void res.end("ok"));
const throws = () => {
  throw new Error("in an event");
};
await exchange("checkContinue", events().on("checkContinue", throws), [
  post.replace("Content", "Expect: 100-continue\r\nContent"),
]);
await exchange("upgrade", events().on("upgrade", throws), [
  "GET / HTTP/1.1\r\nHost: a\r\nConnection: Upgrade\r\nUpgrade: x\r\n\r\n",
]);
await exchange("clientError", events().on("clientError", throws), ["BAD\r\n\r\n"]);

// The parser that stops is the connection's, whatever `req.socket` says now.
{
  let other: any;
  const swapped = http.createServer((req, res) => {
    if (req.url === "/other") return void (other = { req, res });
    Object.defineProperty(req, "socket", { value: other.req.socket });
    req.on("data", (chunk) => {
      throw new Error("on " + chunk);
    });
  });
  swapped.on("clientError", (error: any) => console.log("clientError", error.code));
  await new Promise<void>((done) => swapped.listen(0, done));
  const wait = () => new Promise((done) => setTimeout(done, 80));
  const clients = [0, 1].map(() => net.connect((swapped.address() as any).port, "127.0.0.1"));
  let got = "";
  clients[0].on("data", (chunk) => (got += chunk));
  clients.forEach((client) => client.on("error", () => {}));
  for (const [client, chunk] of [[0, get("/other")], [1, post], [1, "abc"], [1, "def"]] as const) {
    clients[client].write(chunk);
    await wait();
  }
  other.res.end("other");
  await wait();
  clients[0].write(get("/other"));
  await wait();
  other.res.end("other again");
  await wait();
  console.log("swapped", got.match(/other( again)?$/gm));
  clients.forEach((client) => client.destroy());
  swapped.closeAllConnections();
  await new Promise((done) => swapped.close(done));
}

class Response extends http.ServerResponse {
  constructor(req: any, options: any) {
    super(req, options);
    throw new Error("in the constructor");
  }
}
await exchange("constructor", http.createServer({ ServerResponse: Response as any }, handler), [
  get("/ok"),
]);
for (const name of ["keepAliveTimeout", "maxRequestsPerSocket"]) {
  const limited = server();
  Object.defineProperty(limited, name, {
    get() {
      throw new Error("in " + name);
    },
  });
  await exchange(name, limited, [get("/ok"), get("/ok")]);
}

// The message never completes, so `requestTimeout` closes a silent peer.
const limits = { requestTimeout: 100, headersTimeout: 100, connectionsCheckingInterval: 20 };
await exchange("timeout", http.createServer(limits, handler), [get("/throw")]);
await exchange("timeout answered", http.createServer(limits, handler), [get("/answered")]);
await exchange("timeout started", http.createServer(limits, handler), [get("/started")]);
await exchange(
  "timeout constructor",
  http.createServer({ ...limits, ServerResponse: Response as any }, handler),
  [get("/ok")],
);
