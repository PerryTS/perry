// A tls server's socket still sends after its client has called end(): what the
// data and end listeners write arrives, and with allowHalfOpen also what is
// written later.
import tls from "node:tls";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const at = (name: string) => readFileSync(fileURLToPath(new URL("../fixtures/" + name, import.meta.url)), "utf8");
const cert = at("localhost-cert.pem"), key = at("localhost-key.pem");

async function serve(options: any, listener: (socket: any) => void, clients: (once: (send: (client: any) => void) => Promise<string>) => Promise<void>) {
  let opened = 0, closed = 0;
  const server = tls.createServer({ key, cert, ...options }, (socket: any) => {
    opened++;
    socket.on("error", () => {});
    socket.on("close", () => { closed++; });
    listener(socket);
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  const port = (server.address() as any).port;
  await clients((send) => new Promise((done) => {
    const got: Buffer[] = [];
    const client: any = tls.connect({ host: "127.0.0.1", port, servername: "localhost", ca: cert }, () => send(client));
    client.on("data", (chunk: Buffer) => got.push(chunk));
    client.on("error", (error: any) => got.push(Buffer.from("[" + error.code + "]")));
    client.on("close", () => done(Buffer.concat(got).toString()));
  }));
  await new Promise<void>((done) => server.close(() => done()));
  for (let i = 0; i < 200 && closed < opened; i++) await new Promise((done) => setTimeout(done, 10));
  console.log("  server sockets left open", opened - closed);
}
const size = (text: string) => text.length > 80 ? text.length + " bytes, " + text.slice(-5) : JSON.stringify(text);
const echo = (socket: any) => {
  socket.write("hello ");
  socket.on("data", (chunk: any) => socket.write("answer to " + chunk));
  socket.on("end", () => socket.end("."));
};

console.log("one record, 200 clients");
await serve({}, echo, async (once) => {
  const seen: Record<string, number> = {};
  for (let i = 0; i < 200; i++) { const text = await once((client) => client.end("question")); seen[text] = (seen[text] ?? 0) + 1; }
  console.log(" ", JSON.stringify(seen));
});

const late: [string, (socket: any) => void][] = [
  ["async data listener", (socket) => socket.on("data", async (chunk: any) => {
    const text = await Promise.resolve("answer to " + chunk);
    socket.end(text);
  })],
  ["tick of the data listener", (socket) => socket.on("data", (chunk: any) => process.nextTick(() => socket.end("tick " + chunk)))],
  ["tick of the end listener", (socket) => {
    socket.on("data", () => {});
    socket.on("end", () => process.nextTick(() => socket.end("tick at the end")));
  }],
];
for (const maxVersion of ["TLSv1.3", "TLSv1.2"]) {
  for (const [name, listener] of late) {
    await serve({ maxVersion }, listener, async (once) => {
      const seen: Record<string, number> = {};
      for (let i = 0; i < 20; i++) { const text = await once((client) => client.end("question")); seen[text] = (seen[text] ?? 0) + 1; }
      console.log(maxVersion, name, JSON.stringify(seen));
    });
  }
}

console.log("many records");
let bytes = 0;
await serve({}, (socket) => {
  bytes = 0;
  socket.on("data", (chunk: any) => { bytes += chunk.length; });
  socket.on("end", () => socket.end("read " + bytes));
}, async (once) => {
  console.log(" ", await once((client) => { for (let i = 0; i < 50; i++) client.write("x".repeat(20000)); client.end("last"); }));
});

console.log("large answer");
await serve({}, (socket) => {
  socket.on("data", () => {});
  socket.on("end", () => { socket.write("y".repeat(6_000_000)); socket.end("done."); });
}, async (once) => console.log(" ", size(await once((client) => client.end("question")))));
await serve({}, (socket) => socket.on("data", () => socket.end("z".repeat(6_000_000) + "done.")), async (once) => {
  console.log(" ", size(await once((client) => client.end("question"))));
});

for (const allowHalfOpen of [false, true]) {
  console.log("answer after a timer, allowHalfOpen", allowHalfOpen);
  await serve({ allowHalfOpen }, (socket) => {
    socket.on("data", () => {});
    socket.on("end", () => { socket.write("now "); setTimeout(() => socket.end("later"), 20); });
  }, async (once) => console.log(" ", size(await once((client) => client.end("question")))));
}

console.log("nothing written");
await serve({}, (socket) => socket.on("data", () => {}), async (once) => console.log(" ", size(await once((client) => client.end()))));

console.log("client gone");
await serve({}, (socket) => {
  socket.on("data", () => {});
  socket.on("end", () => socket.end("y".repeat(6_000_000)));
}, async (once) => {
  await once((client) => { client.end("question"); setTimeout(() => client.destroy(), 1); });
  console.log("  next client", size(await once((client) => client.end("question"))));
});
