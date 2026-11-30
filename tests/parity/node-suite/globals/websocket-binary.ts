// The global WebSocket's binaryType and bufferedAmount against a local
// hand-rolled server: binary messages arrive as Blob by default and as
// ArrayBuffer after `binaryType = "arraybuffer"`; an invalid binaryType is
// ignored; bufferedAmount counts the payload bytes not yet written.
import crypto from "node:crypto";
import net from "node:net";

const GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

function frame(opcode: number, payload: Buffer): Buffer {
  return Buffer.concat([Buffer.from([0x80 | opcode, payload.length]), payload]);
}

function readFrame(buf: Buffer): { opcode: number; payload: Buffer; size: number } | null {
  if (buf.length < 6) return null;
  const len = buf[1] & 0x7f;
  if (buf.length < 6 + len) return null;
  const mask = buf.subarray(2, 6);
  const payload = Buffer.alloc(len);
  for (let i = 0; i < len; i++) payload[i] = buf[6 + i] ^ mask[i % 4];
  return { opcode: buf[0] & 0x0f, payload, size: 6 + len };
}

const server = net.createServer((socket) => {
  let buf = Buffer.alloc(0);
  let upgraded = false;
  socket.on("data", (chunk: Buffer) => {
    buf = Buffer.concat([buf, chunk]);
    if (!upgraded) {
      const text = buf.toString("latin1");
      const end = text.indexOf("\r\n\r\n");
      if (end < 0) return;
      const key = /sec-websocket-key: *(.*)\r\n/i.exec(text)![1].trim();
      const accept = crypto.createHash("sha1").update(key + GUID).digest("base64");
      socket.write(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n" +
          `Sec-WebSocket-Accept: ${accept}\r\n\r\n`,
      );
      upgraded = true;
      buf = buf.subarray(end + 4);
      socket.write(frame(2, Buffer.from([1, 2, 3, 255])));
    }
    for (let f = readFrame(buf); f; f = readFrame(buf)) {
      buf = buf.subarray(f.size);
      if (f.opcode === 1 || f.opcode === 2) socket.write(frame(f.opcode, f.payload));
      if (f.opcode === 8) {
        socket.write(frame(8, f.payload));
        socket.end();
      }
    }
  });
});

server.listen(0, "127.0.0.1", () => {
  const port = (server.address() as any).port;
  const ws = new WebSocket(`ws://127.0.0.1:${port}/`);
  console.log("initial", ws.binaryType, ws.bufferedAmount);
  ws.binaryType = "bogus" as any;
  console.log("after invalid", ws.binaryType);
  ws.binaryType = "arraybuffer";
  console.log("after arraybuffer", ws.binaryType);
  ws.binaryType = "blob";
  let messages = 0;
  ws.onmessage = async (e) => {
    messages++;
    const data = e.data;
    if (data instanceof Blob) {
      console.log("message", messages, "Blob", data.size, [...new Uint8Array(await data.arrayBuffer())].join(","));
    } else if (data instanceof ArrayBuffer) {
      console.log("message", messages, "ArrayBuffer", data.byteLength, [...new Uint8Array(data)].join(","));
    } else {
      console.log("message", messages, typeof data, data);
    }
    if (messages === 1) {
      ws.binaryType = "arraybuffer";
      ws.send("hello");
      ws.send(new Uint8Array([9, 8, 7, 6, 5, 4, 3, 2, 1, 0]));
      ws.send(data as Blob);
      console.log("buffered after send", ws.bufferedAmount);
    }
    if (messages === 4) {
      // Every echo is back, so every write has completed.
      console.log("buffered after echoes", ws.bufferedAmount);
      ws.close();
    }
  };
  ws.onclose = (e) => {
    console.log("close", e.code, ws.bufferedAmount);
    ws.send("abc");
    console.log("buffered after a send on a closed socket", ws.bufferedAmount);
    server.close();
  };
});
