// The errors of bind and send have errno, address and port as own properties.
import dgram from "node:dgram";

const ports = new Map<number, string>();
function show(name: string, e: any) {
  let text = JSON.stringify([e.message, Object.entries(e).map(([k, v]) => [k, v ?? null])]);
  for (const [port, label] of ports) text = text.replaceAll(String(port), label);
  console.log(name, text);
}
const failed = (socket: dgram.Socket, start: () => void) =>
  new Promise<void>((resolve) => {
    socket.on("error", (e) => {
      show("event", e);
      resolve();
    });
    start();
  });
const sent = (name: string, socket: dgram.Socket, ...to: any[]) =>
  new Promise<void>((resolve) =>
    (socket.send as any)(Buffer.alloc(70_000), ...to, (e: Error) => {
      show(name, e);
      resolve();
    }),
  );

const first = dgram.createSocket("udp4");
await new Promise<void>((resolve) => first.bind(0, "127.0.0.1", resolve));
ports.set(first.address().port, "PORT");
const second = dgram.createSocket("udp4");
await failed(second, () => second.bind(first.address().port, "127.0.0.1"));
const elsewhere = dgram.createSocket("udp4");
await failed(elsewhere, () => elsewhere.bind(0, "192.0.2.1"));

await sent("address", first, 9, "127.0.0.1");
await sent("name", first, 9, "localhost");
first.close();

const connected = dgram.createSocket("udp4");
await new Promise<void>((resolve) => connected.connect(9, "127.0.0.1", resolve));
await sent("connected", connected);
connected.close();
