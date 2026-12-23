// The program can write anything into the lists of an Agent. A request then
// works or throws an ordinary error, and later requests still work.
import * as http from "node:http";
import * as net from "node:net";

const server = http.createServer((req, res) => res.end(`got ${req.url}`));
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as net.AddressInfo).port;
const get = (agent: any, path = "/") =>
  new Promise<string>((resolve) => {
    try {
      http
        .get({ host: "127.0.0.1", port, path, agent }, (res) => {
          let text = "";
          res.on("data", (chunk) => (text += chunk));
          res.on("end", () => setImmediate(resolve, text));
        })
        .on("error", (error: any) => resolve(`error ${error.code}`));
    } catch (error: any) {
      resolve(`threw ${error.name}`);
    }
  });
const name = new http.Agent().getName({ host: "127.0.0.1", port });
// An Agent that finds such a value while a socket closes throws out of its own
// listener; which ones do is not the subject here.
process.on("uncaughtException", () => {});

for (const [label, value] of [
  ["number", () => 7],
  ["string", () => "text"],
  ["object", () => ({})],
  ["array-like", () => ({ length: 5 })],
  ["length text", () => ({ length: "x", push() {}, indexOf: () => -1 })],
  ["frozen", () => Object.freeze([])],
  ["null", () => null],
] as [string, () => any][]) {
  for (const list of ["sockets", "freeSockets", "requests"]) {
    const agent: any = new http.Agent({ keepAlive: true, maxSockets: 2 });
    agent[list][name] = value();
    const first = await Promise.race([
      get(agent),
      new Promise((resolve) => setTimeout(resolve, 500, "queued")),
    ]);
    delete agent[list][name];
    console.log(label, list, first, "then", await get(agent, "/next"));
  }
}
{
  // Entries that are no sockets and no requests.
  const agent: any = new http.Agent({ keepAlive: true, maxSockets: 1 });
  agent.requests[name] = [];
  const first = get(agent, "/first");
  agent.sockets[name].length = 0;
  const second = get(agent, "/second");
  console.log("emptied", await first, await second);
  agent.destroy();
}
{
  // Everything goes while a request runs.
  const agent: any = new http.Agent({ keepAlive: true, maxSockets: 1 });
  const answers = [get(agent, "/a"), get(agent, "/b")];
  delete agent.sockets[name];
  answers.push(get(agent, "/c"));
  console.log("deleted", (await Promise.all(answers)).join());
  for (const list of [agent.sockets, agent.freeSockets, agent.requests]) {
    for (const key of Object.keys(list)) delete list[key];
  }
  console.log("again", await get(agent, "/d"));
  agent.destroy();
}
{
  // Removed by a listener of the socket that is closing.
  const agent: any = new http.Agent({ maxSockets: 1 });
  const answers = [];
  for (const path of ["/x", "/y", "/z"]) answers.push(get(agent, path));
  agent.sockets[name][0].prependListener("close", () => delete agent.sockets[name]);
  console.log("closing", (await Promise.all(answers)).join());
}
server.closeAllConnections();
server.close();
