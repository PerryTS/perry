import * as net from "node:net";

class Client extends net.Socket {
  emit(event, ...args) {
    console.log("sub", event, this === client, args.length);
    if (event === "data") {
      console.log("withheld", args[0]);
      return false;
    }
    return super.emit(event, ...args);
  }
}

const host = "127.0.0.1";
const server = net.createServer(peer => peer.end("abc"));
const client = new Client();
client.setEncoding("utf8");
client.pause();
client.pause();
client.on("data", () => console.log("unexpected data listener"));
client.on("close", () => server.close());
server.listen(0, host, () => {
  client.connect(server.address().port, host, () => {
    console.log("connected");
    client.resume();
    client.resume();
  });
});
