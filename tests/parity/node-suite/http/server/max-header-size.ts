import http from "node:http";
import net from "node:net";

// A request may count fewer than `maxHeaderSize` bytes: the target and every
// field's name and value, not the method, the version or the separators.
const HOST = "Host".length + "x".length;
const url = (length: number) => `GET /${"a".repeat(length - 1)} HTTP/1.1\r\nHost: x\r\n\r\n`;
const field = (length: number) => `GET / HTTP/1.1\r\nHost: x\r\nX-A: ${"b".repeat(length)}\r\n\r\n`;
const fields = (last: number) => {
  const lines = Array.from({ length: 50 }, (_, i) => `X-${10 + i}: ${"c".repeat(296)}\r\n`);
  return `GET / HTTP/1.1\r\nHost: x\r\n${lines.join("")}X-A: ${"d".repeat(last)}\r\n\r\n`;
};

function ask(port: number, parts: string[]): Promise<string> {
  return new Promise((done) => {
    let got = "";
    const socket = net.connect(port, "127.0.0.1", async () => {
      for (const part of parts) {
        socket.write(part);
        await new Promise((next) => setTimeout(next, 20));
      }
    });
    const finish = () => {
      clearTimeout(timer);
      socket.destroy();
      done(got.replace(/(Date|Content-Length): .*\r\n/g, ""));
    };
    const timer = setTimeout(finish, 5000);
    socket.on("data", (chunk) => {
      got += chunk;
      if (got.endsWith("end") || got.includes(" 431 ")) finish();
    });
    socket.on("error", () => {});
    socket.on("close", finish);
  });
}

async function run(label: string, options: any, requests: Record<string, string | string[]>, assigned?: number) {
  const server = http.createServer(options, (req, res) => {
    res.end(`${req.url!.length} ${Object.values(req.headers).join("").length} end`);
  });
  if (assigned !== undefined) (server as any).maxHeaderSize = assigned;
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const { port } = server.address() as net.AddressInfo;
  for (const [name, request] of Object.entries(requests)) {
    console.log(label, name, JSON.stringify(await ask(port, [request].flat())));
  }
  server.close();
  server.closeAllConnections();
}

console.log("default", http.maxHeaderSize);
// The blanks behind a value count, unless there is nothing else in it.
const padded = (length: number, blank: string) =>
  `GET / HTTP/1.1\r\nHost: x\r\nX-A: b${blank.repeat(length - 1)}\r\nX: ${blank.repeat(9)}\r\n\r\n`;
const limits = (max: number) => ({
  "longest url": url(max - 1 - HOST),
  "url too long": url(max - HOST),
  "longest field": field(max - 1 - HOST - 1 - 3),
  "field too long": field(max - HOST - 1 - 3),
});
const all = 1 + HOST + 50 * 300 + 3;
await run("default", {}, {
  "url of 8300": url(8300),
  "url of 15000 in two parts": [url(15000).slice(0, 9000), url(15000).slice(9000)],
  ...limits(16384),
  "most fields": fields(16383 - all),
  "fields too long": fields(16384 - all),
  "unfinished url": `GET /${"a".repeat(20000)}`,
});
await run("small", { maxHeaderSize: 1000 }, {
  ...limits(1000),
  "longest padded field": padded(1000 - 1 - HOST - 1 - 3 - 1, " "),
  "padded field too long": padded(1000 - HOST - 1 - 3 - 1, " "),
  "longest field padded with tabs": padded(1000 - 1 - HOST - 1 - 3 - 1, "\t"),
  "field padded with tabs too long": padded(1000 - HOST - 1 - 3 - 1, "\t"),
  // The blanks ahead of a value do not count.
  "blanks ahead of the values": `GET / HTTP/1.1\r\nHost: x\r\n${Array.from({ length: 8 }, (_, i) => `X-${i}:${" ".repeat(2500)}a\r\n`).join("")}\r\n`,
  // The extension of a chunk is no part of the head.
  "long chunk extension": `POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n3;e=${"e".repeat(2000)}\r\nabc\r\n0\r\n\r\n`,
});
await run("large", { maxHeaderSize: 40000 }, limits(40000));
await run("zero", { maxHeaderSize: 0 }, limits(16384));
await run("assigned", {}, limits(2000), 2000);

// A `'clientError'` listener gets the parser's error.
const server = http.createServer(() => console.log("not reached"));
server.on("clientError", (error: any, socket) => {
  console.log(error.code, error.message, error.reason, error.rawPacket.length);
  socket.destroy();
  server.close();
});
server.listen(0, "127.0.0.1", () => {
  const socket = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1", () => socket.write(url(16379)));
  socket.on("error", () => {});
});
