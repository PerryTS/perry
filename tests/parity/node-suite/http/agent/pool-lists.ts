// `sockets`, `freeSockets` and `requests` are one object each for the life of
// the Agent, and what the program puts in them counts against the limits.
import * as http from "node:http";
import * as net from "node:net";

const server = http.createServer((req, res) => res.end(`got ${req.url}`));
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as net.AddressInfo).port;
const get = (agent: any, path: string) =>
  new Promise<string>((resolve) => {
    http
      .get({ host: "127.0.0.1", port, path, agent }, (res) => {
        let text = "";
        res.on("data", (chunk) => (text += chunk));
        res.on("end", () => setImmediate(resolve, text));
      })
      .on("error", (error: any) => resolve(`error ${error.code}`));
  });
const sizes = (agent: any) =>
  ["sockets", "freeSockets", "requests"]
    .map((list) => Object.values<any[]>(agent[list]).map((entry) => entry.length))
    .map((lengths) => `[${lengths}]`)
    .join(" ");

{
  const agent: any = new http.Agent({ keepAlive: true });
  const lists = [agent.sockets, agent.freeSockets, agent.requests];
  console.log("no prototype", lists.map((list) => Object.getPrototypeOf(list) === null).join());
  agent.sockets.mine = [{ destroy: () => console.log("destroyed mine") }];
  const answer = get(agent, "/one");
  console.log("active", sizes(agent), agent.totalSocketCount);
  console.log(await answer);
  console.log("idle", sizes(agent), agent.totalSocketCount);
  console.log(
    "same objects",
    [agent.sockets, agent.freeSockets, agent.requests].map((list, i) => list === lists[i]).join(),
    Object.keys(agent.sockets).includes("mine"),
  );
  agent.destroy();
}
{
  // A placeholder takes the only place until the program takes it out.
  const agent: any = new http.Agent({ keepAlive: true, maxSockets: 1 });
  const name = agent.getName({ host: "127.0.0.1", port });
  agent.sockets[name] = ["placeholder"];
  const waiting = get(agent, "/waits");
  console.log("placeholder", sizes(agent));
  agent.sockets[name].pop();
  const answer = get(agent, "/goes");
  console.log("removed", sizes(agent));
  console.log(await answer);
  console.log(await waiting);
  agent.destroy();
}
{
  // `totalSocketCount` is a number the program may write.
  const agent: any = new http.Agent({ maxTotalSockets: 1 });
  agent.totalSocketCount++;
  get(agent, "/never");
  console.log("total", agent.totalSocketCount, sizes(agent));
}
server.close();
