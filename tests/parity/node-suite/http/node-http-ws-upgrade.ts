// `server.on('upgrade', (req, socket, head) => ...)` hands over the raw socket:
// the handler completes a WebSocket handshake on it and exchanges messages with
// the global WebSocket client. Plain requests still reach the request handler.

import { createServer } from "node:http";
import { createHash } from "node:crypto";

const server = createServer((_req, res) => res.end("plain"));

// Short unmasked text frame from the server; the client's frames are masked.
const frame = (text: string) => Buffer.concat([Buffer.from([0x81, text.length]), Buffer.from(text)]);

server.on("upgrade", (req, socket, head) => {
  console.log("upgrade", req.method, req.url, req.headers.upgrade, head.length);
  const accept = createHash("sha1")
    .update(req.headers["sec-websocket-key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11")
    .digest("base64");
  socket.write("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n" +
    `Sec-WebSocket-Accept: ${accept}\r\n\r\n`);
  socket.write(frame("hello"));
  let input = Buffer.alloc(0);
  socket.on("data", (chunk: Buffer) => {
    input = Buffer.concat([input, chunk]);
    while (input.length >= 6 && input.length >= 6 + (input[1] & 0x7f)) {
      const end = 6 + (input[1] & 0x7f);
      const body = Buffer.from(input.subarray(6, end).map((byte, i) => byte ^ input[2 + (i % 4)]));
      if ((input[0] & 0x0f) === 8) {
        socket.end(Buffer.concat([Buffer.from([0x88, body.length]), body]));
        return;
      }
      console.log("server received", body.toString());
      socket.write(frame("echo:" + body));
      input = input.subarray(end);
    }
  });
});

server.listen(0, "127.0.0.1", async () => {
  const address = "127.0.0.1:" + (server.address() as any).port;
  const res = await fetch("http://" + address, { headers: { connection: "close" } });
  console.log("plain request", res.status, await res.text());
  const client = new WebSocket("ws://" + address + "/chat");
  client.onmessage = (event) => {
    console.log("client received", event.data);
    if (event.data === "hello") client.send("ping");
    else client.close(1000);
  };
  client.onclose = (event) => {
    console.log("client closed", event.code, event.wasClean);
    server.close(() => console.log("closed"));
  };
});
