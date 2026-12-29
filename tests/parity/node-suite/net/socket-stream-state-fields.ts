// The fields of `_readableState` and `_writableState` that libraries read.
import net from "node:net";

const show = (name: string, socket: any) => {
  const { length, endEmitted, objectMode, highWaterMark } = socket._readableState;
  const out = socket._writableState;
  console.log(name, [length, endEmitted, objectMode, highWaterMark]);
  console.log(name, [out.length, out.finished, out.objectMode, out.highWaterMark]);
};

const server = net.createServer((socket) => {
  socket.pause();
  setTimeout(() => {
    socket.read(0);
    show("buffered", socket);
    socket.on("close", () => show("closed", socket));
    socket.resume();
    socket.on("end", () => server.close());
  }, 50);
});
server.listen(0, "127.0.0.1", () => {
  const client = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
  show("new", client);
  client.end("hello");
});
