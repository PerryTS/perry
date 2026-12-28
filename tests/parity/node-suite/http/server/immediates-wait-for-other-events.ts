// An immediate planned by a listener for an upgrade, a client error, an HTTP/2
// request or a client request's socket runs after the events that arrived
// together with it.
import http from "node:http";
import http2 from "node:http2";
import net from "node:net";

const log: string[] = [];

function note(event: string) {
  log.push(event);
  setImmediate(() => log.push("immediate"));
}

function busy(milliseconds: number) {
  const until = performance.now() + milliseconds;
  while (performance.now() < until);
}

const pause = (milliseconds: number) => new Promise<void>((done) => setTimeout(done, milliseconds));

function show(name: string) {
  const last = log.findLastIndex((x) => x !== "immediate");
  console.log(name, log.slice(0, last + 1).join(" "), "| immediates after:", log.length - last - 1);
  log.length = 0;
}

async function raw(port: number, text: string) {
  const sockets: net.Socket[] = [];
  for (let i = 0; i < 3; i++) {
    const socket = net.connect(port, "127.0.0.1");
    socket.on("error", () => {});
    await new Promise<void>((done) => socket.once("connect", () => done()));
    sockets.push(socket);
  }
  await pause(50);
  for (const socket of sockets) socket.write(text);
  busy(30);
  await pause(100);
  for (const socket of sockets) socket.destroy();
}

const server = http.createServer((_req, res) => res.end("ok"));
server.on("upgrade", (_req, socket) => {
  note("upgrade");
  socket.on("error", () => {});
});
server.on("clientError", (_error, socket) => {
  note("clientError");
  socket.destroy();
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
const port = (server.address() as net.AddressInfo).port;

await raw(port, "GET / HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: test\r\n\r\n");
show("upgrade:");
await raw(port, "NOT HTTP\r\n\r\n");
show("client error:");

const answers: Promise<void>[] = [];
for (let i = 0; i < 3; i++) {
  answers.push(new Promise((done) => {
    const req = http.get({ port, host: "127.0.0.1", agent: false }, (res) => {
      res.resume();
      res.on("end", () => done());
    });
    req.on("socket", () => note("socket"));
  }));
}
await Promise.all(answers);
show("client request:");
server.close();

const second = http2.createServer((_req, res) => {
  note("request");
  res.end("ok");
});
await new Promise<void>((done) => second.listen(0, "127.0.0.1", () => done()));
const session = http2.connect(`http://127.0.0.1:${(second.address() as net.AddressInfo).port}`);
await new Promise<void>((done) => session.once("remoteSettings", () => done()));
await pause(50);
const streams: Promise<void>[] = [];
for (let i = 0; i < 3; i++) {
  const stream = session.request({ ":path": `/${i}` });
  stream.resume();
  streams.push(new Promise((done) => stream.on("close", () => done())));
}
await Promise.all(streams);
await pause(20);
show("http2:");
session.close();
second.close();
