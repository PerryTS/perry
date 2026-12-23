import http2 from "node:http2";

// A throw out of a callback the program gave to a server stream, a response
// or a session is an uncaught exception, and the session keeps serving.
let events: string[] = [];
process.on("uncaughtException", (error: any) => events.push("caught " + error.message));
const thrower = (name: string) => () => {
  events.push(name);
  throw new Error(name);
};
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));

const streams: Record<string, (stream: any) => void> = {
  end: (stream) => stream.end("answered", thrower("end")),
  "end without data": (stream) => stream.end(thrower("end")),
  "end twice": (stream) => {
    stream.end("answered", thrower("end"));
    stream.end(() => events.push("second"));
  },
  write: (stream) => {
    stream.write("answered", thrower("write"));
    setTimeout(() => stream.end(" late"), 10);
  },
  "end callbacks in order": (stream) => {
    stream.on("finish", () => events.push("finish"));
    stream.end("answered", () => events.push("first"));
    stream.end(() => events.push("second"));
  },
  "write then end": (stream) => {
    stream.write("answered", thrower("write"));
    stream.end(" now", () => events.push("end"));
  },
  close: (stream) => stream.close(0, thrower("close")),
  settings: (stream) => {
    stream.session.settings({ maxConcurrentStreams: 50 }, thrower("settings"));
    setTimeout(() => stream.end("answered"), 30);
  },
  ping: (stream) => {
    stream.session.ping(Buffer.from("12345678"), thrower("ping"));
    setTimeout(() => stream.end("answered"), 30);
  },
};
const responses: Record<string, (request: any, response: any) => void> = {
  "response end": (request, response) => {
    request.on("close", () => events.push("request close"));
    response.on("finish", () => events.push("finish"));
    response.on("close", () => events.push("close"));
    response.end("answered", thrower("end"));
  },
  "response end after destroy": (_request, response) => {
    response.on("close", () => events.push("close"));
    response.destroy();
    response.end("lost", () => events.push("end"));
  },
};

async function run(name: string, listen: (server: any) => void) {
  events = [];
  const server = http2.createServer();
  listen(server);
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
  client.on("error", () => {});
  const ask = async (path: string) => {
    const request = client.request({ ":path": path });
    let text = "";
    request.on("error", () => {});
    request.on("data", (chunk) => (text += chunk));
    request.end();
    await wait(80);
    return text;
  };
  const first = await ask("/throw");
  // `destroy()` of a response is about its own events here.
  const next = name === "response end after destroy" ? "-" : await ask("/ok");
  console.log(name, "|", first, "|", next, "|", events.join(", "));
  client.destroy();
  server.close();
}

for (const name of Object.keys(streams)) {
  await run(name, (server) =>
    server.on("stream", (stream: any, headers: any) => {
      stream.respond({ ":status": 200 });
      if (headers[":path"] === "/ok") stream.end("ok");
      else streams[name](stream);
    }),
  );
}
for (const name of Object.keys(responses)) {
  await run(name, (server) =>
    server.on("request", (request: any, response: any) => {
      if (request.url === "/ok") response.end("ok");
      else responses[name](request, response);
    }),
  );
}
