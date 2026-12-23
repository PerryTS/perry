import http2 from "node:http2";

// `setTimeout()` of a server stream and of the compat pair: `'timeout'` after a
// time without a write, never after the stream is closed or destroyed. The
// last case leaves its timer behind; it must not keep the process alive.
type Case = (body: any, answer: any, log: (...args: unknown[]) => void, done: () => void) => void;
const cases: Record<string, Case> = {
  answers: (body, _answer, log, done) => {
    const chained = body.setTimeout(20, function (this: any, ...args: unknown[]) {
      log("timeout", args.length);
      done();
    });
    log(chained === body);
  },
  response: (_body, answer, log, done) => {
    answer.setTimeout(20, () => (log("timeout"), done()));
  },
  event: (body, _answer, log, done) => {
    body.once("timeout", () => (log("event"), done()));
    body.setTimeout(20);
  },
  off: (body, _answer, log, done) => {
    const never = () => log("never");
    body.setTimeout(20, never);
    body.setTimeout(0, never);
    setTimeout(done, 50);
  },
  latest: (body, _answer, log, done) => {
    body.setTimeout(10, () => log("first"));
    body.setTimeout(30, () => (log("second"), done()));
  },
  writes: (_body, answer, log, _done) => {
    answer.setTimeout(300, () => log("never"));
    let count = 0;
    const timer = setInterval(() => {
      answer.write("x");
      if (++count === 10) clearInterval(timer), answer.end();
    }, 40);
  },
  answered: (body, _answer, log, done) => {
    body.setTimeout(20, () => log("never"));
    done();
  },
  throws: (body, _answer, log, done) => {
    body.setTimeout(10, () => {
      setTimeout(done, 5);
      throw new Error("in timeout");
    });
  },
  checks: (body, _answer, log, done) => {
    for (const args of [[], [-1], [NaN], [Infinity], ["5"], [null], [20, null], [20, 1], [20, "f"], [20, {}]] as any[]) {
      try {
        log(body.setTimeout(...args) === body);
      } catch (error: any) {
        log(error.name, error.code, error.message);
      }
    }
    body.setTimeout(0);
    done();
  },
  // The client resets this one.
  reset: (body, _answer, log) => {
    body.on("error", () => {});
    body.setTimeout(60, () => log("never"));
  },
  left: (body, _answer, log, done) => {
    body.setTimeout(600000, () => log("never"));
    done();
  },
};
const onlyStream: Record<string, Case> = {
  closed: (body, _answer, log) => {
    body.setTimeout(10, () => log("never"));
    body.close();
  },
  destroyed: (body, _answer, log) => {
    body.setTimeout(10, () => log("never"));
    body.destroy();
    log(body.setTimeout(10, () => log("never")) === body);
  },
};
process.on("uncaughtException", (error) => console.log("  uncaught", error.message));
const log = (...args: unknown[]) => console.log(" ", ...args);
const serve = async (kind: string, all: Record<string, Case>, listen: (server: any) => void) => {
  const server = http2.createServer();
  listen(server);
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
  for (const name of Object.keys(all)) {
    console.log(kind, name);
    const text = await new Promise((resolve) => {
      const request = client.request({ ":path": "/" + name, ":method": "POST" });
      let body = "";
      request.on("data", (chunk) => (body += chunk));
      request.on("close", () => setTimeout(resolve, 60, body));
      request.on("error", () => {});
      request.end("body");
      if (name === "reset") setTimeout(() => request.close(8), 20);
    });
    console.log("  answer", text);
  }
  client.close();
  server.close();
};
await serve("compat", cases, (server) =>
  server.on("request", (request: any, response: any) =>
    cases[request.url.slice(1)](request, response, log, () => response.end("ok"))));
const all = { ...cases, ...onlyStream };
await serve("stream", all, (server) =>
  server.on("stream", (stream: any, headers: any) =>
    all[headers[":path"].slice(1)](stream, stream, log, () => {
      if (!stream.headersSent) stream.respond();
      stream.end("ok");
    })));
