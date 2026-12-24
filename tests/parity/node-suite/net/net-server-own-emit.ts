import * as net from "node:net";

const server = net.createServer();
const emit = server.emit;
server.listen(0, () => {
  console.log("callback");
  server.close(() => console.log("closed"));
  server.emit = function (event, ...args) {
    console.log("replacement", event, this === server, args.length);
    return emit.call(this, event, ...args);
  };
});
// The queued event must read the method at delivery time.
server.emit = function (event, ...args) {
  console.log("own", event, this === server, args.length);
  return emit.call(this, event, ...args);
};
