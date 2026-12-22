// A server's connection limits are ordinary properties: node reads
// `keepAliveTimeout` and `maxRequestsPerSocket` as each request arrives, the
// idle close as each response finishes, and the receipt limits while a request
// is being received. Close times are bucketed.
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
  until?: number;
};

function run(row: Row): Promise<string> {
  return new Promise((resolve) => {
    let requests = 0;
    let failure = "";
    const server: any = http.createServer({ connectionsCheckingInterval: 50 }, (_req, res) => {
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
      setTimeout(() => {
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
  { name: "headersTimeout", assign: (s) => (s.headersTimeout = 800), send: "GET / HTTP/1.1\r\nHo" },
  { name: "requestTimeout", assign: (s) => (s.requestTimeout = 800), send: "GET / HTTP/1.1\r\nHo" },
  {
    name: "headersTimeout turned off while receiving",
    assign: (s) => { s.headersTimeout = 800; setTimeout(() => (s.headersTimeout = 0), 300); },
    send: "GET / HTTP/1.1\r\nHo",
  },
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
