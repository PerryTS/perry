// The system's answer for a name goes through the blockList too.
import net from "node:net";
import { once } from "node:events";

const list = new net.BlockList();
list.addSubnet("127.0.0.0", 8);
list.addAddress("::1", "ipv6");
let accepted = 0;
const server = net.createServer(() => accepted++);
server.listen(0, "127.0.0.1");
await once(server, "listening");
const port = (server.address() as net.AddressInfo).port;
for (const options of [{}, { family: 4 }, { autoSelectFamily: false }, { host: "" }]) {
  const socket = net.connect({ port, host: "localhost", blockList: list, ...options } as any);
  const [error] = await once(socket, "error");
  console.log(JSON.stringify(options), (error as any).code, accepted);
}
server.close();
