import * as http from "node:http";
import * as net from "node:net";

class H extends http.Server {
  emit(event, ...args) {
    console.log("http", event, this === server, args.length);
    return super.emit(event, ...args);
  }
}

const host = "127.0.0.1";
const server = new H();
server.on("connection", (socket) => {
  console.log("socket", socket instanceof net.Socket);
  socket.destroy();
  server.close(() => console.log("closed"));
});
server.listen(0, host, () => {
  const port = server.address().port;
  const other = http.createServer();
  const emit = other.emit;
  other.emit = function (event, ...args) {
    console.log("own", event, this === other, args.length, args[0]?.code);
    return emit.call(this, event, ...args);
  };
  other.on("error", () => net.connect(port, host));
  other.listen(port, host);
});
