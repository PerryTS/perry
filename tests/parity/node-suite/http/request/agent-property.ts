import * as http from "node:http";
import * as net from "node:net";

const server = http.createServer((req, res) => res.end(req.headers.host));
server.listen(0, "127.0.0.1", async () => {
  const port = (server.address() as any).port;
  const get = (options: any) =>
    new Promise<any>((resolve, reject) => {
      const req: any = http.get({ host: "127.0.0.1", ...options }, (res) => {
        const sameSocket = req.socket === res.socket;
        let body = "";
        res.setEncoding("utf8");
        res.on("data", (chunk) => body += chunk);
        res.on("end", () => resolve({ req, body, sameSocket }));
      });
      req.on("error", reject);
    });

  const agent: any = new http.Agent({ defaultPort: port } as any);
  const own = await get({ agent });
  console.log("own agent:", own.req.agent === agent, "host:", own.body);

  const off = await get({ agent: false, port });
  console.log(
    "agent false:",
    off.req.agent instanceof http.Agent,
    off.req.agent === off.req.agent,
    off.req.agent === http.globalAgent,
  );

  const createConnection = () => net.connect(port, "127.0.0.1");
  console.log("createConnection:", (await get({ createConnection, port })).req.agent);

  const plain = await get({ port });
  console.log("global agent:", plain.req.agent === http.globalAgent);
  console.log("same socket:", plain.sameSocket);
  console.log(
    "classes:",
    plain.req instanceof http.ClientRequest,
    plain.req instanceof http.OutgoingMessage,
  );

  agent.destroy();
  server.close();
  server.closeAllConnections();
});
