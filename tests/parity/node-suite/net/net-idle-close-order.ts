import * as net from "node:net";

// net.Server.close leaves its accepted socket open until we destroy it.
const server = net.createServer(socket => {
  server.close();
  console.log("returned", (server as any)._connections);
  socket.destroy();
  console.log("destroyed", (server as any)._connections);
  Promise.resolve().then(() => console.log("promise"));
  setImmediate(() => console.log("immediate"));
});
server.on("close", () => console.log("close"));
server.listen(0, "127.0.0.1", () => {
  net.connect((server.address() as any).port, "127.0.0.1");
});
