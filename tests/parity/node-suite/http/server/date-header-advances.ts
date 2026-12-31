// The Date header is the time of each answer, on every path that writes a head.
import http from "node:http";
import net from "node:net";

const paths: Record<string, (res: http.ServerResponse) => void> = {
  "/end": (res) => void res.end("ok"),
  "/head": (res) => void res.writeHead(200, { "Content-Length": 2 }).end("ok"),
  "/stream": (res) => { res.write("o"); res.end("k"); },
  "/own": (res) => { res.setHeader("Date", "mine"); res.end("ok"); },
  "/none": (res) => { res.sendDate = false; res.end("ok"); },
};
const server = http.createServer((req, res) => paths[req.url!](res));
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const socket = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
let got = "";
let wake = () => {};
socket.on("data", (part) => { got += part.toString("latin1"); wake(); });

/** The Date line of one answer on the one connection, and whether it is now. Node keeps the text
 * until a timer runs at the next second, so it may be one second behind. */
async function ask(path: string) {
  got = "";
  const before = Math.floor(Date.now() / 1000);
  socket.write(`GET ${path} HTTP/1.1\r\nHost: a\r\n\r\n`);
  while (!/\r\n\r\n(ok|[^]*\r\n0\r\n\r\n)$/.test(got)) await new Promise<void>((go) => (wake = go));
  const line = /^date: (.*)$/im.exec(got)?.[1];
  const at = Date.parse(line ?? "") / 1000;
  const valid = line === new Date(at * 1000 || 0).toUTCString();
  return { line, at, now: valid && at >= before - 1 && at <= Math.floor(Date.now() / 1000) };
}

const first: Record<string, number> = {};
for (const path of ["/end", "/head", "/stream"]) {
  const { at, now } = await ask(path);
  first[path] = at;
  console.log(path, now);
}
for (const path of ["/own", "/none"]) console.log(path, (await ask(path)).line);
// Two seconds, so that a Date one second behind has moved as well.
await new Promise((done) => setTimeout(done, 2100));
for (const path of ["/end", "/head", "/stream"]) {
  const { at, now } = await ask(path);
  console.log(path, now, at > first[path]);
}
socket.destroy();
server.close();
