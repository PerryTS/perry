// A server's connection limits are ordinary properties: node reads
// `keepAliveTimeout` and `maxRequestsPerSocket` as each request arrives, the
// idle close as each response finishes, and the receipt limits while a request
// is being received, every `connectionsCheckingInterval`. Close times are
// bucketed.
import http from "node:http";
import net from "node:net";

const REQUEST = "GET / HTTP/1.1\r\nHost: x\r\n\r\n";
type Row = {
  name: string;
  assign?: (server: any) => void;
  onRequest?: (server: any, n: number) => void;
  sendAt?: number[];
  ignoreClose?: boolean;
  send?: string;
  /** Repeated every 20 ms after the first send. */
  trickle?: string;
  options?: object;
  until?: number;
};

function run(row: Row): Promise<string> {
  return new Promise((resolve) => {
    let requests = 0;
    let failure = "";
    const server: any = http.createServer({ connectionsCheckingInterval: 50, ...row.options }, (_req, res) => {
      row.onRequest?.(server, ++requests);
      res.end("z");
    });
    row.assign?.(server);
    server.on("clientError", (error: any, socket: any) => {
      failure = error.code;
      socket.destroy();
    });
    server.listen(0, "127.0.0.1", () => {
      let received = "";
      let closedAt = 0;
      const start = Date.now();
      const socket = net.connect(server.address().port, "127.0.0.1");
      socket.on("data", (d) => (received += d));
      socket.on("error", () => {});
      socket.on("close", () => (closedAt = Date.now() - start));
      for (const at of row.sendAt ?? [0]) setTimeout(() => socket.write(row.send ?? REQUEST), at);
      const trickle = row.trickle && setInterval(() => socket.write(row.trickle!), 20);
      setTimeout(() => {
        clearInterval(trickle as any);
        const headers = [...received.matchAll(/^(?:connection|keep-alive):.*$/gim)].map((m) => m[0].trim());
        const closed = row.ignoreClose ? "-" : closedAt === 0 ? "open" : closedAt < 500 ? "at once" : "later";
        socket.destroy();
        server.closeAllConnections();
        server.close(() => resolve(`${row.name}: ${headers.join(" | ")} [${closed}] ${failure}`.trim()));
      }, row.until ?? 2200);
    });
  });
}

const short = (server: any) => {
  server.keepAliveTimeout = 1000;
  server.keepAliveTimeoutBuffer = 0;
};
const PARTIAL = "GET / HTTP/1.1\r\nHo";
const soon = (assign: () => void) => setTimeout(assign, 100);
const rows: Row[] = [
  { name: "before listen", assign: short },
  { name: "in the handler", onRequest: short, sendAt: [0, 400] },
  { name: "enabled in the handler", assign: (s) => (s.keepAliveTimeout = 0), onRequest: short },
  { name: "disabled in the handler", assign: short, onRequest: (s) => (s.keepAliveTimeout = 0) },
  { name: "fraction", assign: (s) => { s.keepAliveTimeout = 0.5; s.keepAliveTimeoutBuffer = 0; } },
  { name: "string", assign: (s) => { s.keepAliveTimeout = "1000"; s.keepAliveTimeoutBuffer = 0; } },
  { name: "undefined", assign: (s) => (s.keepAliveTimeout = undefined) },
  { name: "NaN", assign: (s) => (s.keepAliveTimeout = NaN) },
  { name: "negative buffer", assign: (s) => { s.keepAliveTimeout = 200; s.keepAliveTimeoutBuffer = -5; } },
  {
    name: "accessor",
    assign: (s) => {
      Object.defineProperty(s, "keepAliveTimeout", { get: () => 1000 });
      s.keepAliveTimeoutBuffer = 0;
    },
  },
  // At the limit node announces `Connection: close` and leaves the close to
  // the client; Perry closes the connection itself.
  { name: "limit of 1", assign: (s) => (s.maxRequestsPerSocket = 1), ignoreClose: true },
  { name: "limit of 2", assign: (s) => (s.maxRequestsPerSocket = 2), sendAt: [0, 200], ignoreClose: true },
  { name: "limit set in the handler", onRequest: (s) => (s.maxRequestsPerSocket = 2), sendAt: [0, 200, 400], ignoreClose: true },
  { name: "headersTimeout", assign: (s) => (s.headersTimeout = 800), send: PARTIAL },
  { name: "requestTimeout", assign: (s) => (s.requestTimeout = 800), send: PARTIAL },
  {
    name: "headersTimeout turned off while receiving",
    assign: (s) => { s.headersTimeout = 800; setTimeout(() => (s.headersTimeout = 0), 300); },
    send: PARTIAL,
  },
  // A request that is already stalled gets the limit at the next check.
  { name: "shorter headersTimeout", assign: (s) => soon(() => (s.headersTimeout = 250)), send: PARTIAL },
  { name: "shorter requestTimeout", assign: (s) => soon(() => (s.requestTimeout = 250)), send: PARTIAL },
  { name: "shorter while bytes arrive", assign: (s) => soon(() => (s.headersTimeout = 250)), send: PARTIAL, trickle: "s" },
  {
    name: "limit where there was none",
    assign: (s) => { s.headersTimeout = s.requestTimeout = 0; soon(() => (s.headersTimeout = 250)); },
    send: PARTIAL,
  },
  {
    name: "interval read when listening",
    options: { connectionsCheckingInterval: 1000 },
    assign: (s) => soon(() => { s.connectionsCheckingInterval = 50; s.headersTimeout = 250; }),
    send: PARTIAL,
  },
  { name: "interval of 0", options: { connectionsCheckingInterval: 0 }, assign: (s) => soon(() => (s.headersTimeout = 250)), send: PARTIAL },
  // The header advertises ToInt32 of the limit.
  ...[1.5, 0.5, 2 ** 31, 2 ** 32 + 3, 1e20, 4e21].map((limit) => ({
    name: `limit of ${limit}`,
    assign: (s: any) => (s.maxRequestsPerSocket = limit),
    ignoreClose: true,
  })),
];
for (const line of await Promise.all(rows.map(run))) console.log(line);

// A throwing accessor is an uncaught exception, and the server keeps serving.
process.on("uncaughtException", (error) => console.log("uncaught", error.message));
const server: any = http.createServer((_req, res) => res.end("z"));
let reads = 0;
Object.defineProperty(server, "keepAliveTimeout", {
  get() {
    // The first read is at the request's arrival, the second at its finish.
    if (++reads === 2) throw new Error("boom");
    return 5000;
  },
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const get = () =>
  new Promise((resolve) => {
    const agent = new http.Agent({ keepAlive: true });
    http.get({ agent, host: "127.0.0.1", port: server.address().port }, (res) => {
      res.resume();
      res.on("end", () => setTimeout(() => { agent.destroy(); resolve(res.statusCode); }, 100));
    });
  });
console.log("first", await get());
console.log("second", await get());
server.closeAllConnections();
server.close();

// A receipt limit whose getter throws once still ends the request.
const throwing: any = http.createServer({ connectionsCheckingInterval: 50 });
throwing.requestTimeout = 0;
let failing = 0;
Object.defineProperty(throwing, "headersTimeout", {
  get() {
    if (failing === 1) {
      failing = 2;
      throw new Error("limit");
    }
    return 500;
  },
});
await new Promise<void>((resolve) => throwing.listen(0, "127.0.0.1", resolve));
const verdict = new Promise((resolve) => {
  throwing.on("clientError", (error: any, socket: any) => {
    socket.destroy();
    resolve(error.code);
  });
  setTimeout(resolve, 2000, "never");
});
const stalled = net.connect(throwing.address().port, "127.0.0.1", () => stalled.write(PARTIAL));
stalled.on("error", () => {});
setTimeout(() => (failing = 1), 200);
console.log("throwing limit", await verdict);
stalled.destroy();
throwing.close();

// One request sees one value of an accessor that changes on every read.
let values = 0;
const changing: any = http.createServer((_req, res: any) => {
  console.log("response keeps", res._maxRequestsPerSocket);
  res.end("z");
});
Object.defineProperty(changing, "maxRequestsPerSocket", { get: () => ++values * 10 });
await new Promise<void>((resolve) => changing.listen(0, "127.0.0.1", resolve));
await new Promise<void>((resolve) => {
  const agent = new http.Agent({ keepAlive: true });
  http.get({ agent, port: changing.address().port }, (res) => {
    console.log("header says", res.headers["keep-alive"]);
    res.resume();
    res.on("end", () => { agent.destroy(); resolve(); });
  });
});
changing.closeAllConnections();
changing.close();
