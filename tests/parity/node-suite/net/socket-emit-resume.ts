import * as net from "node:net";

const host = "127.0.0.1";
const server = net.createServer(peer => peer.end("payload"));
server.listen(0, host, () => {
  const socket = net.connect(server.address().port, host);
  const emit = socket.emit;
  socket.emit = function (event, ...args) {
    console.log(event, this === socket, args.length);
    if (event === "data") console.log(args[0].toString());
    return emit.call(this, event, ...args);
  };
  socket.resume();
  socket.pause();
  socket.resume();
  socket.once("close", () => server.close());
});
