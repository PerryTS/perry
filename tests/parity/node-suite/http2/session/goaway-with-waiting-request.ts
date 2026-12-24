// A GOAWAY while one request is open and another waits for the stream limit:
// the open one finishes, the session closes and has no error.
import * as http2 from "node:http2";
import * as net from "node:net";

const frame = (type: number, flags: number, id: number, body: number[] = []) =>
  Buffer.from([0, 0, body.length, type, flags, 0, 0, 0, id, ...body]);

const peer = net.createServer((socket) => {
  let seen = Buffer.alloc(0);
  let answered = false;
  socket.on("error", () => {});
  // SETTINGS with MAX_CONCURRENT_STREAMS = 1.
  socket.write(frame(4, 0, 0, [0, 3, 0, 0, 0, 1]));
  socket.on("data", (chunk) => {
    seen = Buffer.concat([seen, chunk]);
    for (let at = 24; at + 9 <= seen.length && !answered; at += 9 + seen.readUIntBE(at, 3)) {
      if (seen[at + 3] !== 1) continue;
      answered = true;
      socket.write(Buffer.concat([
        frame(7, 0, 0, [0, 0, 0, 1, 0, 0, 0, 0]),
        frame(1, 4, 1, [0x88]),
        frame(0, 1, 1, [0x68, 0x69]),
      ]));
    }
  });
});

peer.listen(0, "127.0.0.1", () => {
  const client = http2.connect(`http://127.0.0.1:${(peer.address() as net.AddressInfo).port}`);
  const seen: Record<string, string> = { open: "", waiting: "no error", session: "no error" };
  client.on("error", (error: any) => { seen.session = error.message; });
  client.on("close", () => {
    console.log(seen);
    peer.close();
  });
  client.once("remoteSettings", () => {
    const open = client.request({ ":path": "/open" });
    open.on("data", (chunk) => { seen.open += chunk; });
    const waiting = client.request({ ":path": "/waiting" });
    waiting.on("error", () => { seen.waiting = "error"; });
  });
});
