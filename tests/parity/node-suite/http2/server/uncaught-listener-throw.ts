import http2 from "node:http2";

// A throw out of a server's listener is an uncaught exception: with a process
// listener the server and the session keep serving, and the stream stays as
// the listener left it.
process.on("uncaughtException", (error: any) => console.log("caught", error.message));
process.on("unhandledRejection", (error: any) => console.log("rejected", error.message));

const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));

async function exchange(label: string, server: http2.Http2Server, paths: string[]) {
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
  client.on("error", (error: any) => console.log(label, "client error", error.code));
  for (const path of paths) {
    const got: string[] = [];
    const stream = client.request({ ":path": path });
    stream.setEncoding("utf8");
    stream.on("response", (headers: any) => got.push("status " + headers[":status"]));
    stream.on("data", (chunk: any) => got.push(chunk));
    stream.on("end", () => got.push("end"));
    stream.on("error", (error: any) => got.push("error " + error.code));
    stream.on("close", () => got.push("close"));
    stream.end();
    await wait(80);
    console.log(label, path, JSON.stringify(got), client.closed);
  }
  client.destroy();
  server.close();
  await wait(30);
}

const fail = (message: string) => () => {
  console.log("throws", message);
  throw new Error(message);
};

const onRequest = (req: any, res: any) => {
  if (req.url === "/ok") return void res.end("ok");
  if (req.url === "/answered") res.end("answered");
  if (req.url === "/late") setTimeout(() => res.end("late"), 20);
  throw new Error("in " + req.url);
};
const onStream = (stream: any, headers: any) => {
  const answer = (body: string) => {
    stream.respond({ ":status": 200 });
    stream.end(body);
  };
  const path = headers[":path"];
  if (path === "/ok") return answer("ok");
  if (path === "/answered") answer("answered");
  if (path === "/late") setTimeout(() => answer("late"), 20);
  throw new Error("in " + path);
};

async function main() {
  const paths = ["/throw", "/answered", "/late", "/ok"];
  await exchange("request", http2.createServer(onRequest), paths);
  await exchange("stream", http2.createServer().on("stream", onStream), paths);

  // A throw skips the listeners after it. The `'request'` listeners run in the
  // compat layer's `'stream'` listener, which is the first one.
  const second = (_: any, res: any) => {
    console.log("second");
    res.end("second");
  };
  const ok = () => http2.createServer((_, res) => void res.end("ok"));
  await exchange(
    "request order",
    http2.createServer().on("request", fail("first")).on("request", second),
    ["/a"],
  );
  await exchange(
    "stream order",
    http2.createServer().on("stream", fail("first")).on("stream", (stream) => stream.end("second")),
    ["/a"],
  );
  await exchange(
    "request then stream",
    http2.createServer(fail("handler")).on("stream", fail("stream")),
    ["/a"],
  );
  await exchange("stream after request", ok().on("stream", fail("stream")), ["/a"]);

  const rejects = async (req: any, res: any) => {
    if (req.url === "/ok") return void res.end("ok");
    await null;
    throw new Error("async " + req.url);
  };
  await exchange("async request", http2.createServer(rejects), ["/a", "/ok"]);
  await exchange(
    "async stream",
    http2.createServer().on("stream", async (stream, headers) => onStream(stream, headers)),
    ["/a", "/ok"],
  );

  await exchange("session", ok().on("session", fail("session")), ["/a"]);
  await exchange(
    "session events",
    ok().on("session", (session) => {
      session.on("remoteSettings", fail("remoteSettings"));
      session.on("localSettings", fail("localSettings"));
      session.on("close", fail("session close"));
      session.settings({ enablePush: false }, fail("settings callback"));
    }),
    ["/a"],
  );
  await exchange(
    "session ping",
    ok().on("session", (session) => session.ping(fail("ping callback"))),
    ["/a"],
  );

  const body = http2.createServer((req, res) => {
    req.on("data", (chunk) => {
      throw new Error("on " + chunk);
    });
    req.on("end", () => res.end("done"));
  });
  body.on("listening", fail("listening"));
  body.on("close", fail("close"));
  body.listen(0, "127.0.0.1");
  await wait(30);
  const client = http2.connect("http://127.0.0.1:" + (body.address() as any).port);
  const post = client.request({ ":path": "/", ":method": "POST" });
  post.on("data", (chunk) => console.log("body", String(chunk)));
  post.end("hello");
  await wait(80);

  const busy = http2.createServer();
  busy.on("error", (error: any) => fail(error.code)());
  busy.listen((body.address() as any).port, "127.0.0.1");
  await wait(30);
  client.destroy();
  body.close(fail("skipped by the listener before it"));
  await wait(50);
  console.log("done");
}
main();
