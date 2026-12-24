const net = require("node:net");
const p = net.Server.prototype;
const server = new net.Server();
server.on("listening", () => {
  console.log("listening", server.listening, server.address().port > 0);
  server.close(() => console.log("closed", server.listening));
});
console.log("result", p._listen2.call(server, "127.0.0.1", 0, 4, 32, undefined, 0));
