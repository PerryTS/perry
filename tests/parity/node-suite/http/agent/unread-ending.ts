// A connection whose end or surplus data nobody has read yet serves no other
// request: neither one of the queue nor a later one.
import * as http from "node:http";
import * as net from "node:net";
import { once } from "node:events";

const answer = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok";
const peers: net.Socket[] = [];
const server = net.createServer((socket) => {
  socket.on("error", () => {});
  socket.on("data", () => { peers.push(socket); socket.write(answer); });
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
const { port } = server.address() as net.AddressInfo;
let opened = 0;
server.on("connection", () => { opened++; });

// The peer acts and the kernel gets it before the event loop reads again.
const now = (act: (socket: any) => void) => {
  act(peers.pop());
  const until = Date.now() + 30;
  while (Date.now() < until);
};
const acts: [string, (socket: any) => void][] = [
  ["surplus data", (socket) => socket.write("HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nbad")],
  ["nothing", () => {}],
];
const ask = (agent: http.Agent, atEnd = () => {}) =>
  new Promise<string>((done) => {
    let events = "";
    const request = http.get({ host: "127.0.0.1", port, agent }, (response) => {
      let text = "";
      response.setEncoding("latin1").on("data", (part) => { text += part; });
      response.on("end", () => { events += text; atEnd(); });
    });
    request.on("error", (error: any) => { events += error.code; });
    request.on("close", () => done(`${events}/${request.reusedSocket}`));
  });

for (const [name, act] of acts) {
  for (const scheduling of ["fifo", "lifo"] as const) {
    const agent = new http.Agent({ keepAlive: true, maxSockets: 1, scheduling });
    opened = 0;
    const queued = await Promise.all([ask(agent, () => now(act)), ask(agent), ask(agent)]);
    console.log("queued", name, scheduling, queued.join(" "), "connections", opened);
    agent.destroy();
  }
  const agent = new http.Agent({ keepAlive: true });
  opened = 0;
  const first = await ask(agent);
  await new Promise((resolve) => setTimeout(resolve, 20));
  const idle = Object.values(agent.freeSockets).flat().length;
  now(act);
  console.log("idle", name, idle, first, await ask(agent), "connections", opened);
  agent.destroy();
}

// Many at once, each answered on a connection that ends with its answer.
const short = net.createServer((socket) => {
  socket.on("error", () => {});
  socket.once("data", () => socket.end(answer));
});
short.listen(0, "127.0.0.1");
await once(short, "listening");
for (const maxSockets of [1, 5]) {
  const agent = new http.Agent({ keepAlive: true, maxSockets });
  let served = 0;
  await Promise.all(Array.from({ length: 30 }, () => new Promise<void>((done) => {
    const target = { host: "127.0.0.1", port: (short.address() as net.AddressInfo).port, agent };
    const request = http.get(target, (response) => {
      response.resume();
      response.on("end", () => { served++; now(() => {}); });
    });
    request.on("error", () => {});
    request.on("close", () => done());
  })));
  console.log("served", served, "waiting", Object.keys(agent.requests).length);
}
process.exit(0);
