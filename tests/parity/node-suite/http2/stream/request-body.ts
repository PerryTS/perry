import http2 from "node:http2";
import { pipeline, PassThrough, Readable } from "node:stream";

// A server `Http2Stream` reads its request body and answers it like any Duplex.
const answer = (stream: any, text: string) => {
  stream.respond({ ":status": 200 });
  stream.end(text);
};
const collect = (stream: any, done: (text: string) => void) => {
  let text = "";
  stream.on("data", (chunk: any) => (text += chunk));
  stream.on("end", () => done(text));
};
const cases: Record<string, (stream: any) => unknown> = {
  "/buffer": (stream) => {
    stream.on("data", (chunk: any) => console.log("buffer", Buffer.isBuffer(chunk)));
    stream.on("end", () => answer(stream, "end"));
    stream.on("close", () => console.log("close"));
  },
  "/text": (stream) => {
    stream.setEncoding("utf8");
    stream.on("data", (chunk: any) => console.log(typeof chunk, chunk));
    stream.on("end", () => answer(stream, "end"));
  },
  "/later": (stream) => setTimeout(() => collect(stream, (text) => answer(stream, text)), 10),
  "/once": (stream) => {
    let text = "";
    stream.once("data", (chunk: any) => (text += chunk));
    stream.once("end", () => answer(stream, text));
  },
  "/readable": (stream) => {
    let text = "";
    stream.on("readable", () => {
      for (let chunk; (chunk = stream.read()) !== null; ) text += chunk;
    });
    stream.on("end", () => answer(stream, text));
  },
  "/resume": (stream) => {
    stream.on("end", () => answer(stream, "resumed"));
    stream.resume();
  },
  "/await": async (stream) => {
    let text = "";
    for await (const chunk of stream) text += chunk;
    answer(stream, text);
  },
  "/pipe-out": (stream) => {
    const through = new PassThrough();
    stream.pipe(through);
    collect(through, (text) => answer(stream, text));
  },
  "/pipeline-out": (stream) => {
    const through = new PassThrough();
    let text = "";
    through.on("data", (chunk: any) => (text += chunk));
    pipeline(stream, through, (error) => answer(stream, text + " " + error));
  },
  "/pipe-in": (stream) => {
    stream.respond();
    Readable.from(["a", "b"]).pipe(stream);
  },
  "/echo": (stream) => {
    stream.respond();
    stream.pipe(stream);
  },
  "/implicit": (stream) => {
    stream.write("no ");
    stream.end("respond");
  },
  "/unread": (stream) => {
    stream.on("end", () => console.log("unread end"));
    stream.on("close", () => console.log("unread close"));
    answer(stream, "unread");
  },
};
const server = http2.createServer();
server.on("stream", (stream, headers) => cases[headers[":path"] as string](stream));
server.listen(0, "127.0.0.1", async () => {
  const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
  const post = (path: string, body: string) =>
    new Promise<void>((resolve) => {
      const request = client.request({ ":path": path, ":method": "POST" });
      let status: unknown;
      let text = "";
      request.setEncoding("utf8");
      request.on("response", (headers) => (status = headers[":status"]));
      request.on("data", (chunk) => (text += chunk));
      request.on("close", () => {
        console.log(path, body.length, status, text.length > 20 ? text.length : text);
        setTimeout(resolve, 10);
      });
      request.end(body);
    });
  for (const path of Object.keys(cases)) await post(path, "hello");
  // Several DATA frames.
  await post("/await", "x".repeat(40_000));
  for (const path of ["/buffer", "/text", "/await", "/resume"]) await post(path, "");
  client.close();
  server.close();
});
