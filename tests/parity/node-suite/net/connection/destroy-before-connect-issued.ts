// A literal-address connect is issued on the next tick, so a socket destroyed in
// the tick that created it never reaches the server: no connection is accepted
// and the listen backlog stays free for the next client.
import * as net from "node:net";

let accepted = 0;
const server = net.createServer((socket) => {
  accepted++;
  socket.on("error", () => {});
  socket.end();
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as net.AddressInfo).port;

let closed = 0;
for (let i = 0; i < 200; i++) {
  const socket = net.connect(port, "127.0.0.1");
  socket.on("connect", () => console.log("unexpected connect"));
  socket.on("error", (error: any) => console.log("unexpected error", error.code));
  socket.on("close", () => closed++);
  socket.destroy();
}

const last = net.connect(port, "127.0.0.1", () => console.log("last connected"));
last.on("error", (error: any) => console.log("last error", error.code));
last.resume();
last.on("close", () => {
  console.log("closed", closed, "accepted", accepted);
  server.close();
});
