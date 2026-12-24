// #17792: any answer to a CONNECT is 'connect' with the socket, and the target
// is sent as the program wrote it.
import http from "node:http";
import net from "node:net";

const listen = (server: any) =>
  new Promise<number>((r) => server.listen(0, "127.0.0.1", () => r(server.address().port)));
const text = (socket: any) =>
  new Promise<string>((r) => {
    let all = "";
    socket.on("data", (d: any) => (all += d));
    socket.on("end", () => r(all));
    socket.on("close", () => r(all));
  });

// A proxy: it opens the connection the request names and joins the two.
const origin = net.createServer((s) => {
  s.on("data", (d) => s.end("origin got " + d));
});
const originPort = await listen(origin);
const proxy = http.createServer((req, res) => res.end("plain " + req.method));
proxy.on("connect", (req, socket, head) => {
  console.log("server connect", req.method, req.url === `127.0.0.1:${originPort}`, req.httpVersion,
    req.headers.host === `127.0.0.1:${proxyPort}`, req.headers["x-one"], Buffer.isBuffer(head), head.length,
    socket instanceof net.Socket);
  const [host, port] = req.url!.split(":");
  const up = net.connect(Number(port), host, () => {
    socket.write("HTTP/1.1 200 Connection Established\r\nX-Two: 2\r\n\r\n");
    up.write(head);
    up.pipe(socket);
    socket.pipe(up);
  });
});
const proxyPort = await listen(proxy);

await new Promise<void>((done) => {
  const req = http.request({
    host: "127.0.0.1", port: proxyPort, method: "CONNECT", path: `127.0.0.1:${originPort}`, headers: { "X-One": "1" },
  });
  console.log("request", req.method, req.path === `127.0.0.1:${originPort}`, req.getHeader("host") === `127.0.0.1:${proxyPort}`);
  req.on("response", () => console.log("response"));
  req.on("error", (e) => console.log("error", e.message));
  req.on("close", () => console.log("request close"));
  req.on("connect", async (res, socket, head) => {
    console.log("client connect", res.statusCode, res.statusMessage, res.headers["x-two"], Buffer.isBuffer(head), head.length,
      socket === req.socket, socket instanceof net.Socket, req.destroyed);
    socket.write("hello");
    console.log("tunnel", await text(socket));
    done();
  });
  req.end();
});
proxy.closeAllConnections();

// What a raw server answers, and what the client makes of it.
const answers: [string, string][] = [
  ["head", "HTTP/1.1 200 OK\r\n\r\nfirst bytes"],
  ["length", "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabcdef"],
  ["refused", "HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 4\r\nProxy-Authenticate: Basic\r\n\r\nnope"],
  ["chunked", "HTTP/1.1 403 No\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nnope\r\n0\r\n\r\n"],
  ["old", "HTTP/1.0 200 OK\r\n\r\n"],
  ["hangs up", ""],
  ["cut", "HTTP/1.1 200 O"],
];
for (const [name, answer] of answers) {
  let seen = "";
  const raw = net.createServer((s) => {
    s.on("error", () => {});
    s.once("data", (d) => { seen = String(d); s.end(answer); });
  });
  const port = await listen(raw);
  await new Promise<void>((done) => {
    const req = http.request({ host: "127.0.0.1", port, method: "CONNECT", path: "a.test:443", agent: name === "old" ? false : undefined });
    req.on("response", (res) => { console.log(name, "response", res.statusCode); res.resume(); });
    req.on("error", (e: any) => { console.log(name, "error", e instanceof Error, e.message, e.code); });
    req.on("close", () => { console.log(name, "close"); if (!hit) done(); });
    let hit = false;
    req.on("connect", async (res, socket, head) => {
      hit = true;
      console.log(name, "connect", res.statusCode, res.headers["content-length"], res.httpVersion, String(head), res.complete);
      console.log(name, "rest", await text(socket));
      done();
    });
    req.end();
  });
  if (name === "head" || name === "old") console.log(JSON.stringify(seen.replaceAll(String(port), "PORT")));
  raw.close();
}

// The request without a 'connect' listener.
{
  let closed = 0;
  const raw = net.createServer((s) => { s.on("error", () => {}); s.on("close", () => closed++); s.once("data", () => s.write("HTTP/1.1 200 OK\r\n\r\n")); });
  const port = await listen(raw);
  await new Promise<void>((done) => {
    const req = http.request({ host: "127.0.0.1", port, method: "CONNECT", path: "a.test:443" }, () => console.log("callback"));
    req.on("error", (e: any) => console.log("unheard error", e.message, e.code));
    req.on("close", () => { console.log("unheard close", req.destroyed); done(); });
    req.end();
  });
  await new Promise((r) => setTimeout(r, 50));
  console.log("server saw close", closed);
  raw.close();
}

// A path of another method is sent as written too.
{
  const server = http.createServer((req, res) => res.end(req.method + " " + req.url));
  const port = await listen(server);
  for (const [method, path] of [["OPTIONS", "*"], ["GET", "http://other.test/a"]]) {
    await new Promise<void>((done) => {
      const req = http.request({ host: "127.0.0.1", port, method, path }, (res) => { res.on("data", (d) => console.log(String(d), req.path)); res.on("end", done); });
      req.on("error", (e) => { console.log("error", e.message ?? e); done(); });
      req.end();
    });
  }
  server.close();
}
process.exit(0);
