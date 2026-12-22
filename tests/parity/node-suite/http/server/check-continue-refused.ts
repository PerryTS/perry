import http from "node:http";
import net from "node:net";

// `100 Continue` is the `checkContinue` listener's to send. A response without
// it closes the connection, because the client may never send the body.
const server = http.createServer((req, res) => {
  req.resume();
  req.on("end", () => res.end("accepted"));
});
const post = "POST / HTTP/1.1\r\nHost: a\r\nExpect: 100-continue\r\nContent-Length: 2\r\n\r\n";
const send = () =>
  new Promise<void>((done) => {
    let got = "";
    const socket = net.connect((server.address() as any).port, "127.0.0.1");
    socket.on("data", (chunk) => {
      got += chunk;
      if (String(chunk).includes("100 Continue")) socket.write("hi");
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
    socket.write(post);
  });

await new Promise<void>((done) => server.listen(0, done));
await send();
server.on("checkContinue", (req, res) => {
  res.writeHead(417);
  res.end();
});
await send();
server.close();
server.closeAllConnections();
