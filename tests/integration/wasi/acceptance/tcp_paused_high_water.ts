import * as net from "node:net";

// A paused socket reads to its high-water mark and stops; resuming it delivers
// the rest of the peer's bytes and its end, once each.
const SIZE = 1 << 20;
const server = net.createServer(peer => {
  let seen = 0;
  peer.on("data", data => { seen += data.length; });
  peer.on("end", () => { console.log("server saw", seen); peer.end(); });
});
server.listen(0, "127.0.0.1", () => {
  const receiver = net.createServer(peer => {
    peer.pause();
    let observing = false;
    peer.on("readable", () => {
      if (observing) return;
      observing = true;
      setTimeout(() => {
        console.log("held", peer.readableLength > 0, peer.readableLength < SIZE);
        peer.removeAllListeners("readable");
        let total = 0;
        let wrong = 0;
        peer.on("data", data => {
          for (let i = 0; i < data.length; i++) if (data[i] !== (total + i) % 251) wrong++;
          total += data.length;
        });
        peer.on("end", () => {
          console.log("received", total, wrong);
          receiver.close();
          server.close();
        });
        peer.resume();
      }, 100);
    });
  });
  receiver.listen(0, "127.0.0.1", () => {
    const client = net.connect((receiver.address() as net.AddressInfo).port, "127.0.0.1");
    const bytes = Buffer.alloc(SIZE);
    for (let i = 0; i < SIZE; i++) bytes[i] = i % 251;
    client.end(bytes);
    const other = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
    other.end("ping");
  });
});
