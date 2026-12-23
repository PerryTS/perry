// A request that waits for `maxSockets` connects when a slot frees. The Agent's
// method at that moment is the one that connects, so an address filter
// installed meanwhile applies: the server must see no second connection.
import * as http from "node:http";
import * as net from "node:net";

let connections = 0;
const server = http.createServer((req, res) => {
  res.setHeader("Connection", "close");
  setTimeout(() => res.end(`${req.method} ${req.url} ${req.headers.host === `127.0.0.1:${port}`}`), 30);
});
server.on("connection", () => connections++);
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as net.AddressInfo).port;

function ask(label: string, agent: any, target: any) {
  return new Promise<void>((resolve) => {
    const req = http.get(target, { agent }, (res) => {
      let body = "";
      res.on("data", (chunk) => (body += chunk));
      res.on("end", () => {
        console.log(`${label}: ${res.statusCode} ${body}`);
        resolve();
      });
    });
    req.on("error", (error: any) => {
      console.log(`${label}: ${error.name} ${error.message}`);
      resolve();
    });
  });
}

const refuse = (_options: any, callback: any) => {
  callback(new Error("blocked address"));
};
const open = (options: any) => {
  const { host, port: to, path, _agentKey: key } = options;
  console.log("opens", host, to === port, path, key === `127.0.0.1:${port}:`);
  return net.connect(to, host);
};
const changes: [string, (agent: any) => void][] = [
  ["nothing", () => {}],
  ["createConnection", (agent) => (agent.createConnection = refuse)],
  ["createConnection returns", (agent) => (agent.createConnection = open)],
  ["createSocket", (agent) => (agent.createSocket = (_req: any, _options: any, done: any) =>
    done(new Error("no socket")))],
  ["setPrototypeOf", (agent) =>
    Object.setPrototypeOf(agent, { __proto__: http.Agent.prototype, createConnection: refuse })],
  ["addRequest", (agent) => (agent.addRequest = null)],
];
for (const [label, change] of changes) {
  const before = connections;
  const agent = new http.Agent({ maxSockets: 1 });
  const url = `http://127.0.0.1:${port}/`;
  const all = [ask("first", agent, url), ask("queued", agent, `${url}a?b=1`)];
  change(agent);
  await Promise.all(all);
  console.log(`${label}: connections ${connections - before}`);
}
{
  const before = connections;
  const builtIn = (http.Agent.prototype as any).createConnection;
  const agent = new http.Agent({ maxSockets: 1 });
  const url = `http://127.0.0.1:${port}/`;
  const all = [ask("first", agent, url), ask("queued", agent, url)];
  (http.Agent.prototype as any).createConnection = refuse;
  await Promise.all(all);
  (http.Agent.prototype as any).createConnection = builtIn;
  console.log(`prototype: connections ${connections - before}`);
}
server.close();
