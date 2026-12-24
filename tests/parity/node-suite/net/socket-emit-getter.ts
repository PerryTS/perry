import * as net from "node:net";

const host = "127.0.0.1";
const server = net.createServer(() => {});
server.listen(0, host, () => {
  const socket = new net.Socket();
  const emit = socket.emit;
  Object.defineProperty(socket, "emit", {
    get() {
      console.log("get", this === socket);
      return function (event, ...args) {
        console.log(event, this === socket, args.length);
        return emit.call(this, event, ...args);
      };
    }
  });
  socket.once("close", () => server.close());
  socket.connect(server.address().port, host, () => {
    socket.setTimeout(30, () => {
      console.log("timeout listener");
      socket.destroy();
    });
  });
});
