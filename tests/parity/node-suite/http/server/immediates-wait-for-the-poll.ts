// What a request handler plans with setImmediate or setTimeout runs after all
// requests that arrived together, not between two of them. Its ticks and promise
// jobs do run before the next request.
import http from "node:http";
import net from "node:net";

const CONNECTIONS = 4;
const log: string[] = [];
let round = 0;
let planned = false;
let left = 0;

function busy(milliseconds: number) {
  const until = performance.now() + milliseconds;
  while (performance.now() < until);
}

const server = http.createServer((req, res) => {
  const id = req.url!.slice(1);
  log.push("request");
  process.nextTick(() => log.push("tick"));
  Promise.resolve().then(() => log.push("job"));
  const answer = () => {
    log.push("end");
    if (!planned) {
      planned = true;
      // Due long before the last request has been handled.
      setTimeout(() => log.push("timeout"), 1);
      setImmediate(() => log.push("immediate"));
    }
    busy(5);
    setImmediate(() => setTimeout(() => res.end(id), 20));
  };
  if (req.method === "POST") {
    req.on("data", () => log.push("data"));
    req.on("end", answer);
  } else answer();
});

server.listen(0, "127.0.0.1", async () => {
  const port = (server.address() as net.AddressInfo).port;
  const sockets: net.Socket[] = [];
  for (let i = 0; i < CONNECTIONS; i++) {
    const socket = net.connect(port, "127.0.0.1");
    await new Promise<void>((done) => socket.once("connect", () => done()));
    socket.on("data", (bytes) => {
      if (!String(bytes).includes("\r\n\r\n") || --left > 0) return;
      const last = log.lastIndexOf("end");
      const early = log.slice(0, last).filter((x) => x === "immediate" || x === "timeout");
      console.log(round, "handled together:", log.filter((x) => x === "request").length);
      console.log(round, "ran between requests:", early.length === 0 ? "nothing" : early.join(" "));
      console.log(round, "order:", log.slice(0, last + 1).join(" "));
      console.log(round, "after:", log.slice(last + 1).filter((x) => x === "immediate" || x === "timeout").sort().join(" "));
      next();
    });
    sockets.push(socket);
  }
  // The server has accepted all of them before the first round.
  setTimeout(next, 100);

  function next() {
    round++;
    if (round > 2) {
      for (const socket of sockets) socket.destroy();
      server.close(() => console.log("closed"));
      return;
    }
    log.length = 0;
    planned = false;
    left = CONNECTIONS;
    const request = round === 1
      ? (i: number) => `GET /${i} HTTP/1.1\r\nHost: x\r\n\r\n`
      : (i: number) => `POST /${i} HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\r\nab`;
    sockets.forEach((socket, i) => socket.write(request(i)));
    // All of them have arrived when the server looks again.
    busy(30);
  }
});
