// The keep-alive limit also closes a connection whose request was answered
// while its body was still arriving, once the client sends no more of it.
import http from "node:http";
import net from "node:net";
import { Readable } from "node:stream";

const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const readers: Record<string, (req: http.IncomingMessage) => Promise<void>> = {
  unread: async () => {},
  loop: async (req) => { for await (const _ of req) break; },
  web: async (req) => {
    const reader = Readable.toWeb(req).getReader();
    await reader.read();
    await reader.cancel();
  },
};

async function run(name: string, keepAliveTimeout: number, client: (socket: net.Socket) => Promise<void>, timeout = 0) {
  const server = http.createServer({ keepAliveTimeout, requestTimeout: 60000 }, async (req, res) => {
    req.on("error", () => {});
    if (timeout > 0) req.setTimeout(timeout, () => console.log("timeout of the request", timeout));
    if (req.method === "POST") await readers[name](req);
    res.end(req.method);
  });
  (server as any).keepAliveTimeoutBuffer = 0;
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  let answer = "";
  let closed = false;
  const socket = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
  socket.on("data", (chunk) => (answer += chunk.toString("latin1")));
  socket.on("error", () => {});
  socket.on("close", () => (closed = true));
  socket.write("POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 1000\r\n\r\nabc");
  await client(socket);
  console.log(name, keepAliveTimeout, answer.split("HTTP/1.1 200").length - 1, "answers, closed", closed);
  socket.destroy();
  server.close();
  server.closeAllConnections();
}

for (const name of Object.keys(readers)) {
  await run(name, 300, () => wait(1500));
  await run(name, 0, () => wait(700));
}
// A body that still arrives keeps the connection, and the next request is served.
await run("unread", 600, async (socket) => {
  for (let i = 0; i < 9; i++) {
    await wait(150);
    socket.write("x".repeat(100));
  }
  socket.write("x".repeat(97) + "GET / HTTP/1.1\r\nHost: x\r\n\r\n");
  await wait(200);
});
// So does what is no data: the size line of a chunk, its extension, a trailer.
const pieces = {
  size: ["0", "0", "0", "3", "\r\nhey\r\n0\r\n\r\n"],
  extension: ["3;", "a", "b", "c", "\r\nhey\r\n0\r\n\r\n"],
  trailer: ["0\r\n", "X", "-A:", " b", "\r\n\r\n"],
};
for (const [name, parts] of Object.entries(pieces)) {
  const server = http.createServer({ keepAliveTimeout: 600 }, (req, res) => res.end(req.url));
  (server as any).keepAliveTimeoutBuffer = 0;
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  let answer = "";
  const socket = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
  socket.on("data", (chunk) => (answer += chunk.toString("latin1")));
  socket.on("error", () => {});
  socket.write("POST /a HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nhi\r\n");
  for (const part of parts) {
    await wait(250);
    socket.write(part);
  }
  socket.write("GET /b HTTP/1.1\r\nHost: x\r\n\r\n");
  await wait(200);
  console.log("pieces", name, answer.split("HTTP/1.1 200").length - 1, "answers");
  socket.destroy();
  server.close();
  server.closeAllConnections();
}
// The limit is a timeout of the socket, which hears it.
for (const method of ["POST", "GET"]) {
  for (const own of [true, false]) {
    let heard = 0;
    const server = http.createServer({ keepAliveTimeout: 400 }, (req, res) => {
      if (own) req.socket.setTimeout(200, () => heard++);
      else req.socket.on("timeout", () => heard++);
      res.end();
    });
    (server as any).keepAliveTimeoutBuffer = 0;
    if (!own) server.timeout = 200;
    await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
    let closed = false;
    const socket = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
    socket.resume();
    socket.on("error", () => {});
    socket.on("close", () => (closed = true));
    socket.write(`${method} / HTTP/1.1\r\nHost: x\r\n${method === "POST" ? "Content-Length: 9\r\n\r\nabc" : "\r\n"}`);
    await wait(900);
    console.log(method, own ? "setTimeout" : "server.timeout", "heard", heard, "closed", closed);
    socket.destroy();
    server.close();
    server.closeAllConnections();
  }
}
// The rest of the body and the next request in one packet, on a quiet server.
for (const name of Object.keys(readers)) {
  await run(name, 300, async (socket) => {
    await wait(100);
    socket.write("x".repeat(997) + "GET / HTTP/1.1\r\nHost: x\r\n\r\n");
    await wait(900);
  });
}
// More of an answered body than a connection holds, and behind it more
// requests than it holds while it answers: all of it is read, also by a handler that reads on.
for (const name of ["unread", "read after the answer"]) {
  const server = http.createServer({ keepAliveTimeout: 1000 }, async (req, res) => {
    let read = 0;
    if (req.method === "POST" && name !== "unread") req.on("data", (chunk) => (read += chunk.length)).on("end", () => console.log("read", read));
    res.end(req.method);
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  let answer = "";
  const socket = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
  socket.on("data", (chunk) => (answer += chunk.toString("latin1")));
  socket.on("error", () => {});
  const answers = () => answer.split("HTTP/1.1 200").length - 1;
  const until = async (count: number) => {
    for (let i = 0; i < 400 && answers() < count; i++) await wait(10);
  };
  socket.write("POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 1000003\r\n\r\nabc");
  await until(1);
  const early = answers();
  socket.write("x".repeat(1000000) + `GET / HTTP/1.1\r\nHost: x\r\nA: ${"a".repeat(8000)}\r\n\r\n`.repeat(40));
  await until(41);
  console.log("large", name, early, answers());
  socket.destroy();
  server.close();
  server.closeAllConnections();
}
// An answered request still hears the timeout of its socket, which the
// keep-alive limit replaced. A listener keeps the connection.
for (const [keepAliveTimeout, timeout] of [[300, 900], [300, 150], [5000, 300], [0, 300]]) {
  await run("unread", keepAliveTimeout, () => wait(1500), timeout);
}
// The client sends again: the timeout starts again.
await run("unread", 300, async (socket) => {
  await wait(600);
  socket.write("x".repeat(100));
  await wait(600);
}, 900);
// Without an answer: the request hears it while its body arrives, and only then.
for (const method of ["GET", "POST"]) {
  const heard: string[] = [];
  const server = http.createServer((req) => {
    req.on("error", () => {});
    req.on("timeout", (...args) => heard.push(`listener ${args.length} ${args[0] === req.socket}`));
    heard.push(String(req.setTimeout(100, () => heard.push("callback")) === req), String(req.listenerCount("timeout")));
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  let closed = false;
  const socket = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
  socket.on("error", () => {});
  socket.on("close", () => (closed = true));
  socket.write(`${method} / HTTP/1.1\r\nHost: x\r\n${method === "POST" ? "Content-Length: 9\r\n\r\nabc" : "\r\n"}`);
  await wait(500);
  console.log(method, heard.join(), "closed", closed);
  socket.destroy();
  server.close();
  server.closeAllConnections();
}
// The limit counts from 'finish': a client that takes the answer slowly is not idle.
for (const body of ["abc", "abcdef"]) {
  const events: string[] = [];
  const server = http.createServer({ keepAliveTimeout: 300, requestTimeout: 0 }, (req, res) => {
    req.on("error", () => {});
    res.on("finish", () => events.push("finish"));
    res.end(Buffer.alloc(30_000_000, 97));
  });
  (server as any).keepAliveTimeoutBuffer = 0;
  server.on("timeout", (socket) => {
    events.push("timeout");
    socket.destroy();
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const socket = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
  socket.on("error", () => {});
  let size = 0;
  socket.on("data", (chunk) => (size += chunk.length)).pause();
  socket.write(`POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 6\r\n\r\n${body}`);
  setTimeout(() => socket.resume(), 1000);
  await new Promise<void>((done) => socket.on("close", () => done()));
  console.log("slow reader", body, events.join(), "all of the answer", size > 30_000_000);
  server.close();
}
