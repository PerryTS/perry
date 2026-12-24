// #15174: a 'clientError' listener runs for bytes that are not HTTP and for an
// oversized header block, and its reply reaches the client. createServer's
// IncomingMessage / ServerResponse options are used, and the server is an
// http.Server.
import http from "node:http";
import net from "node:net";

class MyRequest extends http.IncomingMessage {}
class MyResponse extends http.ServerResponse {
  override writeHead(...args: any[]): this {
    this.setHeader("x-from-subclass", "1");
    return (super.writeHead as any)(...args);
  }
}

const server = http.createServer({ IncomingMessage: MyRequest, ServerResponse: MyResponse }, (req, res) => {
  console.log("req instanceof MyRequest:", req instanceof MyRequest);
  console.log("res instanceof MyResponse:", res instanceof MyResponse);
  res.writeHead(200);
  res.end("ok");
});
console.log("server instanceof http.Server:", server instanceof http.Server);
server.on("clientError", (error: NodeJS.ErrnoException, socket: net.Socket) => {
  console.log(`'clientError' emitted: ${error.code}`);
  socket.end("HTTP/1.1 400 Bad Request\r\nContent-Length: 13\r\nConnection: close\r\n\r\nfrom listener");
});

const send = (port: number, label: string, payload: string) =>
  new Promise<void>((resolve) => {
    const client = net.connect(port, "127.0.0.1", () => client.write(payload));
    let received = "";
    client.on("data", (chunk) => (received += chunk.toString()));
    client.on("error", () => {});
    client.on("close", () => {
      console.log(`${label}: client received ${JSON.stringify(received)}`);
      resolve();
    });
  });

server.listen(0, "127.0.0.1", async () => {
  const { port } = server.address() as { port: number };
  await send(port, "not HTTP", "GARBAGE\r\n\r\n");
  await send(port, "oversized header", `GET / HTTP/1.1\r\nHost: x\r\nX-Big: ${"a".repeat(20000)}\r\n\r\n`);
  http.get(`http://127.0.0.1:${port}/`, (res) => {
    console.log("x-from-subclass header:", res.headers["x-from-subclass"]);
    res.resume();
    res.on("end", () => server.close());
  });
});
