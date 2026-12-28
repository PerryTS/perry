import http2 from "node:http2";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { Writable } from "node:stream";

// The program has a request before its body is complete, and reads a body of
// any size as it comes: through the compat request, the stream or both.
const fixture = new URL("../../tls/fixtures/", import.meta.url);
const key = readFileSync(new URL("./localhost-key.pem", fixture));
const cert = readFileSync(new URL("./localhost-cert.pem", fixture));

const body = Buffer.alloc(12 * 1024 * 1024);
for (let i = 0; i < body.length; i += 997) body[i] = i;

const digest = (reader: any, done: (sum: string) => void) => {
  const hash = createHash("sha1");
  let length = 0;
  reader.on("data", (chunk: Buffer) => {
    length += chunk.length;
    hash.update(chunk);
  });
  reader.on("end", () => done(length + " " + hash.digest("hex")));
};

const readers: Record<string, (request: any, response: any) => void> = {
  "/data": (request, response) => digest(request, (sum) => response.end(sum)),
  "/slow-pipe": (request, response) => {
    let length = 0;
    let most = 0;
    const slow = new Writable({
      write(chunk, _encoding, callback) {
        length += chunk.length;
        most = Math.max(most, slow.writableLength);
        if (length % 1048576 < chunk.length) setTimeout(callback, 1);
        else callback();
      },
    });
    slow.on("finish", () => response.end(length + " bounded " + (most < 1048576)));
    request.pipe(slow);
  },
  "/iterate": async (request, response) => {
    let length = 0;
    for await (const chunk of request) {
      length += chunk.length;
      if (length % 1048576 < chunk.length) await new Promise((next) => setTimeout(next, 1));
    }
    response.end("" + length);
  },
  "/pause": (request, response) => {
    request.pause();
    digest(request, (sum) => response.end(sum));
    setTimeout(() => request.resume(), 30);
  },
};

/** A piece at a time: Node refuses a stream when a session has 10 MB to send. */
function send(stream: any, data: Buffer) {
  let at = 0;
  const next = () => {
    while (at < data.length) {
      const piece = data.subarray(at, (at += 65536));
      if (!stream.write(piece)) return void stream.once("drain", next);
    }
    stream.end();
  };
  next();
}

async function exercise(name: string, server: any, scheme: string) {
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", listening));
  const url = `${scheme}://localhost:${server.address().port}`;
  const client = http2.connect(url, { rejectUnauthorized: false });
  const post = (path: string, size: number) =>
    new Promise<string>((done) => {
      const stream = client.request({ ":method": "POST", ":path": path });
      let answer = "";
      stream.on("data", (chunk) => (answer += chunk));
      stream.on("end", () => done(answer));
      send(stream, body.subarray(0, size));
    });
  for (const path of Object.keys(readers)) {
    console.log(name, path, await post(path, body.length));
  }
  const sizes = [1, 70_000, 300_000, 1_000_000];
  console.log(name, await Promise.all(sizes.map((size) => post("/data", size))));
  client.close();
  await new Promise<void>((closed) => server.close(() => closed()));
}

const compat = (request: any, response: any) => readers[request.url](request, response);
const stream = (stream: any, headers: any) => {
  stream.respond({ ":status": 200 });
  readers[headers[":path"]](stream, stream);
};
await exercise("compat", http2.createServer(compat), "http");
await exercise("compat tls", http2.createSecureServer({ key, cert }, compat), "https");
await exercise("stream", http2.createServer().on("stream", stream), "http");
await exercise("stream tls", http2.createSecureServer({ key, cert }).on("stream", stream), "https");
const seen: string[] = [];
const both = http2.createServer(compat).on("stream", (stream) => {
  digest(stream, (sum) => seen.push(sum));
});
await exercise("both", both, "http");
console.log(seen.length, new Set(seen).size);
