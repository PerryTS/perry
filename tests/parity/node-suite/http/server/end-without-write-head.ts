// `end(body)` without `writeHead`: the exact bytes of a plain answer and the
// fields the response has afterwards. Then answers in which a program changed
// something that has a say in the head: what it did must arrive.
import * as http from "node:http";
import * as net from "node:net";

type Answer = (res: http.ServerResponse) => void;
const plain: Record<string, Answer> = {
  text: (res) => res.end("hello"),
  "text of several bytes": (res) => res.end("h\u00e9llo"),
  buffer: (res) => res.end(Buffer.from("hello")),
  empty: (res) => res.end(""),
  nothing: (res) => res.end(),
  callback: (res) => res.end(() => {}),
  long: (res) => res.end("x".repeat(70_000)),
  "status 404": (res) => { res.statusCode = 404; res.end("no"); },
  "status 299": (res) => { res.statusCode = 299; res.end("odd"); },
  strict: (res) => { res.strictContentLength = true; res.end("ok"); },
};
const changed: Record<string, Answer> = {
  "status 204": (res) => { res.statusCode = 204; res.end(); },
  "status 304": (res) => { res.statusCode = 304; res.end("x"); },
  message: (res) => { res.statusMessage = "Fine"; res.end("ok"); },
  "no date": (res) => { res.sendDate = false; res.end("ok"); },
  header: (res) => { res.setHeader("X-A", "1"); res.end("ok"); },
  "header set and removed": (res) => { res.setHeader("X-A", "1"); res.removeHeader("X-A"); res.end("ok"); },
  "written before": (res) => { res.write("a"); res.end("b"); },
  "own writeHead": (res) => {
    res.writeHead = replaced("Vary");
    res.end("ok");
  },
  "changed by a listener": (res) => {
    res.on("finish", () => {});
    res.end("ok");
    res.statusCode = 500;
  },
};
const real = http.ServerResponse.prototype.writeHead as (...a: unknown[]) => http.ServerResponse;
function replaced(name: string): typeof http.ServerResponse.prototype.writeHead {
  return function (this: http.ServerResponse, ...args: unknown[]) {
    this.setHeader(name, "yes");
    return real.apply(this, args);
  } as typeof http.ServerResponse.prototype.writeHead;
}

let current: Answer = () => {};
let last: http.ServerResponse;
const server = http.createServer((_req, res) => { last = res; current(res); });

function ask(port: number, request: string): Promise<string> {
  return new Promise((done) => {
    const socket = net.connect(port, "127.0.0.1", () => socket.end(request));
    let all = "";
    socket.on("data", (d) => { all += d.toString("latin1"); });
    socket.on("close", () => done(all));
    socket.on("error", () => {});
  });
}
const undated = (text: string): string => text.replace(/Date: [^\r]*GMT/g, "Date: D");

/** What does not depend on the order of the fields or on the framing. */
function gist(all: string): string {
  const end = all.indexOf("\r\n\r\n");
  const [status, ...fields] = undated(all.slice(0, end)).split("\r\n");
  const chunked = fields.includes("Transfer-Encoding: chunked");
  const body = all.slice(end + 4);
  const text = chunked ? body.split("\r\n").filter((_, i) => i % 2 === 1).join("") : body;
  return JSON.stringify([status, fields.filter((f) => !/^(Content-Length|Transfer-Encoding)/.test(f)).sort(), text]);
}

async function main(): Promise<void> {
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  const port = (server.address() as net.AddressInfo).port;
  const get = "GET / HTTP/1.1\r\nHost: x\r\n\r\n";
  const exact = async (name: string, request = get): Promise<void> => {
    const all = undated(await ask(port, request));
    const r = last as http.ServerResponse & { _header: string; _contentLength: number };
    const head = all.slice(0, all.indexOf("\r\n\r\n") + 4);
    console.log(name, JSON.stringify(all.length > 600 ? `${head} ${all.length}` : all));
    console.log("  ", r.statusCode, r.statusMessage, r.headersSent, r.writableEnded, r.writableFinished, r._contentLength, undated(r._header) === head);
  };
  for (const [name, answer] of Object.entries(plain)) {
    current = answer;
    await exact(name);
  }
  current = plain.text;
  await exact("two at once", get + get);
  for (const [name, answer] of Object.entries(changed)) {
    current = answer;
    console.log(name, gist(await ask(port, get)));
  }
  current = plain.text;
  console.log("HEAD", gist(await ask(port, "HEAD / HTTP/1.1\r\nHost: x\r\n\r\n")));
  console.log("HTTP/1.0", gist(await ask(port, "GET / HTTP/1.0\r\n\r\n")));
  console.log("asked to close", gist(await ask(port, "GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")));

  // Changes of the prototype are seen by every later answer.
  const proto = http.ServerResponse.prototype;
  proto.writeHead = replaced("X-Seen");
  console.log("prototype's writeHead", gist(await ask(port, get)));
  proto.writeHead = real as typeof proto.writeHead;
  console.log("as before", gist(await ask(port, get)));
  proto.statusCode = 201;
  console.log("prototype's status", gist(await ask(port, get)));
  proto.statusCode = 200;
  server.keepAliveTimeout = 0;
  console.log("no keep-alive limit", gist(await ask(port, get)));
  await new Promise<void>((done) => server.close(() => done()));
}
await main();
