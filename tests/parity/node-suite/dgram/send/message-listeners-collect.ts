// Every 'message' listener gets the message, though the ones before it allocate
// enough to collect.
import dgram from "node:dgram";

const socket = dgram.createSocket("udp4");
const got: any[] = [];
for (let i = 0; i < 3; i++) {
  socket.on("message", (message, remote) => {
    const made: any[] = [];
    for (let k = 0; k < 40000; k++) made.push({ k, text: "x" + k });
    got.push([i, message.toString(), remote.size]);
    if (i === 2) {
      socket.close();
      console.log(got);
    }
  });
}
socket.bind(0, "127.0.0.1", () => socket.send("hello", socket.address().port, "127.0.0.1"));
