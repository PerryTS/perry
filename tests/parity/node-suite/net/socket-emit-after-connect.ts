import * as net from "node:net";
import { EventEmitter } from "node:events";

const host = "127.0.0.1";
const g: string[] = [];
const server = net.createServer(peer => peer.end("ok"));
server.on("close", () => console.log(g.length, g.join(" ")));
server.listen(0, host, () => {
  const s = new net.Socket();
  s.on("data", chunk => console.log(chunk.toString()));
  s.on("close", () => server.close());
  s.connect(server.address().port, host);
  s.emit = function (e, ...a) {
    g.push(e);
    return EventEmitter.prototype.emit.call(this, e, ...a);
  };
});
