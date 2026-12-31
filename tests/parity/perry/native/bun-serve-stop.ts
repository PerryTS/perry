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
  const idleClosed = new Promise<void>((resolve) =>
    idle.on("close", () => {
      events.push("idle closed");
      resolve();
    }),
  );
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
  // The turn that closes the idle connection can take longer than any fixed sleep.
  await Promise.race([idleClosed, sleep(5000)]);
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

// The last chunk waits for the test, so `stop()` can only settle after it.
{
  let release = () => {};
  const server: any = Bun.serve({
    port: 0,
    fetch: () =>
      new Response(
        new ReadableStream({
          start(c) {
            c.enqueue("st");
            release = () => {
              c.enqueue("ream");
              c.close();
            };
          },
        }),
      ),
  });
  const text = fetch(`http://127.0.0.1:${server.port}/`).then((r) => r.text());
  await sleep(50);
  let settled = false;
  const stopped = server.stop().then(() => (settled = true));
  await sleep(50);
  console.log("held", settled);
  release();
  console.log("released", await text, await stopped);
}

// `stop(true)` with handlers that have not answered: each request's signal
// aborts, and a stream answered later is cancelled. The first `cancel` of the
// second server stops it, and the other body is cancelled before that returns.
for (const pending of [true, false]) {
  const events: string[] = [];
  const server: any = Bun.serve({
    port: 0,
    async fetch(request: Request) {
      const path = new URL(request.url).pathname;
      request.signal.addEventListener("abort", () => events.push("aborted"));
      if (pending) await sleep(80);
      return new Response(
        new ReadableStream({
          start(c) {
            c.enqueue("x");
          },
          cancel() {
            events.push("cancelled");
            if (!pending && path === "/a") {
              server.stop(true);
              events.push("stop returned");
            }
          },
        }),
      );
    },
  });
  const clients = ["/a", "/b"].map((path) => {
    const client = net.connect(server.port, "127.0.0.1", () =>
      client.write(`GET ${path} HTTP/1.1\r\nHost: a\r\n\r\n`),
    );
    client.on("error", () => {});
    return client;
  });
  await sleep(50);
  if (pending) {
    const stopped = server.stop(true);
    events.push("stop returned");
    await stopped;
  } else clients[0].destroy();
  await sleep(100);
  console.log(pending ? "stop, pending" : "stop in cancel", events.join());
  clients[1].destroy();
}
