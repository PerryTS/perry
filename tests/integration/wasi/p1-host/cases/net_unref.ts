import * as net from "node:net";

// The host delays lookup so the connect is still pending at unref().
const socket = net.connect(Number(process.env.PEER_PORT), "localhost");
socket.unref();
socket.on("connect", () => {
  // Each request must keep the loop alive on its own.
  socket.write("ping", () => {
    console.log("flushed", socket.bytesWritten);
    socket.end(() => console.log("finished"));
  });
});
