import http2 from "node:http2";
import net from "node:net";

// The socket of a client session counts its bytes.
const settings = Buffer.from([0, 0, 0, 4, 0, 0, 0, 0, 0]);
const acknowledged = Buffer.from([0, 0, 0, 4, 1, 0, 0, 0, 0]);
const ping = Buffer.concat([Buffer.from([0, 0, 8, 6, 0, 0, 0, 0, 0]), Buffer.alloc(8)]);
let read = 0;
const server = net.createServer((socket) => {
  socket.on("error", () => {});
  socket.on("data", (data) => (read += data.length));
  socket.write(Buffer.concat([settings, acknowledged]));
});
const accepted = new Promise<net.Socket>((done) => server.on("connection", done));
await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
const client = http2.connect(`http://127.0.0.1:${(server.address() as net.AddressInfo).port}`);
console.log("at once", client.socket.bytesRead, client.socket.bytesWritten);
const until = async (bytes: number) => {
  while (read < bytes) await new Promise((done) => setTimeout(done, 5));
};
await until(42);
console.log("after the settings", client.socket.bytesRead, client.socket.bytesWritten);
(await accepted).write(ping);
await until(59);
console.log("after a ping", client.socket.bytesRead, client.socket.bytesWritten);
client.destroy();
server.close();
