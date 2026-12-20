import * as net from "node:net";

class S extends net.Server {
  emit(event, ...args) {
    console.log("emit", event, this === server, args.length);
    if (event === "connection") {
      console.log("socket", args[0] instanceof net.Socket);
      accepted = args[0];
    }
    if (event === "error") {
      console.log("bind", args[0].code, args[0].syscall, args[0].port === port);
      failure = args[0];
    }
    return super.emit(event, ...args);
  }
}

const host = "127.0.0.1";
const server = new S();
const conflict = new S();
let port = 0;
let accepted;
let failure;
server.on("connection", (socket) => {
  console.log("connection listener", socket === accepted);
  server.close(() => console.log("closed"));
  socket.end();
});
conflict.on("close", () => console.log("unexpected close"));
conflict.on("error", (error) => {
  console.log("error listener", error === failure);
  net.connect(port, host);
});
server.listen(0, host, () => {
  port = server.address().port;
  conflict.listen(port, host);
});
