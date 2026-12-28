// A body whose length is not the declared one is sent as it is; only
// `strictContentLength` refuses it.
import http from "node:http";
import net from "node:net";
function raw(port: number, m = "GET"): Promise<string> {
  return new Promise((r) => {
    const c = net.connect(port, "127.0.0.1", () => c.write(m + " / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"));
    const parts: Buffer[] = []; const t = setTimeout(() => { console.log("(hang)"); c.destroy(); }, 1500);
    c.on("data", (d: Buffer) => parts.push(d)); c.on("error", (e: any) => console.log("raw", e.code));
    c.on("close", () => { clearTimeout(t); r(Buffer.concat(parts).toString("latin1").replace(/Date: [^\r]*\r\n/, "")); });
  });
}
const H: [string, (r: any) => void][] = [
  ["long end", (r) => { r.setHeader("content-length", 3); r.end("hello"); }],
  ["short end", (r) => { r.setHeader("content-length", 9); r.end("hello"); }],
  ["long write", (r) => { r.setHeader("content-length", 3); r.write("hel"); r.write("lo"); r.end(); }],
  ["long write end", (r) => { r.setHeader("content-length", 3); r.write("he"); r.end("llo"); }],
  ["short write", (r) => { r.setHeader("content-length", 9); r.write("hello"); r.end(); }],
  ["writeHead long", (r) => { r.writeHead(200, { "content-length": 3 }); r.end("hello"); }],
  ["writeHead short", (r) => { r.writeHead(200, { "content-length": "9" }); r.end("hello"); }],
  ["writeHead long write", (r) => { r.writeHead(200, { "Content-Length": 3 }); r.write("hello"); r.end("x"); }],
  ["zero", (r) => { r.setHeader("content-length", 0); r.end("hello"); }],
  ["buf", (r) => { r.setHeader("content-length", 3); r.end(Buffer.from("hello")); }],
  ["bad cl", (r) => { r.setHeader("content-length", "abc"); r.end("hello"); }],
  ["204", (r) => { r.statusCode = 204; r.setHeader("content-length", 3); r.end("hello"); }],
  ["strict long", (r) => { r.strictContentLength = true; r.setHeader("content-length", 3); r.end("hello"); }],
  ["strict short", (r) => { r.strictContentLength = true; r.setHeader("content-length", 9); r.end("hello"); }],
  ["strict long write", (r) => { r.strictContentLength = true; r.setHeader("content-length", 3); r.write("hello"); r.end(); }],
  ["strict exact", (r) => { r.strictContentLength = true; r.setHeader("content-length", 5); r.write("he"); r.end("llo"); }],
];
for (const m of ["GET", "HEAD"]) for (const [n, f] of H) {
  if (m === "HEAD" && n.startsWith("strict")) continue;
  const srv = http.createServer((_q, r: any) => { r.on("finish", () => console.log(n, "finish", r.writableFinished)); r.on("error", (e: any) => console.log(n, "error", e.code)); try { f(r); } catch (e: any) { console.log(n, e.name, e.code, e.message); r.destroy(); } });
  await new Promise<void>((r) => srv.listen(0, "127.0.0.1", () => r()));
  console.log(m, n, JSON.stringify(await raw((srv.address() as any).port, m)));
  await new Promise<void>((r) => srv.close(() => r()));
}
