import * as http from "node:http";

const server = http.createServer((req, res) => {
  const socket = req.socket;
  const emit = socket.emit;
  socket.emit = function (event, ...args) {
    if (event === "close") console.log("close", this === socket, args.length, args[0]);
    return emit.call(this, event, ...args);
  };
  socket.once("close", () => console.log("listener"));
  res.end("done");
});
server.listen(0, "127.0.0.1", () => {
  http.get({ host: "127.0.0.1", port: server.address().port, agent: false }, res => {
    res.resume();
    res.once("end", () => server.close());
  });
});
