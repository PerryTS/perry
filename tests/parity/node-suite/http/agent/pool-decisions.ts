// What decides between an idle socket, a new one and an error.
import * as http from "node:http";
import * as net from "node:net";

const servers = ["a", "b"].map((name) => http.createServer((_req, res) => res.end(name)));
for (const server of servers) await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const ports = servers.map((server) => (server.address() as net.AddressInfo).port);

function get(agent: any, port = ports[0], onSocket?: (socket: any) => void) {
  return new Promise<string>((resolve) => {
    const done = (text: string) => { clearTimeout(timer); setTimeout(resolve, 50, text); };
    const timer = setTimeout(done, 3000, "no answer");
    try {
      const req = http.get({ host: "127.0.0.1", port, agent }, (res) => {
        let body = "";
        res.on("data", (chunk) => { body += chunk; });
        res.on("end", () => done(`${body} reused ${req.reusedSocket}`));
      });
      req.on("error", (error: any) => done(`error ${error.code ?? error.message}`));
      if (onSocket) req.on("socket", onSocket);
    } catch (error: any) {
      done(`threw ${error.name}`);
    }
  });
}

{
  // The name of the kept socket comes from the options the connection had.
  class Rewriting extends http.Agent {
    createSocket(req: any, options: any, cb: any): void { (super.createSocket as any)(req, { ...options, port: ports[1] }, cb); }
  }
  const agent: any = new Rewriting({ keepAlive: true });
  console.log("rewritten port:", await get(agent), "|", await get(agent), "|", await get(agent, ports[1]));
  agent.destroy();
}
{
  const agent: any = new http.Agent({ keepAlive: true });
  agent.options = null;
  console.log("no options:", await get(agent));
  agent.destroy();
}
{
  const agent = new http.Agent({ keepAlive: true });
  console.log("destroyed with an error:", await get(agent, ports[0], (socket) => socket.destroy(new Error("mine"))));
  console.log("after it:", await get(agent));
  agent.destroy();
}
{
  // A hook decides who connects, not whether an idle socket serves.
  console.log("global:", await get(undefined));
  const prototype: any = http.Agent.prototype;
  const builtIn = prototype.createConnection;
  prototype.createConnection = (_options: any, cb: any) => { cb(new Error("blocked")); };
  console.log("hook on the prototype, same origin:", await get(undefined));
  console.log("hook on the prototype, another one:", await get(undefined, ports[1]));
  prototype.createConnection = builtIn;
  http.globalAgent.destroy();
}
{
  // A slot that a socket frees goes to a request of another origin.
  const agent = new http.Agent({ maxTotalSockets: 1 });
  console.log("another origin waits:", await Promise.all([get(agent), get(agent, ports[1]), get(agent)]));
  agent.destroy();
}
for (const server of servers) { server.closeAllConnections(); server.close(); }
