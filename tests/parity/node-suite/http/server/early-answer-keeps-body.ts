// A handler that answers before it reads its request: a reader attached in the
// same turn gets the body, however the answer was sent, and one attached after
// 'finish' dumped the request gets no part of it. The request behind it on the
// connection is answered too. Bodies come with the head, in pieces and late.
import http from "node:http";
import https from "node:https";
import net from "node:net";
import tls from "node:tls";
import { readFileSync } from "node:fs";
import { Writable } from "node:stream";

type Req = http.IncomingMessage;
type Res = http.ServerResponse;
let log: string[] = [];
let body = "";
const add = (chunk: Buffer) => { body += chunk; };
const ended = (name: string) => () => { log.push(`${name} ${JSON.stringify(body)}`); };
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));

const answers: Record<string, (res: Res) => void> = {
  "length, write, end"(res) { res.writeHead(200, { "Content-Length": 2 }); res.write("ok"); res.end(); },
  "setHeader, write, end"(res) { res.setHeader("Content-Length", 2); res.write("ok"); res.end(); },
  "length, end"(res) { res.writeHead(200, { "Content-Length": 2 }); res.end("ok"); },
  "length, flushHeaders, end"(res) { res.writeHead(200, { "Content-Length": 2 }); res.flushHeaders(); res.end("ok"); },
  "chunked"(res) { res.write("ok"); res.end(); },
  "implicit"(res) { res.end("ok"); },
  "no body"(res) { res.writeHead(204); res.end(); },
  "length, write, close"(res) { res.writeHead(200, { "Content-Length": 2, Connection: "close" }); res.write("ok"); res.end(); },
  "write, end later"(res) { res.writeHead(200, { "Content-Length": 2 }); res.write("ok"); setTimeout(() => res.end(), 60); },
};
const readers: Record<string, (req: Req) => void> = {
  data(req) { req.on("data", add); req.on("end", ended("end")); },
  readable(req) {
    req.on("readable", () => { for (let c; (c = req.read()) !== null;) add(c); });
    req.on("end", ended("end"));
  },
  async iterate(req) { for await (const chunk of req) add(chunk); ended("done")(); },
  pipe(req) { req.pipe(new Writable({ write(c, _, next) { add(c); next(); }, final(next) { ended("final")(); next(); } })); },
  microtask(req) { Promise.resolve().then(() => readers.data(req)); },
};
const bodies: Record<string, string[]> = {
  "with the head": ["Content-Length: 6\r\n\r\nabcdef"],
  "chunked with the head": ["Transfer-Encoding: chunked\r\n\r\n6\r\nabcdef\r\n0\r\n\r\n"],
  "in two pieces": ["Content-Length: 6\r\n\r\nabc", "def"],
  "chunked in two pieces": ["Transfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n", "3\r\ndef\r\n0\r\n\r\n"],
  "after the head": ["Content-Length: 6\r\n\r\n", "abcdef"],
};

let answer = "";
let reader = "";
function handler(req: Req, res: Res) {
  if (req.url === "/next") { res.end("next"); return; }
  answers[answer](res);
  readers[reader](req);
}

async function exchange(secure: boolean, port: number, parts: string[]) {
  log = [];
  body = "";
  const socket = secure
    ? tls.connect({ port, host: "127.0.0.1", rejectUnauthorized: false })
    : net.connect(port, "127.0.0.1");
  let text = "";
  socket.on("data", (part) => { text += part; });
  socket.on("error", () => {});
  await new Promise((done) => socket.once(secure ? "secureConnect" : "connect", done));
  const closes = answer.endsWith("close");
  const done = new Promise<void>((resolve) => {
    socket.on("close", () => resolve());
    socket.on("data", () => { if (text.endsWith("next")) resolve(); });
  });
  const next = closes ? "" : "GET /next HTTP/1.1\r\nHost: x\r\n\r\n";
  for (let i = 0; i < parts.length; i++) {
    if (i > 0) await wait(20);
    const head = i === 0 ? "POST / HTTP/1.1\r\nHost: x\r\n" : "";
    socket.write(head + parts[i] + (i === parts.length - 1 ? next : ""));
  }
  await done;
  await wait(1);
  socket.destroy();
  const status = [...text.matchAll(/HTTP\/1\.1 (\d+)/g)].map((m) => m[1]).join(" ");
  return `${status}: ${log.join(", ")}`;
}

for (const secure of [false, true]) {
  const files = "tests/parity/node-suite/tls/fixtures/localhost-";
  const server = secure
    ? https.createServer({ cert: readFileSync(`${files}cert.pem`), key: readFileSync(`${files}key.pem`) }, handler)
    : http.createServer(handler);
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  const { port } = server.address() as net.AddressInfo;
  for (const kind of Object.keys(bodies)) {
    for (answer of secure ? ["length, write, end", "length, end"] : Object.keys(answers)) {
      // A close ends the connection before the rest of the body is in.
      if (answer.endsWith("close") && bodies[kind].length > 1) continue;
      for (reader of secure ? ["data", "iterate"] : Object.keys(readers)) {
        const result = await exchange(secure, port, bodies[kind]);
        console.log(secure ? "https" : "http", kind, "|", answer, "|", reader, "|", result);
      }
    }
  }
  await new Promise<void>((done) => { server.close(() => done()); });
}

// 'finish' and the callback of end() come after the handler, also when the
// answer was sent whole before end().
const late = http.createServer((_req, res) => {
  const order: string[] = [];
  res.writeHead(200, { "Content-Length": 2 });
  res.write("ok");
  setImmediate(() => {
    res.end(() => order.push("callback"));
    order.push("ended");
    res.on("finish", () => order.push("finish"));
    process.nextTick(() => order.push("tick"));
    setImmediate(() => { console.log("order", order.join(", ")); late.close(); });
  });
});
late.listen(0, "127.0.0.1", () => {
  http.get({ port: (late.address() as net.AddressInfo).port, host: "127.0.0.1", agent: false }, (res) => { res.resume(); });
});
