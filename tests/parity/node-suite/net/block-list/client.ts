// A socket with a blockList dials no address that it refuses.
import net from "node:net";
import { once } from "node:events";

const list = (...addresses: string[]) => {
  const made = new net.BlockList();
  for (const it of addresses) made.addAddress(it, net.isIPv6(it) ? "ipv6" : "ipv4");
  return made;
};
const show = (value: any) =>
  value instanceof Error
    ? `${value.name} ${(value as any).code} ${JSON.stringify(value.message)}` +
      ((value as any).errors ? ` [${(value as any).errors.map((it: any) => it.message)}]` : "")
    : String(value);

let accepted = 0;
const server = net.createServer((socket) => {
  accepted++;
  socket.on("error", () => {});
  socket.end();
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
const port = (server.address() as net.AddressInfo).port;

async function dial(label: string, make: () => any) {
  const before = accepted;
  const socket = make();
  const events: string[] = [];
  for (const name of ["lookup", "connectionAttempt", "connectionAttemptFailed", "connect", "error"]) {
    socket.on(name, (...args: any[]) => events.push(`${name}(${args.map(show)})`));
  }
  socket.resume();
  const hadError = await new Promise((done) => socket.on("close", done));
  console.log(label, hadError, accepted - before);
  for (const event of events) console.log("  " + event.replaceAll(String(port), "PORT"));
  const attempted = socket.autoSelectFamilyAttemptedAddresses;
  if (attempted) console.log("  attempted", attempted.join().replaceAll(String(port), "PORT"));
}

const local = list("127.0.0.1");
await dial("IPv4", () => net.connect({ port, host: "127.0.0.1", blockList: local } as any));
await dial("mapped", () => net.connect({ port, host: "::ffff:127.0.0.1", blockList: local } as any));
await dial("IPv6", () => net.connect({ port, host: "::1", blockList: list("::1") } as any));
await dial("allowed", () => net.connect({ port, host: "127.0.0.1", blockList: list("::1") } as any));
await dial("constructor", () => new net.Socket({ blockList: local } as any).connect(port, "127.0.0.1"));
await dial("only to connect()", () =>
  new net.Socket().connect({ port, host: "127.0.0.1", blockList: local } as any));
await dial("rule after connect", () => {
  const late = new net.BlockList();
  const socket = net.connect({ port, host: "127.0.0.1", blockList: late } as any);
  late.addAddress("127.0.0.1");
  return socket;
});
await dial("any object with check", () => {
  const socket: any = new net.Socket();
  socket.blockList = { check: (...args: any[]) => console.log("check", ...args) === undefined };
  return socket.connect(port, "127.0.0.1");
});

const named = (addresses: string[], rules: net.BlockList, autoSelectFamily: boolean) => () =>
  net.connect({
    port,
    host: "name.test",
    autoSelectFamily,
    blockList: rules,
    lookup: (_host: string, options: any, done: any) => {
      const all = addresses.map((address) => ({ address, family: net.isIP(address) }));
      process.nextTick(done, null, ...(options.all ? [all] : [all[0].address, all[0].family]));
    },
  } as any);
for (const auto of [true, false]) {
  await dial(`one address, ${auto}`, named(["127.0.0.1"], local, auto));
  await dial(`first refused, ${auto}`, named(["::1", "127.0.0.1"], list("::1"), auto));
  await dial(`all refused, ${auto}`, named(["127.0.0.1", "::1"], list("::1", "127.0.0.1"), auto));
}
await dial("last refused", named(["127.0.0.1", "::1"], list("::1"), true));
server.close();
