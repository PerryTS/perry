// The request handler runs when the head of the request is in, not after its
// body, over http and https. The client is a raw socket that holds its body
// back: a refusal arrives before any body byte is sent, a slow body arrives as
// 'data' events one by one, and a large body that is read and dropped does not
// pile up in memory.
import http from "node:http";
import https from "node:https";
import net from "node:net";
import tls from "node:tls";
import { readFileSync } from "node:fs";

const cert = readFileSync("tests/parity/node-suite/tls/fixtures/localhost-cert.pem");
const key = readFileSync("tests/parity/node-suite/tls/fixtures/localhost-key.pem");
const MB = 1024 * 1024;

// Both ends note what they do here, so the order is visible.
let log: string[] = [];
let changed = () => {};
const note = (text: string) => { log.push(text); changed(); };
async function until(text: string) {
  const deadline = Date.now() + 15000;
  while (!log.includes(text)) {
    if (Date.now() > deadline) { note(`no "${text}"`); return; }
    await new Promise<void>((done) => { changed = done; setTimeout(done, 100); });
  }
}
const report = (name: string) => { console.log(name, JSON.stringify(log)); log = []; };

let dropped = 0;
function handler(req: http.IncomingMessage, res: http.ServerResponse) {
  note(`handler ${req.method}`);
  if (req.url === "/refuse") {
    res.writeHead(413, { connection: "close", "content-length": "0" });
    res.end();
  } else if (req.url === "/drop") {
    req.on("data", (part: Buffer) => { dropped += part.length; });
    req.on("end", () => res.end(`dropped ${dropped / MB} MB`));
  } else {
    req.on("data", (part: Buffer) => note(`data ${part}`));
    req.on("end", () => { note(`end ${req.complete}`); res.end("done"); });
  }
}

type Open = () => Promise<net.Socket>;
async function client(open: Open) {
  const socket = await open();
  let text = "";
  socket.on("data", (part) => {
    text += part;
    for (;;) {
      const end = text.indexOf("\r\n\r\n");
      if (end < 0) return;
      const head = text.slice(0, end);
      const length = Number(/content-length: *(\d+)/i.exec(head)?.[1] ?? 0);
      if (text.length < end + 4 + length) return;
      const connection = /^connection: *(.*)$/im.exec(head)?.[1];
      note(`answer ${head.slice(9, 12)}${connection === "close" ? " close" : ""}`);
      if (length > 10) note(text.slice(end + 4, end + 4 + length));
      text = text.slice(end + 4 + length);
    }
  });
  socket.on("error", () => {});
  socket.on("close", () => note("closed"));
  return socket;
}

async function run(name: string, server: http.Server, open: Open) {
  for (const [kind, header] of [["length", "Content-Length: 1000000"], ["chunked", "Transfer-Encoding: chunked"]]) {
    // Only the head is ever sent.
    const refused = await client(open);
    refused.write(`POST /refuse HTTP/1.1\r\nHost: x\r\n${header}\r\n\r\n`);
    await until("closed");
    report(`${name} refused, ${kind}:`);
    refused.destroy();
  }

  for (const kind of ["length", "chunked"]) {
    // Each part is sent when the one before it was received.
    const slow = await client(open);
    const chunked = kind === "chunked";
    slow.write(`POST /slow HTTP/1.1\r\nHost: x\r\n${chunked ? "Transfer-Encoding: chunked" : "Content-Length: 11"}\r\n\r\n`);
    await until("handler POST");
    for (const part of ["one", "two", "three"]) {
      note(`send ${part}`);
      slow.write(chunked ? `${part.length}\r\n${part}\r\n` : part);
      await until(`data ${part}`);
    }
    if (chunked) slow.write("0\r\n\r\n");
    await until("answer 200");
    slow.destroy();
    await until("closed");
    report(`${name} slow, ${kind}:`);
  }

  // The body waits for "100 Continue".
  const expects = "Host: x\r\nContent-Length: 3\r\nExpect: 100-continue\r\n\r\n";
  const patient = await client(open);
  patient.write(`POST /slow HTTP/1.1\r\n${expects}`);
  await until("answer 100");
  await until("handler POST");
  patient.write("abc");
  await until("answer 200");
  patient.destroy();
  await until("closed");
  // The two ends run in one process: whether the handler or the client is
  // first after the head is not told.
  log.sort();
  report(`${name} expect, continued:`);

  server.on("checkContinue", (req, res) => { note("checkContinue"); handler(req, res); });
  const turnedAway = await client(open);
  turnedAway.write(`POST /refuse HTTP/1.1\r\n${expects}`);
  await until("closed");
  report(`${name} expect, refused:`);
  turnedAway.destroy();

  // 400 MB, sent as fast as the server takes them. A server that kept them
  // would grow by at least that much; collected late, Node grows by up to 150 MB.
  const part = Buffer.alloc(MB, 0x61);
  const sender = await client(open);
  const before = process.memoryUsage().rss;
  let peak = before;
  dropped = 0;
  let wake = () => {};
  sender.on("drain", () => wake());
  sender.on("close", () => wake());
  sender.write(`POST /drop HTTP/1.1\r\nHost: x\r\nContent-Length: ${400 * MB}\r\n\r\n`);
  for (let i = 0; i < 400 && !sender.destroyed; i++) {
    if (!sender.write(part)) await new Promise<void>((done) => { wake = done; });
    peak = Math.max(peak, process.memoryUsage().rss);
  }
  await until("answer 200");
  await until("dropped 400 MB");
  sender.destroy();
  await until("closed");
  const grown = (peak - before) / MB;
  if (process.env.SHOW_MEMORY) console.error(name, "grew by", Math.round(grown), "MB");
  report(`${name} 400 MB, grew by less than 300 MB ${grown < 300}:`);
}

const listen = (server: net.Server) => new Promise<number>((done) =>
  server.listen(0, "127.0.0.1", () => done((server.address() as net.AddressInfo).port)));

const plain = http.createServer(handler);
const port = await listen(plain);
await run("http", plain, () => new Promise((done) => {
  const socket = net.connect(port, "127.0.0.1", () => done(socket));
}));
plain.close();

const secure = https.createServer({ cert, key }, handler);
const securePort = await listen(secure);
await run("https", secure, () => new Promise((done) => {
  const socket = tls.connect({ port: securePort, host: "127.0.0.1", rejectUnauthorized: false }, () => done(socket));
}));
secure.close();
