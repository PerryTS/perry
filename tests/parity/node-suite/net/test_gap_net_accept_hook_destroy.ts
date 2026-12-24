import { createHook } from "node:async_hooks";
import * as net from "node:net";

// An init hook destroys the first accepted socket while the second one is
// being accepted. The server must count one connection, not two.
let first: any;
let armed = false;
let destroyed = false;
const hook = createHook({
  init(_id: number, type: string) {
    if (!armed || type !== "TCPWRAP") return;
    armed = false;
    first.destroy();
    destroyed = true;
  },
}).enable();

const server = net.createServer(socket => {
  if (!first) {
    first = socket;
    console.log("first", (server as any)._connections);
    net.connect((server.address() as any).port, "127.0.0.1");
    armed = true;
    return;
  }
  hook.disable();
  console.log("destroyed in hook", destroyed, first.destroyed);
  console.log("second", (server as any)._connections);
  server.getConnections((error, count) => {
    console.log("getConnections", error, count);
    const timer = setTimeout(() => {
      console.log("no close", (server as any)._connections);
      process.exit();
    }, 2000);
    server.on("close", () => {
      clearTimeout(timer);
      console.log("close", (server as any)._connections);
    });
    server.close();
    socket.destroy();
    console.log("after destroy", (server as any)._connections);
  });
});
server.listen(0, "127.0.0.1", () => {
  net.connect((server.address() as any).port, "127.0.0.1");
});
