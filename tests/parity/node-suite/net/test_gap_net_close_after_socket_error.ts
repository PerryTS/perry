import * as net from "node:net";

// The last accepted socket of a closing server is destroyed with an error.
// The socket's 'error' comes before the server's 'close'.
const events: string[] = [];
const server = net.createServer(socket => {
  socket.on("error", error => events.push("socket error " + error.message));
  server.close();
  socket.destroy(new Error("bad"));
});
server.on("close", () => {
  events.push("server close");
  setTimeout(() => console.log(events.join(", ")), 50);
});
server.listen(0, "127.0.0.1", () => {
  net.connect((server.address() as any).port, "127.0.0.1").on("error", () => {});
});
