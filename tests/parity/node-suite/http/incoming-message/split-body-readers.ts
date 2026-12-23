// A request body that arrives in timed parts reaches every reader whole,
// whether the reader starts at once or later.
import http from "node:http";
import net from "node:net";
import { PassThrough, Readable, Writable } from "node:stream";
import { pipeline } from "node:stream/promises";
import "node:stream/web";

const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
class Digest {
  length = 0;
  hash = 7;
  add(chunk: Uint8Array | string) {
    const bytes = typeof chunk === "string" ? Buffer.from(chunk) : chunk;
    for (let i = 0; i < bytes.length; i++) this.hash = (this.hash * 33 + bytes[i]) >>> 0;
    this.length += bytes.length;
  }
  async all(source: AsyncIterable<any>) {
    for await (const chunk of source) this.add(chunk);
  }
}
const readers: Record<string, (request: http.IncomingMessage, body: Digest) => Promise<unknown>> = {
  data: (request, body) =>
    new Promise((resolve) => request.on("data", (chunk) => body.add(chunk)).on("end", resolve)),
  readable: (request, body) =>
    new Promise((resolve) => {
      request.on("readable", () => {
        for (let chunk; (chunk = request.read()) !== null; ) body.add(chunk);
      });
      request.on("end", resolve);
    }),
  iterate: (request, body) => body.all(request),
  pipeline: (request, body) =>
    pipeline(
      request,
      new Writable({
        write(chunk, _encoding, done) {
          body.add(chunk);
          setTimeout(done, 1);
        },
      }),
    ),
  toWeb: async (request, body) => {
    const reader = Readable.toWeb(request).getReader();
    for (let part; !(part = await reader.read()).done; ) body.add(part.value);
  },
  slowToWeb: async (request, body) => {
    const reader = Readable.toWeb(request).getReader();
    for (let part; !(part = await reader.read()).done; ) {
      body.add(part.value);
      await wait(3);
    }
  },
  iterateToWeb: (request, body) => body.all(Readable.toWeb(request) as any),
  fromWeb: (request, body) => body.all(Readable.fromWeb(Readable.toWeb(request) as any)),
  toWebOfPass: (request, body) => body.all(Readable.toWeb(request.pipe(new PassThrough())) as any),
};

const server = http.createServer(async (request, response) => {
  const [, name, late] = request.url!.split("/");
  const body = new Digest();
  if (late) await wait(12);
  await readers[name](request, body);
  response.end(`${body.length} ${body.hash}`);
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));

const post = (path: string, body: Buffer, chunked: boolean) =>
  new Promise<string>(async (resolve) => {
    const socket = net.connect((server.address() as any).port, "127.0.0.1");
    let text = "";
    socket.on("data", (chunk) => (text += chunk)).on("close", () => {
      resolve(text.slice(text.indexOf("\r\n\r\n") + 4));
    });
    const framing = chunked ? "Transfer-Encoding: chunked" : `Content-Length: ${body.length}`;
    socket.write(`POST ${path} HTTP/1.1\r\nHost: a\r\nConnection: close\r\n${framing}\r\n\r\n`);
    const size = Math.ceil(body.length / 5);
    for (let at = 0; at < body.length; at += size) {
      await wait(5);
      const part = body.subarray(at, at + size);
      if (chunked) socket.write(`${part.length.toString(16)}\r\n`);
      socket.write(part);
      if (chunked) socket.write("\r\n");
    }
    if (chunked) socket.write("0\r\n\r\n");
  });

for (const size of [1, 1000, 300_000]) {
  const body = Buffer.from(Array.from({ length: size }, (_, i) => 33 + ((i * 31 + (i >> 8)) % 90)));
  const sent = new Digest();
  sent.add(body);
  for (const name of Object.keys(readers)) {
    const results = [];
    for (const path of [`/${name}`, `/${name}/late`])
      for (const chunked of [false, true]) results.push(await post(path, body, chunked));
    const whole = results.every((result) => result === `${sent.length} ${sent.hash}`);
    console.log(size, name, whole ? "whole" : results.join(" | "));
  }
}
server.close();
process.exit(0);
