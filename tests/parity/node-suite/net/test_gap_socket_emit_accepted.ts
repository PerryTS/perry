import * as net from "node:net";

const host = "127.0.0.1";
const server = net.createServer(socket => {
  const emit = socket.emit;
  socket.emit = function (event, ...args) {
    console.log("accepted", event, this === socket, args.length);
    if (event === "data") console.log(args[0].toString());
    if (event === "close") console.log("error", args[0]);
    return emit.call(this, event, ...args);
  };
  socket.on("readable", () => {
    const data = socket.read();
    console.log("read", data === null ? "EOF" : data.toString());
  });
  socket.once("close", () => server.close());
});
server.listen(0, host, () => {
  const client = net.connect(server.address().port, host, () => client.end("ok"));
  client.resume();
});
