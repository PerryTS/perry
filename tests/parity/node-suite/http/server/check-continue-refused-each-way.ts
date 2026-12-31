import http from "node:http";
import net from "node:net";

// A `checkContinue` listener that answers without `100 Continue` closes the
// connection, whichever calls make the answer.
const next = "GET /next HTTP/1.1\r\nHost: a\r\n\r\n";
const answers: Record<string, (res: http.ServerResponse) => void> = {
  "/number": (res) => res.writeHead(401, { "Content-Length": 2 }).end("no"),
  "/string": (res) => res.writeHead(413, { "content-length": "2", "x-a": "b" }).end("no"),
  "/bytes": (res) => res.writeHead(200, { "Content-Length": 2 }).end(Buffer.from("no")),
  "/empty": (res) => res.writeHead(401, { "Content-Length": 0 }).end(),
  "/later": (res) => {
    res.writeHead(200, { "Content-Length": 2 });
    setTimeout(() => res.end("no"), 5);
  },
  "/plain": (res) => res.end("no"),
  "/plain-bytes": (res) => res.end(Buffer.from("no")),
  "/plain-empty": (res) => res.end(),
  "/status": (res) => {
    res.statusCode = 417;
    res.end("no");
  },
  "/header": (res) => res.setHeader("X-A", "a").end("no"),
  "/header-length": (res) => res.setHeader("Content-Length", 2).end("no"),
  "/header-status": (res) => {
    res.statusCode = 401;
    res.setHeader("X-A", "a");
    res.setHeader("content-length", "2");
    res.end("no");
  },
  "/header-later": (res) => {
    res.setHeader("X-A", "a");
    setTimeout(() => res.end("no"), 5);
  },
  "/continued-plain": (res) => {
    res.writeContinue();
    res.setHeader("X-A", "a");
    res.end("yes");
  },
  "/continued": (res) => {
    res.writeContinue();
    res.writeHead(200, { "Content-Length": 3 }).end("yes");
  },
};
const served: string[] = [];
const server = http.createServer((req, res) => {
  served.push(req.url!);
  res.writeHead(200, { "Content-Length": 4 }).end("next");
});
server.on("checkContinue", (req, res) => {
  req.on("data", (chunk: Buffer) => served.push(`${req.url} read ${chunk}`));
  answers[req.url!](res);
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));

for (const url of Object.keys(answers)) {
  for (const framing of [`Content-Length: ${next.length}`, "Transfer-Encoding: chunked"]) {
    if (url.startsWith("/continued") && framing.startsWith("Transfer")) continue;
    let got = "";
    let sent = false;
    await new Promise<void>((done) => {
      const socket = net.connect((server.address() as any).port, "127.0.0.1", () =>
        socket.write(`POST ${url} HTTP/1.1\r\nHost: a\r\nExpect: 100-continue\r\n${framing}\r\n\r\n`));
      const timer = setTimeout(() => ((got += "\r\nstill open"), socket.destroy()), 300);
      socket.on("data", (chunk) => {
        got += chunk;
        if (!sent && /HTTP\/1.1 [2-4]/.test(got)) {
          sent = true;
          // The next request, as long as the body that was declared.
          socket.write(next);
        }
      });
      socket.on("error", () => {});
      socket.on("close", () => (clearTimeout(timer), done()));
    });
    // The order of the fields is another matter.
    const lines = got.split("\r\n").filter((line) => line && !/^(Date|Keep-Alive):/.test(line));
    console.log(url, framing.split(":")[0], JSON.stringify(lines.sort()));
  }
}
console.log(served);
server.close();
server.closeAllConnections();
