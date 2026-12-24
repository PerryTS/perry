// Which requests may share a connection. One that is reused for another host or
// before its response was read would give a program somebody else's answer.
import * as http from "node:http";
import * as net from "node:net";

const listen = (server: any, host = "127.0.0.1") => new Promise<number>((done) => server.listen(0, host, () => done(server.address().port)));
type Answer = { text: string; reused: boolean };
const ask = (options: any, body?: string) => new Promise<Answer>((done) => {
  const req = http.request({ host: "127.0.0.1", ...options }, (res) => {
    let text = "";
    res.setEncoding("latin1");
    res.on("data", (part) => { text += part; });
    res.on("error", (error: any) => done({ text: `cut ${error.code} ${text}`, reused: req.reusedSocket }));
    res.on("end", () => setTimeout(done, 20, { text, reused: req.reusedSocket }));
  });
  req.on("error", (error: any) => done({ text: `error ${error.code}`, reused: req.reusedSocket }));
  req.end(body);
});
const show = (label: string, answers: Answer[]) => console.log(label, answers.map((a) => `${a.text}/${a.reused}`).join(" "));

let ids = 0;
const numbered = (name: string) => {
  const server = http.createServer((req, res) => {
    const socket: any = req.socket;
    socket.number ??= ++ids;
    let size = 0;
    req.on("data", (part) => { size += part.length; });
    req.on("end", () => {
      if (req.url === "/close") res.setHeader("Connection", "close");
      res.end(`${name}:${size}`);
    });
  });
  let opened = 0;
  server.on("connection", () => { opened++; });
  return { server, opened: () => { const n = opened; opened = 0; return n; } };
};
const one = numbered("one"), two = numbered("two");
const portOne = await listen(one.server), portTwo = await listen(two.server);

// The default agent: methods and bodies on one connection, another port on its own.
show("default", [await ask({ port: portOne }), await ask({ port: portOne, method: "POST" }, "abc"), await ask({ port: portOne })]);
console.log("connections", one.opened());
show("two ports", [await ask({ port: portTwo }), await ask({ port: portOne }), await ask({ port: portTwo })]);
console.log("connections", one.opened(), two.opened());
show("closed by the server", [await ask({ port: portOne, path: "/close" }), await ask({ port: portOne })]);
console.log("connections", one.opened());

// Another name for the same address is another key, and so is a local address.
for (const [label, extra] of [["other name", { host: "localhost", family: 4 }], ["local address", { localAddress: "127.0.0.1" }]] as [string, any][]) {
  const agent = new http.Agent({ keepAlive: true });
  show(label, [await ask({ port: portOne, agent }), await ask({ port: portOne, agent, ...extra }), await ask({ port: portOne, agent, ...extra })]);
  console.log("connections", one.opened());
  agent.destroy();
}

// A raw server: the first answer of each connection is `first`, each later one "second".
const raw = (first: string) => net.createServer((socket) => {
  let answered = 0;
  socket.on("error", () => {});
  socket.on("data", () => socket.write(answered++ === 0 ? first : "HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nsecond"));
});
const cases: [string, string][] = [
  ["complete", "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nfirst"],
  ["chunked", "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nfirst\r\n0\r\n\r\n"],
  ["http 1.0", "HTTP/1.0 200 OK\r\nContent-Length: 5\r\n\r\nfirst"],
  ["http 1.0 kept", "HTTP/1.0 200 OK\r\nConnection: keep-alive\r\nContent-Length: 5\r\n\r\nfirst"],
  ["surplus answer", "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nfirstHTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\nsmuggled"],
];
for (const [label, first] of cases) {
  const server = raw(first), port = await listen(server);
  const agent = new http.Agent({ keepAlive: true });
  show(label, [await ask({ port, agent }), await ask({ port, agent })]);
  agent.destroy();
  server.close();
}

// Not read to the end: destroyed, or still waiting for the program.
const large = http.createServer((_req, res) => { res.end("x".repeat(3_000_000)); });
let opened = 0;
large.on("connection", () => { opened++; });
const port = await listen(large);
for (const how of ["destroyed", "paused"]) {
  const agent = new http.Agent({ keepAlive: true });
  opened = 0;
  const held = await new Promise<any>((done) => {
    const req = http.get({ host: "127.0.0.1", port, agent }, (res) => res.once("data", () => {
      if (how === "destroyed") res.destroy(); else res.pause();
      setTimeout(done, 50, res);
    }));
    req.on("error", () => {});
  });
  const next = await ask({ port, agent });
  console.log(how, next.text.length, next.text.replaceAll("x", "") === "", next.reused, opened, Object.keys(agent.freeSockets).length);
  held.destroy();
  agent.destroy();
}

// maxSockets: a queued request takes the socket of a finished one, and a new one after a failure.
const limited = new http.Agent({ maxSockets: 1 });
show("queued", await Promise.all([1, 2, 3].map(() => ask({ port: portOne, agent: limited }))));
console.log("connections", one.opened());
let waiting = 0, most = 0;
const failing = net.createServer((socket) => {
  socket.on("error", () => {});
  socket.once("data", () => {
    most = Math.max(most, ++waiting);
    setTimeout(() => {
      waiting--;
      if (++opened % 2) socket.destroy();
      else socket.end("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
    }, 20);
  });
});
opened = 0;
const bad = await listen(failing);
show("after a failure", await Promise.all([1, 2, 3, 4].map(() => ask({ port: bad, agent: limited }))));
console.log("at a time", most);
process.exit(0);
