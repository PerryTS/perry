// The socket of a client session tells both ends of its connection.
import http2 from "node:http2";

const server = http2.createServer();
server.listen(0, "127.0.0.1");
await new Promise((resolve) => server.on("listening", resolve));
const port = (server.address() as any).port;
const session = http2.connect("http://127.0.0.1:" + port);
await new Promise((resolve) => session.on("connect", resolve));
const socket = session.socket;
console.log(socket.remotePort === port, socket.remoteAddress, socket.remoteFamily);
console.log(typeof socket.localPort, socket.localPort !== port, socket.localAddress, socket.localFamily);
console.log(socket.destroyed, socket.connecting, socket.readable, socket.writable);
session.close();
server.close();
