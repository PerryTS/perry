import http2 from "node:http2";
import net from "node:net";

// A client session too holds at most 1000 acknowledgements that wait to be sent.
const frame = (type: number, flags: number, payload = Buffer.alloc(0)) => {
  const head = Buffer.alloc(9);
  head.writeUIntBE(payload.length, 0, 3);
  head[3] = type;
  head[4] = flags;
  return Buffer.concat([head, payload]);
};
const ping = frame(6, 0, Buffer.alloc(8));
const settings = frame(4, 0);
const times = (count: number, bytes: Buffer) => Buffer.concat(Array(count).fill(bytes));
const describe = (error: any) => `${error.name} ${error.code} ${error.errno} ${error.message}`;

async function run(name: string, drive: (socket: net.Socket) => void, reads: boolean) {
  const server = net.createServer((socket) => {
    socket.on("error", () => {});
    socket.setNoDelay(true);
    socket.write(Buffer.concat([settings, frame(4, 1)]));
    let begun = false;
    socket.on("data", () => {
      if (begun) return;
      begun = true;
      if (!reads) socket.pause();
      // The client has acknowledged the first SETTINGS by then.
      setTimeout(() => drive(socket), 50);
    });
  });
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
  const client = http2.connect(`http://127.0.0.1:${(server.address() as net.AddressInfo).port}`);
  const told: string[] = [];
  client.on("error", (error) => told.push(`session error ${describe(error)}, destroyed ${client.destroyed}`));
  const request = client.request({ ":path": "/" });
  request.on("error", (error) => told.push(`request error ${describe(error)}`));
  request.on("close", () => told.push(`request close ${request.rstCode}`));
  const closed = new Promise<void>((done) => {
    client.on("close", () => {
      told.push("session close");
      done();
    });
  });
  const lives = setTimeout(() => {
    told.push("lives");
    client.destroy();
  }, reads ? 300 : 20_000);
  await closed;
  clearTimeout(lives);
  await new Promise<void>((done) => server.close(() => done()));
  console.log(name);
  for (const line of told) console.log(" ", line);
}

await run("1000 settings", (socket) => socket.write(times(1000, settings)), true);
await run("1001 settings", (socket) => socket.write(times(1001, settings)), true);
await run("500 pings, 501 settings", (socket) => socket.write(Buffer.concat([times(500, ping), times(501, settings)])), true);
const unread = (one: Buffer) => (socket: net.Socket) => {
  const thousand = times(1000, one);
  let left = 1000;
  const more = () => {
    while (left-- > 0 && !socket.destroyed) if (!socket.write(thousand)) return void socket.once("drain", more);
  };
  more();
};
await run("unread pings", unread(ping), false);
await run("unread settings", unread(settings), false);
