import * as net from "node:net";

const host = "127.0.0.1";
const server = net.createServer();
server.maxConnections = 0;
const emit = server.emit;
server.emit = function (event, ...args) {
  console.log("emit", event, this === server, args.length);
  if (event === "drop") {
    const data = args[0];
    console.log(Object.getPrototypeOf(data) === null, data.localAddress, data.localFamily,
                data.localPort === server.address().port, data.remoteAddress,
                data.remoteFamily, data.remotePort > 0);
  }
  return emit.call(this, event, ...args);
};
server.on("drop", () => server.close());
server.listen(0, host, () => net.connect(server.address().port, host));
