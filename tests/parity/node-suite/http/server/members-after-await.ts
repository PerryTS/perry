// The members node:net and node:http install on `http.Server.prototype` and
// its parent `net.Server.prototype` are present on a server whose bindings
// also hold `undefined` before they are assigned (top-level await hoists
// them): `address()`, `close()` and the rest are not absent reads.
import http from "node:http";

const server = http.createServer((_req, res) => {
  res.end("x");
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", () => resolve()));

const addr = server.address();
console.log("address:", typeof addr, addr !== null, !!addr, Boolean(addr));
const port = typeof addr === "object" && addr ? addr.port : 0;
const port2 = addr && typeof addr === "object" ? addr.port : 0;
const port3 = (addr as { port: number }).port;
console.log("port:", port > 0, port2 > 0, port3 > 0);
if (addr) console.log("if address: taken");
else console.log("if address: skipped");

const listening = server.listening;
console.log("listening:", typeof listening, listening);

const connections = server.getConnections;
const closeAll = server.closeAllConnections;
const closeIdle = server.closeIdleConnections;
const setTimeoutMember = server.setTimeout;
const ref = server.ref;
const unref = server.unref;
console.log(
  "members:",
  !!connections,
  !!closeAll,
  !!closeIdle,
  !!setTimeoutMember,
  !!ref,
  !!unref,
);

const closed = server.close();
console.log("close:", !!closed, closed === server);
