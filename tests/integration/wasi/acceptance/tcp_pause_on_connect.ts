import * as net from "node:net";

// The accepted socket never starts reading. Once the write finishes,
// the process can exit with both ends of the connection open.
const server = net.createServer({ pauseOnConnect: true }, socket => {
  server.close();
  socket.write("ping", () => console.log("flushed", socket.bytesWritten));
  const guard = setTimeout(() => {
    console.log("still alive");
    process.exit(1);
  }, 5000);
  guard.unref();
});
server.listen(0, "127.0.0.1", () => {
  net.connect((server.address() as net.AddressInfo).port, "127.0.0.1").unref();
});
