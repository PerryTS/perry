// A `Bun.serve` response whose body is a ReadableStream goes out as the stream
// produces it (#17883). Node has no Bun.serve, so the expected output is
// committed. Bun 1.4.2 sends the same bodies, except that it drops a pipelined
// request, and prints `boom` its own way.
import * as net from "node:net";

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const two = () =>
  new ReadableStream({
    async start(c) {
      c.enqueue("st");
      await sleep(10);
      c.enqueue(new TextEncoder().encode("ream"));
      c.close();
    },
    cancel() {
      console.log("cancelled");
    },
  });
const fails = () =>
  new ReadableStream({
    async start(c) {
      c.enqueue("st");
      await sleep(10);
      throw "boom";
    },
  });
const block = new Uint8Array(65536);
let pulled = 0;

const server: any = Bun.serve({
  port: 0,
  fetch(request: Request) {
    switch (new URL(request.url).pathname) {
      case "/two":
        return new Response(two(), { headers: { "x-a": "1" } });
      case "/length":
        return new Response(two(), { headers: { "Content-Length": "3" } });
      case "/closed":
        return new Response(
          new ReadableStream({
            start(c) {
              c.enqueue("all");
              c.close();
            },
          }),
        );
      case "/pull": {
        let n = 0;
        return new Response(
          new ReadableStream({
            async pull(c) {
              await sleep(2);
              if (n++ < 3) c.enqueue("p" + n);
              else c.close();
            },
          }),
        );
      }
      case "/error":
        return new Response(
          new ReadableStream({
            async start(c) {
              c.enqueue("st");
              await sleep(10);
              c.error("boom");
            },
          }),
        );
      case "/tee":
        return new Response(fails().tee()[0]);
      case "/transform":
        return new Response(fails().pipeThrough(new TransformStream()));
      case "/endless":
        return new Response(
          new ReadableStream({
            pull(c) {
              c.enqueue("x");
            },
            cancel() {
              console.log("cancelled");
            },
          }),
        );
      case "/large": {
        pulled = 0;
        return new Response(
          new ReadableStream({
            pull(c) {
              if (pulled++ < 800) c.enqueue(block);
              else c.close();
            },
          }),
        );
      }
    }
    return new Response("plain");
  },
});

// Here every answer comes after its client left.
const late = (name: string) =>
  new Response(
    new ReadableStream({
      start(c) {
        c.enqueue("late");
      },
      cancel() {
        console.log("  cancelled", name);
      },
    }),
  );
const slow: any = Bun.serve({
  port: 0,
  async fetch(request: Request) {
    const path = new URL(request.url).pathname;
    const { signal } = request;
    signal.addEventListener("abort", () =>
      console.log("  aborted", signal.reason.name, signal.reason.message),
    );
    if (path === "/failed") throw new Error(path);
    if (path === "/mid") return late(path);
    await sleep(60);
    if (path === "/throws") throw new Error(path);
    return late(path);
  },
  async error(error: Error) {
    console.log("  error", error.message);
    await sleep(60);
    return late("the error's");
  },
} as any);
async function leave(path: string, end: boolean) {
  console.log("leave", path, end ? "half closed" : "closed");
  const socket = net.connect(slow.port, "127.0.0.1", () =>
    socket.write(`GET ${path} HTTP/1.1\r\nHost: a\r\n\r\n`),
  );
  socket.on("error", () => {});
  await sleep(30);
  if (end) socket.end();
  else socket.destroy();
  await sleep(100);
  socket.destroy();
}

/** Send `requests` and return what arrives until `until` or the close. */
function exchange(requests: string, until: string): Promise<string> {
  return new Promise((resolve) => {
    let out = "";
    const socket = net.connect(server.port, "127.0.0.1", () => socket.write(requests));
    socket.on("data", (data) => {
      out += data.toString("latin1");
      if (out.endsWith(until)) socket.destroy();
    });
    socket.on("error", () => {});
    socket.on("close", () => resolve(out));
  });
}
const line = (method: string, path: string) => `${method} ${path} HTTP/1.1\r\nHost: a\r\n\r\n`;
const show = (name: string, text: string) =>
  console.log(name, JSON.stringify(text.replace(/(Date|Keep-Alive|Connection): [^\r]*\r\n/gi, "")));

const end = "0\r\n\r\n";
show("chunked", await exchange(line("GET", "/two"), end));
show("declared length", await exchange(line("GET", "/length"), end));
show("pull", await exchange(line("GET", "/pull"), end));
show("already closed", await exchange(line("GET", "/closed"), "all"));
show("HEAD", await exchange(line("HEAD", "/two"), "\r\n\r\n"));
show("next request", await exchange(line("GET", "/two") + line("GET", "/plain"), "plain"));
show("HTTP/1.0", await exchange("GET /two HTTP/1.0\r\nHost: a\r\n\r\n", "never"));
show("error", await exchange(line("GET", "/error"), "never"));
show("tee error", await exchange(line("GET", "/tee"), "never"));
show("transform error", await exchange(line("GET", "/transform"), "never"));
console.log(
  await fetch(`http://127.0.0.1:${server.port}/error`)
    .then((r) => r.text())
    .then(
      () => "a cut body looks whole",
      () => "a cut body rejects",
    ),
);

// The client leaves: `cancel` runs and nothing is pulled any more.
await exchange(line("GET", "/endless"), "x\r\n");
await sleep(50);

for (const path of ["/answers", "/throws", "/failed", "/mid"]) await leave(path, false);
await leave("/answers", true);
await slow.stop(true);

// A slow client: the server does not read the stream ahead of it.
await new Promise<void>((resolve) => {
  let size = 0;
  const socket = net.connect(server.port, "127.0.0.1", () =>
    socket.write("GET /large HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n"),
  );
  socket.pause();
  socket.on("data", (data) => (size += data.length));
  socket.on("close", () => {
    console.log("large", size > 800 * block.length, pulled);
    resolve();
  });
  setTimeout(() => {
    console.log("read ahead", pulled > 400);
    socket.resume();
  }, 300);
});
// A failed body left no connection behind that would hold `stop()`.
await server.stop();
console.log("stopped");
