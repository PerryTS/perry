// The 'close' of a socket that a timer destroys comes at the end of that turn
// of the loop, before a timer that is due by then.
import * as http from "node:http";
import * as net from "node:net";

const server = net.createServer((socket) => { socket.on("error", () => {}); socket.resume(); });
server.listen(0, "127.0.0.1", () => {
  const { port } = server.address() as net.AddressInfo;
  const round = (name: string, subject: any, next: () => void) => {
    const seen: string[] = [];
    for (const event of ["error", "close"]) subject.on(event, () => seen.push(event));
    setTimeout(() => {
      subject.destroy();
      setImmediate(() => seen.push("immediate"));
      setTimeout(() => seen.push("timer"), 1);
      const start = Date.now();
      while (Date.now() - start < 10);
      setTimeout(() => { console.log(name, seen.join()); next(); }, 50);
    }, 50);
  };
  round("socket", net.connect(port, "127.0.0.1"), () => {
    const request = http.request({ host: "127.0.0.1", port, agent: false, method: "POST" });
    request.end("body");
    round("request", request, () => server.close());
  });
});
