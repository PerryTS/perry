// Node joins the first string written for UTF-8 to a head that is not chunked,
// and sends both as UTF-8. Every other head goes out as latin1.
import * as http from "node:http";
import * as net from "node:net";
import { once } from "node:events";

const chunks: [string, any[]][] = [
  ["string", ["hi"]], ["utf8", ["hi", "utf8"]], ["utf-8", ["hi", "utf-8"]], ["latin1", ["hi", "latin1"]],
  ["callback", ["hi", () => {}]], ["bytes", [Buffer.from("hi")]], ["empty", [""]], ["none", []],
];
const ways: [string, (res: any, args: any[]) => void][] = [
  ["write", (res, args) => { if (args.length) res.write(...args); res.end(); }],
  ["corked", (res, args) => { res.cork(); if (args.length) res.write(...args); res.uncork(); res.end(); }],
  ["end", (res, args) => res.end(...args)],
  ["flushed", (res, args) => { res.flushHeaders(); res.end(...args); }],
];
let answer: (res: any) => void;
const server = http.createServer((req, res) => answer(res));
await once(server.listen(0, "127.0.0.1"), "listening");
const port = (server.address() as any).port;

for (const method of ["GET", "HEAD"]) {
  for (const framing of [{ "content-length": 2 }, { "transfer-encoding": "chunked" }, {}] as any[]) {
    for (const [way, send] of ways) {
      const seen: string[] = [];
      for (const [name, args] of chunks) {
        answer = (res) => {
          res.writeHead(200, "caf\xe9", { "x-name": "caf\xe9", ...framing });
          send(res, args);
        };
        const socket = net.connect(port, "127.0.0.1");
        socket.write(`${method} / HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n`);
        const wire: Buffer[] = [];
        socket.on("data", (data) => wire.push(data as Buffer));
        await once(socket, "close");
        const [, reason, value] = /200 ([^\r]*)[^]*x-name: ([^\r]*)/.exec(Buffer.concat(wire).toString("latin1"))!;
        seen.push(`${name} ${reason === value ? value.length === 5 ? "utf8" : "latin1" : "mixed"}`);
      }
      console.log(method, Object.keys(framing).join() || "default", way, seen.join(", "));
    }
  }
}
server.close();
