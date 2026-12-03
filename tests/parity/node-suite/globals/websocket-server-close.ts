// The global WebSocket when the server sends its last messages and its close
// frame in one write: every message is delivered before the close event. A
// refused connection's error event is an ErrorEvent, as in Node.
import crypto from "node:crypto";
import net from "node:net";

const GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

function frame(opcode: number, payload: Buffer): Buffer {
  return Buffer.concat([Buffer.from([0x80 | opcode, payload.length]), payload]);
}

const server = net.createServer((socket) => {
  let upgraded = false;
  socket.on("data", (chunk: Buffer) => {
    if (upgraded) {
      socket.end();
      return;
    }
    const text = chunk.toString("latin1");
    const key = /sec-websocket-key: *(.*)\r\n/i.exec(text)![1].trim();
    const accept = crypto.createHash("sha1").update(key + GUID).digest("base64");
    socket.write(
      "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n" +
        `Sec-WebSocket-Accept: ${accept}\r\n\r\n`,
    );
    upgraded = true;
    const close = Buffer.concat([Buffer.from([0x0f, 0xa0]), Buffer.from("bye")]);
    socket.write(Buffer.concat([frame(1, Buffer.from("first")), frame(1, Buffer.from("last")), frame(8, close)]));
  });
});

server.listen(0, "127.0.0.1", () => {
  const port = (server.address() as any).port;
  const ws = new WebSocket(`ws://127.0.0.1:${port}/`);
  let messages = 0;
  ws.onmessage = (e) => console.log("message", e.data, ++messages, ws.readyState);
  ws.onclose = (e) => {
    console.log("close", e.code, e.reason, e.wasClean, messages);
    server.close();
    const refused = new WebSocket(`ws://127.0.0.1:${port}/`);
    refused.onerror = (e: any) =>
      console.log("error", e.constructor.name, e instanceof ErrorEvent, e instanceof Event, typeof e.message, e.error?.constructor.name);
    refused.onclose = (e) => console.log("refused close", e.code);
  };
});
