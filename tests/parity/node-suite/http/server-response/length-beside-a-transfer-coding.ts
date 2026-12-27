// A response that names a length and a transfer coding goes out as the program
// wrote it, and the connection keeps or ends as the coding frames it.
import http from "node:http";
import net from "node:net";
const variants: Record<string, (res: any) => void> = {
  both: (r) => { r.setHeader("content-length", "5"); r.setHeader("transfer-encoding", "chunked"); r.end("hello"); },
  bothOrder: (r) => { r.setHeader("transfer-encoding", "chunked"); r.setHeader("content-length", "5"); r.end("hello"); },
  writeHead: (r) => { r.writeHead(200, { "Content-Length": 5, "Transfer-Encoding": "chunked" }); r.end("hello"); },
  writeHeadArr: (r) => { r.writeHead(200, ["Content-Length", "5", "Transfer-Encoding", "chunked"]); r.end("hello"); },
  identity: (r) => { r.setHeader("content-length", "5"); r.setHeader("transfer-encoding", "identity"); r.end("hello"); },
  identityOnly: (r) => { r.setHeader("transfer-encoding", "identity"); r.end("hello"); },
  gzipChunked: (r) => { r.setHeader("content-length", "5"); r.setHeader("transfer-encoding", "gzip, chunked"); r.end("hello"); },
  gzip: (r) => { r.setHeader("transfer-encoding", "gzip"); r.end("hello"); },
  teOnly: (r) => { r.setHeader("transfer-encoding", "chunked"); r.end("hello"); },
  teUpper: (r) => { r.setHeader("transfer-encoding", "Chunked"); r.setHeader("content-length", "5"); r.end("hello"); },
  teEmptyEnd: (r) => { r.setHeader("transfer-encoding", "chunked"); r.end(); },
  bothEmptyEnd: (r) => { r.setHeader("content-length", "0"); r.setHeader("transfer-encoding", "chunked"); r.end(); },
  wrongLen: (r) => { r.setHeader("content-length", "3"); r.setHeader("transfer-encoding", "chunked"); r.end("hello"); },
  s204: (r) => { r.statusCode = 204; r.setHeader("content-length", "5"); r.setHeader("transfer-encoding", "chunked"); r.end(); },
  s204te: (r) => { r.statusCode = 204; r.setHeader("transfer-encoding", "chunked"); r.end(); },
  s304: (r) => { r.statusCode = 304; r.setHeader("content-length", "5"); r.setHeader("transfer-encoding", "chunked"); r.end(); },
  flush: (r) => { r.setHeader("content-length", "5"); r.setHeader("transfer-encoding", "chunked"); r.flushHeaders(); r.end("hello"); },
  cl: (r) => { r.setHeader("content-length", "5"); r.write("he"); r.end("llo"); },
  trailer: (r) => { r.setHeader("content-length", "5"); r.setHeader("transfer-encoding", "chunked"); r.setHeader("Trailer", "X-A"); r.write("hello"); r.addTrailers({ "X-A": "1" }); r.end(); },
};
const server = http.createServer((req, res) => {
  try { variants[req.url!.slice(1)](res); } catch (e: any) { console.log("throws", req.url, e.code, e.message); if (!res.headersSent) { res.removeHeader("transfer-encoding"); res.removeHeader("content-length"); } res.end("err"); }
});
function one(name: string, head: string): Promise<string> {
  return new Promise((done) => {
    const socket = net.connect((server.address() as any).port, "127.0.0.1");
    let text = "";
    socket.setEncoding("latin1");
    socket.on("data", (d) => (text += d));
    socket.on("error", (e: any) => (text += "E:" + e.code));
    socket.on("close", () => done(text.replace(/Date: .*?\r\n/g, "")));
    socket.write(head.replace(/URL/g, "/" + name));
  });
}
server.listen(0, "127.0.0.1", async () => {
  const forms: [string, string][] = [
    ["close", "GET URL HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n"],
    ["keep", "GET URL HTTP/1.1\r\nHost: a\r\n\r\nGET URL HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n"],
    ["head", "HEAD URL HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n"],
    ["1.0", "GET URL HTTP/1.0\r\nHost: a\r\n\r\n"],
    ["1.0ka", "GET URL HTTP/1.0\r\nHost: a\r\nConnection: keep-alive\r\n\r\nGET URL HTTP/1.0\r\nHost: a\r\n\r\n"],
  ];
  for (const name of Object.keys(variants)) for (const [f, head] of forms) console.log(name, f, JSON.stringify(await one(name, head)));
  server.close();
});
