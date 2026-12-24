// The parser knows the methods of `http.METHODS`, in capitals; a request that
// takes its connection over is complete.
import http from "node:http";
import net from "node:net";

const server = http.createServer((request, response) => response.end(request.method));
server.on("clientError", (error: any, socket: any) => {
  console.log("  clientError", error.code, error.reason);
  socket.end("HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n");
});
server.on("connect", (request, socket) => {
  console.log("  connect", request.url, request.complete);
  socket.end("HTTP/1.1 200 OK\r\n\r\n");
});
server.on("upgrade", (request, socket) => {
  console.log("  upgrade", request.complete);
  socket.end("HTTP/1.1 101 Switching Protocols\r\nUpgrade: x\r\nConnection: upgrade\r\n\r\n");
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as any;
const send = (line: string, more = "") =>
  new Promise<void>((done) => {
    let text = "";
    const socket = net.connect(port, "127.0.0.1", () => {
      socket.write(`${line} HTTP/1.1\r\nHost: h\r\nConnection: ${more ? "Upgrade" : "close"}\r\n${more}\r\n`);
    });
    socket.on("data", (data) => (text += data));
    socket.on("error", () => {});
    socket.on("close", () => (console.log(line, text.split("\r\n")[0], text.split("\r\n\r\n")[1]), done()));
  });
for (const method of http.METHODS) await send(`${method} ${method === "CONNECT" ? "a:1" : "/"}`);
for (const line of ["get /", "Post /", "connect a:1", "FOO /"]) await send(line);
await send("GET /upgrade", "Upgrade: x\r\n");
server.close();
