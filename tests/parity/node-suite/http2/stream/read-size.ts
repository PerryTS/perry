import http2 from "node:http2";
import { PassThrough } from "node:stream";

// `read(size)` of a server stream and of the compat request: what each size
// takes, and when `'readable'` and `'end'` come again.
type Log = (...args: unknown[]) => void;
const show = (value: any) =>
  Buffer.isBuffer(value) ? `<${value.toString("latin1")}>` : typeof value === "string" ? JSON.stringify(value) : String(value);
const sizes = (list: any[], encoding?: string) => (body: any, log: Log, done: () => void) => {
  if (encoding) body.setEncoding(encoding);
  body.on("data", (chunk: any) => log("data", show(chunk)));
  body.once("readable", () => {
    for (const size of list) {
      try {
        log(`read(${String(size)})`, show(size === "none" ? body.read() : body.read(size)));
      } catch (error: any) {
        log(`read(${String(size)})`, error.name, error.code, error.message);
      }
    }
  });
  body.on("end", () => (log("end", show(body.read()), show(body.read(2))), done()));
};
const until = (size: number, stop = 0) => (body: any, log: Log, done: () => void) => {
  let left = stop;
  body.on("readable", () => {
    log("readable");
    for (let chunk; (chunk = body.read(size)) !== null; ) {
      log("chunk", show(chunk));
      if (--left === 0) break;
    }
  });
  body.on("end", () => (log("end"), stop || done()));
  if (stop) setTimeout(done, 40);
};
const cases: Record<string, (body: any, log: Log, done: () => void) => void> = {
  small: sizes([2, "none"]),
  each: sizes([2, 2, 2, 2, 2]),
  equal: sizes([8, 1]),
  larger: sizes([9, "none", "none"]),
  zero: sizes([0, 0, "none"]),
  negative: sizes([-1, -5, "none"]),
  parsed: sizes(["3", 2.7, 0.5, "x"]),
  all: sizes([NaN, null, undefined]),
  infinity: sizes([Infinity, "none"]),
  tooLarge: sizes([2 ** 31, 2 ** 40, "none"]),
  aboveMark: sizes([100000, "none"]),
  utf8: sizes([2, 3, "none"], "utf8"),
  hex: sizes([3, 5, "none"], "hex"),
  base64: sizes([3, 5, "none"], "base64"),
  characters: sizes([1, 1, 1, "none"], "utf8"),
  empty: sizes([2, "none", 0]),
  loop: until(3),
  loopWhole: until(8),
  loopLarge: until(100),
  one: until(3, 1),
  never: (body, log, done) => {
    body.on("readable", () => log("readable", show(body.read(0))));
    body.on("end", () => log("end"));
    setTimeout(() => (log(show(body.read())), done()), 40);
  },
  before: (body, log, done) => {
    log(show(body.read()), show(body.read(2)), show(body.read(0)), show(body.read(-1)));
    until(3)(body, log, done);
  },
  later: (body, log, done) => {
    body.pause();
    setTimeout(() => {
      log(show(body.read(2)), show(body.read(3)), show(body.read()));
      body.on("end", () => log("end"));
      setTimeout(done, 20);
    }, 20);
  },
  thenFlow: (body, log, done) => {
    body.once("readable", () => {
      log(show(body.read(2)));
      body.on("data", (chunk: any) => log("data", show(chunk)));
      body.resume();
    });
    body.on("end", () => (log("end"), done()));
  },
  thenPipe: (body, log, done) => {
    body.once("readable", () => {
      log(show(body.read(2)));
      const through = body.pipe(new PassThrough());
      through.on("data", (chunk: any) => log("piped", show(chunk)));
      through.on("end", () => (log("piped end"), done()));
    });
  },
  thenIterate: (body, log, done) => {
    body.once("readable", async () => {
      log(show(body.read(2)));
      for await (const chunk of body) log("chunk", show(chunk));
      done();
    });
  },
  thenEncode: (body, log, done) => {
    body.once("readable", () => {
      log(show(body.read(2)));
      body.setEncoding("utf8");
      log(show(body.read(3)), show(body.read(1)));
      setTimeout(done, 20);
    });
  },
  thenRemove: (body, log, done) => {
    const listener = () => {
      log("readable", show(body.read(3)));
      body.off("readable", listener);
      body.on("data", (chunk: any) => log("data", show(chunk)));
    };
    body.on("readable", listener);
    body.on("end", () => (log("end"), done()));
  },
};
const log: Log = (...args) => console.log(" ", ...args);
const serve = async (kind: string, server: any) => {
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const client = http2.connect("http://127.0.0.1:" + server.address().port);
  for (const name of Object.keys(cases)) {
    console.log(kind, name);
    await new Promise<void>((resolve) => {
      const request = client.request({ ":path": "/" + name, ":method": "POST" });
      request.resume();
      request.on("close", () => resolve());
      request.end(name === "empty" ? "" : name === "characters" ? "é€😀b" : "body-123");
    });
  }
  client.destroy();
  server.close();
};
await serve("compat", http2.createServer((request, response) => {
  cases[request.url.slice(1)](request, log, () => response.end("ok"));
}));
await serve("stream", http2.createServer().on("stream", (stream: any, headers: any) => {
  cases[headers[":path"].slice(1)](stream, log, () => {
    stream.respond();
    stream.end("ok");
  });
}));
