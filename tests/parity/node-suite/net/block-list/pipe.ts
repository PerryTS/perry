// A pipe has no address, so a blockList says nothing about it.
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { once } from "node:events";

const everything = new net.BlockList();
everything.addSubnet("0.0.0.0", 0);
everything.addSubnet("::", 0, "ipv6");
const name = `perry-block-list-${process.pid}`;
const at = process.platform === "win32" ? `\\\\.\\pipe\\${name}` : path.join(os.tmpdir(), name);
const server = net.createServer({ blockList: everything } as any, (socket) => socket.end("through"));
server.listen(at);
await once(server, "listening");
const socket = net.connect({ path: at, blockList: everything } as any);
let text = "";
socket.on("data", (chunk) => (text += chunk));
await once(socket, "close");
console.log(text);
server.close();
