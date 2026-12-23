// An Agent is an EventEmitter: "free" for each socket that ends a request, and
// the built-in listener that keeps the socket is one the program can see.
import * as http from "node:http";
import * as https from "node:https";
import * as net from "node:net";
import { EventEmitter } from "node:events";

class Sub extends http.Agent {}
const agents: [string, any][] = [
  ["plain", new http.Agent()], ["https", new https.Agent()], ["subclass", new Sub()],
  ["http global", http.globalAgent], ["https global", https.globalAgent],
];
for (const [name, agent] of agents) {
  const got: unknown[] = [];
  const listener = function (this: any, value: unknown) { got.push(value, this === agent); };
  console.log(name, agent instanceof EventEmitter, agent.on("custom", listener) === agent);
  agent.once("custom", (value: unknown) => got.push(`once ${value}`));
  console.log(name, agent.emit("custom", 1), agent.emit("custom", 2), agent.emit("nobody"), got.join());
  console.log(name, agent.listenerCount("custom"), agent.listenerCount("free"), agent.eventNames().map(String).sort().join());
  agent.off("custom", listener);
  console.log(name, agent.listenerCount("custom"), agent.listeners("free").length);
}

const server = http.createServer((_req, res) => res.end("ok"));
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as net.AddressInfo).port;
const get = (agent: any) => new Promise<string>((resolve) => {
  const req = http.get({ host: "127.0.0.1", port, agent }, (res) => { res.resume(); res.on("end", () => setTimeout(resolve, 50, `reused ${req.reusedSocket}`)); });
  req.on("error", (error: any) => resolve(`error ${error.code}`));
});
for (const [name, agent] of [["plain", new http.Agent({ keepAlive: true })], ["subclass", new Sub({ keepAlive: true })]] as [string, any][]) {
  const seen: string[] = [];
  agent.on("free", (socket: any, options: any) => {
    seen.push(`${socket instanceof net.Socket} ${options.port === port} ${agent.getName(options) === options._agentKey} kept ${Object.keys(agent.freeSockets).length}`);
  });
  console.log(name, await get(agent), await get(agent), seen.join(" | "));
  // Without the built-in listener nobody keeps or closes the socket.
  agent.removeAllListeners("free");
  console.log(name, await get(agent), Object.keys(agent.freeSockets).length, Object.keys(agent.sockets).length);
  agent.destroy();
}
server.closeAllConnections();
server.close();
