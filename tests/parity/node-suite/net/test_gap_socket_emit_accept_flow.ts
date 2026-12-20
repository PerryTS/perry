import * as net from "node:net";
import { EventEmitter } from "node:events";

const host = "127.0.0.1";
let g = "";
const server = net.createServer(socket => {
  socket.emit = function (event, ...args) {
    if (event === "data" || event === "end" || event === "close") {
      g += event + " ";
    }
    return EventEmitter.prototype.emit.call(this, event, ...args);
  };
  // Only register listeners on the accepted socket. The server starts its reads.
  socket.on("data", chunk => console.log(chunk.toString()));
  socket.on("end", () => console.log("EOF"));
  socket.on("close", () => server.close());
});
server.on("close", () => console.log(g.trim()));
server.listen(0, host, () => {
  const client = net.connect(server.address().port, host, () => client.end("ok"));
  client.resume();
});
