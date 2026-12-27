// `write()` and `end()` of a response decode their text with its encoding.
import http from "node:http";
import net from "node:net";
import { Writable } from "node:stream";
const cases: [string, string][] = [["6869", "hex"], ["aGVsbG8=", "base64"], ["aGk_-w", "base64url"], ["h\u00e9\u20ac", "latin1"], ["h\u00e9\u20ac", "binary"], ["h\u00e9\u20ac", "ascii"], ["h\u00e9\u20ac", "utf8"], ["h\u00e9\u20ac", "utf-8"], ["h\u00e9", "utf16le"], ["h\u00e9", "ucs2"], ["h\u00e9", "ucs-2"], ["6869", "HEX"]];
function raw(port: number): Promise<string> {
  return new Promise((r) => {
    const c = net.connect(port, "127.0.0.1", () => c.write("GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"));
    const parts: Buffer[] = [];
    c.on("data", (d: Buffer) => parts.push(d));
    c.on("close", () => {
      const [head, ...body] = Buffer.concat(parts).toString("latin1").split("\r\n\r\n");
      r(head.split("\r\n").filter((line) => !line.startsWith("Date:")).sort().join(" | ") + " || " + body.join(" | "));
    });
  });
}
async function one(name: string, h: (res: any, s: string, e: any) => void) {
  for (const [s, e] of cases) {
    const srv = http.createServer((_q, res) => { try { h(res, s, e); } catch (x: any) { console.log(name, e, x.code, x.message); res.destroy(); } });
    await new Promise<void>((r) => srv.listen(0, "127.0.0.1", () => r()));
    console.log(name, e, JSON.stringify(await raw((srv.address() as any).port)));
    await new Promise<void>((r) => srv.close(() => r()));
  }
}
await one("res.end", (r, s, e) => r.end(s, e));
await one("res.write", (r, s, e) => { r.write(s, e); r.end(); });
await one("res.write2", (r, s, e) => { r.write(s, e, () => {}); r.write("x"); r.end(s, e, () => {}); });
await one("res.head", (r, s, e) => { r.writeHead(200, { "x-a": "b" }); r.write(s, e); r.end(s, e); });
await one("res.cork", (r, s, e) => { r.cork(); r.write(s, e); r.uncork(); r.end(s, e); });
// A response of its own writes the same bytes to the socket it is given.
for (const body of ["h\u00e9", Buffer.from([0x68, 0xff, 0x00])]) {
  const chunks: Buffer[] = [];
  const socket: any = new Writable({
    write(chunk, encoding, callback) {
      chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk, encoding));
      callback();
    },
  });
  const response = new http.ServerResponse({ method: "GET", httpVersionMajor: 1, httpVersionMinor: 1, headers: {} } as any);
  response.sendDate = false;
  response.assignSocket(socket);
  response.end(body, "latin1");
  await new Promise((resolve) => setTimeout(resolve, 10));
  console.log("alone", Buffer.concat(chunks).toString("latin1").split("\r\n\r\n")[1].length);
}
