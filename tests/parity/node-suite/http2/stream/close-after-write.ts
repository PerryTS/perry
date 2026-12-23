import http2 from "node:http2";
import net from "node:net";

// The bytes a server stream wrote before `close()` or `destroy()` reach the
// peer, and `close()` after `end()` waits for the whole body. The peer is a raw
// socket that counts DATA bytes and opens its windows late.
const cases: Record<string, (stream: any) => void> = {
  "write, close": (stream) => (stream.write("part"), stream.close()),
  "write, destroy": (stream) => (stream.write("part"), stream.destroy()),
  "end, close": (stream) => (stream.end(Buffer.alloc(200000, 97)), stream.close()),
};
const frame = (type: number, flags: number, id: number, payload: Buffer) => {
  const head = Buffer.alloc(9);
  head.writeUIntBE(payload.length, 0, 3);
  head[3] = type;
  head[4] = flags;
  head.writeUInt32BE(id, 5);
  return Buffer.concat([head, payload]);
};
const window = (id: number) => {
  const size = Buffer.alloc(4);
  size.writeUInt32BE(1000000);
  return frame(8, 0, id, size);
};
let current = "";
const server = http2.createServer();
server.on("stream", (stream: any) => {
  stream.respond({ ":status": 200 });
  cases[current](stream);
});
server.on("sessionError", () => {});
server.listen(0, "127.0.0.1", async () => {
  for (current of Object.keys(cases)) {
    await new Promise<void>((resolve) => {
      const socket = net.connect((server.address() as any).port, "127.0.0.1");
      let input = Buffer.alloc(0);
      let bytes = 0;
      socket.write("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
      socket.write(frame(4, 0, 0, Buffer.alloc(0)));
      // GET http / with the static table, `:authority: a`.
      const head = Buffer.from([0x82, 0x86, 0x84, 0x41, 0x01, 0x61]);
      socket.write(frame(1, 5, 1, head));
      setTimeout(() => socket.write(Buffer.concat([window(0), window(1)])), 50);
      socket.on("data", (chunk) => {
        input = Buffer.concat([input, chunk]);
        while (input.length >= 9 && input.length >= 9 + input.readUIntBE(0, 3)) {
          const length = input.readUIntBE(0, 3);
          if (input[3] === 0) bytes += length;
          input = input.subarray(9 + length);
        }
      });
      setTimeout(() => (console.log(current, bytes), socket.destroy(), resolve()), 200);
    });
  }
  server.close();
});
