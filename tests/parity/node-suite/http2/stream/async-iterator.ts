import http2 from "node:http2";

// `for await` and `iterator()` of a server stream and of the compat request:
// leaving early destroys them, and a loop ends or fails as they did.
const show = (value: any): string => {
  if (Buffer.isBuffer(value)) return `<${value}>`;
  return value instanceof Error ? `${value.name} ${(value as any).code} ${value.message}` : String(value);
};
const result = (r: any) => `${show(r.value)} ${r.done}`;

type Case = (readable: any, log: (...args: unknown[]) => void, answer: () => void) => unknown;

const loop = async (iterable: any, log: (...args: unknown[]) => void, body?: (chunk: any) => boolean | void) => {
  try {
    for await (const chunk of iterable) {
      log("chunk", show(chunk));
      if (body?.(chunk)) break;
    }
    log("left");
  } catch (error) {
    log("threw", show(error));
  }
};
const largeText = "x" + "😀".repeat(40000);
const fail = () => {
  throw new Error("mine");
};

const cases: Record<string, Case> = {
  whole: async (r, log, answer) => {
    await loop(r, log);
    log("destroyed", r.destroyed);
    await loop(r, log);
    answer();
  },
  break: async (r, log, answer) => {
    await loop(r, log, () => true);
    log("destroyed", r.destroyed);
    await loop(r, log);
    answer();
  },
  throw: async (r, log, answer) => {
    await loop(r, log, fail);
    log("destroyed", r.destroyed);
    answer();
  },
  keep: async (r, log, answer) => {
    await loop(r.iterator({ destroyOnReturn: false }), log, () => true);
    log("destroyed", r.destroyed);
    await loop(r, log);
    answer();
  },
  options: (r, log, answer) => {
    for (const options of [null, 3, "x", undefined, {}] as any[]) {
      try {
        log(typeof r.iterator(options).next);
      } catch (error) {
        log(show(error));
      }
    }
    answer();
  },
  ended: (r, log, answer) => {
    r.resume();
    r.on("end", () => setImmediate(async () => (await loop(r, log), answer())));
  },
  gone: async (r, log, answer) => {
    r.destroy();
    await loop(r, log);
    answer();
  },
  goneError: async (r, log, answer) => {
    r.destroy(new Error("why"));
    await loop(r, log);
    answer();
  },
  during: async (r, log, answer) => {
    await loop(r, log, () => void r.destroy());
    answer();
  },
  duringError: async (r, log, answer) => {
    await loop(r, log, () => void r.destroy(new Error("why")));
    answer();
  },
  parallel: async (r, log, answer) => {
    const iterator = r[Symbol.asyncIterator]();
    log(Object.keys(iterator).join(), iterator[Symbol.asyncIterator]() === iterator, iterator.stream === r);
    const all = await Promise.all([iterator.next(), iterator.next(), iterator.next()]);
    log(...all.map(result));
    log(result(await iterator.return(7)));
    answer();
  },
  queued: async (r, log, answer) => {
    const iterator = r[Symbol.asyncIterator]();
    const all = await Promise.all([iterator.next(), iterator.return(8), iterator.next()]);
    log(...all.map(result), r.destroyed);
    answer();
  },
  untouched: async (r, log, answer) => {
    const iterator = r[Symbol.asyncIterator]();
    log(result(await iterator.return(7)), r.destroyed);
    await loop(r, log);
    answer();
  },
  throwMethod: async (r, log, answer) => {
    const iterator = r[Symbol.asyncIterator]();
    log(result(await iterator.next()));
    await iterator.throw(new Error("in")).catch((error: any) => log(show(error)));
    log(r.destroyed, result(await iterator.next()));
    answer();
  },
  listeners: async (r, log, answer) => {
    r.on("data", (chunk: any) => log("data", show(chunk)));
    await loop(r, log);
    answer();
  },
  // More than one chunk: the loop leaves before it has everything.
  large: async (r, log, answer) => {
    let size = 0;
    let chunks = 0;
    for await (const chunk of r) {
      size += chunk.length;
      chunks++;
    }
    log(size, "in several", chunks > 1);
    answer();
  },
  // No chunk of text ends inside a character.
  largeText: async (r, log, answer) => {
    r.setEncoding("utf8");
    let text = "";
    let broken = 0;
    for await (const chunk of r) {
      text += chunk;
      if (Buffer.from(chunk).toString() !== chunk) broken++;
    }
    log(text === largeText, "broken", broken);
    answer();
  },
  // The answer does not take what the loop has not read yet.
  largeAnswered: async (r, log, answer) => {
    let size = 0;
    answer();
    for await (const chunk of r) size += chunk.length;
    log(size);
  },
  largeBreak: async (r, log, answer) => {
    let size = 0;
    for await (const chunk of r) {
      size += chunk.length;
      break;
    }
    log("some", size > 0, "all", size === 300000);
    answer();
  },
};

const run = (readable: any, tag: string, name: string, answer: () => void) => {
  const log = (...args: unknown[]) => console.log(tag, name, ...args);
  // Nobody hears the error of a loop left early, which is not an uncaught one.
  if (name !== "break") readable.on("error", (error: any) => log("error", show(error)));
  for (const event of ["end", "close"]) readable.on(event, () => log(event, readable.destroyed, readable.rstCode));
  cases[name](readable, log, answer);
};

for (const kind of ["stream", "compat"]) {
  const server = http2.createServer();
  if (kind === "stream") {
    server.on("stream", (stream: any, headers: any) =>
      run(stream, kind, headers[":path"].slice(1), () => {
        if (stream.destroyed) return;
        stream.respond();
        stream.end("ok");
      }),
    );
  } else {
    server.on("request", (req: any, res: any) => run(req, kind, req.url.slice(1), () => res.end("ok")));
  }
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  for (const name of Object.keys(cases)) {
    // The compat request leaves its stream open, and then the rest of this body
    // waits for a window that nobody opens again.
    if (kind === "compat" && name === "largeBreak") continue;
    const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
    const request = client.request({ ":path": `/${name}`, ":method": "POST" });
    let text = "";
    request.on("data", (chunk) => (text += chunk));
    request.on("error", () => {});
    const closed = new Promise((resolve) => request.on("close", () => resolve("closed")));
    request.end(name === "largeText" ? largeText : name.startsWith("large") ? "x".repeat(300000) : "body");
    const late = new Promise((resolve) => setTimeout(resolve, 3000, "left open"));
    const end = await Promise.race([closed, late]);
    await new Promise((resolve) => setTimeout(resolve, 20));
    console.log(kind, name, "client", end, text, request.rstCode);
    client.destroy();
  }
  server.close();
}
process.exit(0);
