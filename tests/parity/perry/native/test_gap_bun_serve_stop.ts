// `server.stop()` lets the responses in progress finish and closes the other
// connections; `server.stop(true)` cuts them (#17884). Node has no Bun.serve,
// so the expected output is committed.
import * as net from "node:net";

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const SIZE = 16_000_000;
const large = () => "x".repeat(SIZE);
const stream = () =>
  new ReadableStream({
    async start(c) {
      c.enqueue("st");
      await sleep(150);
      c.enqueue("ream");
      c.close();
    },
    cancel() {
      console.log("cancelled");
    },
  });

async function run(name: string, body: () => any, connection: string, force: boolean) {
  const server: any = Bun.serve({ port: 0, fetch: () => new Response(body()) });
  const events: string[] = [];
  let text = "";
  let size = 0;
  const client = net.connect(server.port, "127.0.0.1");
  const idle = net.connect(server.port, "127.0.0.1");
  idle.on("error", () => {});
  idle.on("close", () => events.push("idle closed"));
  client.on("error", () => {});
  client.on("data", (data) => {
    size += data.length;
    if (size < 1000) text += data.toString("latin1");
  });
  const closed = new Promise<void>((resolve) => client.on("close", () => resolve()));
  await sleep(30);
  // Only a client that does not read leaves the large body in the server.
  if (body === large) client.pause();
  client.write(`GET / HTTP/1.1\r\nHost: a\r\nConnection: ${connection}\r\n\r\n`);
  await sleep(50);
  const stopped = server.stop(force).then(() => events.push("stopped"));
  const again = server.stop();
  await sleep(50);
  console.log(name, connection, force ? "cut" : "finish", events.join() || "-");
  client.resume();
  await closed;
  await stopped;
  await again;
  await server.stop();
  console.log(" ", body === large ? size > SIZE : text.endsWith("ream\r\n0\r\n\r\n"), events.join());
}

for (const force of [false, true]) {
  for (const connection of ["close", "keep-alive"]) {
    await run("large", large, connection, force);
    await run("stream", stream, connection, force);
  }
}
