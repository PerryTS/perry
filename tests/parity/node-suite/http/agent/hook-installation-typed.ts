// An Agent whose class the compiler knows answers for its hooks like any object:
// what is assigned reads back, is called, and decides who connects.
import * as http from "node:http";
import * as https from "node:https";
import type { AddressInfo } from "node:net";

let connections = 0;
const server = http.createServer((_req, res) => res.end("ok"));
server.on("connection", () => connections++);
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as AddressInfo).port;

function ask(label: string, agent: any) {
  return new Promise<void>((resolve) => {
    const before = connections;
    const done = (outcome: string) => {
      console.log(`${label}: ${outcome}, connections ${connections - before}`);
      resolve();
    };
    try {
      const req = http.get({ host: "127.0.0.1", port, agent }, (res) => {
        res.resume();
        res.on("end", () => done(`status ${res.statusCode}`));
      });
      req.on("error", (error) => done(`error ${error.message}`));
    } catch (error: any) {
      done(`threw ${error.code ?? error.message}`);
    }
  });
}

const block: any = () => {
  throw new Error("blocked");
};
{
  const agent = new http.Agent();
  const builtIn = http.Agent.prototype.createConnection;
  console.log("inherited", agent.createConnection === builtIn, typeof (agent as any).createSocket);
  agent.createConnection = block;
  console.log("own", agent.createConnection === block, Object.keys(agent).includes("createConnection"));
  await ask("createConnection", agent);
}
for (const value of [null, undefined, "text"] as any[]) {
  const agent = new http.Agent();
  agent.createConnection = value;
  console.log("reads back", agent.createConnection === value);
  await ask(`createConnection ${value}`, agent);
}
for (const value of [block, null]) {
  const agent = new http.Agent();
  (agent as any).createSocket = value;
  console.log("reads back", (agent as any).createSocket === value);
  await ask(`createSocket ${typeof value}`, agent);
}
for (const value of [block, null]) {
  const agent = new http.Agent();
  (agent as any).addRequest = value;
  await ask(`addRequest ${typeof value}`, agent);
}
{
  const agent = new http.Agent();
  agent.getName = () => "mine";
  console.log(agent.getName({} as any), agent.getName === http.Agent.prototype.getName);
  await ask("getName", agent);
}
{
  const agent = new http.Agent();
  Object.assign(agent, { createConnection: block, getName: () => "assigned" });
  console.log(agent.createConnection === block, agent.getName({} as any));
  await ask("Object.assign", agent);
}
{
  const agent = new http.Agent();
  const proto = { __proto__: http.Agent.prototype, createConnection: block, getName: () => "proto" };
  Object.setPrototypeOf(agent, proto);
  console.log(agent.createConnection === block, agent.getName({} as any));
  await ask("setPrototypeOf", agent);
}
{
  const agent = new https.Agent();
  console.log("https", agent.createConnection === https.Agent.prototype.createConnection);
  agent.createConnection = block;
  agent.getName = () => "secure";
  console.log("https", agent.createConnection === block, agent.getName({} as any));
}
{
  const agent = new http.Agent();
  console.log(agent.destroy(), agent.destroy() === undefined);
  agent.destroy = (() => "replaced") as any;
  console.log(agent.destroy());
}
server.closeAllConnections();
server.close();
