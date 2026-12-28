import http from "node:http";

// readableDidRead, readableAborted and aborted of a client response.
const server = http.createServer((req, res) => {
  res.write("part");
  if (req.url === "/whole") res.end();
  if (req.url === "/cut") setTimeout(() => res.destroy(), 10);
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
const port = (server.address() as any).port;
type Use = (res: http.IncomingMessage, note: (at: string) => void) => void;
const cases: [string, string, Use][] = [
  ["data", "/whole", (res, note) => { res.on("data", () => note("data")); }],
  ["resume", "/whole", (res) => { res.resume(); }],
  ["read", "/whole", (res, note) => { res.on("readable", () => { while (res.read() !== null) note("read"); }); }],
  ["destroy", "/open", (res, note) => { res.destroy(); note("destroyed"); }],
  ["destroy after data", "/open", (res, note) => { res.on("data", () => { res.destroy(); note("destroyed"); }); }],
  ["cut", "/cut", (res, note) => { res.on("data", () => note("data")); }],
  ["cut unread", "/cut", () => {}],
];
for (const [name, path, use] of cases) {
  await new Promise<void>((done) => {
    http.get({ host: "127.0.0.1", port, path, agent: false }, (res) => {
      const note = (at: string) => console.log(name, at, res.readableDidRead, res.readableAborted, res.aborted);
      note("response");
      res.on("error", () => note("error"));
      res.on("aborted", () => note("aborted"));
      res.on("end", () => note("end"));
      res.on("close", () => { note("close"); done(); });
      use(res, note);
    }).on("error", () => {});
  });
}
server.close();
server.closeAllConnections();
