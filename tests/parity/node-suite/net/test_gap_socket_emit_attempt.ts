import * as net from "node:net";

const host = "127.0.0.1";
const server = net.createServer();
server.listen(0, host, () => {
  const port = server.address().port;
  server.close(() => {
    const socket = new net.Socket();
    const emit = socket.emit;
    let failure;
    socket.emit = function (event, ...args) {
      console.log(event, this === socket, args.length);
      if (event === "lookup") console.log(args[0] === null, args[1], args[2], args[3]);
      if (event === "connectionAttempt" || event === "connectionAttemptFailed") {
        console.log(args[0], args[1] === port, args[2]);
      }
      if (event === "connectionAttemptFailed") failure = args[3];
      if (event === "error") console.log(args[0] === failure, args[0].code);
      if (event === "close") console.log(args[0]);
      return emit.call(this, event, ...args);
    };
    socket.once("error", err => console.log("listener", err === failure));
    socket.connect({
      host: "loopback.test", port, family: 4,
      lookup(name, options, done) { done(null, host, 4); }
    });
  });
});
