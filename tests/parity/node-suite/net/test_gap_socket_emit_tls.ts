import * as tls from "node:tls";
import * as fs from "node:fs";

const cert = fs.readFileSync(new URL("../tls/fixtures/localhost-cert.pem", import.meta.url));
const key = fs.readFileSync(new URL("../tls/fixtures/localhost-key.pem", import.meta.url));
const server = tls.createServer({ cert, key }, peer => peer.end("secret"));
server.listen(0, "127.0.0.1", () => {
  const socket = tls.connect({
    host: "127.0.0.1", port: server.address().port, rejectUnauthorized: false
  });
  const emit = socket.emit;
  socket.emit = function (event, ...args) {
    if (event === "secure" || event === "secureConnect" || event === "data" || event === "end") {
      console.log(event, this === socket, args.length);
    }
    return emit.call(this, event, ...args);
  };
  socket.once("secureConnect", () => console.log("secure listener"));
  socket.on("data", data => console.log(data.toString()));
  socket.once("close", () => server.close());
});
