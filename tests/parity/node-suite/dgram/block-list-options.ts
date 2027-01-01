// receiveBlockList drops a datagram; sendBlockList fails a send or a connect.
import dgram from "node:dgram";
import net from "node:net";
import { once } from "node:events";

const loopback = new net.BlockList();
loopback.addSubnet("127.0.0.0", 8);
const open = async (options: any = {}) => {
  const socket = dgram.createSocket({ type: "udp4", ...options });
  const listening = once(socket, "listening");
  socket.bind(0, "127.0.0.1");
  await listening;
  return socket;
};
const show = (error: any) => (error ? `${error.name} ${error.code} ${error.message}` : "sent");
const send = (from: dgram.Socket, text: string, port: number, host: string) =>
  new Promise<string>((done) => from.send(text, port, host, (error) => done(show(error))));

const rules: any = new net.BlockList();
rules.addAddress("127.0.0.1");
const receiver = await open({ receiveBlockList: rules });
const plain = await open();
receiver.on("message", () => console.log("not expected"));
console.log("to a receiver with a list", await send(plain, "one", receiver.address().port, "127.0.0.1"));

const target = await open();
const messages: string[] = [];
target.on("message", (message) => messages.push(String(message)));
const sender = await open({ sendBlockList: loopback });
sender.on("error", (error) => console.log("error event", show(error)));
const port = target.address().port;
sender.send("silent", port, "127.0.0.1");
console.log("address", await send(sender, "two", port, "127.0.0.1"));
console.log("name", await send(sender, "three", port, "localhost"));
console.log("connect", await new Promise((done) => (sender as any).connect(port, "127.0.0.1", (error: any) => done(show(error)))));
const failed = once(sender, "error");
sender.connect(port, "127.0.0.1");
await failed;
const unbound = dgram.createSocket({ type: "udp4", sendBlockList: loopback });
let listening = false;
unbound.on("listening", () => (listening = true));
const refused = await new Promise((done) => (unbound as any).connect(port, "127.0.0.1", (error: any) => done(show(error))));
console.log("unbound connect", refused, "listening", listening, unbound.address().port > 0);
const allowed = await open({ sendBlockList: new net.BlockList() });
const arrived = once(target, "message");
console.log("allowed", await send(allowed, "four", port, "127.0.0.1"));
await arrived;
console.log(messages.join());
for (const socket of [receiver, plain, target, sender, unbound, allowed]) socket.close();
