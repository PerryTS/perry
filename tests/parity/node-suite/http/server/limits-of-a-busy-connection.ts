// Every time limit of a connection fires when it is due, whatever the
// connection did before: the limits move on with each request and each byte.
import http from "node:http";
import net from "node:net";

type Answer = (req: http.IncomingMessage, res: http.ServerResponse, server: http.Server) => void;
const wait = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));
const GET = "GET / HTTP/1.1\r\nHost: a\r\n\r\n";

class Client {
  got = "";
  closed = 0;
  socket: net.Socket;
  waiting: (() => void)[] = [];
  constructor(port: number) {
    this.socket = net.connect(port, "127.0.0.1");
    this.socket.on("data", (part) => { this.got += part.toString("latin1"); this.wake(); });
    this.socket.on("error", () => {});
    this.socket.on("close", () => { this.closed = performance.now(); this.wake(); });
  }
  wake() { for (const go of this.waiting.splice(0)) go(); }
  answers() { return this.got.split("HTTP/1.1 200").length - 1; }
  /** Until `count` whole answers of the body "ok" are here. */
  async until(count: number) {
    while (!this.closed && this.got.split("\r\n\r\nok").length - 1 < count) await new Promise<void>((go) => this.waiting.push(go));
  }
  async ask() { const count = this.answers() + 1; this.socket.write(GET); await this.until(count); }
}

/**
 * `drive` returns when the limit began and how long it is. It must not fire
 * before that, nor long after; the slack is for a busy machine.
 */
async function limit(name: string, options: Record<string, number>, answer: Answer, drive: (c: Client, server: http.Server) => Promise<[number, number]>): Promise<string> {
  const server = http.createServer({ connectionsCheckingInterval: 50 }, (req, res) => answer(req, res, server));
  Object.assign(server, { keepAliveTimeoutBuffer: 0 }, options);
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const client = new Client((server.address() as net.AddressInfo).port);
  const [from, ms] = await drive(client, server);
  const end = performance.now() + 5000;
  while (!client.closed && performance.now() < end) await wait(10);
  const after = client.closed - from;
  const when = !client.closed ? "never" : after < ms - 40 ? `early, ${Math.round(after)}` : after > ms + 2000 ? `late, ${Math.round(after)}` : "in time";
  client.socket.destroy();
  server.close();
  return `${name}: closed ${when}, answers ${client.answers()}, 408 ${client.got.includes("HTTP/1.1 408")}`;
}

const ok: Answer = (_req, res) => res.end("ok");
const now = () => performance.now();
const long = { keepAliveTimeout: 60_000 };

const lines = await Promise.all([
  limit("keep-alive after one answer", { keepAliveTimeout: 400 }, ok, async (c) => {
    await c.ask();
    return [now(), 400];
  }),
  limit("keep-alive after many answers", { keepAliveTimeout: 500 }, ok, async (c) => {
    for (let i = 0; i < 5; i++) { await c.ask(); await wait(200); }
    await c.ask();
    return [now(), 500];
  }),
  limit("keep-alive after pipelined requests", { keepAliveTimeout: 400 }, ok, async (c) => {
    await c.ask();
    c.socket.write(GET + GET + GET);
    await c.until(4);
    return [now(), 400];
  }),
  limit("keep-alive after a slow answer", { keepAliveTimeout: 300 }, (_req, res) => void setTimeout(() => res.end("ok"), 700), async (c) => {
    await c.ask();
    return [now(), 300];
  }),
  limit("keep-alive after a slow, streamed answer", { keepAliveTimeout: 300 }, (_req, res) => {
    res.setHeader("Content-Length", 6);
    res.write("....");
    setTimeout(() => res.end("ok"), 700);
  }, async (c) => {
    c.socket.write(GET);
    while (!c.got.endsWith("ok")) await wait(5);
    return [now(), 300];
  }),
  limit("a shorter keep-alive from the second answer", { keepAliveTimeout: 60_000 }, (req, res, server) => {
    if (req.headers.shorter) server.keepAliveTimeout = 300;
    res.end("ok");
  }, async (c) => {
    await c.ask();
    c.socket.write("GET / HTTP/1.1\r\nHost: a\r\nShorter: 1\r\n\r\n");
    await c.until(2);
    return [now(), 300];
  }),
  limit("a longer keep-alive from the second answer", { keepAliveTimeout: 300 }, (req, res, server) => {
    if (req.headers.longer) server.keepAliveTimeout = 900;
    res.end("ok");
  }, async (c) => {
    await c.ask();
    c.socket.write("GET / HTTP/1.1\r\nHost: a\r\nLonger: 1\r\n\r\n");
    await c.until(2);
    return [now(), 900];
  }),
  limit("headersTimeout of a new connection", { headersTimeout: 400, requestTimeout: 60_000 }, ok, async (c) => {
    const from = now();
    c.socket.write("GET / HTTP/1.1\r\nHost:");
    return [from, 400];
  }),
  limit("headersTimeout of a used connection, byte by byte", { ...long, headersTimeout: 500, requestTimeout: 60_000 }, ok, async (c) => {
    for (let i = 0; i < 3; i++) await c.ask();
    const from = now();
    for (const byte of "GET / H") { c.socket.write(byte); await wait(40); }
    return [from, 500];
  }),
  limit("requestTimeout of a body in small parts", { ...long, headersTimeout: 300, requestTimeout: 600 }, (req, res) => {
    req.resume().on("error", () => {}).on("end", () => res.end("ok"));
  }, async (c) => {
    const from = now();
    c.socket.write("POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 90\r\n\r\n");
    for (let i = 0; i < 7; i++) { c.socket.write("part"); await wait(60); }
    return [from, 600];
  }),
]);
// A program that sets a timeout of a socket gives every connection that check.
lines.push(...await Promise.all([
  limit("server.timeout, moved on by requests", { ...long, timeout: 500, keepAliveTimeout: 0 }, ok, async (c) => {
    for (let i = 0; i < 4; i++) { await c.ask(); await wait(250); }
    const from = now();
    await c.ask();
    return [from, 500];
  }),
  limit("server.timeout beside a shorter keep-alive", { timeout: 60_000, keepAliveTimeout: 300 }, ok, async (c) => {
    await c.ask();
    await c.ask();
    return [now(), 300];
  }),
  limit("socket.setTimeout while the answer waits", long, (req) => void req.socket.setTimeout(400), async (c) => {
    const from = now();
    c.socket.write(GET);
    return [from, 400];
  }),
  limit("socket.setTimeout of a later request", long, (req, res) => {
    if (req.headers.wait) req.socket.setTimeout(400);
    else res.end("ok");
  }, async (c) => {
    await c.ask();
    await c.ask();
    const from = now();
    c.socket.write("GET / HTTP/1.1\r\nHost: a\r\nWait: 1\r\n\r\n");
    return [from, 400];
  }),
  limit("socket.setTimeout(0) leaves the keep-alive", { timeout: 60_000, keepAliveTimeout: 400 }, (req, res) => {
    req.socket.setTimeout(200);
    req.socket.setTimeout(0);
    setTimeout(() => res.end("ok"), 500);
  }, async (c) => {
    await c.ask();
    return [now(), 400];
  }),
  limit("response.setTimeout", long, (_req, res) => void res.setTimeout(400), async (c) => {
    const from = now();
    c.socket.write(GET);
    return [from, 400];
  }),
]));
console.log(lines.join("\n"));
