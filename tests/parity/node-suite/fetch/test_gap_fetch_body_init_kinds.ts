// A fetch / Request body is converted by kind: a byte view is sent as its
// bytes, a string as is, an async iterable is iterated ([Symbol.asyncIterator],
// then next() with the iterator as `this`), any other object is ToString'd
// (its toString runs with the body as `this`). The init may be spread-built.
import http from "node:http";

const log: string[] = [];

class Named {
  name: string;
  constructor(name: string) {
    this.name = name;
  }
  toString(): string {
    log.push(`toString ${this.name}`);
    return `named:${this.name}`;
  }
}

class Chunks {
  i = 0;
  parts: string[];
  constructor(parts: string[]) {
    this.parts = parts;
  }
  next(): Promise<IteratorResult<Uint8Array>> {
    log.push(`next ${this.i}`);
    if (this.i >= this.parts.length) return Promise.resolve({ done: true, value: undefined as any });
    return Promise.resolve({ done: false, value: new TextEncoder().encode(this.parts[this.i++]) });
  }
}

class Iterable {
  parts: string[];
  constructor(parts: string[]) {
    this.parts = parts;
  }
  [Symbol.asyncIterator](): Chunks {
    log.push(`asyncIterator ${this.parts.length}`);
    return new Chunks(this.parts);
  }
}

const server = http.createServer((req, res) => {
  const chunks: Buffer[] = [];
  req.on("data", (c: Buffer) => chunks.push(c));
  req.on("end", () => res.end(`${req.method} ${Buffer.concat(chunks).toString()}`));
});

function send(url: string, method: string, bytes: ArrayBuffer): Promise<Response> {
  return fetch(url, {
    method,
    headers: { "x-kind": "bytes" },
    ...(method === "PUT" ? { body: new Uint8Array(bytes) } : {}),
  });
}

server.listen(0, "127.0.0.1", async () => {
  const { port } = server.address() as { port: number };
  const url = `http://127.0.0.1:${port}/`;
  try {
    const bytes = new TextEncoder().encode("raw bytes").buffer as ArrayBuffer;
    let res = await send(url, "PUT", bytes);
    console.log("spread PUT", await res.text());
    res = await send(url, "GET", bytes);
    console.log("spread GET", await res.text());
    res = await fetch(url, { method: "POST", body: "plain" });
    console.log("string", await res.text());
    res = await fetch(url, { method: "POST", body: new Named("a") as any });
    console.log("object", await res.text());
    res = await fetch(url, { method: "POST", body: new Iterable(["x", "y"]) as any, duplex: "half" });
    console.log("iterable", await res.text());
    const req = new Request(url, { method: "POST", body: new Named("r") as any });
    console.log("request", await req.text());
    console.log(log.join("\n"));
  } finally {
    server.close();
  }
});
