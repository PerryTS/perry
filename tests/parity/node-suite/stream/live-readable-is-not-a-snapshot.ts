// A source whose data comes later than the call: Readable.from(), the stream
// consumers and a pipeline() with function stages see all of it.
import http from "node:http";
import net from "node:net";
import { PassThrough, Readable, Transform } from "node:stream";
import { arrayBuffer, buffer, json, text } from "node:stream/consumers";
import { pipeline } from "node:stream/promises";

const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
const late = (parts = ["abc", "def", "ghi"]) => {
  const source = new PassThrough();
  (async () => {
    for (const part of parts) {
      await wait(4);
      source.write(part);
    }
    source.end();
  })();
  return source;
};
const generated = async function* () {
  for (const part of ["abc", "def", "ghi"]) {
    await wait(4);
    yield part;
  }
};
const join = async (source: AsyncIterable<any>) => {
  let all = "";
  for await (const chunk of source) all += chunk;
  return all;
};
const upper = async function* (source: AsyncIterable<any>) {
  for await (const chunk of source) yield String(chunk).toUpperCase();
};
const attempt = async (label: string, call: () => unknown) => {
  try {
    console.log(label, JSON.stringify(await call()));
  } catch (error: any) {
    console.log(label, "rejected", error.name, error.message);
  }
};

await attempt("buffer", async () => String(await buffer(late())));
await attempt("text", () => text(late()));
await attempt("json", () => json(late(['{"a":', "1}"])));
await attempt("arrayBuffer", async () => (await arrayBuffer(late())).byteLength);
await attempt("text of a generator", () => text(Readable.from(generated())));
await attempt("text of an array", () => text(Readable.from(["a", "bc"])));
await attempt("text of an ended stream", () => {
  const source = new PassThrough();
  source.end("abc");
  return text(source);
});
await attempt("text of a failing stream", () => {
  const source = late();
  setTimeout(() => source.destroy(new Error("boom")), 6);
  return text(source);
});

await attempt("from", () => join(Readable.from(late())));
await attempt("from an array stream", () => join(Readable.from(Readable.from(["a", "bc"]))));
await attempt("from a failing stream", () => {
  const source = late();
  setTimeout(() => source.destroy(new Error("boom")), 6);
  return join(Readable.from(source));
});
await attempt("from a failing generator", () =>
  join(Readable.from((async function* () {
    yield "abc";
    await wait(3);
    throw new Error("boom");
  })())));
await attempt("from an ended stream", () => {
  const source = new PassThrough();
  source.end("abc");
  return join(Readable.from(source));
});

await attempt("pipeline to a function", () => pipeline(late(), join));
await attempt("through a generator", () => pipeline(late(), upper, join));
await attempt("through two generators", () => pipeline(late(), upper, upper, join));
await attempt("generator to a stream", async () => {
  const sink = new PassThrough();
  const all = join(sink);
  await pipeline(late(), upper, sink);
  return all;
});
await attempt("transform, generator, stream", async () => {
  const sink = new PassThrough();
  const all = join(sink);
  const twice = new Transform({ transform: (chunk, _encoding, done) => done(null, chunk + chunk) });
  await pipeline(late(), twice, upper, sink);
  return all;
});
await attempt("ends in a generator", async () => {
  const seen: string[] = [];
  const result = await pipeline(late(), async function* (source: any) {
    for await (const chunk of source) seen.push(String(chunk));
  });
  return [seen, result === undefined];
});
await attempt("function throws", () =>
  pipeline(late(), async (source: any) => {
    for await (const _ of source) throw new Error("no more");
  }));
await attempt("generator throws", () =>
  pipeline(late(), async function* (source: any) {
    for await (const chunk of source) {
      yield chunk;
      throw new Error("no more");
    }
  }, new PassThrough().resume()));
await attempt("source fails", () => {
  const source = late();
  setTimeout(() => source.destroy(new Error("boom")), 6);
  return pipeline(source, upper, join);
});

const readers: Record<string, (request: http.IncomingMessage) => Promise<string>> = {
  "/text": (request) => text(request),
  "/from": (request) => join(Readable.from(request)),
  "/pipeline": (request) => pipeline(request, join),
  "/generator": (request) => pipeline(request, upper, join),
};
const server = http.createServer(async (request, response) => {
  response.end(await readers[request.url!](request));
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const post = (path: string, parts: string[]) =>
  new Promise<string>(async (resolve) => {
    const port = (server.address() as any).port;
    const request = http.request({ host: "127.0.0.1", port, path, method: "POST" }, (response) => {
      let all = "";
      response.on("data", (chunk) => (all += chunk)).on("end", () => resolve(all));
    });
    for (const part of parts) {
      request.write(part);
      await wait(4);
    }
    request.end();
  });
for (const path of Object.keys(readers))
  console.log(path, await post(path, ["whole"]), await post(path, ["in ", "three ", "parts"]));

// A client that leaves in the middle of its upload: the handler sees the error,
// and the server goes on.
let settled: () => void;
const outcome = new Promise<void>((resolve) => (settled = resolve));
const uploads = http.createServer(async (request, response) => {
  if (request.url === "/") return void response.end("alive");
  await join(Readable.from(request)).catch((error) => console.log("upload", error.code));
  settled();
});
await new Promise<void>((resolve) => uploads.listen(0, "127.0.0.1", resolve));
const uploadsPort = (uploads.address() as any).port;
const upload = net.connect(uploadsPort, "127.0.0.1", () => {
  upload.write("POST /upload HTTP/1.1\r\nHost: x\r\nContent-Length: 1000\r\n\r\npart");
  setTimeout(() => upload.destroy(), 20);
});
await outcome;
console.log(await (await fetch(`http://127.0.0.1:${uploadsPort}/`)).text());
uploads.close();
server.close();
process.exit(0);
