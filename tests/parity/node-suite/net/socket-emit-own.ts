import * as net from "node:net";

const host = "127.0.0.1";
const server = net.createServer(peer => peer.end("hello"));
const socket = new net.Socket();
const emit = socket.emit;
let port = 0;
let chunk;
socket.on("data", data => console.log("listener", data === chunk, data.toString()));
socket.once("close", hadError => {
  console.log("closed", hadError);
  server.close();
});
// The data listener already scheduled resume. Resolve emit at dispatch.
socket.emit = function (event, ...args) {
  console.log(event, this === socket, args.length);
  if (event === "connectionAttempt") console.log(args[0], args[1] === port, args[2]);
  if (event === "data") chunk = args[0];
  return emit.call(this, event, ...args);
};
server.listen(0, host, () => {
  port = server.address().port;
  socket.connect(port, host);
});
