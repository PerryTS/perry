// #17792: a CONNECT takes its socket out of the Agent, and the request queued behind it gets another.
import * as http from "node:http";

const server = http.createServer((req, res) => res.end(`answer ${req.url}`));
let opened = 0;
server.on("connection", () => opened++);
server.on("connect", (_req, socket) => {
  socket.on("error", () => {});
  socket.write("HTTP/1.1 200 OK\r\n\r\n");
  socket.on("data", (part) => socket.end(`echo ${part}`));
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as any;
const count = (lists: any) => Object.values(lists).reduce((sum: number, list: any) => sum + list.length, 0);

for (const heard of [true, false]) {
  opened = 0;
  const agent = new http.Agent({ keepAlive: true, maxSockets: 1 });
  let tunnel: any;
  const connect = http.request({ host: "127.0.0.1", port, agent, method: "CONNECT", path: "a.test:443" });
  connect.on("response", () => console.log("response"));
  connect.on("error", (error) => console.log("error", error.message));
  if (heard) connect.on("connect", (_res, socket) => (tunnel = socket));
  const closed = new Promise<void>((done) => connect.on("close", () => done()));
  connect.end();
  const answers = await Promise.all(
    ["/one", "/two"].map(
      (path) =>
        new Promise<string>((done) => {
          const req = http.get({ host: "127.0.0.1", port, agent, path }, (res) => {
            let text = "";
            res.on("data", (part) => (text += part));
            res.on("end", () => done(`${text} ${req.reusedSocket} ${req.socket === tunnel}`));
          });
          req.on("error", (error) => done(`error ${error.message}`));
        }),
    ),
  );
  await closed;
  await new Promise((done) => setTimeout(done, 20));
  console.log(heard ? "with a listener" : "without one", answers.join(", "), "opened", opened);
  console.log("sockets", count(agent.sockets), "free", count(agent.freeSockets), "queued", count(agent.requests));
  if (tunnel) {
    let text = "";
    tunnel.on("data", (part: any) => (text += part));
    const ended = new Promise<void>((done) => tunnel.on("close", () => done()));
    tunnel.write("hello");
    await ended;
    console.log("tunnel", text);
  }
  agent.destroy();
}
process.exit(0);
