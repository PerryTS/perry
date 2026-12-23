import http from "node:http";
import net from "node:net";

// `100 Continue` is the `checkContinue` listener's to send. A response without
// it closes the connection, because the client may never send the body.
const server = http.createServer((req, res) => {
  req.resume();
  req.on("end", () => res.end("accepted"));
});
const post = "POST / HTTP/1.1\r\nHost: a\r\nExpect: 100-continue\r\nContent-Length: 2\r\n\r\n";
const send = (request = post) =>
  new Promise<void>((done) => {
    let got = "";
    let sent = false;
    const socket = net.connect((server.address() as any).port, "127.0.0.1");
    socket.on("data", (chunk) => {
      got += chunk;
      if (!sent && got.includes("100 Continue")) {
        sent = true;
        socket.write("hi");
      }
    });
    const finish = () => {
      clearTimeout(timer);
      const lines = got.split("\r\n").filter((line) => !/^(Date|Content-Length):/.test(line));
      console.log(JSON.stringify(lines));
      socket.destroy();
      done();
    };
    socket.on("end", () => ((got += "\r\nended"), finish()));
    const timer = setTimeout(finish, 200);
    socket.write(request);
  });

await new Promise<void>((done) => server.listen(0, done));
await send();
server.on("checkContinue", (req, res) => {
  res.writeHead(417);
  res.end();
});
await send();
server.removeAllListeners("checkContinue");

// An upgrade request waits for `100 Continue` too, unless a listener takes it.
const upgrade = post.replace("Expect", "Connection: Upgrade\r\nUpgrade: x\r\nExpect");
await send(upgrade);
server.on("upgrade", (req, socket, head) => {
  console.log("upgrade", head.length);
  socket.end("taken over");
});
await send(upgrade);
server.close();
server.closeAllConnections();
