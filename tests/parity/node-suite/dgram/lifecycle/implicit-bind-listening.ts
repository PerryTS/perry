// The first send or connect binds the socket, which emits 'listening' once.
import dgram from "node:dgram";

const run = (label: string, start: (socket: dgram.Socket, log: string[], done: () => void) => void) =>
  new Promise<void>((finished) => {
    const log: string[] = [];
    const socket = dgram.createSocket("udp4");
    socket.on("listening", () => log.push(`listening ${socket.address().port > 0}`));
    socket.on("close", () => {
      console.log(label, log.join());
      finished();
    });
    start(socket, log, () => socket.close());
  });

await run("send", (socket, log, done) =>
  socket.send("x", 9, "127.0.0.1", () => {
    log.push("sent");
    socket.send("x", 9, "127.0.0.1", () => {
      log.push("sent");
      done();
    });
  }),
);
await run("connect", (socket, log, done) =>
  socket.connect(9, "127.0.0.1", () => {
    log.push("connected");
    done();
  }),
);
await run("bind", (socket, log, done) =>
  socket.bind(0, "127.0.0.1", () => socket.send("x", 9, "127.0.0.1", () => {
    log.push("sent");
    done();
  })),
);
await run("closed by its listener", (socket, log) => {
  socket.on("listening", () => socket.close());
  socket.connect(9, "127.0.0.1", () => log.push("not expected"));
});
