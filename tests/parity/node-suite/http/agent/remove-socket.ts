// An Agent's own removeSocket runs when one of its sockets closes.
import * as http from "node:http";
import * as net from "node:net";
const server = http.createServer((_req, res) => { res.setHeader("Connection", "close"); res.end("ok"); });
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as net.AddressInfo).port;
async function ask(label: string, agent: any, calls: boolean[]) {
  const status = await new Promise((resolve, reject) => {
    http.get({ host: "127.0.0.1", port, agent }, (res) => { res.resume(); res.on("end", () => resolve(res.statusCode)); }).on("error", reject);
  });
  for (let i = 0; i < 100 && calls.length === 0; i++) await new Promise((resolve) => setTimeout(resolve, 20));
  console.log(`${label}: status ${status}, called ${calls.length > 0}, with a socket ${calls[0]}`);
}
{
  const calls: boolean[] = [];
  class Tracking extends http.Agent {
    removeSocket(socket: any, options: any): void { calls.push(socket instanceof net.Socket); (super.removeSocket as any)(socket, options); }
  }
  await ask("subclass", new Tracking(), calls);
}
{
  const calls: boolean[] = [];
  const agent: any = new http.Agent();
  const builtIn = agent.removeSocket;
  agent.removeSocket = function (socket: any, options: any) { calls.push(socket instanceof net.Socket); return builtIn.call(this, socket, options); };
  await ask("assigned", agent, calls);
}
server.close();
