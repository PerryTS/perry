import * as net from "node:net";

const server = new net.Server();
const emit = server.emit;
Object.defineProperty(server, "emit", {
  get() {
    console.log("get", this === server);
    return function (event, ...args) {
      console.log("emit", event, this === server, args.length);
      return emit.call(this, event, ...args);
    };
  },
});
server.listen(0);
server.close(() => console.log("closed"));
console.log("returned");
