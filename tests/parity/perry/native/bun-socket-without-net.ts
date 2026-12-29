// The sockets of "bun" deliver their events in a program that does not import
// node:net. Node has no Bun.listen, so the expected output is committed.
import { connect, listen } from "bun";

const server = listen({
  hostname: "127.0.0.1",
  port: 0,
  socket: {
    open() {
      console.log("server open");
    },
    data(socket: any, bytes: any) {
      console.log("server data", bytes.toString());
      socket.write("pong");
      socket.end();
    },
  },
});
let closed: any;
const done = new Promise((resolve) => {
  closed = resolve;
});
let received = "";
const client = await connect({
  hostname: "127.0.0.1",
  port: server.port,
  socket: {
    open(socket: any) {
      socket.write("ping");
    },
    data(_socket: any, bytes: any) {
      received += bytes.toString();
    },
    close() {
      closed();
    },
  },
});
console.log("connected", typeof client);
await done;
console.log("client data", received);
server.stop();
