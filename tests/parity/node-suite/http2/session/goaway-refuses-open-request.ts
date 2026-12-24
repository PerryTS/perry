// A GOAWAY whose last stream id is below the open request fails that request,
// and the session still closes.
import * as http2 from "node:http2";
import * as net from "node:net";

const frame = (type: number, body: number[] = []) =>
  Buffer.from([0, 0, body.length, type, 0, 0, 0, 0, 0, ...body]);

const peer = net.createServer((socket) => {
  let seen = Buffer.alloc(0);
  let answered = false;
  socket.on("error", () => {});
  socket.write(frame(4));
  socket.on("data", (chunk) => {
    seen = Buffer.concat([seen, chunk]);
    for (let at = 24; at + 9 <= seen.length && !answered; at += 9 + seen.readUIntBE(at, 3)) {
      if (seen[at + 3] !== 1) continue;
      answered = true;
      socket.write(frame(7, [0, 0, 0, 0, 0, 0, 0, 0]));
    }
  });
});

peer.listen(0, "127.0.0.1", () => {
  const client = http2.connect(`http://127.0.0.1:${(peer.address() as net.AddressInfo).port}`);
  client.on("error", (error: any) => console.log("session error", error.message));
  client.on("close", () => {
    console.log("session close");
    peer.close();
  });
  const request = client.request({ ":path": "/" });
  request.on("error", (error: any) => console.log(error.code));
  request.on("close", () => {
    console.log("request close", request.rstCode);
    client.close();
  });
});
