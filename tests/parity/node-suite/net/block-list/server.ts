// A server with a blockList closes a refused connection without an event.
import net from "node:net";
import { once } from "node:events";

const list = (fill: (list: net.BlockList) => void) => {
  const made = new net.BlockList();
  fill(made);
  return made;
};
const loopback = list((it) => it.addSubnet("127.0.0.0", 8));

type Setup = {
  options?: any;
  at?: string;
  from?: string;
  ready?: (server: any) => void;
};

async function visit(label: string, { options = {}, at = "127.0.0.1", from = at, ready }: Setup) {
  const events: string[] = [];
  const server: any = net.createServer(options, (socket) => {
    events.push("connection");
    socket.on("error", () => {});
    socket.end("hello");
  });
  server.on("drop", (data: any) => {
    const { localPort, remotePort, ...rest } = data;
    events.push(`drop ${JSON.stringify(rest)} ${localPort === port} ${remotePort > 0}`);
  });
  server.listen(0, at);
  await once(server, "listening");
  const port = server.address().port;
  ready?.(server);
  const client = net.connect({ port, host: from });
  let text = "";
  client.on("data", (chunk) => (text += chunk));
  client.on("error", () => {});
  await once(client, "close");
  server.close();
  await once(server, "close");
  console.log(label, "|", events.join(", ") || "no event", "|", JSON.stringify(text));
  return server;
}

await visit("no list", {});
const server = await visit("subnet", { options: { blockList: loopback } });
console.log("own property", Object.hasOwn(server, "blockList"), server.blockList === loopback);
await visit("address", { options: { blockList: list((it) => it.addAddress("127.0.0.1")) } });
await visit("range", { options: { blockList: list((it) => it.addRange("127.0.0.1", "127.0.0.9")) } });
await visit("another address", { options: { blockList: list((it) => it.addAddress("127.0.0.2")) } });
await visit("IPv6", { options: { blockList: list((it) => it.addAddress("::1", "ipv6")) }, at: "::1" });
await visit("IPv4 peer of an IPv6 server", { options: { blockList: loopback }, at: "::", from: "127.0.0.1" });
await visit("mapped rule", {
  options: { blockList: list((it) => it.addAddress("::ffff:127.0.0.1", "ipv6")) },
});
await visit("rule after listen", {
  options: { blockList: new net.BlockList() },
  ready: (it) => it.blockList.addAddress("127.0.0.1"),
});
await visit("list after listen", { ready: (it) => (it.blockList = loopback) });
await visit("list removed", { options: { blockList: loopback }, ready: (it) => (it.blockList = null) });
await visit("pauseOnConnect", { options: { blockList: loopback, pauseOnConnect: true } });
await visit("maxConnections comes first", {
  options: { blockList: loopback },
  ready: (it) => (it.maxConnections = 0),
});
await visit("room left", { options: { blockList: loopback }, ready: (it) => (it.maxConnections = 1) });
