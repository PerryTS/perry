// A request whose body stops short after its handler ran: the server reports `clientError`, then
// the request is aborted. Without a listener the client gets 400, unless a response head is out.
import { createServer } from "node:http";
import { connect } from "node:net";

const CUT = "POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 1000\r\n\r\nab";
const CHUNKED = "POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n";

async function run(name: string, listen: boolean, head: boolean, first: string, bad?: string) {
  const events: string[] = [];
  let started = () => {};
  let finished = () => {};
  const received = new Promise<void>((r) => { started = r; });
  const requestClosed = new Promise<void>((r) => { finished = r; });
  const server = createServer((req, res) => {
    req.on("aborted", () => events.push("aborted"));
    req.on("error", (e: NodeJS.ErrnoException) => events.push(`error ${e.code}`));
    if (head) {
      res.writeHead(200, { "content-length": "10" });
      res.write("part");
    }
    req.on("data", () => started());
    req.on("close", () => finished());
  });
  if (listen) {
    server.on("clientError", (e: NodeJS.ErrnoException, socket) => {
      events.push(`clientError ${e.code}`);
      socket.destroy();
    });
  }
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
  const socket = connect((server.address() as { port: number }).port, "127.0.0.1");
  let text = "";
  socket.on("error", () => {});
  socket.on("data", (d) => { text += d; });
  const closed = new Promise<void>((r) => socket.on("close", () => r()));
  socket.write(first);
  await received;
  if (bad === undefined) socket.end();
  else socket.write(bad);
  await Promise.all([closed, requestClosed]);
  await new Promise<void>((r) => server.close(() => r()));
  const statuses = text.match(/HTTP\/1\.1 \d+/g) ?? [];
  console.log(`${name}: ${events.join(", ")}; client ${statuses.join(" ") || "nothing"}`);
}

await run("cut, listener", true, false, CUT);
await run("cut, no listener", false, false, CUT);
await run("cut after the head", false, true, CUT);
await run("bad chunk, listener", true, false, CHUNKED, "zz\r\n");
await run("bad chunk, no listener", false, false, CHUNKED, "zz\r\n");
await run("bad chunk after the head", false, true, CHUNKED, "zz\r\n");
