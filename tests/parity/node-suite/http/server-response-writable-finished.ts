// A server response's writableFinished turns true when the socket has taken
// the last chunk (node's onFinish), before 'finish', and stays true after.
import * as http from "node:http";

const log: string[] = [];
const server = http.createServer((_req, res) => {
  res.on("finish", () => log.push("finish " + res.writableFinished));
  res.on("close", () => log.push("close " + res.writableFinished));
  res.end("ok", () => log.push("end callback " + res.writableFinished));
  log.push("after end " + res.writableFinished);
});

server.listen(0, "127.0.0.1", () => {
  const port = (server.address() as { port: number }).port;
  http.get({ host: "127.0.0.1", port, path: "/" }, (res) => {
    res.resume();
    res.on("end", () => {
      server.close(() => {
        for (const line of log) console.log(line);
      });
    });
  });
});
