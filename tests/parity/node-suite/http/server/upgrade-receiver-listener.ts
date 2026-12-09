// #10471: a non-WebSocket `Upgrade:` request reaches the 'upgrade' listener of
// a server built on its JavaScript receiver (not the 'request' handler), with
// a Buffer `head`, and bytes the client sends after the 101 arrive on the
// socket's 'data'. A server with no 'upgrade' listener answers it as a request.
import http from "node:http";
import net from "node:net";

function exchange(server: http.Server, label: string): Promise<void> {
  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      const port = (server.address() as net.AddressInfo).port;
      const s = net.connect(port, "127.0.0.1", () =>
        s.write("GET /up HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: Upgrade\r\nUpgrade: echo\r\n\r\n"));
      let received = "";
      let sentPing = false;
      s.on("data", (d) => {
        received += String(d);
        if (!sentPing && received.startsWith("HTTP/1.1 101") && received.includes("\r\n\r\n")) {
          sentPing = true;
          s.write("ping");
        }
      });
      s.on("close", () => {
        console.log(label, "client got:", JSON.stringify(received.replace(/Date: [^\r]*\r\n/, "")));
        server.close();
        resolve();
      });
      setTimeout(() => s.destroy(), 2000).unref();
    });
  });
}

const upgrading = http.createServer((_req, res) => {
  res.writeHead(426);
  res.end();
});
upgrading.on("upgrade", (req, socket, head) => {
  console.log("'upgrade'", req.url, req.headers.upgrade, "head is Buffer:", Buffer.isBuffer(head), head.length);
  socket.write("HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: echo\r\n\r\n");
  socket.on("data", (d: Buffer) => {
    console.log("server got:", String(d));
    socket.end(`echo:${d}`);
  });
});

const plain = http.createServer((_req, res) => {
  res.writeHead(426, { Connection: "close" });
  res.end();
});

await exchange(upgrading, "with listener");
await exchange(plain, "without listener");
